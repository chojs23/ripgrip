//! Oracle through the driver of Oracle itself, which needs no other programs.
//!
//! The driver waits for each answer. So every connection has a thread of its own, which gets one piece of work after the
//! other, and the rest of the app only waits for that.

mod numbers;
mod origins;
mod relay;
mod rows;
mod status;
mod values;

use std::{
    collections::HashSet,
    sync::{Arc, Mutex, mpsc},
    thread,
};

use oracledb::{Config, Metadata, OracleVersion, Row, ToDbValue};
use ripgrip_sql::{Dialect, TokenKind, oracle, tokenize};
use tokio::{
    sync::{mpsc as later, oneshot},
    time::timeout,
};

pub(super) use self::status::{INDEX_BYTES, LOCKS, SESSIONS, TABLE_ROWS, indexes};
pub(crate) use self::values::value_kind;
use self::{
    relay::Relay,
    values::{as_text, is_large, type_name, value, without_zeros},
};
use super::{
    Collector, Finish, Flow, Sink, connection_error, first_word,
    patience::{ANSWER_TIME, LOGIN_TIME, LoginTime},
    reader::more_than_reading,
};
use crate::{
    Column, DataSource, DbError, Engine, ErrorKind, Origin, Result, TlsMode, Value, Window,
    oracle::{FORMATS, text_of},
    tls::Tls,
    value::unhex,
    ways::Ways,
};

const ENGINE: Engine = Engine::Oracle;

/// How many rows come with one answer.
const ROWS_AT_ONCE: u32 = 1000;
/// The same if each of them can be megabytes large.
const LARGE_ROWS_AT_ONCE: u32 = 20;

pub struct Connection {
    jobs: mpsc::Sender<Job>,
    calls: Arc<Calls>,
    version: OracleVersion,
    /// Nothing is committed by itself while this is on.
    in_transaction: bool,
    only_reads: bool,
    /// In a transaction of the user, [`Guard::Off`] lets functions change something.
    is_unguarded: bool,
    notices: Vec<String>,
}

type Job = Box<dyn FnOnce(&mut Worker) + Send>;
type Failed = oracledb::Error;

/// What the thread of a connection works with.
struct Worker {
    conn: oracledb::Connection,
    calls: Arc<Calls>,
    /// The types of objects that the driver has read. See [`Worker::learn_types`].
    types: HashSet<String>,
    /// See [`Connection::only_reads`].
    guard: Guard,
}

/// Since version 23, a session can have the server refuse everything that changes something, also in the functions that
/// a query calls. It then refuses `COMMIT` and `ROLLBACK` as well, and nothing of this can change in a transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Guard {
    Missing,
    On,
    /// For the time of a transaction.
    Off,
}

/// Something of the driver that must not be dropped after a panic in it. That would be a second panic, which ends the
/// whole app. This way, only the connection is lost.
struct Held<T>(Option<T>);

impl<T> Held<T> {
    fn new(own: T) -> Self {
        Self(Some(own))
    }

    fn get(&mut self) -> &mut T {
        self.0.as_mut().expect("it is there until it is dropped")
    }
}

impl<T> Drop for Held<T> {
    fn drop(&mut self) {
        if thread::panicking() {
            std::mem::forget(self.0.take());
        }
    }
}

/// Whether the server has something to do, and the way to stop it.
struct Calls {
    relay: Relay,
    state: Mutex<State>,
}

enum State {
    Idle,
    Running,
    /// The signal is on its way. This hears when it has left.
    Stopped(oneshot::Receiver<()>),
}

#[derive(Clone)]
pub struct Canceller(Arc<Calls>);

impl Canceller {
    pub fn cancel(&self) {
        let mut state = self.0.state.lock().unwrap();
        // One that arrives too late would stop the next statement.
        if matches!(*state, State::Running) {
            *state = State::Stopped(self.0.relay.stop_statement());
        }
    }

    pub fn give_up(&self) {
        if !matches!(*self.0.state.lock().unwrap(), State::Idle) {
            self.0.relay.close();
        }
    }
}

impl Drop for Connection {
    /// The thread would wait for the end of the statement, and keep the connection for so long.
    fn drop(&mut self) {
        Canceller(self.calls.clone()).give_up();
    }
}

// ============================================================================
// The login
// ============================================================================

/// What a name after the address stands for. Old servers only have a SID, and people take one for the other.
#[derive(Clone, Copy)]
enum Target {
    Service,
    Sid,
}

impl Connection {
    pub async fn open(source: &DataSource, password: Option<&str>, ways: Ways) -> Result<Self> {
        let tls = match source.tls {
            TlsMode::Disable => None,
            _ => Some(Arc::new(Tls::load(source).await?.config()?)),
        };
        let mut time = LoginTime::new(source.times.to_connect(LOGIN_TIME));
        let ways = Arc::new(ways);
        let mut log_in = async |target| {
            let relay = Relay::open(ways.clone(), (source.host.clone(), source.port), tls.clone());
            // Setting up a tunnel has a limit of its own.
            let relay = relay.await?;
            let config = config(source, password.unwrap_or_default(), relay.port, target)?;
            time.on(Self::log_in(relay, config)).await
        };
        let mut connection = match log_in(Target::Service).await {
            Err(error) if error.message == unknown_name(source) => {
                // If that fails too, the first error is about what the user has most likely meant.
                log_in(Target::Sid).await.map_err(|second| if second.kind == error.kind { error } else { second })?
            }
            connection => connection?,
        };
        connection.on_thread(|worker| worker.conn.execute(FORMATS, &[]).map(drop).map_err(problem)).await??;
        // Only some may not use it, and they have no use for it either.
        let _ = connection.on_thread(|worker| worker.conn.execute("BEGIN DBMS_OUTPUT.ENABLE(NULL); END;", &[])).await?;
        if source.read_only && connection.version.0 >= 23 {
            let guard = |worker: &mut Worker| {
                worker.guard = Guard::Off;
                worker.set_guard(Guard::On).inspect_err(|_| worker.guard = Guard::Missing)
            };
            connection.only_reads = connection.on_thread(guard).await?.is_ok();
        }
        Ok(connection)
    }

