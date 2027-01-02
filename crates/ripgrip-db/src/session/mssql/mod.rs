#[cfg(test)]
mod tests;
mod values;
mod windows_login;
mod wire;

use std::{
    borrow::Cow,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use futures_util::FutureExt as _;
use ripgrip_sql::{Dialect, tokenize};
use rustls::ClientConfig;
use tokio::sync::Notify;

use self::{
    values::Field,
    windows_login::WindowsLogin,
    wire::{Encryption, Login, Message, Proof, Wire, batch, not_tds, port_of},
};
use super::{
    connection_error,
    patience::{ANSWER_TIME, LoginTime},
};
use crate::{
    Collector, Column, DataSource, DbError, Engine, ErrorKind, Finish, Flow, MssqlLogin, Origin, ProxyLogin, Result,
    Sink, TlsMode, Value, Window, edit,
    entra::{Account, Authority, TOKENS, Tokens},
    oauth::TOKEN_NEEDS_TLS,
    tls::Tls,
};

const LOGIN_FAILED: i32 = 18456;
const CANNOT_OPEN_DATABASE: i32 = 4060;
/// From here on, the server ends the session after the error.
const FATAL: u8 = 20;
const NOT_A_PROCESS: i32 = 6106;
/// "Changed database context to …" and the same about the language.
const CHANGED_CONTEXT: [i32; 2] = [5701, 5703];

pub struct Connection {
    /// `None` once something went wrong in the middle of an answer.
    wire: Option<Wire>,
    canceller: Canceller,
    state: State,
    /// The database of the first moment.
    home: String,
    read_only: bool,
}

/// What the server says about the session between its answers.
#[derive(Default)]
struct State {
    /// Its number, or 0. Each batch has to say to which one it belongs.
    transaction: u64,
    notices: Vec<String>,
    packet_size: Option<usize>,
    /// The one that names without a database are looked up in. A `USE` changes it.
    database: String,
    /// Azure sends some clients on to another address.
    other_address: Option<(String, u16)>,
    /// Where to get the token that the server waits for.
    wants_token_from: Option<String>,
    /// What the server says to Windows.
    for_windows: Option<Vec<u8>>,
    is_logged_in: bool,
}

#[derive(Clone, Default)]
pub struct Canceller {
    stop: Arc<Notify>,
    given_up: Arc<Notify>,
    is_running: Arc<AtomicBool>,
}

impl Canceller {
    pub fn cancel(&self) {
        if self.is_running.load(Ordering::Relaxed) {
            self.stop.notify_one();
        }
    }

    pub fn give_up(&self) {
        self.given_up.notify_waiters();
    }
}

/// What a batch has returned besides its rows.
#[derive(Default)]
struct Answer {
    fields: Vec<Field>,
    has_rows: bool,
    affected: Option<u64>,
    errors: Vec<ServerError>,
    /// What the server said about the statement that it is still at.
    last_notice: Option<ServerError>,
    /// Of the sink.
    failure: Option<DbError>,
    has_enough: bool,
    /// The statement came to its end, so it is too late to stop it.
    is_complete: bool,
    was_stopped: bool,
}

struct ServerError {
    number: i32,
    severity: u8,
    message: String,
    line: usize,
    in_procedure: bool,
}

impl Connection {
    /// `tunnel` is the local port that leads to the server, if there is one. The proxy is for the way to Microsoft.
    pub async fn open(
        source: &DataSource,
        password: Option<&str>,
        tunnel: Option<u16>,
        proxy: Option<&ProxyLogin>,
    ) -> Result<Self> {
        Self::open_with(&TOKENS, source, password, tunnel, proxy).await
    }

    async fn open_with(
        tokens: &Tokens,
        source: &DataSource,
        password: Option<&str>,
        tunnel: Option<u16>,
        proxy: Option<&ProxyLogin>,
    ) -> Result<Self> {
        let account = Account::of(source, password)?;
        let is_windows = source.mssql.login == MssqlLogin::Windows;
        if account.is_some() && source.tls != TlsMode::VerifyFull {
            return Err(connection_error(TOKEN_NEEDS_TLS));
        }
        let mut time = LoginTime::new(source.times.to_connect(ANSWER_TIME));
        let (host, instance) = source.server();
        let mut address = match (tunnel, instance) {
            (Some(port), _) => ("127.0.0.1".to_owned(), port),
            // Somebody who writes a port knows it.
            (None, Some(instance)) if source.port == Engine::SqlServer.default_port() => {
                (host.to_owned(), time.on(port_of(host, instance)).await?)
            }
            (None, _) => (host.to_owned(), source.port),
        };
        let mut name = host.to_owned();
        let tls = match source.tls {
            TlsMode::Disable => None,
            _ => Some(Tls::load(source).await?.config_of_1_2()?),
        };
        let canceller = Canceller::default();
        // The first address can be one that only knows where the server is.
        for _ in 0..3 {
            let (mut state, mut windows) = (State::default(), None);
            let asking = async {
                let mut wire =
                    connect(&address, &name, source.tls, tls.clone(), account.is_some(), &canceller.stop).await?;
                let first;
                let proof = match &account {
                    None if is_windows => {
                        // The domain knows the server by its own port, and not by that of the tunnel.
                        let port = if tunnel.is_some() { source.port } else { address.1 };
                        let (login, message) = WindowsLogin::start(&name, port).await?;
                        (windows, first) = (Some(login), message);
                        Proof::Windows(&first)
                    }
                    None => Proof::Password { user: &source.user, password: password.unwrap_or_default() },
                    Some(account) => {
                        let no_tokens = || connection_error("This server does not know logins with Microsoft Entra ID");
                        Proof::Token { way: way_to_token(account), is_wanted: wire.wants_token.ok_or_else(no_tokens)? }
                    }
                };
                let login = Login { proof, server: &name, database: &source.database };
                wire.send(Message::Login, &login.message()).await?;
                let answer = read(&mut wire, &mut state, "", Vec::new(), &mut Collector::new(Window::ALL)).await?;
                Ok((wire, answer))
            };
            let (mut wire, mut answer) = time.on(asking).await?;
            if let Some(account) = &account
                && let Some(from) = state.wants_token_from.take()
            {
                let from = Authority::at(&from)?;
                let token = tokens.get(account, &from, proxy).await?;
                let showing = async {
                    wire.send(Message::Token, &wire::token(&token)).await?;
                    read(&mut wire, &mut state, "", Vec::new(), &mut Collector::new(Window::ALL)).await
                };
                answer = time.on(showing).await?;
                if !answer.errors.is_empty() {
                    tokens.forget(account, &from);
                }
            }
            while let (Some(login), Some(message)) = (windows.take(), state.for_windows.take()) {
                let proving = async {
                    let (login, next) = login.answer(message).await?;
                    match next {
                        Some(next) => wire.send(Message::Windows, &next).await?,
                        None if state.is_logged_in || !answer.errors.is_empty() => return Ok((login, None)),
                        // The answer to the login is a message of its own, for which the server waits for nobody.
                        None => wire.start_message(),
                    }
                    let next = read(&mut wire, &mut state, "", Vec::new(), &mut Collector::new(Window::ALL)).await?;
                    Ok((login, Some(next)))
                };
                let (login, next) = time.on(proving).await?;
                windows = Some(login);
                answer = next.unwrap_or(answer);
            }
            if let Some(error) = answer.error("") {
                return Err(match error.kind {
                    // Another password would not help.
                    ErrorKind::Auth if account.is_some() => connection_error(format!(
                        "The server has no user for this account of Microsoft Entra ID, or not for this database\n{}",
                        error.message
                    )),
                    ErrorKind::Auth if is_windows => {
                        let problem = match cfg!(windows) {
                            true => "The server has no user for this Windows account, or not for this database",
                            false => "The server has no user for this Kerberos ticket, or not for this database",
                        };
                        connection_error(format!("{problem}\n{}", error.message))
                    }
                    _ => error,
                });
            }
            if let Some((host, port)) = state.other_address.take().filter(|_| tunnel.is_none()) {
                (address, name) = ((host.clone(), port), host);
                continue;
            }
            state.notices.clear();
            wire.packet_size = state.packet_size.unwrap_or(wire.packet_size);
            let home = state.database.clone();
            return Ok(Self { wire: Some(wire), canceller, state, home, read_only: source.read_only });
        }
        Err(connection_error("The server sends its clients from one address to the next"))
    }

    pub fn canceller(&self) -> Canceller {
        self.canceller.clone()
    }

    pub fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.state.notices)
    }

    /// The session is where the user wants it to start. Returns the name of this database.
    pub fn make_home(&mut self) -> String {
        self.home.clone_from(&self.state.database);
        self.home.clone()
    }

    /// Whether the session still is in the database that it was made for, which the loaded structure is about.
    pub fn is_home(&self) -> bool {
        self.state.database == self.home
    }

    pub fn in_transaction(&self) -> bool {
        self.state.transaction != 0
    }

    pub async fn ping(&mut self) -> Result<()> {
        self.run("SELECT 1", Vec::new(), &mut Collector::new(Window::ALL)).await.map(|_| ())
    }

    /// `with_origins` costs one more round trip.
    pub async fn fetch(
        &mut self,
        sql: &str,
        with_origins: bool,
        window: Window,
        sink: &mut dyn Sink,
    ) -> Result<Finish> {
        if ripgrip_sql::tsql::is_repeat(sql) {
            return Err(DbError::query("GO cannot run a batch more than once here"));
        }
        if self.read_only {
            // The server has no such mode for a session.
            if let Some(word) = ripgrip_sql::tsql::change(sql) {
                return Err(DbError {
                    position: Some(word.start),
                    ..DbError::query(format!("The data source is read-only, so {} does not run", &sql[word]))
                });
            }
        }
        // It is the only statement that does not work without its sign at the end.
        let is_merge =
            tokenize(sql, Dialect::TSql).iter().any(|token| sql[token.range()].eq_ignore_ascii_case("MERGE"));
        let sql =
            if is_merge && !ripgrip_sql::tsql::is_module(sql) { Cow::from(format!("{sql}\n;")) } else { sql.into() };
        let sql = sql.as_ref();
        let origins = if with_origins { self.origins(sql).await? } else { Vec::new() };
        let mut sink = Windowed { sink, skip: window.offset, offset: window.offset };
        self.run(sql, origins, &mut sink).await
    }

    async fn run(&mut self, sql: &str, origins: Vec<Option<Origin>>, sink: &mut dyn Sink) -> Result<Finish> {
        // It stays away if this does not come to its end.
        let mut wire = self.wire.take().ok_or_else(|| connection_error("The connection was closed"))?;
        // Forgets a wish to stop what has already ended.
        let _ = self.canceller.stop.notified().now_or_never();
        self.canceller.is_running.store(true, Ordering::Relaxed);
        let answer = async {
            wire.send(Message::Batch, &batch(sql, self.state.transaction)).await?;
            read(&mut wire, &mut self.state, sql, origins, sink).await
        };
        let answer = tokio::select! {
            answer = answer => answer,
            () = self.canceller.given_up.notified() => {
                Err(connection_error("Stopped by closing the connection, as the server did not answer"))
            }
        };
        self.canceller.is_running.store(false, Ordering::Relaxed);
        let answer = answer?;
        self.wire = Some(wire);

        if let Some(error) = answer.failure {
            return Err(error);
        }
        if answer.was_stopped && !answer.has_enough && !answer.is_complete {
            return Err(DbError::new(ErrorKind::Cancelled, "Cancelled"));
        }
        if let Some(error) = answer.error(sql) {
            return Err(error);
        }
        Ok(match answer {
            Answer { has_rows: true, .. } => Finish::Rows,
            Answer { affected: Some(count), .. } => Finish::Affected(count),
            _ => Finish::Done,
        })
    }

    /// The table columns behind the columns of a query. The server only tells if somebody asks.
    async fn origins(&mut self, sql: &str) -> Result<Vec<Option<Origin>>> {
        // An origin has no database, so it would stand for the table of this name at home.
        if !self.is_home() {
            return Ok(Vec::new());
        }
        let sql = edit::literal(Engine::SqlServer, &Value::Text(sql.to_owned()));
        let question = format!(
            "SELECT CASE WHEN source_database = DB_NAME() THEN source_schema END, source_table, source_column \
             FROM sys.dm_exec_describe_first_result_set({sql}, NULL, 1) WHERE is_hidden = 0 ORDER BY column_ordinal"
        );
        let mut found = Collector::new(Window::ALL);
        match self.run(&question, Vec::new(), &mut found).await {
            Ok(_) => {}
            // The query itself will say what is wrong with it.
            Err(error) if error.kind == ErrorKind::Query => return Ok(Vec::new()),
            Err(error) => return Err(error),
        }
        let origin = |row: Vec<Value>| {
            let mut names = row.into_iter().map(|name| name.display());
            let mut next = || names.next().flatten();
            Some(Origin { schema: next()?, table: next()?, column: next()? })
        };
        Ok(found.results.pop().unwrap_or_default().rows.into_iter().map(origin).collect())
    }

    /// Runs a `KILL`. Returns `false` if there is no such session any more.
    pub async fn kill(&mut self, command: &str) -> Result<bool> {
        match self.run(command, Vec::new(), &mut Collector::new(Window::ALL)).await {
            Ok(_) => Ok(true),
            Err(error) if error.message.starts_with(&format!("[{NOT_A_PROCESS}]")) => Ok(false),
            Err(error) => Err(error),
        }
    }
}

