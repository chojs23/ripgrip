use std::{
    collections::{BTreeSet, HashMap},
    io::Cursor,
    net::Ipv4Addr,
    pin::pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use futures_util::{SinkExt, StreamExt, future::poll_fn};
use ripgrip_sql::{Dialect, TokenKind, tokenize};
use tokio::sync::Notify;
use tokio_postgres::{
    AsyncMessage, CancelToken, Client, Config, SimpleQueryMessage, SimpleQueryRow,
    config::SslMode,
    error::{ErrorPosition, SqlState},
    types::Kind,
};
use tokio_postgres_rustls::MakeRustlsConnect;

use super::{
    connection_error,
    patience::{self, ANSWER_TIME, GiveUp},
};
use crate::{
    Column, DataSource, DbError, Engine, ErrorKind, Finish, Flow, Origin, Result, Sink, TlsMode, Value, ValueKind,
    Window, redshift, tls::Tls,
};

/// Rows per round trip when there is no limit.
const BATCH: usize = 2000;

pub struct Connection {
    client: Client,
    canceller: Canceller,
    notices: Arc<Notices>,
    /// CockroachDB has them too, but nobody can cancel a query that runs inside of one. Those of Redshift
    /// keep the whole result on the leader node.
    has_cursors: bool,
    is_redshift: bool,
    /// The database that a session of CockroachDB has started in. Nobody can leave that of PostgreSQL.
    home: Option<String>,
    /// Whether a session of Redshift was told to `USE` another database.
    has_moved: bool,
}

/// What the server says while a statement runs.
#[derive(Default)]
pub struct Notices {
    texts: Mutex<Vec<String>>,
    came: Notify,
}

impl Notices {
    fn add(&self, text: String) {
        self.texts.lock().unwrap().push(text);
        self.came.notify_one();
    }

    pub fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.texts.lock().unwrap())
    }

    /// Waits until the server says something certain, and takes only that.
    pub async fn find<T>(&self, wanted: impl Fn(&str) -> Option<T>) -> T {
        loop {
            // A notice that comes right after the look is not missed, as the permit stays.
            let found = {
                let mut texts = self.texts.lock().unwrap();
                let found = texts.iter().enumerate().find_map(|(index, text)| Some((index, wanted(text)?)));
                found.map(|(index, found)| {
                    texts.remove(index);
                    found
                })
            };
            match found {
                Some(found) => return found,
                None => self.came.notified().await,
            }
        }
    }
}

#[derive(Clone)]
pub struct Canceller {
    token: CancelToken,
    tls: MakeRustlsConnect,
    pub give_up: Arc<GiveUp>,
    arrival: Arc<tokio::sync::Mutex<Option<Instant>>>,
    /// Whether the current statement should stop.
    is_wanted: Arc<AtomicBool>,
}

/// How long the server takes to pass a wish to cancel on to the process of the session, or longer.
const DELIVERY_TIME: Duration = Duration::from_millis(50);

impl Canceller {
    pub async fn cancel(&self) -> Result<()> {
        // The next statement waits for this.
        let mut arrival = self.arrival.lock().await;
        self.is_wanted.store(true, Ordering::Relaxed);
        let started = Instant::now();
        // This takes a connection of its own.
        self.give_up.unless(self.token.cancel_query(self.tls.clone())).await;
        // It is only on its way now, and that is no longer than the way for all of this.
        *arrival = Some(Instant::now() + started.elapsed().max(DELIVERY_TIME));
        Ok(())
    }

    /// The server does not know which statement somebody wants to stop. If that one has ended meanwhile, the
    /// wish would stop the next one. Without any, the server forgets it.
    async fn let_arrive(&self) {
        if let Some(arrival) = self.arrival.lock().await.take() {
            tokio::time::sleep_until(arrival.into()).await;
        }
    }