    async fn log_in(relay: Relay, config: Config) -> Result<Self> {
        let calls = Arc::new(Calls { relay, state: Mutex::new(State::Running) });
        let (jobs, waiting) = mpsc::channel::<Job>();
        // If nobody waits for the login any more, its end closes the relay, and the thread with it.
        let mut connection = Self {
            jobs,
            calls: calls.clone(),
            version: OracleVersion(0, 0, 0, 0, 0),
            in_transaction: false,
            only_reads: false,
            is_unguarded: false,
            notices: Vec::new(),
        };
        let (told, hears) = oneshot::channel();
        let work = move || {
            let opened = oracledb::connect(config).and_then(|conn| Ok((conn.version()?, conn)));
            let (version, conn) = match opened {
                Ok(opened) => opened,
                Err(error) => return drop(told.send(Err(error))),
            };
            *calls.state.lock().unwrap() = State::Idle;
            let _ = told.send(Ok(version));
            let mut worker = Worker { conn, calls, types: HashSet::new(), guard: Guard::Missing };
            for job in waiting {
                job(&mut worker);
            }
        };
        thread::Builder::new().name("oracle".into()).spawn(work).map_err(connection_error)?;
        match hears.await {
            Ok(Ok(version)) => connection.version = version,
            Ok(Err(error)) => return Err(connection.calls.relay.problem().unwrap_or_else(|| problem(error))),
            Err(_) => return Err(connection_error("The driver of Oracle has failed")),
        }
        Ok(connection)
    }

    /// Lets the thread do this after all that it already has to do.
    async fn on_thread<T: Send + 'static>(&self, work: impl FnOnce(&mut Worker) -> T + Send + 'static) -> Result<T> {
        let (answer, waiting) = oneshot::channel();
        let gone =
            || self.calls.relay.problem().unwrap_or_else(|| connection_error("The server closed the connection"));
        self.jobs.send(Box::new(move |worker| drop(answer.send(work(worker))))).map_err(|_| gone())?;
        waiting.await.map_err(|_| gone())
    }

    pub fn canceller(&self) -> Canceller {
        Canceller(self.calls.clone())
    }

    pub fn in_transaction(&self) -> bool {
        self.in_transaction
    }

    /// Whether the server itself refuses each change.
    pub fn only_reads(&self) -> bool {
        self.only_reads
    }

    pub fn full_version(&self) -> String {
        format!("{}.{}.{}", self.version.0, self.version.1, self.version.2)
    }

    pub fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    pub async fn ping(&mut self) -> Result<()> {
        let pong = self.on_thread(|worker| worker.conn.ping().map_err(problem));
        match timeout(ANSWER_TIME, pong).await {
            Ok(pong) => pong?,
            Err(_) => {
                self.calls.relay.close();
                Err(connection_error("The server does not answer any more"))
            }
        }
    }
}

fn config(source: &DataSource, password: &str, port: u16, target: Target) -> Result<Config> {
    let (user, role) = role_of(&source.user);
    let name = match target {
        Target::Service => "SERVICE_NAME",
        Target::Sid => "SID",
    };
    // It is a part of a text with a syntax of its own.
    if source.database.contains(['(', ')', '=', '"', '\\']) {
        return Err(connection_error(unknown_name(source)));
    }
    // It would also wait after the last try.
    let text = format!(
        "(DESCRIPTION=(RETRY_DELAY=0)(ADDRESS=(PROTOCOL=tcp)(HOST=127.0.0.1)(PORT={port}))(CONNECT_DATA=({name}={})))",
        source.database
    );
    let config = Config::default().set_credentials(user, password).set_auth_mode(role);
    config.set_program("ripgrip").and_then(|config| config.set_connect_string(&text)).map_err(problem)
}

/// Administrators log in `as sysdba`, and every other tool takes that as a part of the name.
fn role_of(user: &str) -> (&str, u8) {
    const ROLES: [(&str, u8); 7] = [
        ("sysdba", oracledb::AUTH_MODE_SYSDBA),
        ("sysoper", oracledb::AUTH_MODE_SYSOPER),
        ("sysasm", oracledb::AUTH_MODE_SYSASM),
        ("sysbackup", oracledb::AUTH_MODE_SYSBKP),
        ("sysdg", oracledb::AUTH_MODE_SYSDGD),
        ("syskm", oracledb::AUTH_MODE_SYSKMT),
        ("sysrac", oracledb::AUTH_MODE_SYSRAC),
    ];
    let words: Vec<&str> = user.split_whitespace().collect();
    if let [name, middle, role] = words[..]
        && middle.eq_ignore_ascii_case("as")
        && let Some((_, mode)) = ROLES.iter().find(|(name, _)| role.eq_ignore_ascii_case(name))
    {
        return (name, *mode);
    }
    (user, oracledb::AUTH_MODE_DEFAULT)
}