async fn connect(
    address: &(String, u16),
    name: &str,
    mode: TlsMode,
    tls: Option<ClientConfig>,
    has_token: bool,
    stop: &Arc<Notify>,
) -> Result<Wire> {
    let address = (address.0.as_str(), address.1);
    let Some(tls) = tls else {
        return match Wire::connect(address, None, has_token, stop.clone()).await? {
            (wire, Encryption::NotSupported) => Ok(wire),
            (_, Encryption::On) => Err(connection_error("The server only accepts encrypted connections")),
        };
    };
    match Wire::connect(address, Some((tls, name)), has_token, stop.clone()).await {
        Ok((wire, Encryption::On)) => Ok(wire),
        Ok((_, Encryption::NotSupported)) if mode != TlsMode::Prefer => {
            Err(connection_error("The server does not offer encrypted connections"))
        }
        Err(error) if mode != TlsMode::Prefer => Err(error),
        _ => Wire::connect(address, None, has_token, stop.clone()).await.map(|(wire, _)| wire),
    }
}

/// Reads everything that the server says to a request.
async fn read(
    wire: &mut Wire,
    state: &mut State,
    sql: &str,
    mut origins: Vec<Option<Origin>>,
    sink: &mut dyn Sink,
) -> Result<Answer> {
    let mut answer = Answer::default();
    let mut is_full = false;
    loop {
        if wire.is_at_end().await? {
            if !wire.is_stopping {
                return Ok(answer);
            }
            // The statement was faster than the wish to stop it. That still gets its own answer.
            wire.start_message();
            continue;
        }
        match wire.u8().await? {
            0x81 => {
                answer.fields = values::fields(wire).await?;
                if answer.fields.is_empty() {
                    continue;
                }
                answer.has_rows = true;
                let fields = answer.fields.iter().filter(|field| !field.is_hidden);
                // They only are about the first result.
                let mut origins = std::mem::take(&mut origins);
                if origins.len() != fields.clone().count() {
                    origins.clear();
                }
                let mut origins = origins.into_iter();
                let columns = fields.map(|field| Column {
                    name: field.name.clone(),
                    type_name: field.type_name.clone(),
                    kind: field.kind,
                    origin: origins.next().flatten(),
                });
                let columns = columns.collect();
                is_full = false;
                if answer.failure.is_none() && !answer.has_enough {
                    answer.failure = sink.begin(columns).err();
                }
            }
            kind @ (0xD1 | 0xD2) => {
                let row = values::row(wire, &answer.fields, kind == 0xD2).await?;
                if answer.failure.is_some() || answer.has_enough || is_full {
                    continue;
                }
                match sink.row(row) {
                    Ok(Flow::Continue) => {}
                    // A procedure or an `UPDATE` with `OUTPUT` would stop in the middle of its work.
                    Ok(Flow::Stop) if ripgrip_sql::tsql::change(sql).is_some() => is_full = true,
                    Ok(Flow::Stop) => {
                        answer.has_enough = true;
                        wire.stop().await?;
                    }
                    Err(error) => {
                        answer.failure = Some(error);
                        wire.stop().await?;
                    }
                }
            }
            kind @ (0xFD..=0xFF) => {
                let status = wire.u16().await?;
                let _command = wire.u16().await?;
                let count = wire.u64().await?;
                let is = |bit: u16| status & bit != 0;
                if is(0x20) {
                    wire.is_stopping = false;
                    answer.was_stopped = true;
                    return Ok(answer);
                }
                if is(0x10) {
                    // Inside of a procedure or a trigger, each statement counts for itself. What
                    // comes last is the statement of the batch.
                    let so_far = if kind == 0xFF { answer.affected } else { None };
                    answer.affected = Some(so_far.unwrap_or_default() + count);
                }
                // The server refuses a few statements with a mere notice, such as `GRANT CREATE DATABASE`.
                if let Some(notice) = answer.last_notice.take()
                    && is(0x02)
                    && answer.errors.is_empty()
                {
                    state.notices.pop();
                    answer.errors.push(notice);
                }
                answer.is_complete = !is(0x01) && !is(0x02);
            }
            kind @ (0xAA | 0xAB) => {
                wire.u16().await?;
                let number = i32::from_le_bytes(wire.array().await?);
                let [_state, severity] = wire.array().await?;
                let message = wire.long_text().await?;
                wire.short_text().await?;
                let in_procedure = !wire.short_text().await?.is_empty();
                let line = wire.u32().await? as usize;
                if kind == 0xAA {
                    answer.errors.push(ServerError { number, severity, message, line, in_procedure });
                } else if !CHANGED_CONTEXT.contains(&number) {
                    state.notices.push(message.clone());
                    answer.last_notice = Some(ServerError { number, severity, message, line, in_procedure });
                }
            }
            0xE3 => {
                let length = wire.u16().await?;
                let change = wire.bytes(length.into()).await?.to_vec();
                state.change(&change);
            }
            0x79 => drop(wire.u32().await?),
            0xAC => values::skip_returned(wire).await?,
            // The answer to the login, the order of the rows, and names for old clients.
            token @ (0xAD | 0xA9 | 0xA4 | 0xA5) => {
                state.is_logged_in |= token == 0xAD;
                let length = wire.u16().await?;
                wire.bytes(length.into()).await?;
            }
            0xED => {
                let length = wire.u16().await?;
                state.for_windows = Some(wire.bytes(length.into()).await?.to_vec());
            }
            0xAE => {
                while wire.u8().await? != 0xFF {
                    let length = wire.u32().await?;
                    wire.bytes(length as usize).await?;
                }
            }
            0xEE => {
                let length = wire.u32().await?;
                state.wants_token_from = login_address(wire.bytes(length as usize).await?);
            }
            _ => return Err(not_tds()),
        }
    }
}