    /// A statement takes several steps, and between them the server has nothing to stop. So it forgets a wish that
    /// comes then, and the next step must not begin.
    fn next_step(&self) -> Result<()> {
        match self.is_wanted.load(Ordering::Relaxed) {
            true => Err(DbError::new(ErrorKind::Cancelled, "Cancelled")),
            false => Ok(()),
        }
    }
}

impl Connection {
    /// `tunnel` is the local port that leads to the server, if there is one.
    pub async fn open(source: &DataSource, password: Option<&str>, tunnel: Option<u16>) -> Result<Self> {
        let time = source.times.to_connect(patience::LOGIN_TIME);
        patience::log_in(time, Self::log_in(source, password, tunnel)).await
    }

    async fn log_in(source: &DataSource, password: Option<&str>, tunnel: Option<u16>) -> Result<Self> {
        let mut config = Config::new();
        config
            .host(&source.host)
            .port(tunnel.unwrap_or(source.port))
            .application_name("ripgrip")
            .connect_timeout(source.times.to_connect(ANSWER_TIME))
            .keepalives_idle(patience::SILENCE)
            .keepalives_interval(patience::BETWEEN_QUESTIONS)
            .keepalives_retries(patience::QUESTIONS)
            .ssl_mode(match source.tls {
                TlsMode::Disable => SslMode::Disable,
                TlsMode::Prefer => SslMode::Prefer,
                TlsMode::Require | TlsMode::VerifyCa | TlsMode::VerifyFull => SslMode::Require,
            });
        if tunnel.is_some() {
            // The certificate is still checked against `host`.
            config.hostaddr(Ipv4Addr::LOCALHOST.into());
        }
        if !source.user.is_empty() {
            config.user(&source.user);
        }
        if !source.database.is_empty() {
            config.dbname(&source.database);
        }
        // Without a password the driver fails with a vague configuration error. An empty
        // one makes the server answer with a login error, so the app can ask for it.
        config.password(password.unwrap_or_default());

        let tls = MakeRustlsConnect::new(Tls::load(source).await?.config()?);
        let connected = config.connect(tls.clone()).await.map_err(error).map_err(redshift::explain_login);
        let (client, mut connection) = connected?;

        // The connection future does the socket work and ends when `client` is
        // dropped. Connection errors also reach the statement that is waiting.
        let notices = Arc::new(Notices::default());
        let sink = notices.clone();
        let give_up = Arc::new(GiveUp::default());
        let given_up = give_up.clone();
        let work = async move {
            while let Some(Ok(message)) = poll_fn(|cx| connection.poll_message(cx)).await {
                if let AsyncMessage::Notice(notice) = message {
                    sink.add(format!("{}: {}", notice.severity(), notice.message()));
                }
            }
        };
        tokio::spawn(async move {
            tokio::select! {
                () = work => {}
                () = given_up.wanted() => {}
            }
        });

        if source.read_only {
            let read_only = match source.engine {
                Engine::Redshift => "SET readonly = 1",
                _ => "SET default_transaction_read_only = on",
            };
            client.batch_execute(read_only).await.map_err(error)?;
        }
        let is_redshift = source.engine == Engine::Redshift;
        if is_redshift {
            // The driver asks the server about types that it does not know, first in a way that only newer
            // servers understand. Such an error would break an open transaction, so it has to happen now.
            for sql in ["SELECT NULL::pg_catalog.tinterval", "SELECT JSON_PARSE('null')"] {
                let _ = client.prepare(sql).await;
            }
        }
        let canceller = Canceller {
            token: client.cancel_token(),
            tls,
            give_up,
            arrival: Arc::default(),
            is_wanted: Arc::default(),
        };
        let has_cursors = source.engine == Engine::Postgres;
        Ok(Self { client, canceller, notices, has_cursors, is_redshift, home: None, has_moved: false })
    }

    /// Whether the startup SQL has chosen another database than that of the data source.
    pub async fn has_left(&self, source: &DataSource) -> Result<bool> {
        match source.engine {
            Engine::Cockroach => Ok(current_database(&self.client).await? != source.database),
            _ => Ok(self.has_moved),
        }
    }