fn unknown_name(source: &DataSource) -> String {
    format!("The server has no service {}", source.database)
}

// ============================================================================
// Statements
// ============================================================================

/// What a statement does to the transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    /// Only the app writes this. The server starts a transaction by itself, with the first change.
    Begin,
    /// `SET TRANSACTION`, which has to be the first statement of one.
    Set,
    End,
    /// `RELEASE SAVEPOINT`, which does not exist there.
    Nothing,
}

fn control(sql: &str) -> Option<Control> {
    let words: Vec<String> = tokenize(sql, Dialect::Oracle)
        .into_iter()
        .filter(|token| !token.is_trivia() && &sql[token.range()] != ";")
        .take(3)
        .map(|token| sql[token.range()].to_ascii_uppercase())
        .collect();
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["BEGIN"] => Some(Control::Begin),
        ["SET", "TRANSACTION", ..] => Some(Control::Set),
        ["RELEASE", "SAVEPOINT", _] => Some(Control::Nothing),
        ["ROLLBACK", "TO", ..] | ["ROLLBACK", "WORK", "TO"] => None,
        ["COMMIT" | "ROLLBACK", ..] => Some(Control::End),
        _ => None,
    }
}

/// What comes from the thread while a statement runs.
enum Part {
    Columns(Vec<Column>),
    Rows(Vec<Vec<Value>>),
}

/// What is left to know at the end.
struct Outcome {
    finish: Finish,
    notices: Vec<String>,
    /// The statement has committed what was open, as each change of the structure does.
    has_committed: bool,
}

impl Connection {
    /// Before version 23, a function can change something while a query calls it. So a query with one of the user does
    /// not run for those who may only read. It needs no parentheses there.
    pub async fn refuse_functions(&mut self, sql: &str) -> Result<()> {
        let names = tokenize(sql, Dialect::Oracle)
            .into_iter()
            .filter(|token| matches!(token.kind, TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::Keyword));
        let names: HashSet<String> = names
            .map(|token| match token.kind {
                TokenKind::QuotedIdent => text_of(sql[token.range()].trim_matches('"')),
                _ => text_of(&sql[token.range()].to_uppercase()),
            })
            .collect();
        let names: Vec<String> = names.into_iter().collect();
        // A list has at most 1,000 entries.
        for names in names.chunks(1000) {
            let question = format!(
                "SELECT MIN(name) FROM (
                     SELECT o.object_name name FROM all_objects o WHERE {{kinds}} AND o.object_name IN ({0})
                     UNION ALL
                     SELECT s.synonym_name FROM all_synonyms s
                     JOIN all_objects o ON o.owner = s.table_owner AND o.object_name = s.table_name
                     WHERE {{kinds}} AND s.synonym_name IN ({0}))",
                names.join(", ")
            );
            let kinds = "o.oracle_maintained = 'N' AND o.object_type IN ('FUNCTION', 'PACKAGE', 'TYPE')";
            let mut answer = Collector::new(Window::ALL);
            self.fetch(&question.replace("{kinds}", kinds), false, Window::ALL, &mut answer).await?;
            let found = answer.results.first().and_then(|result| result.rows.first()?.first()?.display());
            if let Some(name) = found {
                return Err(DbError::query(more_than_reading(&name)));
            }
        }
        Ok(())
    }

    /// Without a transaction, each statement is committed by itself. The server would wait for a `COMMIT`.
    pub async fn fetch(&mut self, sql: &str, of_user: bool, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        let control = control(sql).filter(|control| !of_user || matches!(control, Control::Set | Control::End));
        if let Some(Control::Begin | Control::Nothing) = control {
            self.in_transaction |= control == Some(Control::Begin);
            return Ok(Finish::Done);
        }
        if of_user && self.only_reads && self.is_unguarded && control.is_none() {
            Box::pin(self.refuse_functions(sql)).await?;
        }
        let commits = !self.in_transaction && control.is_none();
        let (parts, mut coming) = later::channel(4);
        let text = sql.to_owned();
        let run = self.on_thread(move |worker| {
            worker.call(|worker| match control {
                Some(control) if worker.guard != Guard::Missing => {
                    let before = worker.guard;
                    worker.set_guard(Guard::Off)?;
                    let done = worker.run(&text, of_user, commits, window, &parts);
                    let is_over = if done.is_ok() { control == Control::End } else { before == Guard::On };
                    if is_over {
                        worker.set_guard(Guard::On)?;
                    }
                    done
                }
                _ => worker.run(&text, of_user, commits, window, &parts),
            })
        });
        let (done, taken) = tokio::join!(run, async {
            let taken = pass_on(&mut coming, sink).await;
            // The thread would wait for ever for somebody who takes the rest.
            coming.close();
            taken
        });
        let outcome = match done {
            Ok(outcome) => outcome,
            Err(error) => Err(error),
        };
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(error) => {
                if self.in_transaction && error.kind != ErrorKind::Connection && is_ddl(sql) {
                    // It has committed before it has failed, unless it was not even read.
                    self.in_transaction = self.on_thread(|worker| worker.has_changes()).await?;
                }
                return Err(self
                    .calls
                    .relay
                    .problem()
                    .filter(|_| error.kind == ErrorKind::Connection)
                    .unwrap_or(error));
            }
        };
        match control {
            Some(Control::Set) => (self.in_transaction, self.is_unguarded) = (true, true),
            Some(_) => (self.in_transaction, self.is_unguarded) = (false, false),
            None => self.in_transaction &= !outcome.has_committed,
        }
        self.notices.extend(outcome.notices);
        taken?;
        Ok(outcome.finish)
    }
}

