//! ClickHouse through its interface for HTTP, which every server has. Each statement is a request of its own.

mod answer;
mod status;
mod values;

use std::{
    borrow::Cow,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use http_body_util::{BodyExt as _, Full};
use hyper::{
    Method, Request, Response, StatusCode,
    body::{Bytes, Incoming},
    client::conn::http1::{SendRequest, handshake},
    header::{HOST, HeaderMap, HeaderValue},
};
use hyper_util::rt::TokioIo;
use ripgrip_sql::{Dialect, TokenKind, name_of, tokenize};
use rustls::{ClientConfig, pki_types::ServerName};
use tokio::{net::TcpStream, time::sleep};
use tokio_rustls::TlsConnector;
use uuid::Uuid;

use self::answer::{Answer, problem};
use super::{
    Finish, Sink, connection_error, first_word, mongodb, not_one_row,
    patience::{ANSWER_TIME, GiveUp, LOGIN_TIME, log_in, watch},
    reader::more_than_reading,
    traces::leaves_traces,
};
use crate::{
    Collector, DataSource, DbError, Engine, ErrorKind, Result, TlsMode, Window, aws::reason, clickhouse::text_of,
    tls::Tls,
};

const ENGINE: Engine = Engine::ClickHouse;

/// Names and types come first, and then a line for each row.
const FORMAT: &str = "TabSeparatedWithNamesAndTypes";

/// How long the server keeps a session that nobody uses, in seconds. Most servers do not allow more.
const SESSION_TIME: u32 = 3600;

/// How long a connection can be used again if the server does not say when it closes it.
const IDLE_TIME: Duration = Duration::from_secs(3);

const NO_SESSION: u32 = 372;
const SESSION_IS_BUSY: u32 = 373;
const SESSION_TIME_TOO_LONG: u32 = 374;

/// A part of the name of the error that a user gets who may not change a setting.
const READ_ONLY: &str = "(READONLY)";

pub struct Connection {
    server: Arc<Server>,
    /// What names without a database mean. It goes along with each request, so that it does not need a session.
    database: Option<String>,
    session: Option<ServerSession>,
    /// The server refuses everything that is no reading.
    only_reads: bool,
    time_zone: Option<String>,
    link: Option<Link>,
    running: Arc<Mutex<Option<Running>>>,
}

/// Only there once a statement has left something behind, such as a setting or a temporary table. Behind a load
/// balancer, the next request could reach another server, and that one would not know it.
struct ServerSession {
    id: String,
    time: Option<u32>,
    has_begun: bool,
}

struct Server {
    /// Where to connect to, which can be a tunnel.
    address: (String, u16),
    /// What the server calls itself.
    name: String,
    headers: HeaderMap,
    tls: Option<Arc<ClientConfig>>,
    time: Duration,
}

/// A connection for one request after the other.
struct Link {
    sender: SendRequest<Full<Bytes>>,
    used: Instant,
    /// After this time, the server may be about to close it.
    lasts: Duration,
}

#[derive(Clone)]
struct Running {
    id: String,
    give_up: Arc<GiveUp>,
}

#[derive(Clone)]
pub struct Canceller {
    server: Arc<Server>,
    running: Arc<Mutex<Option<Running>>>,
}

impl Canceller {
    pub async fn cancel(&self) -> Result<()> {
        let running = self.running.lock().unwrap().clone();
        if let Some(Running { id, give_up }) = running {
            let is_over = || self.running.lock().unwrap().as_ref().is_none_or(|now| now.id != id);
            let stop = async {
                // It may not have reached the server yet.
                while !is_over() && !self.server.kill(&id).await? {
                    sleep(Duration::from_millis(200)).await;
                }
                Ok::<(), DbError>(())
            };
            give_up.unless(stop).await;
        }
        Ok(())
    }

    pub fn give_up(&self) {
        if let Some(running) = &*self.running.lock().unwrap() {
            running.give_up.now();
        }
    }
}

// ============================================================================
// The way to the server
// ============================================================================

impl Server {
    async fn link(&self) -> Result<Link> {
        // Every request may need a new connection. Without the box, each of them would carry its whole size around.
        let sender = Box::pin(log_in(self.time, async {
            let (host, port) = &self.address;
            let stream = TcpStream::connect((host.as_str(), *port)).await.map_err(connection_error)?;
            watch(&stream);
            let _ = stream.set_nodelay(true);
            match &self.tls {
                None => talk(stream).await,
                Some(config) => {
                    let name = ServerName::try_from(self.name.clone()).map_err(connection_error)?;
                    talk(TlsConnector::from(config.clone()).connect(name, stream).await.map_err(connection_error)?)
                        .await
                }
            }
        }));
        Ok(Link { sender: sender.await?, used: Instant::now(), lasts: IDLE_TIME })
    }

    fn request(&self, parameters: &[(&str, &str)], sql: &str) -> Request<Full<Bytes>> {
        let parameters: Vec<String> =
            parameters.iter().map(|(name, value)| format!("{name}={}", escape(value))).collect();
        let mut request = Request::new(Full::new(Bytes::copy_from_slice(sql.as_bytes())));
        *request.method_mut() = Method::POST;
        *request.uri_mut() = format!("/?{}", parameters.join("&")).parse().expect("it is escaped");
        *request.headers_mut() = self.headers.clone();
        request
    }

    /// Stops a statement. Returns `false` if the server does not run it.
    async fn kill(&self, id: &str) -> Result<bool> {
        let sql = format!("KILL QUERY WHERE query_id = '{id}' SYNC");
        let mut link = self.link().await?;
        let request = self.request(&[("default_format", FORMAT)], &sql);
        let response = link.sender.send_request(request).await.map_err(lost)?;
        Ok(response.status() == StatusCode::OK
            && response.into_body().collect().await.is_ok_and(|body| !body.to_bytes().is_empty()))
    }
}

async fn talk<S>(stream: S) -> Result<SendRequest<Full<Bytes>>>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let (sender, connection) = handshake(TokioIo::new(stream)).await.map_err(lost)?;
    // Whoever waits for an answer gets its error.
    tokio::spawn(connection);
    Ok(sender)
}