    /// The session is where the user wants it to start.
    pub async fn make_home(&mut self, engine: Engine) -> Result<()> {
        self.has_moved = false;
        if engine == Engine::Cockroach {
            self.home = Some(current_database(&self.client).await?);
        }
        Ok(())
    }

    /// Whether the names of schemas still stand for those of the data source, also after a `USE`.
    pub async fn is_home(&self) -> Result<bool> {
        match &self.home {
            Some(home) => Ok(current_database(&self.client).await? == *home),
            None => Ok(!self.has_moved),
        }
    }

    pub fn canceller(&self) -> Canceller {
        self.canceller.clone()
    }

    /// An empty statement also works after an error in a transaction.
    pub async fn ping(&self) -> Result<()> {
        self.client.batch_execute("").await.map_err(error)
    }

    /// Whether the open transaction takes nothing more after an error.
    pub async fn is_broken(&self) -> bool {
        let answer = self.client.batch_execute("SELECT 1").await;
        answer.is_err_and(|error| error.code() == Some(&SqlState::IN_FAILED_SQL_TRANSACTION))
    }

    pub fn notices(&self) -> Arc<Notices> {
        self.notices.clone()
    }

    pub fn take_notices(&mut self) -> Vec<String> {
        self.notices.take()
    }

    /// `with_origins` costs one more round trip.
    pub async fn fetch(
        &mut self,
        sql: &str,
        with_cursor: bool,
        with_origins: bool,
        in_transaction: bool,
        window: Window,
        sink: &mut dyn Sink,
    ) -> Result<Finish> {
        self.canceller.let_arrive().await;
        self.canceller.is_wanted.store(false, Ordering::Relaxed);
        self.canceller.give_up.next_statement();
        let done = self.read(sql, with_cursor, with_origins, in_transaction, window, sink).await;
        self.canceller.give_up.next_statement();
        done.map_err(|error| self.canceller.give_up.explain(error))
    }

    async fn read(
        &mut self,
        sql: &str,
        with_cursor: bool,
        with_origins: bool,
        in_transaction: bool,
        window: Window,
        sink: &mut dyn Sink,
    ) -> Result<Finish> {
        if self.is_redshift {
            self.has_moved = moves(sql).unwrap_or(self.has_moved);
        }
        if ends_step(sql) {
            // Between two messages, a wish to stop would leave the transaction open, and the next statement would
            // commit what should be undone.
            return self.client.batch_execute(sql).await.map(|()| Finish::Done).map_err(|e| error_in(e, sql));
        }
        // The simple query protocol returns every type as text, which is what we
        // want, but no column types. Preparing the statement first provides them,
        // and reports syntax errors with a position in the user's own SQL.
        let statement = self.client.prepare(sql).await.map_err(|e| error_in(e, sql))?;
        let origins = if with_origins { self.origins(statement.columns()).await? } else { HashMap::new() };
        let columns: Vec<Column> = statement
            .columns()
            .iter()
            .map(|c| Column {
                name: c.name().to_owned(),
                type_name: type_name(c.type_().name()),
                kind: match c.type_().kind() {
                    Kind::Enum(_) => ValueKind::Enum,
                    _ => value_kind(c.type_().name()),
                },
                origin: origin_id(c).and_then(|id| origins.get(&id).cloned()),
            })
            .collect();
        self.canceller.next_step()?;

        if with_cursor && !columns.is_empty() && self.has_cursors {
            self.fetch_cursor(sql, columns, in_transaction, window, sink).await?;
            return Ok(Finish::Rows);
        }
        let dialect = if self.is_redshift { Dialect::Redshift } else { Dialect::Postgres };
        // Without columns it is a `SELECT INTO`, which has to take all rows.
        let page = if with_cursor && !columns.is_empty() { page_of(sql, dialect, window) } else { None };
        // A query with a limit of its own is read from the start.
        let mut skipped = if with_cursor && page.is_none() { window.offset } else { 0 };

        let kinds: Vec<ValueKind> = columns.iter().map(|c| c.kind).collect();
        let has_rows = !columns.is_empty();
        if has_rows {
            sink.begin(columns)?;
        }
        let run = page.as_deref().unwrap_or(sql);
        let mut stream = pin!(self.client.simple_query_raw(run).await.map_err(|e| error_in(e, sql))?);
        let mut affected = 0;
        let mut flow = Flow::Continue;
        while let Some(message) = stream.next().await {
            match message.map_err(|e| error_in(e, sql))? {
                SimpleQueryMessage::Row(_) if skipped > 0 => skipped -= 1,
                // PostgreSQL also has rows without columns, as in `SELECT FROM customers`.
                SimpleQueryMessage::Row(row) if has_rows && flow == Flow::Continue => {
                    flow = sink.row(values(&row, &kinds, self.is_redshift)?)?;
                }
                SimpleQueryMessage::CommandComplete(count) => affected = count,
                _ => {}
            }
        }
        Ok(if has_rows { Finish::Rows } else { Finish::Affected(affected) })
    }