async fn pass_on(coming: &mut later::Receiver<Part>, sink: &mut dyn Sink) -> Result<()> {
    while let Some(part) = coming.recv().await {
        match part {
            Part::Columns(columns) => sink.begin(columns)?,
            Part::Rows(rows) => {
                for row in rows {
                    if sink.row(row)? == Flow::Stop {
                        return Ok(());
                    }
                }
            }
        }
    }
    Ok(())
}

fn is_ddl(sql: &str) -> bool {
    const WORDS: [&str; 15] = [
        "ALTER",
        "ANALYZE",
        "ASSOCIATE",
        "AUDIT",
        "COMMENT",
        "CREATE",
        "DISASSOCIATE",
        "DROP",
        "FLASHBACK",
        "GRANT",
        "NOAUDIT",
        "PURGE",
        "RENAME",
        "REVOKE",
        "TRUNCATE",
    ];
    WORDS.contains(&&*first_word(sql, ENGINE)) && !is_about_session(sql)
}

/// `ALTER SESSION` changes no structure, and keeps the transaction.
pub(super) fn is_about_session(sql: &str) -> bool {
    let words = tokenize(sql, Dialect::Oracle).into_iter().filter(|token| !token.is_trivia());
    let words: Vec<String> = words.take(2).map(|token| sql[token.range()].to_ascii_uppercase()).collect();
    words == ["ALTER", "SESSION"]
}

impl Worker {
    /// Lets others stop what this does.
    fn call<T>(&mut self, work: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        *self.calls.state.lock().unwrap() = State::Running;
        let done = work(self);
        let state = std::mem::replace(&mut *self.calls.state.lock().unwrap(), State::Idle);
        if let State::Stopped(sent) = state
            && !done.as_ref().is_err_and(|error| matches!(error.kind, ErrorKind::Cancelled | ErrorKind::Connection))
        {
            // It was done before the signal has arrived, and the signal now hits what comes next.
            let _ = sent.blocking_recv();
            let _ = self.conn.ping();
        }
        done
    }

    fn set_guard(&mut self, guard: Guard) -> Result<()> {
        if self.guard != guard {
            let value = if guard == Guard::On { "TRUE" } else { "FALSE" };
            self.conn.execute(&format!("ALTER SESSION SET READ_ONLY = {value}"), &[]).map_err(problem)?;
            self.guard = guard;
        }
        Ok(())
    }

    /// Ends the transaction that the server has started for a single statement.
    fn end(&mut self, keeps: bool) -> Result<()> {
        let done = if keeps { self.conn.commit() } else { self.conn.rollback() };
        if keeps && done.is_err() {
            // The user may have stopped it at the last moment. The next statement would save the change after all.
            let _ = self.conn.rollback();
        }
        done.map_err(problem)
    }

    /// Whether there is something that a `COMMIT` would keep.
    fn has_changes(&mut self) -> bool {
        let id = self.conn.query_row("SELECT DBMS_TRANSACTION.LOCAL_TRANSACTION_ID FROM DUAL", &[]);
        id.and_then(|row| row.get::<Option<String>>(0)).map_or(true, |id| id.is_some())
    }

    fn run(
        &mut self,
        sql: &str,
        of_user: bool,
        commits: bool,
        window: Window,
        parts: &later::Sender<Part>,
    ) -> Result<Outcome> {
        let known = if of_user { self.origins(sql)? } else { None };
        let mut sent = Sent::new(sql);
        // The system views have no objects, and the app asks them many questions.
        let asks_views = !of_user && ["all_", "ALL_", "v$", "V$"].iter().any(|view| sql.contains(view));
        if !asks_views {
            self.learn_types(&sent.text)?;
        }
        // The driver would not run a query with a large column that it has only looked at before. Apart from that, it
        // would not notice that a table has other columns by now. And it only tells the type of such a column to somebody
        // who wants to read it bit by bit.
        let statement =
            self.conn.statement(&sent.text).and_then(|builder| builder.exclude_from_cache().fetch_lobs().build());
        let mut statement = Held::new(statement.map_err(|error| sent.problem(error))?);
        let statement = statement.get();
        if statement.is_query() {
            statement.ensure_fully_parsed().map_err(|error| sent.problem(error))?;
            let columns = statement.out_metadata().to_vec();
            // What the app reads from these views is short, also where it could be long.
            let at_once = if asks_views { ROWS_AT_ONCE } else { rows_at_once(&columns) };
            let read = self.read(&sent, &columns, at_once, window, known, parts);
            // Only these keep something open.
            if commits && locks_rows(sql) {
                let guard = self.guard;
                if guard == Guard::On {
                    self.set_guard(Guard::Off)?;
                }
                let ended = self.end(read.is_ok());
                self.set_guard(guard)?;
                read.and(ended)?;
            } else {
                read?;
            }
            return Ok(Outcome { finish: Finish::Rows, notices: Vec::new(), has_committed: false });
        }

        let (is_dml, is_plsql, is_ddl) = (statement.is_dml(), statement.is_plsql(), is_ddl(sql));
        let binds: Vec<&dyn ToDbValue> = sent.values.iter().map(Large::as_bind).collect();
        let mut done = statement.execute(&binds);
        // Not every place takes them.
        if !binds.is_empty()
            && done.as_ref().is_err_and(|error| matches!(code(error), Some(1460 | 1461 | 24816 | 32136)))
        {
            sent = Sent::whole(sql);
            let statement = self.conn.statement(&sent.text).and_then(|builder| builder.exclude_from_cache().build());
            done = statement.and_then(|mut statement| statement.execute(&[]));
        }
        let done = match done {
            Ok(done) => done,
            Err(error) => {
                if commits {
                    let _ = self.end(false);
                }
                return Err(sent.problem(error));
            }
        };
        let finish = if is_dml { Finish::Affected(done.rows_affected()) } else { Finish::Done };
        if commits && !is_ddl {
            self.end(true)?;
        }
        let notices = if of_user && (is_dml || is_plsql) { self.output() } else { Vec::new() };
        if is_ddl && let Some(error) = self.compile_error(sql) {
            return Err(error);
        }
        Ok(Outcome { finish, notices, has_committed: is_ddl })
    }