/// How the account gets its token, in the numbers of the protocol. The drivers of Microsoft have the same.
fn way_to_token(account: &Account) -> u8 {
    match account {
        Account::ServicePrincipal { .. } => 1,
        Account::AzureCli | Account::Browser { .. } => 3,
    }
}

/// Finds the address among what the server says about tokens: a list with the number, the length and the place of each
/// part, and then the parts. The places are counted from the start of the list.
fn login_address(parts: &[u8]) -> Option<String> {
    const ADDRESS: u8 = 1;
    let count = u32::from_le_bytes(*parts.first_chunk()?) as usize;
    let entry = parts[4..].as_chunks::<9>().0.iter().take(count).find(|entry| entry[0] == ADDRESS)?;
    let [length, place] = [1, 5].map(|at| u32::from_le_bytes([entry[at], entry[at + 1], entry[at + 2], entry[at + 3]]));
    parts.get(place as usize..)?.get(..length as usize).map(wire::utf16)
}

impl State {
    fn change(&mut self, change: &[u8]) {
        let Some((kind, rest)) = change.split_first() else { return };
        let text = |bytes: &[u8]| -> Option<String> {
            let (length, rest) = bytes.split_first()?;
            rest.get(..usize::from(*length) * 2).map(wire::utf16)
        };
        match kind {
            1 => self.database = text(rest).unwrap_or_default(),
            4 => self.packet_size = text(rest).and_then(|size| size.parse().ok()),
            8 => {
                let number = rest.get(1..9).and_then(|bytes| bytes.try_into().ok()).map(u64::from_le_bytes);
                self.transaction = number.unwrap_or_default();
            }
            9 | 10 | 12 | 17 => self.transaction = 0,
            20 => {
                // Its length, the protocol, the port, and the name after its own length.
                let port = rest.get(3..5).map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]));
                let length = rest.get(5..7).map(|bytes| usize::from(u16::from_le_bytes([bytes[0], bytes[1]])));
                let name = length.and_then(|length| rest.get(7..7 + length * 2)).map(wire::utf16);
                self.other_address = name.zip(port);
            }
            _ => {}
        }
    }
}