    pub async fn copy_in(&mut self, sql: &str, mut next: impl FnMut() -> Result<Option<Vec<u8>>> + Send) -> Result<()> {
        // The server says in which line of the data the problem is.
        let error = |source: tokio_postgres::Error| {
            let place = source.as_db_error().and_then(|db| db.where_()).map(|place| format!("\n{place}"));
            let error = error_in(source, sql);
            DbError { message: error.message + &place.unwrap_or_default(), ..error }
        };
        let mut sink = pin!(self.client.copy_in(sql).await.map_err(error)?);
        // Without `finish`, the server undoes what it has got.
        while let Some(data) = next()? {
            sink.send(Cursor::new(data)).await.map_err(error)?;
        }
        sink.finish().await.map(|_| ()).map_err(error)
    }

    /// The names behind the table and column numbers in the description of a result.
    async fn origins(&self, columns: &[tokio_postgres::Column]) -> Result<HashMap<OriginId, Origin>> {
        let tables: BTreeSet<String> = columns.iter().filter_map(origin_id).map(|(table, _)| table).collect();
        // An origin has no database, so it would stand for the table of this name at home.
        if tables.is_empty() || !self.is_home().await? {
            return Ok(HashMap::new());
        }
        let names = format!(
            "SELECT a.attrelid, a.attnum, n.nspname, c.relname, a.attname
             FROM pg_catalog.pg_attribute a
             JOIN pg_catalog.pg_class c ON c.oid = a.attrelid
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
             WHERE a.attnum > 0 AND a.attrelid IN ({})",
            Vec::from_iter(tables).join(", ")
        );
        let mut origins = HashMap::new();
        for message in self.client.simple_query(&names).await.map_err(error)? {
            if let SimpleQueryMessage::Row(row) = message {
                let text = |index: usize| row.get(index).unwrap_or_default().to_owned();
                origins.insert((text(0), text(1)), Origin { schema: text(2), table: text(3), column: text(4) });
            }
        }
        Ok(origins)
    }