    /// Lets the driver read the types of the objects in a query, if that also has a large column. The driver would
    /// panic otherwise, as it then needs such a type before it has read it.
    fn learn_types(&mut self, sql: &str) -> Result<()> {
        const READ: &str = "DECLARE
                own INTEGER := DBMS_SQL.OPEN_CURSOR;
                count_of INTEGER;
                columns_of DBMS_SQL.DESC_TAB3;
                types VARCHAR2(32767);
                is_large BOOLEAN := FALSE;
            BEGIN
                DBMS_SQL.PARSE(own, :1, DBMS_SQL.NATIVE);
                DBMS_SQL.DESCRIBE_COLUMNS3(own, count_of, columns_of);
                FOR i IN 1 .. count_of LOOP
                    IF columns_of(i).col_type = 109 AND columns_of(i).col_type_name <> 'XMLTYPE' THEN
                        types := types || '\"' || columns_of(i).col_schema_name || '\".\"'
                            || columns_of(i).col_type_name || '\"' || CHR(10);
                    ELSIF columns_of(i).col_type IN (112, 113, 114, 119, 127) THEN
                        is_large := TRUE;
                    END IF;
                END LOOP;
                DBMS_SQL.CLOSE_CURSOR(own);
                IF is_large THEN
                    :2 := types;
                END IF;
            EXCEPTION WHEN OTHERS THEN
                IF DBMS_SQL.IS_OPEN(own) THEN
                    DBMS_SQL.CLOSE_CURSOR(own);
                END IF;
            END;";
        if !matches!(&*first_word(sql, ENGINE), "SELECT" | "WITH" | "(") {
            return Ok(());
        }
        let read = self.conn.execute(READ, &[&sql, &oracledb::DB_TYPE_LONG]);
        let types = if_possible(read.and_then(|mut done| done.out_bind_data().take::<Option<String>>(0)))?.flatten();
        for name in types.iter().flat_map(|types| types.lines()) {
            if !self.types.contains(name) && if_possible(self.conn.get_type(name))?.is_some() {
                self.types.insert(name.to_owned());
            }
        }
        Ok(())
    }

    /// Passes the rows of a query on.
    fn read(
        &mut self,
        sent: &Sent,
        columns: &[Metadata],
        most: u32,
        window: Window,
        known: Option<Vec<Option<Origin>>>,
        parts: &later::Sender<Part>,
    ) -> Result<()> {
        let origins = known.filter(|known| known.len() == columns.len()).unwrap_or_else(|| vec![None; columns.len()]);
        let shown = columns.iter().zip(origins).map(|(metadata, origin)| {
            let type_name = type_name(metadata);
            Column { name: metadata.name().to_owned(), kind: value_kind(&type_name), type_name, origin }
        });
        let shown: Vec<Column> = shown.collect();

        // One more than wanted tells whether there are more.
        let wanted = window.limit.map(|limit| window.offset.saturating_add(limit).saturating_add(1));
        let at_once = wanted.and_then(|wanted| u32::try_from(wanted).ok()).unwrap_or(u32::MAX).min(most);
        let query = |sql: &str| {
            let builder = self.conn.statement(sql)?.exclude_from_cache();
            builder.fetch_array_size(at_once).prefetch_rows(at_once).build()?.query(&[])
        };
        let as_texts = match InTexts::new(&sent.text, columns) {
            Some(InTexts { sql, locks }) => {
                if locks {
                    // The rows stay locked behind the end of this. It neither needs nor knows their values.
                    const LOCK: &str = "DECLARE own SYS_REFCURSOR; BEGIN OPEN own FOR :1; CLOSE own; END;";
                    self.conn.execute(LOCK, &[&sent.text]).map_err(|error| first_line(problem(error)))?;
                }
                // Not every query can be a part of another one.
                if_possible(query(&sql))?
            }
            None => None,
        };
        let is_changed = as_texts.is_some();
        let mut rows = Held::new(match as_texts {
            Some(rows) => rows,
            None => query(&sent.text).map_err(|error| sent.problem(error))?,
        });
        let rows = rows.get();
        if parts.blocking_send(Part::Columns(shown)).is_err() {
            return Ok(());
        }
        let now = rows.columns().to_vec();
        let has_zone = |index: usize| is_changed && columns[index].db_type().name().starts_with("DB_TYPE_TIMESTAMP_");
        let values = |mut row: Row| -> std::result::Result<Vec<Value>, Failed> {
            let one = |(index, metadata): (usize, &Metadata)| {
                Ok(match value(&mut row, index, metadata)? {
                    Value::Text(text) if has_zone(index) => Value::Text(without_zeros(&text)),
                    value => value,
                })
            };
            now.iter().enumerate().map(one).collect()
        };
        let mut batch = Vec::new();
        for (index, row) in rows.enumerate() {
            let row = row.map_err(|error| sent.problem(error))?;
            if index < window.offset {
                continue;
            }
            batch.push(values(row).map_err(problem)?);
            if batch.len() >= at_once as usize && parts.blocking_send(Part::Rows(std::mem::take(&mut batch))).is_err() {
                return Ok(());
            }
            if wanted.is_some_and(|wanted| index + 1 >= wanted) {
                break;
            }
        }
        // Nobody may want them any more.
        let _ = parts.blocking_send(Part::Rows(batch));
        Ok(())
    }