/// The text of these errors only says what was going on. The reason is in their source.
fn lost(error: hyper::Error) -> DbError {
    connection_error(reason(&error))
}

fn escape(text: &str) -> String {
    let escape = |byte: u8| match byte {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => char::from(byte).to_string(),
        _ => format!("%{byte:02X}"),
    };
    text.bytes().map(escape).collect()
}

// ============================================================================
// Statements
// ============================================================================

impl Connection {
    /// `tunnel` is the local port that leads to the server, if there is one.
    pub async fn open(source: &DataSource, password: Option<&str>, tunnel: Option<u16>) -> Result<Self> {
        let tls = match source.tls {
            TlsMode::Disable => None,
            _ => Some(Arc::new(Tls::load(source).await?.config()?)),
        };
        let address = match tunnel {
            Some(port) => ("127.0.0.1".to_owned(), port),
            None => (source.host.clone(), source.port),
        };
        let server = Server {
            address,
            name: source.host.clone(),
            headers: headers(source, password)?,
            tls,
            time: source.times.to_connect(LOGIN_TIME),
        };
        let mut connection = Self {
            server: Arc::new(server),
            database: Some(source.database.clone()).filter(|name| !name.is_empty()),
            session: None,
            only_reads: false,
            time_zone: None,
            link: None,
            running: Arc::default(),
        };
        log_in(source.times.to_connect(LOGIN_TIME), connection.ping()).await?;
        if source.read_only {
            connection.only_read().await?;
        }
        Ok(connection)
    }

    /// Lets the server refuse all changes from now on. Returns whether it did so before.
    pub async fn only_read(&mut self) -> Result<bool> {
        let before = std::mem::replace(&mut self.only_reads, true);
        match self.ping().await {
            // This user can only read in any case, and may not even ask for it.
            Err(error) if error.message.contains(READ_ONLY) => {
                self.only_reads = false;
                Ok(before)
            }
            result => result.map(|()| before),
        }
    }

    pub fn write_again(&mut self) {
        self.only_reads = false;
    }