    /// Reads a query through a cursor, so that only the needed rows leave the server.
    async fn fetch_cursor(
        &mut self,
        sql: &str,
        columns: Vec<Column>,
        in_transaction: bool,
        window: Window,
        sink: &mut dyn Sink,
    ) -> Result<()> {
        // Cursors only live inside a transaction. Reuse the user's if there is one:
        // our COMMIT would otherwise end it.
        let begin = if in_transaction { "" } else { "BEGIN; " };
        let declare = format!("{begin}DECLARE ripgrip_cursor NO SCROLL CURSOR FOR {sql}");
        let result = match self.client.batch_execute(&declare).await {
            Ok(()) => self.read_cursor(columns, window, sink).await,
            Err(refusal) => Err(error(refusal)),
        };
        if result.is_err() {
            // A wish to stop must not hit the cleanup.
            self.canceller.let_arrive().await;
        }
        let cleanup = match (&result, in_transaction) {
            (Ok(()), false) => "COMMIT",
            (Err(_), false) => "ROLLBACK",
            // If the server has refused something, this fails too, and the transaction waits for the user to roll it back.
            (_, true) => "CLOSE ripgrip_cursor",
        };
        let cleaned = self.client.batch_execute(cleanup).await.map_err(error);
        result.and(cleaned)
    }

    async fn read_cursor(&self, columns: Vec<Column>, window: Window, sink: &mut dyn Sink) -> Result<()> {
        if window.offset > 0 {
            self.canceller.next_step()?;
            let skip = format!("MOVE FORWARD {} IN ripgrip_cursor", window.offset);
            self.client.batch_execute(&skip).await.map_err(error)?;
        }
        let kinds: Vec<ValueKind> = columns.iter().map(|c| c.kind).collect();
        sink.begin(columns)?;

        let batch = window.limit.map_or(BATCH, |limit| (limit + 1).min(BATCH));
        let fetch = format!("FETCH FORWARD {batch} FROM ripgrip_cursor");
        loop {
            self.canceller.next_step()?;
            let mut count = 0;
            for message in self.client.simple_query(&fetch).await.map_err(error)? {
                if let SimpleQueryMessage::Row(row) = message {
                    count += 1;
                    if sink.row(values(&row, &kinds, false)?)? == Flow::Stop {
                        return Ok(());
                    }
                }
            }
            if count < batch {
                return Ok(());
            }
        }
    }
}

/// Whether this is a single statement that keeps or undoes what came before it.
fn ends_step(sql: &str) -> bool {
    if sql.contains(';') {
        return false;
    }
    let first = tokenize(sql, Dialect::Postgres).into_iter().find(|token| !token.is_trivia());
    let is = |word: &&str| first.is_some_and(|first| sql[first.range()].eq_ignore_ascii_case(word));
    ["COMMIT", "END", "ROLLBACK", "ABORT", "RELEASE"].iter().any(is)
}

/// The query with the limits of a page, and one more row to tell whether there is another page. `None` if
/// it has limits of its own, or locks what it reads.
fn page_of(sql: &str, dialect: Dialect, window: Window) -> Option<String> {
    let limit = window.limit?;
    let (mut depth, mut end) = (0, 0);
    for token in tokenize(sql, dialect).into_iter().filter(|token| !token.is_trivia()) {
        let text = &sql[token.range()];
        match text {
            "(" => depth += 1,
            ")" => depth -= 1,
            ";" => continue,
            _ => {}
        }
        let is_word = matches!(token.kind, TokenKind::Keyword | TokenKind::Ident);
        let ends_query = ["LIMIT", "OFFSET", "FETCH", "FOR"].iter().any(|word| text.eq_ignore_ascii_case(word));
        // As in `SELECT TOP 10`. For PostgreSQL, this is a name.
        let is_top = token.kind == TokenKind::Keyword && text.eq_ignore_ascii_case("TOP");
        if depth == 0 && is_word && (ends_query || is_top) {
            return None;
        }
        end = token.end;
    }
    Some(format!("{} LIMIT {} OFFSET {}", &sql[..end], limit + 1, window.offset))
}

/// The numbers of a table and one of its columns, as text.
type OriginId = (String, String);

async fn current_database(client: &Client) -> Result<String> {
    let answer = client.simple_query("SELECT current_database()").await.map_err(error)?;
    let name = answer.iter().find_map(|message| match message {
        SimpleQueryMessage::Row(row) => row.get(0),
        _ => None,
    });
    Ok(name.unwrap_or_default().to_owned())
}