    /// What the statement has printed.
    fn output(&mut self) -> Vec<String> {
        const READ: &str = "DECLARE
                line VARCHAR2(32767);
                status INTEGER := 0;
                lines VARCHAR2(32767);
            BEGIN
                WHILE status = 0 AND NVL(LENGTHB(lines), 0) < 16000 LOOP
                    DBMS_OUTPUT.GET_LINE(line, status);
                    IF status = 0 THEN
                        lines := SUBSTRB(lines || line || CHR(10), 1, 32767);
                    END IF;
                END LOOP;
                :1 := lines;
            END;";
        let mut all = String::new();
        loop {
            let read = self.conn.execute(READ, &[&oracledb::DB_TYPE_LONG]);
            match read.and_then(|mut done| done.out_bind_data().take::<Option<String>>(0)) {
                Ok(Some(lines)) => all += &lines,
                Ok(None) => break,
                Err(error) => {
                    log::debug!("DBMS_OUTPUT: {error}");
                    break;
                }
            }
        }
        match all.trim_end_matches('\n') {
            "" => Vec::new(),
            text => vec![text.to_owned()],
        }
    }

    /// The server takes a procedure or a view with mistakes, and keeps it as invalid. It only tells when asked.
    fn compile_error(&mut self, sql: &str) -> Option<DbError> {
        let made = Made::new(sql)?;
        let question = "SELECT line, position, text FROM all_errors
            WHERE owner = NVL(:1, SYS_CONTEXT('USERENV', 'CURRENT_SCHEMA')) AND name = :2 AND type = :3
              AND attribute = 'ERROR' ORDER BY sequence";
        let rows = self.conn.query(question, &[&made.schema, &made.name, &made.kind]).ok()?;
        let mut first = None;
        let mut message = format!("{} {} was saved, but it has errors:", made.kind, made.name);
        for row in rows.map_while(|row| row.ok()).take(20) {
            let (line, column): (i64, i64) = (row.get(0).ok()?, row.get(1).ok()?);
            let text: String = row.get(2).ok()?;
            first.get_or_insert((line, column));
            // It says this after each of the others.
            if !text.ends_with("Statement ignored") {
                message += &format!("\n{}", text.trim_end());
            }
        }
        let (line, column) = first?;
        Some(DbError { kind: ErrorKind::Partial, message, position: made.place(sql, line, column) })
    }
}

/// Whether a query keeps something until the end of the transaction: locked rows, or a connection to another server.
fn locks_rows(sql: &str) -> bool {
    let tokens = tokenize(sql, Dialect::Oracle).into_iter().filter(|token| !token.is_trivia());
    let words: Vec<&str> = tokens.map(|token| &sql[token.range()]).collect();
    let is_locking = |pair: &[&str]| pair[0].eq_ignore_ascii_case("FOR") && pair[1].eq_ignore_ascii_case("UPDATE");
    words.windows(2).any(is_locking) || words.contains(&"@")
}

/// A query with the columns as texts that the driver cannot read as they are.
struct InTexts {
    sql: String,
    /// The query itself locks its rows, and this one does not, as it is a part of another one here.
    locks: bool,
}

impl InTexts {
    /// `None` if there are no such columns.
    ///
    /// Each column gets another name inside, as two of them can have the same one.
    fn new(sql: &str, columns: &[Metadata]) -> Option<Self> {
        columns.iter().find_map(|own| as_text(own.db_type(), ""))?;
        let names: Vec<String> = (1..=columns.len()).map(|index| format!("C{index}")).collect();
        let shown =
            names.iter().zip(columns).map(|(name, own)| as_text(own.db_type(), name).unwrap_or_else(|| name.clone()));
        let (names, shown) = (names.join(", "), shown.collect::<Vec<_>>().join(", "));
        let lock = lock_of(sql);
        // It would also read the rows that this leaves out.
        let locks = lock.is_some_and(|lock| !sql[lock..].to_ascii_uppercase().contains("SKIP"));
        let rows = lock.filter(|_| locks).map_or(sql, |lock| &sql[..lock]);
        let sql = format!("WITH ripgrip_rows ({names}) AS ({rows}\n) SELECT {shown} FROM ripgrip_rows");
        Some(Self { sql, locks })
    }
}