    /// Goes along with each request, as the name of the database does.
    pub async fn use_time_zone(&mut self, zone: &str) -> Result<()> {
        // It only has names, and those of a difference count the other way round.
        let name = match zone.strip_suffix(":00").unwrap_or(zone).parse::<i8>() {
            Ok(hours) => format!("Etc/GMT{:+}", -hours),
            Err(_) => zone.to_owned(),
        };
        self.time_zone = Some(name);
        self.ping().await.map_err(|error| match error.kind {
            // Somebody who may not choose settings hears about that.
            ErrorKind::Query if !error.message.contains("readonly") => DbError::query(format!(
                "The server does not know the time zone {zone}. Try a difference such as +09:00"
            )),
            _ => error,
        })
    }

    pub fn canceller(&self) -> Canceller {
        Canceller { server: self.server.clone(), running: self.running.clone() }
    }

    /// It also keeps the session on the server.
    pub async fn ping(&mut self) -> Result<()> {
        self.fetch("SELECT 1", Window::ALL, &mut Collector::new(Window::ALL)).await.map(|_| ())
    }

    pub async fn fetch(&mut self, sql: &str, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        let chosen = chosen_database(sql);
        if chosen.is_none() && self.session.is_none() && leaves_traces(sql, ENGINE) {
            self.session =
                Some(ServerSession { id: Uuid::new_v4().to_string(), time: Some(SESSION_TIME), has_begun: false });
        }
        let running = Running { id: Uuid::new_v4().to_string(), give_up: Arc::default() };
        let give_up = running.give_up.clone();
        *self.running.lock().unwrap() = Some(running.clone());
        let done = tokio::select! {
            done = self.ask(&running.id, sql, window, sink) => done,
            () = give_up.wanted() => {
                self.link = None;
                Err(match &self.session {
                    // It waits for the end of the statement on the server.
                    Some(_) => give_up.explain(connection_error("")),
                    None => DbError::new(ErrorKind::Cancelled, "Stopped"),
                })
            }
        };
        *self.running.lock().unwrap() = None;
        give_up.next_statement();
        if done.is_ok() && chosen.is_some() {
            self.database = chosen;
        }
        done
    }

    async fn ask(&mut self, id: &str, sql: &str, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        let started = Instant::now();
        loop {
            let response = self.send(id, sql).await?;
            let status = response.status();
            let lasts = time_to_close(response.headers());
            let header =
                |name: &str| response.headers().get(name).and_then(|value| value.to_str().ok()).map(str::to_owned);
            let (format, summary) = (header("x-clickhouse-format"), header("x-clickhouse-summary"));
            let (code, tag) = (header("x-clickhouse-exception-code"), header("x-clickhouse-exception-tag"));
            let mut body = response.into_body();

            if status != StatusCode::OK || code.is_some() {
                let text = body.collect().await.map(|body| body.to_bytes()).unwrap_or_default();
                self.can_go_on(lasts);
                let (code, error) = problem(&String::from_utf8_lossy(&text), status.as_u16(), sql);
                match (code, &mut self.session) {
                    // The last statement was stopped, but the server is still about to end it.
                    (Some(SESSION_IS_BUSY), Some(_)) if started.elapsed() < ANSWER_TIME => {
                        sleep(Duration::from_millis(100)).await;
                        continue;
                    }
                    (Some(SESSION_TIME_TOO_LONG), Some(session)) if session.time.is_some() => {
                        session.time = None;
                        continue;
                    }
                    (Some(NO_SESSION), _) => {
                        return Err(connection_error("The server has ended the session, as nobody has used it"));
                    }
                    _ => return Err(error),
                }
            }
            if let Some(session) = &mut self.session {
                session.has_begun = true;
            }

            let Some(format) = format else {
                body.collect().await.map_err(lost)?;
                self.can_go_on(lasts);
                let is_insert = first_word(sql, ENGINE) == "INSERT";
                return Ok(match summary.filter(|_| is_insert).and_then(|summary| written_rows(&summary)) {
                    Some(count) => Finish::Affected(count),
                    None => Finish::Done,
                });
            };
            let mut answer = Answer::new(&format, tag.is_some(), window, sink)?;
            while let Some(frame) = body.frame().await {
                // What has come until then can hold the reason.
                let Ok(frame) = frame else { return answer.end(true, sql, sink) };
                if let Some(data) = frame.data_ref()
                    && answer.take(data, sink)?
                {
                    // The server only sees that the connection is closed when it has more rows to send, which can be
                    // much later. And a session is busy until then.
                    let (server, id) = (self.server.clone(), id.to_owned());
                    tokio::spawn(async move { server.kill(&id).await });
                    return Ok(Finish::Rows);
                }
            }
            self.can_go_on(lasts);
            return answer.end(false, sql, sink);
        }
    }