/// Whether Redshift works in another database after this statement. `None` if it stays where it is.
fn moves(sql: &str) -> Option<bool> {
    let tokens = tokenize(sql, Dialect::Postgres);
    let mut words = tokens.iter().filter(|token| !token.is_trivia()).map(|token| sql[token.range()].to_uppercase());
    match (words.next()?.as_str(), words.next()?.as_str()) {
        ("USE", _) => Some(true),
        ("RESET", "USE") => Some(false),
        _ => None,
    }
}

fn origin_id(column: &tokio_postgres::Column) -> Option<OriginId> {
    Some((column.table_oid()?.to_string(), column.column_id()?.to_string()))
}

/// Redshift writes bytes as hexadecimal digits, and nothing in front of them.
fn values(row: &SimpleQueryRow, kinds: &[ValueKind], has_bare_bytes: bool) -> Result<Vec<Value>> {
    kinds
        .iter()
        .enumerate()
        .map(|(index, kind)| {
            let Some(text) = row.try_get(index).map_err(error)? else { return Ok(Value::Null) };
            Ok(match kind {
                ValueKind::Number => Value::Number(text.to_owned()),
                ValueKind::Bool => Value::Text(if text == "t" { "true" } else { "false" }.to_owned()),
                ValueKind::Binary => text
                    .strip_prefix("\\x")
                    .or_else(|| has_bare_bytes.then_some(text))
                    .and_then(crate::value::unhex)
                    .map_or_else(|| Value::Text(text.to_owned()), Value::Bytes),
                _ => Value::Text(text.to_owned()),
            })
        })
        .collect()
}

/// Array types are named `_int4` internally and shown as `int4[]`.
fn type_name(name: &str) -> String {
    name.strip_prefix('_').map_or_else(|| name.to_owned(), |element| format!("{element}[]"))
}

fn value_kind(type_name: &str) -> ValueKind {
    match type_name {
        "int2" | "int4" | "int8" | "float4" | "float8" | "numeric" | "oid" => ValueKind::Number,
        "bool" => ValueKind::Bool,
        "json" | "jsonb" | "super" => ValueKind::Json,
        "bytea" | "varbyte" => ValueKind::Binary,
        "date" | "time" | "timetz" | "timestamp" | "timestamptz" | "interval" => ValueKind::DateTime,
        "text" | "varchar" | "bpchar" | "char" | "name" | "citext" => ValueKind::Text,
        _ => ValueKind::Other,
    }
}

fn error(error: tokio_postgres::Error) -> DbError {
    let Some(db) = error.as_db_error() else {
        // The outer message is only "error connecting to server". The cause says why.
        let cause = std::error::Error::source(&error).map(|c| format!(": {c}")).unwrap_or_default();
        return connection_error(format!("{error}{cause}"));
    };
    let mut message = format!("[{}] {}: {}", db.code().code(), db.severity(), db.message());
    if let Some(detail) = db.detail() {
        message.push_str(&format!("\nDetail: {detail}"));
    }
    if let Some(hint) = db.hint() {
        message.push_str(&format!("\nHint: {hint}"));
    }
    let kind = match *db.code() {
        SqlState::INVALID_PASSWORD | SqlState::INVALID_AUTHORIZATION_SPECIFICATION => ErrorKind::Auth,
        SqlState::QUERY_CANCELED => ErrorKind::Cancelled,
        _ => ErrorKind::Query,
    };
    DbError::new(kind, message)
}

/// Like [`error`], for an error whose position refers to `sql`.
fn error_in(source: tokio_postgres::Error, sql: &str) -> DbError {
    let position = match source.as_db_error().and_then(|db| db.position()) {
        // Postgres counts characters and starts at 1.
        Some(ErrorPosition::Original(position)) => {
            Some(sql.char_indices().nth(*position as usize - 1).map_or(sql.len(), |(byte, _)| byte))
        }
        _ => None,
    };
    DbError { position, ..error(source) }
}