/// Where the `FOR UPDATE` of a query starts.
fn lock_of(sql: &str) -> Option<usize> {
    let tokens: Vec<_> = tokenize(sql, Dialect::Oracle).into_iter().filter(|token| !token.is_trivia()).collect();
    let is = |index: usize, word: &str| sql[tokens[index].range()].eq_ignore_ascii_case(word);
    let start = (1..tokens.len()).rev().find(|index| is(index - 1, "FOR") && is(*index, "UPDATE"))?;
    Some(tokens[start - 1].start)
}

fn rows_at_once(columns: &[Metadata]) -> u32 {
    if columns.iter().any(|own| is_large(own.db_type())) { LARGE_ROWS_AT_ONCE } else { ROWS_AT_ONCE }
}

/// `None` for something that may fail. But if the user has stopped it, nothing goes on, and without a connection
/// nothing can.
fn if_possible<T>(done: std::result::Result<T, Failed>) -> Result<Option<T>> {
    match done.map_err(problem) {
        Ok(done) => Ok(Some(done)),
        Err(error) if matches!(error.kind, ErrorKind::Cancelled | ErrorKind::Connection) => Err(error),
        Err(error) => {
            log::debug!("{}", error.message);
            Ok(None)
        }
    }
}

/// Without the lines about the block of the app that a statement has run in.
fn first_line(error: DbError) -> DbError {
    let message = error.message.lines().next().unwrap_or_default().to_owned();
    DbError { message, position: None, ..error }
}

/// A statement as the server gets it.
struct Sent {
    text: String,
    /// Large values, which are not a part of the text. The server would need seconds to read them there.
    values: Vec<Large>,
    /// Where the values were, and how many bytes the text got shorter there.
    shorter: Vec<(usize, usize)>,
    /// How many bytes come before the text of the user, and how many of the user are left out at the start.
    added: usize,
    left_out: usize,
}

impl Sent {
    /// The server refuses a semicolon at the end of SQL, and wants one at the end of PL/SQL. `EXEC` is none of both, but
    /// people know it from `sqlplus`.
    fn new(sql: &str) -> Self {
        let tokens: Vec<_> = tokenize(sql, Dialect::Oracle).into_iter().filter(|token| !token.is_trivia()).collect();
        let word = |index: usize| tokens.get(index).map(|token| sql[token.range()].to_ascii_uppercase());
        let (first, second) = (word(0).unwrap_or_default(), word(1).unwrap_or_default());
        if matches!(&*first, "EXEC" | "EXECUTE") && second != "IMMEDIATE" && !second.is_empty() {
            const BEGIN: &str = "BEGIN ";
            let left_out = tokens[1].start;
            let call = sql[left_out..].trim_end().trim_end_matches(';');
            return Self {
                text: format!("{BEGIN}{call}; END;"),
                values: Vec::new(),
                shorter: Vec::new(),
                added: BEGIN.len(),
                left_out,
            };
        }
        let whole = Self::whole(sql);
        let text = &*whole.text;
        let mut sent = Self::whole("");
        let mut done = 0;
        if matches!(&*first, "INSERT" | "UPDATE" | "DELETE" | "MERGE") {
            let mut index = 0;
            while index < tokens.len() {
                let Some((value, count)) = Large::read(text, &tokens[index..]) else {
                    index += 1;
                    continue;
                };
                let range = tokens[index].start..tokens[index + count - 1].range().end;
                sent.text += &text[done..range.start];
                sent.values.push(value);
                let name = format!(":{}", sent.values.len());
                sent.text += &name;
                sent.shorter.push((sent.text.len(), range.len() - name.len()));
                (done, index) = (range.end, index + count);
            }
        }
        sent.text += &text[done..];
        sent
    }

    /// With all values in the text.
    fn whole(sql: &str) -> Self {
        let text = if oracle::is_block(sql) { sql } else { sql.trim_end().trim_end_matches(';') };
        Self { text: text.to_owned(), values: Vec::new(), shorter: Vec::new(), added: 0, left_out: 0 }
    }

    fn problem(&self, error: Failed) -> DbError {
        let error = problem(error);
        let place = |place: usize| {
            let shorter: usize = self.shorter.iter().filter(|(start, _)| *start <= place).map(|(_, bytes)| bytes).sum();
            place.checked_sub(self.added).map(|place| place + self.left_out + shorter)
        };
        DbError { position: error.position.and_then(place), ..error }
    }
}

/// A value that the app writes in pieces or as many digits, as in [`oracle::text_literal`].
enum Large {
    Text(String),
    Bytes(Vec<u8>),
}