    async fn send(&mut self, id: &str, sql: &str) -> Result<Response<Incoming>> {
        let time = self.session.as_ref().and_then(|session| session.time).map(|time| time.to_string());
        let mut parameters = vec![("query_id", id), ("default_format", FORMAT)];
        if let Some(database) = &self.database {
            parameters.push(("database", database));
        }
        if self.only_reads {
            // The other one that only reads does not allow settings either.
            parameters.push(("readonly", "2"));
        }
        if let Some(zone) = &self.time_zone {
            parameters.push(("session_timezone", zone));
        }
        if let Some(session) = &self.session {
            parameters.push(("session_id", &session.id));
            if let Some(time) = &time {
                parameters.push(("session_timeout", time));
            }
            // Otherwise the server would begin a new one without a word.
            if session.has_begun {
                parameters.push(("session_check", "1"));
            }
        }
        let mut request = self.server.request(&parameters, sql);
        if let Some(mut link) = self.link.take().filter(|link| link.used.elapsed() < link.lasts)
            && link.sender.ready().await.is_ok()
        {
            match link.sender.try_send_request(request).await {
                Ok(response) => {
                    self.link = Some(link);
                    return Ok(response);
                }
                // The server had closed it, and has not seen this request.
                Err(mut error) => match error.take_message() {
                    Some(unsent) => request = unsent,
                    None => return Err(lost(error.into_error())),
                },
            }
        }
        let mut link = self.server.link().await?;
        let response = link.sender.send_request(request).await.map_err(lost)?;
        self.link = Some(link);
        Ok(response)
    }

    /// The whole answer is here, so the connection is free for the next request.
    fn can_go_on(&mut self, lasts: Duration) {
        if let Some(link) = &mut self.link {
            (link.used, link.lasts) = (Instant::now(), lasts);
        }
    }
}

fn headers(source: &DataSource, password: Option<&str>) -> Result<HeaderMap> {
    let value = |text: &str| {
        HeaderValue::from_bytes(text.as_bytes())
            .map_err(|_| DbError::new(ErrorKind::Auth, "The user name or the password has a control character"))
    };
    let host = if source.host.contains(':') { format!("[{}]", source.host) } else { source.host.clone() };
    let user = if source.user.is_empty() { "default" } else { &source.user };
    let mut headers = HeaderMap::new();
    headers.insert(HOST, value(&format!("{host}:{}", source.port))?);
    headers.insert("x-clickhouse-user", value(user)?);
    if let Some(password) = password.filter(|password| !password.is_empty()) {
        let mut password = value(password)?;
        password.set_sensitive(true);
        headers.insert("x-clickhouse-key", password);
    }
    Ok(headers)
}

/// When to stop using a connection, a while before the server closes it: `Keep-Alive: timeout=30, max=9999`
fn time_to_close(headers: &HeaderMap) -> Duration {
    let value = headers.get("keep-alive").and_then(|value| value.to_str().ok()).unwrap_or_default();
    let seconds = value.split(',').find_map(|part| part.trim().strip_prefix("timeout=")?.parse::<u64>().ok());
    seconds.map_or(IDLE_TIME, |seconds| Duration::from_secs(seconds) / 2)
}

fn written_rows(summary: &str) -> Option<u64> {
    let summary: serde_json::Value = serde_json::from_str(summary).ok()?;
    summary["written_rows"].as_str()?.parse().ok()
}

/// The name in `USE shop`.
fn chosen_database(sql: &str) -> Option<String> {
    let tokens: Vec<_> = tokenize(sql, Dialect::ClickHouse)
        .into_iter()
        .filter(|token| !token.is_trivia() && &sql[token.range()] != ";")
        .collect();
    let (first, last) = (tokens.first()?, tokens.last()?);
    let is_name = matches!(last.kind, TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::Keyword);
    let is_use = sql[first.range()].eq_ignore_ascii_case("USE") && matches!(tokens.len(), 2 | 3) && is_name;
    is_use.then(|| name_of(&sql[last.range()], Dialect::ClickHouse))
}