impl Answer {
    fn error(&self, sql: &str) -> Option<DbError> {
        let first = self.errors.first()?;
        let has = |number: i32| self.errors.iter().any(|error| error.number == number);
        // A database that is not there also counts as a login that has failed.
        let is_login = has(LOGIN_FAILED) && !has(CANNOT_OPEN_DATABASE);
        let mut lines: Vec<String> = Vec::new();
        for ServerError { number, message, .. } in &self.errors {
            let line = format!("[{number}] {message}");
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
        let kind = match self.errors.iter().any(|error| error.severity >= FATAL) {
            _ if is_login => ErrorKind::Auth,
            true => ErrorKind::Connection,
            false => ErrorKind::Query,
        };
        let position = (!first.in_procedure).then(|| first.position(sql)).flatten();
        Some(DbError { position, ..DbError::new(kind, lines.join("\n")) })
    }
}

impl ServerError {
    /// The server only says the line. But its message mostly has the word in quotes.
    fn position(&self, sql: &str) -> Option<usize> {
        let line = self.line.checked_sub(1)?;
        let start: usize = sql.split_inclusive('\n').take(line).map(str::len).sum();
        let rest = sql.get(start..).filter(|rest| !rest.is_empty())?;
        let word = self.message.split('\'').nth(1).filter(|word| !word.is_empty());
        // `dbo.orders` can be there as `[dbo].[orders]`.
        let found = word.and_then(|word| rest.find(word).or_else(|| rest.find(word.rsplit('.').next()?)));
        let blank = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        Some(start + found.unwrap_or(blank))
    }
}

/// Leaves out the rows before the window.
struct Windowed<'a> {
    sink: &'a mut dyn Sink,
    offset: usize,
    skip: usize,
}

impl Sink for Windowed<'_> {
    fn begin(&mut self, columns: Vec<Column>) -> Result<()> {
        self.skip = self.offset;
        self.sink.begin(columns)
    }

    fn row(&mut self, row: Vec<Value>) -> Result<Flow> {
        if self.skip > 0 {
            self.skip -= 1;
            return Ok(Flow::Continue);
        }
        self.sink.row(row)
    }
}