impl Large {
    /// The value that starts with the first token, and the number of its tokens.
    fn read(sql: &str, tokens: &[ripgrip_sql::Token]) -> Option<(Self, usize)> {
        /// What fits into a literal need not go another way.
        const SMALL: usize = 4_000;
        let of_call = |tokens: &[ripgrip_sql::Token], name: &str| {
            let [function, open, text, close, ..] = tokens else { return None };
            let fits = &sql[function.range()] == name && &sql[open.range()] == "(" && &sql[close.range()] == ")";
            let text = (fits && text.kind == TokenKind::String).then(|| &sql[text.range()])?;
            text.strip_prefix('\'')?.strip_suffix('\'')
        };
        if let Some(digits) = of_call(tokens, "HEXTORAW") {
            return (digits.len() > SMALL).then(|| Some((Self::Bytes(unhex(digits)?), 4)))?;
        }
        let mut whole = of_call(tokens, "TO_CLOB")?.replace("''", "'");
        let mut count = 4;
        while let Some(next) = tokens.get(count).filter(|next| &sql[next.range()] == "||")
            && let Some(text) = of_call(&tokens[count + 1..], "TO_CLOB")
        {
            debug_assert!(next.start > 0);
            whole += &text.replace("''", "'");
            count += 5;
        }
        (count > 4).then_some((Self::Text(whole), count))
    }

    fn as_bind(&self) -> &dyn ToDbValue {
        match self {
            Self::Text(text) => text,
            Self::Bytes(bytes) => bytes,
        }
    }
}

/// What a `CREATE` has made, if the server compiles such things.
struct Made {
    schema: Option<String>,
    name: String,
    kind: String,
    /// Where the lines of its errors start.
    start: usize,
}

impl Made {
    fn new(sql: &str) -> Option<Self> {
        const KINDS: [&str; 7] = ["FUNCTION", "LIBRARY", "PACKAGE", "PROCEDURE", "TRIGGER", "TYPE", "VIEW"];
        let tokens: Vec<_> = tokenize(sql, Dialect::Oracle).into_iter().filter(|token| !token.is_trivia()).collect();
        let word = |index: usize| tokens.get(index).map(|token| sql[token.range()].to_ascii_uppercase());
        if !matches!(word(0)?.as_str(), "CREATE" | "ALTER") {
            return None;
        }
        // There are words such as `OR REPLACE EDITIONABLE` in between.
        let place = (1..8).find(|index| word(*index).is_some_and(|word| KINDS.contains(&&*word)))?;
        let (mut kind, mut next) = (word(place)?, place + 1);
        if matches!(&*kind, "PACKAGE" | "TYPE") && word(next)? == "BODY" {
            (kind, next) = (format!("{kind} BODY"), next + 1);
        }
        if word(next)? == "IF" {
            next += 3;
        }
        let name = |index: usize| {
            let token = tokens.get(index)?;
            Some(ripgrip_sql::name_of(&sql[token.range()], Dialect::Oracle))
        };
        let (schema, name) = match word(next + 1).as_deref() {
            Some(".") => (name(next), name(next + 2)?),
            _ => (None, name(next)?),
        };
        // Those of a trigger are counted from its body.
        let body = |token: &&ripgrip_sql::Token| {
            ["BEGIN", "CALL", "COMPOUND", "DECLARE"].iter().any(|own| sql[token.range()].eq_ignore_ascii_case(own))
        };
        let start = match &*kind {
            "TRIGGER" => tokens[next..].iter().find(body)?.start,
            _ => tokens[place].start,
        };
        Some(Self { schema, name, kind, start })
    }

    /// Both count from one.
    fn place(&self, sql: &str, line: i64, column: i64) -> Option<usize> {
        let (line, column) = (usize::try_from(line).ok()?.checked_sub(1)?, usize::try_from(column).ok()?);
        let text = &sql[self.start..];
        let before: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
        let place = self.start + before + column.saturating_sub(1);
        sql.is_char_boundary(place).then_some(place)
    }
}

// ============================================================================
// Errors
// ============================================================================

fn code(error: &Failed) -> Option<usize> {
    match error.kind() {
        oracledb::ErrorKind::DbError(own) => Some(own.code()),
        _ => None,
    }
}

fn problem(error: Failed) -> DbError {
    use oracledb::ErrorKind as Kind;
    /// The server has ended the session, or the connection.
    const LOST: [usize; 12] = [28, 1012, 1033, 1034, 1089, 1090, 1092, 2396, 3113, 3114, 3135, 12537];
    match error.kind() {
        Kind::DbError(own) => {
            let message = own.message().trim_end().to_owned();
            match own.code() {
                1013 => DbError::new(ErrorKind::Cancelled, "Cancelled"),
                1005 | 1017 => DbError::new(ErrorKind::Auth, message),
                code if LOST.contains(&code) => connection_error(message),
                // It also says so if it knows no place.
                _ => DbError { position: Some(own.offset()).filter(|place| *place > 0), ..DbError::query(message) },
            }
        }
        Kind::NoCredentials => DbError::new(ErrorKind::Auth, "The server needs a user and a password"),
        // Their texts name the port of the relay, which means nothing to anybody.
        Kind::InvalidServiceName(_, name, ..) | Kind::InvalidSid(_, name, ..) => {
            connection_error(format!("The server has no service {name}"))
        }
        Kind::ListenerRefusedConnection(.., code) => {
            connection_error(format!("The server has refused the connection: ORA-{code:05}"))
        }
        Kind::DeadConnection | Kind::NotConnected => connection_error("The server closed the connection"),
        Kind::UnexpectedRefuse(_)
        | Kind::ServerVersionNotSupported
        | Kind::StreamOperation
        | Kind::LockPoisoned
        | Kind::OutOfData
        | Kind::UnknownPacketType(_)
        | Kind::UnknownTtcMessageType(..) => connection_error(error),
        _ => DbError::query(error.to_string()),
    }
}