/// Table functions that compute their rows, or take them from tables of this server and its copies.
const OWN_PLACES: &str = "
    cluster clusterallreplicas dictionary format fuzzjson fuzzquery generate_series generaterandom generateseries loop
    merge null numbers numbers_mt primes sqlstandardvalues values view viewexplain viewifpermitted zeros zeros_mt
";

impl Connection {
    /// Refuses a query that reads from elsewhere. A part of it goes there, and another server could write it down.
    ///
    /// Each version of the server has more of these functions, so it is the one to ask.
    pub async fn refuse_other_places(&mut self, sql: &str) -> Result<()> {
        let tokens: Vec<_> =
            tokenize(sql, Dialect::ClickHouse).into_iter().filter(|token| !token.is_trivia()).collect();
        let called = tokens.windows(2).filter(|pair| &sql[pair[1].range()] == "(");
        let called = called.map(|pair| name_of(&sql[pair[0].range()], Dialect::ClickHouse).to_lowercase());
        let is_own = |name: &String| {
            OWN_PLACES.split_whitespace().any(|own| own == name)
                || ["mergetree", "timeseries"].iter().any(|start| name.starts_with(start))
        };
        let names: Vec<String> = called.filter(|name| !is_own(name)).map(|name| text_of(&name)).collect();
        if names.is_empty() {
            return Ok(());
        }
        let question = format!("SELECT name FROM system.table_functions WHERE lower(name) IN ({})", names.join(", "));
        let name = self.first_cell(&question).await?;
        name.map_or(Ok(()), |name| Err(DbError::query(more_than_reading(&name))))
    }
}

// ============================================================================
// Edits of a grid
// ============================================================================

impl Connection {
    /// Runs the statements one by one, as there are no transactions.
    ///
    /// A key does not belong to one row only. So before a change, this counts the rows that it is for.
    pub async fn apply(&mut self, statements: &[String]) -> Result<()> {
        for (index, sql) in statements.iter().enumerate() {
            let mark = Uuid::new_v4().simple().to_string();
            let sql = &*self.with_time_zone(sql).await?;
            let change = Change::read(sql);
            let applied = async {
                if let Some(change) = &change {
                    let count = self.first_cell(&change.count_of_rows()).await?;
                    let count = count.and_then(|count| count.parse().ok()).unwrap_or_default();
                    if count != 1 {
                        return Err(match index {
                            0 => not_one_row(count, sql),
                            _ => DbError::query(format!("A change matched {count} rows instead of 1.\n{sql}")),
                        });
                    }
                }
                let marked = change.as_ref().map(|change| change.marked(&mark));
                self.fetch(marked.as_deref().unwrap_or(sql), Window::ALL, &mut Collector::new(Window::ALL)).await
            };
            if let Err(error) = applied.await {
                let is_made = change.is_some() && self.give_up_change(&mark).await;
                return Err(mongodb::after(index + usize::from(is_made), error));
            }
        }
        Ok(())
    }

    /// Ends a change that has failed or was stopped. The server would go on with it, and make no other change of the
    /// table as long as it fails. Returns whether it was made nevertheless.
    async fn give_up_change(&mut self, mark: &str) -> bool {
        let is_it = format!("position(command, '{mark}') > 0");
        let _ = self.first_cell(&format!("KILL MUTATION WHERE NOT is_done AND {is_it} SYNC")).await;
        let is_made =
            format!("SELECT count() FROM system.mutations WHERE is_done AND latest_fail_reason = '' AND {is_it}");
        matches!(self.first_cell(&is_made).await, Ok(Some(count)) if count != "0")
    }

    async fn first_cell(&mut self, sql: &str) -> Result<Option<String>> {
        let mut found = Collector::new(Window::ALL);
        self.fetch(sql, Window::ALL, &mut found).await?;
        Ok(found.results.first().and_then(|result| result.rows.first()?.first()?.display()))
    }

    /// Names the time zone of this connection in types such as `Array(DateTime)`. The server itself only sees to
    /// values that are a time. What is in a list or a map, a change would read in the time zone of the server.
    async fn with_time_zone<'a>(&mut self, sql: &'a str) -> Result<Cow<'a, str>> {
        let Some(zone) = &self.time_zone else { return Ok(sql.into()) };
        let Some(named) = name_time_zone(sql, zone) else { return Ok(sql.into()) };
        // Before 26.4, the times of a table stay in the zone of the server in any case.
        let version = self.first_cell("SELECT version()").await?.unwrap_or_default();
        let mut parts = version.split('.').map(|part| part.parse().unwrap_or(0));
        Ok(if (parts.next(), parts.next()) >= (Some(26), Some(4)) { named.into() } else { sql.into() })
    }
}

/// `CAST(a AS Array(DateTime))` with the zone in the type. `None` if there is no such type.
fn name_time_zone(sql: &str, zone: &str) -> Option<String> {
    let zone = text_of(zone);
    let tokens: Vec<_> = tokenize(sql, Dialect::ClickHouse).into_iter().filter(|token| !token.is_trivia()).collect();
    let word = |index: usize| tokens.get(index).map_or("", |token| &sql[token.range()]);
    let mut named = sql.to_owned();
    for (index, token) in tokens.iter().enumerate().rev() {
        match (word(index), word(index + 1), word(index + 3)) {
            ("DateTime", next, _) if next != "(" => named.insert_str(token.end, &format!("({zone})")),
            ("DateTime64", "(", ")") => named.insert_str(tokens[index + 2].end, &format!(", {zone}")),
            _ => {}
        }
    }
    (named.len() > sql.len()).then_some(named)
}

/// What a statement of [`RowChange`](crate::RowChange) is made of: it is an `ALTER TABLE … UPDATE … WHERE … SETTINGS …`,
/// or has a `DELETE` in place of the `UPDATE`.
struct Change<'a> {
    table: &'a str,
    before: &'a str,
    condition: &'a str,
    settings: &'a str,
}

impl<'a> Change<'a> {
    fn read(sql: &'a str) -> Option<Self> {
        let tokens: Vec<_> =
            tokenize(sql, Dialect::ClickHouse).into_iter().filter(|token| !token.is_trivia()).collect();
        let mut depth = 0;
        let mut top = Vec::new();
        for token in &tokens {
            match &sql[token.range()] {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth -= 1,
                word if depth == 0 && matches!(token.kind, TokenKind::Keyword | TokenKind::Ident) => {
                    top.push((word, token))
                }
                _ => {}
            }
        }
        let find = |words: &[&str]| top.iter().find(|(word, _)| words.contains(word)).map(|(_, token)| *token);
        let last = |word: &str| top.iter().rfind(|(other, _)| *other == word).map(|(_, token)| *token);
        if top.first()?.0 != "ALTER" {
            return None;
        }
        let (table, change) = (find(&["TABLE"])?, find(&["UPDATE", "DELETE"])?);
        let (condition, settings) = (last("WHERE")?, last("SETTINGS")?);
        Some(Self {
            table: sql[table.end..change.start].trim(),
            before: &sql[..condition.end],
            condition: sql[condition.end..settings.start].trim(),
            settings: &sql[settings.start..],
        })
    }

    fn count_of_rows(&self) -> String {
        format!("SELECT count() FROM {} WHERE {}", self.table, self.condition)
    }

    /// With a part that is always true, to find the change again in the list of the server.
    fn marked(&self, mark: &str) -> String {
        format!("{} ({}) AND '{mark}' <> '' {}", self.before, self.condition, self.settings)
    }
}

/// The text in a literal such as `'it\'s'`.
pub(crate) fn unquoted(literal: &str) -> String {
    let inner = literal.strip_prefix('\'').and_then(|rest| rest.strip_suffix('\'')).unwrap_or(literal);
    String::from_utf8_lossy(&values::unescape(inner.as_bytes())).into_owned()
}

/// The type without what only tells how its values are kept.
pub(crate) fn inner_type(type_name: &str) -> &str {
    values::inner_type(type_name)
}

/// A map as an expression. In a change, ClickHouse makes no map of a text, as it does with lists.
pub(crate) fn map_literal(text: &str) -> Option<String> {
    values::map_literal(text)
}
