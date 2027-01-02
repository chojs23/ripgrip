mod changing;
mod checkup;
pub(crate) mod clickhouse;
mod duckdb;
mod dynamodb;
mod files;
mod items;
mod keep;
mod kerberos;
mod locks;
pub(crate) mod mongodb;
mod mssql;
mod mysql;
mod once;
pub(crate) mod oracle;
mod origins;
mod outdated;
pub(crate) mod patience;
mod postgres;
mod reader;
mod redis;
mod sizes;
mod sqlite;
mod status;
mod summary;
mod traces;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use ripgrip_sql::{StatementKind, TokenKind, split, statement_kind, tokenize, tsql};
use tokio::{sync::oneshot, time::timeout};

pub use changing::may_change;
pub use once::one_statement;
pub use outdated::Submitted;
pub(crate) use postgres::Notices;
pub use reader::Reader;

use self::patience::STOP_TIME;

pub use traces::may_change_schema;

use crate::{
    Catalog, Collector, Column, Credentials, DataSource, DbError, DbObject, Engine, ErrorKind, Isolation, Plan, Result,
    ResultSet, Secret, Value, Window,
    catalog::{self, Assembler, CatalogQueries, Scope, Wanted, text},
    change,
    channels::Heard,
    design,
    documents::DocumentImport,
    edit::{self, Edits, OutdatedCell},
    import::{self, Import},
    joined::{self, Reach},
    key_edit::KeyEdit,
    key_folders::Folder,
    key_memory::KeyMemory,
    keys::{Browse, KeyFacts, KeyKind},
    oracle as oracle_catalog, others, plan,
    proxy::ProxyLogin,
    rebuild,
    records::Records,
    script::Ignore,
    shell,
    sql_log::{Answer, LogStep, OnStep, SessionLog, SqlLog},
    stream_groups::StreamGroups,
    tls,
    tunnel::{Tunnel, Tunnels},
    ways::Ways,
};

/// Receives the rows of a statement as they arrive.
pub trait Sink: Send {
    /// Starts a result set. One statement can return several, like `CALL` in MySQL.
    fn begin(&mut self, columns: Vec<Column>) -> Result<()>;
    fn row(&mut self, row: Vec<Value>) -> Result<Flow>;
}

/// Only counts the rows.
struct Counter(u64);

impl Sink for Counter {
    fn begin(&mut self, _: Vec<Column>) -> Result<()> {
        Ok(())
    }

    fn row(&mut self, _: Vec<Value>) -> Result<Flow> {
        self.0 += 1;
        Ok(Flow::Continue)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Continue,
    /// The sink has enough rows: the server should stop sending them.
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finish {
    /// The statement returned rows.
    Rows,
    /// The statement changed this many rows.
    Affected(u64),
    /// The statement finished and has no row count, like DDL.
    Done,
}

/// What a long task has done.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Of rows or statements.
    pub count: usize,
    /// What the user still has to know.
    pub warning: Option<String>,
}

/// One open connection.
///
/// A session runs one statement at a time. To stop a running statement, use a
/// [`Canceller`], which works from any other task.
pub struct Session {
    driver: Driver,
    /// Stays open for as long as a session uses it.
    _tunnel: Option<Arc<Tunnel>>,
    engine: Engine,
    read_only: bool,
    database: String,
    manual: bool,
    /// A transaction is open, started by us in manual mode or by the user's SQL.
    in_transaction: bool,
    /// It only belongs to one change, and the user does not know of it.
    in_own_step: bool,
    /// A statement of the user may have left something here that a new session would not have.
    has_traces: bool,
    log: Option<SessionLog>,
    /// Notices that nobody has taken yet, but which were told while the statement ran.
    told: Vec<String>,
    /// The old rows of the open transaction, see [`crate::undo`].
    kept: Vec<(crate::Store, i64)>,
    /// `LOCK TABLES` of MySQL is in use.
    locks_tables: bool,
    /// What names without a schema mean at the start. For PostgreSQL that is a search path, and `None` stands for that
    /// of the user.
    home_schema: Option<String>,
}

enum Driver {
    Postgres(Box<postgres::Connection>),
    Mysql(Box<mysql::Connection>),
    Sqlite(sqlite::Connection),
    DuckDb(Box<duckdb::Connection>),
    ClickHouse(Box<clickhouse::Connection>),
    Joined(Box<joined::Connection>),
    Redis(Box<redis::Connection>),
    DynamoDb(Box<dynamodb::Connection>),
    SqlServer(Box<mssql::Connection>),
    Oracle(Box<oracle::Connection>),
    MongoDb(Box<mongodb::Connection>),
    /// No database, but what these files create.
    Files(Box<DataSource>),
}

/// Stops the running statement of one session.
#[derive(Clone)]
pub enum Canceller {
    Postgres(Box<postgres::Canceller>),
    Mysql(Box<mysql::Canceller>),
    Sqlite(sqlite::Canceller),
    DuckDb(duckdb::Canceller),
    ClickHouse(clickhouse::Canceller),
    Joined(joined::Canceller),
    Redis(redis::Canceller),
    DynamoDb(dynamodb::Canceller),
    SqlServer(mssql::Canceller),
    Oracle(oracle::Canceller),
    MongoDb(mongodb::Canceller),
    /// There is nothing to stop.
    Files,
}

impl Canceller {
    pub async fn cancel(&self) -> Result<()> {
        match self {
            Canceller::Postgres(canceller) => canceller.cancel().await,
            Canceller::Mysql(canceller) => canceller.cancel().await,
            Canceller::Joined(canceller) => canceller.cancel().await,
            Canceller::ClickHouse(canceller) => canceller.cancel().await,
            Canceller::MongoDb(canceller) => canceller.cancel().await,
            Canceller::Sqlite(canceller) => {
                canceller.cancel();
                Ok(())
            }
            Canceller::DuckDb(canceller) => {
                canceller.cancel();
                Ok(())
            }
            Canceller::Redis(canceller) => {
                canceller.cancel();
                Ok(())
            }
            Canceller::DynamoDb(canceller) => {
                canceller.cancel();
                Ok(())
            }
            Canceller::SqlServer(canceller) => {
                canceller.cancel();
                Ok(())
            }
            Canceller::Oracle(canceller) => {
                canceller.cancel();
                Ok(())
            }
            Canceller::Files => Ok(()),
        }
    }

    /// Closes the connection under the running work, for a server that does not answer. The others do so by
    /// themselves when they are cancelled.
    pub fn give_up(&self) {
        match self {
            Canceller::Postgres(canceller) => canceller.give_up.now(),
            Canceller::Mysql(canceller) => canceller.give_up(),
            Canceller::SqlServer(canceller) => canceller.give_up(),
            Canceller::Oracle(canceller) => canceller.give_up(),
            Canceller::Joined(canceller) => canceller.give_up(),
            Canceller::ClickHouse(canceller) => canceller.give_up(),
            Canceller::Sqlite(_)
            | Canceller::DuckDb(_)
            | Canceller::Redis(_)
            | Canceller::DynamoDb(_)
            | Canceller::MongoDb(_)
            | Canceller::Files => {}
        }
    }

    /// Waits for this work of the session. If it takes longer than this, it is stopped and fails with
    /// the message.
    pub async fn within<T>(self, time: Duration, message: String, work: impl Future<Output = Result<T>>) -> Result<T> {
        // Only the first of both to end says so. A query that is done must not be cancelled: that
        // could hit the next one.
        let is_over = Arc::new(AtomicBool::new(false));
        let over = is_over.clone();
        let (at_work, ended) = oneshot::channel::<()>();
        // SQLite does not return while it works, so this needs a task of its own.
        let timer = tokio::spawn(async move {
            tokio::time::sleep(time).await;
            if !over.swap(true, Ordering::Relaxed) {
                let _ = self.cancel().await;
                if timeout(STOP_TIME, ended).await.is_err() {
                    self.give_up();
                }
            }
        });
        let result = work.await;
        if !is_over.swap(true, Ordering::Relaxed) {
            timer.abort();
            return result;
        }
        drop(at_work);
        let _ = timer.await;
        result.map_err(|error| match error.kind {
            ErrorKind::Cancelled => DbError::new(ErrorKind::Cancelled, message),
            _ => error,
        })
    }
}

impl Session {
    pub async fn connect(source: &DataSource, credentials: &Credentials, tunnels: &Tunnels) -> Result<Self> {
        Self::connect_through(None, source, credentials, tunnels).await
    }

    /// The proxy only counts if it [`is_for`](crate::Proxy::is_for) the data source.
    pub async fn connect_through(
        proxy: Option<&ProxyLogin>,
        source: &DataSource,
        credentials: &Credentials,
        tunnels: &Tunnels,
    ) -> Result<Self> {
        if !source.files.is_empty() {
            return Self::of_files(source);
        }
        let source = source.to_connect()?;
        let source = &*source;
        let ways = Ways::new(source, credentials, proxy, tunnels);
        // Microsoft can be behind it, also if the server is not.
        let any_proxy = proxy;
        let proxy = proxy.filter(|login| login.proxy.is_for(source));
        // A listener of Oracle can lead to another server, and those with several hosts always do.
        let finds_others = source.engine.has_several_hosts() || source.engine == Engine::Oracle;
        let tunnel = match finds_others {
            // Each server gets its own once it is known.
            true => None,
            false => tunnels.way_to(source, credentials, proxy).await?,
        };
        let password = credentials.get(Secret::Password);
        let port = tunnel.as_ref().map(|tunnel| tunnel.port);
        let driver = match source.engine {
            Engine::Postgres | Engine::Cockroach | Engine::Redshift => {
                postgres::Connection::open(source, password, port).await.map(Box::new).map(Driver::Postgres)
            }
            Engine::Mysql => mysql::Connection::open(source, password, port).await.map(Box::new).map(Driver::Mysql),
            Engine::Sqlite => sqlite::Connection::open(source).map(Driver::Sqlite),
            Engine::DuckDb => duckdb::Connection::open(source).map(Box::new).map(Driver::DuckDb),
            Engine::ClickHouse => {
                clickhouse::Connection::open(source, password, port).await.map(Box::new).map(Driver::ClickHouse)
            }
            Engine::Redis => redis::Connection::open(source, password, ways).await.map(Box::new).map(Driver::Redis),
            Engine::DynamoDb => {
                dynamodb::Connection::open(source, password, proxy).await.map(Box::new).map(Driver::DynamoDb)
            }
            Engine::SqlServer => {
                mssql::Connection::open(source, password, port, any_proxy).await.map(Box::new).map(Driver::SqlServer)
            }
            Engine::Oracle => oracle::Connection::open(source, password, ways).await.map(Box::new).map(Driver::Oracle),
            Engine::MongoDb => {
                mongodb::Connection::open(source, password, ways, any_proxy).await.map(Box::new).map(Driver::MongoDb)
            }
        };
        let driver = match (driver.map_err(|error| tls::explain(error, source)), &tunnel) {
            (Err(error), Some(tunnel)) => return Err(tunnel.explain(error).await),
            (driver, _) => driver?,
        };
        let mut session = Self { _tunnel: tunnel, ..Self::over(driver, source) };
        if source.engine.has_time_zones() && !source.time_zone.is_empty() {
            session.use_time_zone(&source.time_zone).await?;
        }
        if source.isolation.is_some() {
            session.set_isolation(source.isolation).await?;
        }
        if source.engine.is_relational() {
            session.start_with(&source.startup).await?;
            // The next session starts with the same.
            session.has_traces = false;
            session.make_home(source).await?;
        }
        session.home_schema = session.first_schema(source).await?;
        Ok(session)
    }

    /// For queries over the tables of several data sources.
    pub fn join(reach: Arc<dyn Reach>) -> Result<Self> {
        Ok(Self::over(Driver::Joined(Box::new(joined::Connection::open(reach)?)), &DataSource::joining("")))
    }

    /// An empty database of SQLite. It is in memory until it becomes too large, and then in a file
    /// that SQLite deletes at the end.
    pub(crate) fn temporary() -> Result<Self> {
        let nameless = DataSource { database: String::new(), ..DataSource::new(Engine::Sqlite) };
        Ok(Self::over(Driver::Sqlite(sqlite::Connection::open(&nameless)?), &nameless))
    }

    /// Where the SQL files of somebody can create what is in them.
    pub(crate) fn for_files(engine: Engine) -> Result<Self> {
        match engine {
            Engine::DuckDb => {
                let nameless = DataSource { database: String::new(), ..DataSource::new(engine) };
                Ok(Self::over(Driver::DuckDb(Box::new(duckdb::Connection::apart()?)), &nameless))
            }
            _ => Self::temporary(),
        }
    }

    fn over(driver: Driver, source: &DataSource) -> Self {
        Self {
            driver,
            _tunnel: None,
            engine: source.engine,
            read_only: source.read_only,
            database: source.database.clone(),
            manual: false,
            in_transaction: false,
            in_own_step: false,
            has_traces: false,
            log: None,
            told: Vec::new(),
            kept: Vec::new(),
            locks_tables: false,
            home_schema: None,
        }
    }

    /// Without this SQL a session could see or change something else than the user expects, so
    /// there is none if it fails.
    async fn start_with(&mut self, sql: &str) -> Result<()> {
        let shared = match &self.driver {
            Driver::DuckDb(connection) => Some(connection.started()),
            _ => None,
        };
        let mut done = match &shared {
            Some(shared) => Some(shared.lock().await),
            None => None,
        };
        for statement in split(sql, self.engine.dialect()) {
            let sql = &sql[statement.range];
            let ran = match (&mut self.driver, &mut done) {
                (Driver::DuckDb(connection), Some(done)) if duckdb::is_for_all(sql) => connection.start_all(sql, done),
                _ => self.query(sql, Window::first(1)).await.map(|_| ()),
            };
            ran.map_err(|error| match error.kind {
                ErrorKind::Connection => error,
                _ => DbError::new(error.kind, format!("The startup SQL has failed: {}", error.message)),
            })?;
        }
        Ok(())
    }

    pub(crate) async fn use_time_zone(&mut self, zone: &str) -> Result<()> {
        if let Driver::ClickHouse(connection) = &mut self.driver {
            return connection.use_time_zone(zone).await;
        }
        let text = edit::literal(self.engine, &Value::Text(zone.to_owned()));
        let sql = match self.engine {
            // By itself, `+09:00` would be west of Greenwich there, which only POSIX agrees with.
            // It does not know intervals such as `+09:00`.
            Engine::Redshift if zone.starts_with(['+', '-']) => {
                let (hours, minutes) = zone.split_once(':').unwrap_or((zone, "0"));
                let difference = Value::Text(format!("{hours} hours {}{minutes} minutes", &hours[..1]));
                format!("SET TIME ZONE INTERVAL {}", edit::literal(self.engine, &difference))
            }
            Engine::Postgres | Engine::Cockroach if zone.starts_with(['+', '-']) => {
                format!("SET TIME ZONE INTERVAL {text} HOUR TO MINUTE")
            }
            engine if engine.is_postgres_like() => format!("SET TIME ZONE {text}"),
            // It only has names, and those of a difference count the other way round.
            Engine::DuckDb => match zone.strip_suffix(":00").unwrap_or(zone).parse::<i8>() {
                Ok(hours) => format!("SET TimeZone = 'Etc/GMT{:+}'", -hours),
                Err(_) => format!("SET TimeZone = {text}"),
            },
            Engine::Oracle => format!("ALTER SESSION SET TIME_ZONE = {text}"),
            _ => format!("SET SESSION time_zone = {text}"),
        };
        self.exec(&sql).await.map_err(|error| match error.kind {
            ErrorKind::Connection => error,
            // MySQL only knows the names after someone has loaded them.
            _ => DbError::new(
                error.kind,
                format!("The server does not know the time zone {zone}. Try a difference such as +09:00"),
            ),
        })
    }

    /// Writes down all statements from now on. Those of the login are left out, as they have passwords.
    pub fn log_to(&mut self, log: &SqlLog, source: &DataSource) {
        let log = SessionLog::new(log.clone(), source);
        // One command can stand for many, and Redis knows them all.
        match &mut self.driver {
            Driver::Redis(connection) => connection.log = Some(log),
            _ => self.log = Some(log),
        }
    }

    /// Tells about these statements while they run.
    pub fn tell(&mut self, on_step: OnStep) {
        let log = match &mut self.driver {
            Driver::Redis(connection) => &mut connection.log,
            _ => &mut self.log,
        };
        if let Some(log) = log {
            log.on_step = Some(on_step);
        }
    }

    /// For questions that the app asks all the time. They would bury those of the user.
    pub(crate) fn stop_log(&mut self) {
        self.log = None;
    }

    pub fn canceller(&self) -> Canceller {
        match &self.driver {
            Driver::Postgres(c) => Canceller::Postgres(Box::new(c.canceller())),
            Driver::Mysql(c) => Canceller::Mysql(Box::new(c.canceller())),
            Driver::Sqlite(c) => Canceller::Sqlite(c.canceller()),
            Driver::DuckDb(c) => Canceller::DuckDb(c.canceller()),
            Driver::ClickHouse(c) => Canceller::ClickHouse(c.canceller()),
            Driver::Joined(c) => Canceller::Joined(c.canceller()),
            Driver::Redis(c) => Canceller::Redis(c.canceller()),
            Driver::DynamoDb(c) => Canceller::DynamoDb(c.canceller()),
            Driver::SqlServer(c) => Canceller::SqlServer(c.canceller()),
            Driver::Oracle(c) => Canceller::Oracle(c.canceller()),
            Driver::MongoDb(c) => Canceller::MongoDb(c.canceller()),
            Driver::Files(_) => Canceller::Files,
        }
    }

    pub fn engine(&self) -> Engine {
        self.engine
    }

    pub fn in_transaction(&self) -> bool {
        self.in_transaction
    }

    /// Whether a new session would do just as well.
    pub fn is_replaceable(&self) -> bool {
        !self.in_transaction && !self.has_traces
    }

    /// Whether something may be left here that a new session would not have, besides a transaction.
    pub fn has_traces(&self) -> bool {
        self.has_traces
    }

    /// What the user has lost if the connection is gone. `None` if a new one will do just as well.
    pub fn loss(&self) -> Option<&'static str> {
        let lost = match self.engine.is_relational() {
            true if !self.engine.has_transactions() => "Temporary tables and settings of this session are gone.",
            true => "The open transaction, temporary tables and settings of this session are gone.",
            // It may have been in another one since a `SELECT 3` of Redis or a `use shop` of MongoDB.
            false => "Commands run in the database of the data source again. An open transaction is gone.",
        };
        (!self.is_replaceable()).then_some(lost)
    }

    /// Asks the server something that costs nothing. So it sees that somebody is still there, and so
    /// does everything on the way to it.
    pub async fn ping(&mut self) -> Result<()> {
        match &mut self.driver {
            Driver::Postgres(c) => c.ping().await,
            Driver::Mysql(c) => c.ping().await,
            Driver::Redis(c) => c.ping().await,
            Driver::SqlServer(c) => c.ping().await,
            Driver::Oracle(c) => c.ping().await,
            Driver::MongoDb(c) => c.ping().await,
            Driver::ClickHouse(c) => c.ping().await,
            // There is no connection that could be lost.
            Driver::Sqlite(_) | Driver::DuckDb(_) | Driver::Joined(_) | Driver::DynamoDb(_) | Driver::Files(_) => {
                Ok(())
            }
        }
    }

    /// Server messages since the last call, such as `RAISE NOTICE` in Postgres.
    pub fn take_notices(&mut self) -> Vec<String> {
        let mut notices = std::mem::take(&mut self.told);
        notices.extend(self.new_notices());
        notices
    }

    /// Passes the notices on to who follows the statements.
    fn tell_notices(&mut self) {
        let log = match &self.driver {
            Driver::Redis(connection) => &connection.log,
            _ => &self.log,
        };
        let Some(on_step) = log.as_ref().and_then(|log| log.on_step.clone()) else { return };
        for notice in self.new_notices() {
            on_step(LogStep::Notice(notice.clone()));
            self.told.push(notice);
        }
    }

    fn new_notices(&mut self) -> Vec<String> {
        match &mut self.driver {
            Driver::Postgres(c) => c.take_notices(),
            Driver::Redis(c) => c.take_notices(),
            Driver::DynamoDb(c) => c.take_notices(),
            Driver::Joined(c) => c.take_notices(),
            Driver::SqlServer(c) => c.take_notices(),
            Driver::Oracle(c) => c.take_notices(),
            Driver::MongoDb(c) => c.take_notices(),
            Driver::Mysql(_) | Driver::Sqlite(_) | Driver::DuckDb(_) | Driver::ClickHouse(_) | Driver::Files(_) => {
                Vec::new()
            }
        }
    }

    /// The same as they come, also while a statement runs. Only PostgreSQL has them.
    pub(crate) fn notices(&self) -> Option<Arc<Notices>> {
        match &self.driver {
            Driver::Postgres(connection) => Some(connection.notices()),
            _ => None,
        }
    }

    /// Switches between committing every statement and waiting for [`Self::commit`].
    pub async fn set_manual(&mut self, manual: bool) -> Result<()> {
        // Nothing can change there.
        if matches!(self.driver, Driver::Joined(_) | Driver::Files(_)) || !self.engine.has_transactions() {
            return Ok(());
        }
        // MySQL commits by itself around DDL. A `BEGIN` sent earlier would then be
        // gone and later writes would commit at once, so there the server has to
        // keep track of the mode.
        if self.engine == Engine::Mysql {
            self.exec(if manual { "SET autocommit = 0" } else { "SET autocommit = 1" }).await?;
        }
        self.manual = manual;
        if manual { Ok(()) } else { self.commit().await }
    }

    /// For the transactions from now on, and with `None` as the server does it by itself.
    pub async fn set_isolation(&mut self, isolation: Option<Isolation>) -> Result<()> {
        if !isolation.is_none_or(|level| self.engine.isolations().contains(&level)) {
            return Ok(());
        }
        // PostgreSQL would forget it with a rollback.
        if self.in_transaction {
            return Err(DbError::query("The isolation level cannot change inside a transaction"));
        }
        let level = isolation.map(|level| level.label().to_uppercase());
        let sql = match self.engine {
            Engine::Postgres | Engine::Cockroach => match level {
                Some(level) => format!("SET default_transaction_isolation = '{}'", level.to_lowercase()),
                None => "RESET default_transaction_isolation".to_owned(),
            },
            Engine::Mysql => {
                let level = match level {
                    Some(level) => level,
                    // Its name depends on the version.
                    None => {
                        let names = "('transaction_isolation', 'tx_isolation')";
                        let rows = self.rows(&format!("SHOW GLOBAL VARIABLES WHERE Variable_name IN {names}")).await?;
                        rows.first().map(|row| text(row, 1).replace('-', " ")).unwrap_or_default()
                    }
                };
                format!("SET SESSION TRANSACTION ISOLATION LEVEL {level}")
            }
            Engine::SqlServer => {
                format!("SET TRANSACTION ISOLATION LEVEL {}", level.as_deref().unwrap_or("READ COMMITTED"))
            }
            Engine::Oracle => {
                format!("ALTER SESSION SET ISOLATION_LEVEL = {}", level.as_deref().unwrap_or("READ COMMITTED"))
            }
            _ => return Ok(()),
        };
        self.exec(&sql).await
    }

    pub async fn commit(&mut self) -> Result<()> {
        self.end_transaction("COMMIT").await
    }

    pub async fn rollback(&mut self) -> Result<()> {
        self.end_transaction("ROLLBACK").await
    }

    async fn end_transaction(&mut self, command: &str) -> Result<()> {
        if self.in_transaction {
            // There a `BEGIN` inside of a transaction only counts one up.
            let every = if self.engine == Engine::SqlServer { "WHILE @@TRANCOUNT > 0 " } else { "" };
            let is_broken = command == "COMMIT" && self.is_broken().await;
            let mut ended = self.exec(&format!("{every}{command}")).await;
            if command == "COMMIT" {
                ended = ended.map_err(maybe_saved);
            }
            if ended.is_err() && !self.has_ended_by_error().await {
                return ended;
            }
            self.in_transaction = false;
            self.transaction_over(is_broken || ended.is_err() || command == "ROLLBACK");
            ended?;
            if is_broken {
                return Err(DbError::query(UNDONE));
            }
        }
        Ok(())
    }

    /// Whether the server only waits for the end of the transaction because of an error in it.
    async fn is_broken(&mut self) -> bool {
        match &self.driver {
            Driver::Postgres(connection) if self.in_transaction => connection.is_broken().await,
            Driver::DuckDb(connection) if self.in_transaction => connection.is_broken(),
            _ => false,
        }
    }

    /// Whether a refused `COMMIT` has ended the transaction. PostgreSQL then undoes it, for example because of a
    /// deferred foreign key, but not if the mistake is in the command itself.
    async fn has_ended_by_error(&mut self) -> bool {
        match self.engine {
            Engine::DuckDb => !self.in_transaction,
            engine => engine.is_postgres_like() && !self.is_broken().await,
        }
    }

    /// In manual mode the first statement opens the transaction.
    pub(crate) async fn begin_if_manual(&mut self) -> Result<()> {
        if self.manual && !self.in_transaction {
            // Without autocommit, MySQL does this by itself.
            match self.engine {
                Engine::Mysql => {}
                Engine::SqlServer => self.exec("BEGIN TRANSACTION").await?,
                _ => self.exec("BEGIN").await?,
            }
            self.in_transaction = true;
        }
        Ok(())
    }

    /// A change of the structure of CockroachDB commits what is open, even if the change itself fails. This
    /// asks whether that has happened. MySQL does the same, but tells it in each of its answers.
    async fn follow_transaction(&mut self) -> Result<()> {
        if self.engine == Engine::Cockroach && self.in_transaction {
            self.in_transaction = self.number("SHOW TRANSACTION STATUS").await? != "NoTxn";
        }
        Ok(())
    }

    /// Makes names without a schema mean those in this one, and with `None` those that they meant at the start. A new
    /// session can do the same, so this one stays replaceable.
    pub async fn enter_schema(&mut self, schema: Option<&str>) -> Result<()> {
        if let Driver::MongoDb(connection) = &mut self.driver {
            if let Some(name) = schema.or(self.home_schema.as_deref()) {
                connection.enter(name);
            }
            return Ok(());
        }
        let sql = match (schema, &self.home_schema) {
            (Some(name), _) => {
                // PostgreSQL takes any name.
                if self.engine.is_postgres_like() && !self.may_use_schema(name).await? {
                    return Err(DbError::query(format!("There is no schema {name}, or no right to use it")));
                }
                crate::structure::enter(self.engine, name)
            }
            (None, Some(path)) if self.engine.is_postgres_like() => Some(format!("SET search_path = {path}")),
            (None, None) if self.engine.is_postgres_like() => Some("RESET search_path".into()),
            (None, Some(home)) => crate::structure::enter(self.engine, home),
            (None, None) => return Err(DbError::query("The session has started without a schema")),
        };
        self.exec(&sql.unwrap_or_default()).await
    }

    async fn may_use_schema(&mut self, name: &str) -> Result<bool> {
        let name = edit::literal(self.engine, &Value::Text(name.to_owned()));
        let sql = format!(
            "SELECT nspname FROM pg_catalog.pg_namespace WHERE nspname = {name} AND has_schema_privilege(nspname, 'USAGE')"
        );
        Ok(!self.quiet_rows(&sql).await?.is_empty())
    }

    /// What the log does not have to show, as neither the user nor the app has asked for it.
    async fn quiet_rows(&mut self, sql: &str) -> Result<Vec<Vec<Value>>> {
        let log = self.log.take();
        let rows = self.rows(sql).await;
        self.log = log;
        rows
    }

    /// The schema that names without one mean now. MySQL starts without any.
    pub async fn current_schema(&mut self) -> Result<Option<String>> {
        if let Driver::MongoDb(connection) = &self.driver {
            return Ok(Some(connection.database().to_owned()));
        }
        let sql = match self.engine {
            engine if engine.is_postgres_like() => "SELECT current_schema()",
            Engine::DuckDb => "SELECT current_schema()",
            Engine::ClickHouse => "SELECT currentDatabase()",
            Engine::Mysql => "SELECT DATABASE()",
            Engine::Oracle => "SELECT SYS_CONTEXT('USERENV', 'CURRENT_SCHEMA') FROM DUAL",
            _ => return Ok(None),
        };
        let rows = self.quiet_rows(sql).await?;
        Ok(rows.first().and_then(|row| row.first()).and_then(Value::display))
    }

    /// Lets a query over several data sources read all its rows again.
    pub fn forget_rows(&mut self) -> Result<()> {
        match &mut self.driver {
            Driver::Joined(connection) => connection.forget_rows(),
            _ => Ok(()),
        }
    }

    /// Runs one statement and passes the rows of `window` to the sink.
    pub async fn run(&mut self, sql: &str, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        // Also if it fails, as a part of it can have worked.
        self.has_traces |= traces::leaves_traces(sql, self.engine);
        if !self.engine.is_relational() || matches!(self.driver, Driver::Joined(_) | Driver::Files(_)) {
            return self.fetch(sql, window, sink, true).await;
        }
        self.follow_locks(sql);
        let (control, was_open) = (transaction_control(sql, self.engine), self.in_transaction);
        if control.is_none()
            && !is_setting(sql, self.engine)
            && !(self.engine == Engine::SqlServer && controls_transaction(sql))
        {
            self.begin_if_manual().await?;
        }
        let word = first_word(sql, self.engine);
        let undoes = matches!(&*word, "ROLLBACK" | "ABORT");
        let commits = control.is_some() && !undoes && !matches!(&*word, "BEGIN" | "START");
        let is_broken = commits && self.is_broken().await;
        let guard = if control.is_none() { self.guard(sql).await? } else { None };
        let mut finish = self.fetch(sql, window, sink, true).await;
        let mut followed = Ok(());
        let is_other = control.is_none() && statement_kind(sql, self.engine.dialect()) == StatementKind::Other;
        if is_other {
            followed = self.follow_transaction().await;
        }
        if let Some([accept, undo]) = guard.filter(|_| self.in_transaction) {
            self.end_guard(finish.is_ok(), &accept, &undo).await;
        }
        if let Some(open) = control.filter(|_| finish.is_ok()) {
            self.in_transaction = open;
        } else if commits && self.has_ended_by_error().await {
            self.in_transaction = false;
        }
        if let Driver::Mysql(connection) = &mut self.driver
            && let Ok(open) = connection.in_transaction().await
        {
            self.in_transaction = open;
        }
        if is_broken && finish.is_ok() {
            finish = Err(DbError::query(UNDONE));
        }
        if was_open && (!self.in_transaction || finish.is_ok() && begins_next(sql, self.engine)) {
            // An error of SQL Server or a deadlock in MySQL can undo everything.
            let is_committed = is_other && self.engine.commits_changes_of_structure()
                || self.engine == Engine::SqlServer && can_commit(sql);
            let is_undone = finish.is_err() && !is_committed;
            self.transaction_over(undoes || is_undone);
            if is_undone && !undoes && !self.in_own_step {
                finish = finish.map_err(all_undone);
            }
        }
        let finish = finish?;
        followed?;
        Ok(match finish {
            Finish::Affected(_) if statement_kind(sql, self.engine.dialect()) != StatementKind::Write => Finish::Done,
            finish => finish,
        })
    }

    /// After an error, PostgreSQL refuses everything until the transaction is rolled back. With a savepoint before each
    /// statement, only that statement is undone. This returns how to keep and to undo it.
    ///
    /// A transaction that the user has begun in a script stays as the server does it: the `COMMIT` at its end
    /// must not keep the half of it.
    async fn guard(&mut self, sql: &str) -> Result<Option<[String; 2]>> {
        let can_guard =
            self.manual && self.in_transaction && matches!(self.engine, Engine::Postgres | Engine::Cockroach);
        // A savepoint of the user would go with the one around it, and the server refuses to change the
        // transaction after a savepoint.
        let is_about_transaction = match &*first_word(sql, self.engine) {
            "SAVEPOINT" | "RELEASE" => true,
            "SET" => sql.to_ascii_uppercase().contains("TRANSACTION"),
            _ => false,
        };
        if !can_guard || is_about_transaction {
            return Ok(None);
        }
        let [begin, accept, undo] = self.savepoint("ripgrip_statement");
        match self.quietly(async |session| session.exec(&begin).await).await {
            Ok(()) => Ok(Some([accept, undo])),
            // The transaction already waits for its end. The statement tells so.
            Err(error) if error.kind == ErrorKind::Query => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// If this fails, the transaction is broken as it would be without a savepoint.
    async fn end_guard(&mut self, has_worked: bool, accept: &str, undo: &str) {
        self.quietly(async |session| {
            if has_worked || session.exec(undo).await.is_ok() {
                let _ = session.exec(accept).await;
            }
        })
        .await;
    }

    /// Runs one statement and gathers its rows.
    pub async fn query(&mut self, sql: &str, window: Window) -> Result<(Vec<ResultSet>, Finish)> {
        let mut collector = Collector::new(window);
        let finish = self.run(sql, window, &mut collector).await?;
        Ok((collector.results, finish))
    }

    /// How many rows a query has.
    pub async fn count_rows(&mut self, sql: &str) -> Result<u64> {
        if let Some(count) = self.counting(sql) {
            match self.query(&count, Window::first(1)).await {
                Ok((results, _)) => {
                    let count = results.first().and_then(|result| result.rows.first()?.first()?.display());
                    return Ok(count.and_then(|count| count.parse().ok()).unwrap_or_default());
                }
                // Not every query can stand in another one there, such as one that has two columns of the same name.
                Err(error) if error.kind == ErrorKind::Query && self.counts_after_error() => {}
                Err(error) => return Err(error),
            }
        }
        let mut counter = Counter(0);
        self.run(sql, Window::ALL, &mut counter).await?;
        Ok(counter.0)
    }

    /// The SQL that lets the server count the rows of a query.
    fn counting(&self, sql: &str) -> Option<String> {
        if self.engine == Engine::MongoDb {
            // Transactions do not have the command for this.
            return shell::counting(sql).filter(|_| !self.in_transaction);
        }
        let word = first_word(sql, self.engine);
        let can_nest = match &*word {
            "WITH" | "VALUES" | "TABLE" => true,
            "FROM" => matches!(self.engine, Engine::ClickHouse | Engine::DuckDb),
            _ => false,
        };
        if !self.engine.is_relational() || matches!(self.driver, Driver::Joined(_)) || !can_nest {
            return None;
        }
        let tokens = tokenize(sql, self.engine.dialect());
        let last = tokens.iter().rfind(|token| !token.is_trivia() && &sql[token.range()] != ";")?;
        let count = edit::count_all(self.engine);
        let named = if self.engine == Engine::Oracle { "" } else { "AS " };
        let query = &sql[..last.end];
        Some(match self.engine {
            Engine::SqlServer => tsql::count_of(query, count),
            _ => format!("SELECT {count} FROM ({query}) {named}ripgrip_rows"),
        })
    }

    /// Whether an open transaction goes on after a statement that has failed.
    fn counts_after_error(&self) -> bool {
        matches!(self.engine, Engine::Mysql | Engine::SqlServer | Engine::Oracle | Engine::ClickHouse)
    }

    /// Like [`Self::query`], but stops a statement that takes longer than this.
    pub async fn query_within(
        &mut self,
        time: Duration,
        sql: &str,
        window: Window,
    ) -> Result<(Vec<ResultSet>, Finish)> {
        let message = format!("Not done after {} s", time.as_secs());
        self.canceller().within(time, message, self.query(sql, window)).await
    }

    /// Reads a page of the keys of Redis, or of a value.
    pub async fn browse(&mut self, browse: &Browse, window: Window) -> Result<ResultSet> {
        let mut collector = Collector::new(window);
        let has_more = self.browse_into(browse, window, &mut collector).await?;
        let page = collector.results.pop().unwrap_or_default();
        Ok(ResultSet { has_more, ..page })
    }

    /// Passes the rows of `window` on. Returns whether there can be more after them.
    pub async fn browse_into(&mut self, browse: &Browse, window: Window, sink: &mut dyn Sink) -> Result<bool> {
        match &mut self.driver {
            Driver::Redis(c) => {
                let has_more = c.browse(browse, window, sink).await;
                self.tell_notices();
                has_more
            }
            _ => Err(DbError::query(format!("{} has no keys to look at", self.engine.label()))),
        }
    }

    /// Submits edits of a value of Redis: either all of them, or none.
    pub async fn change_key(&mut self, edit: &KeyEdit) -> Result<()> {
        match &mut self.driver {
            Driver::Redis(c) => c.change(edit).await,
            _ => Err(DbError::query(format!("{} has no keys to change", self.engine.label()))),
        }
    }

    /// Listens to channels of Redis until the connection ends, and returns the reason. Drop this to
    /// stop. The session can then go on with something else.
    pub async fn listen(&mut self, names: &[Vec<u8>], on_heard: impl FnMut(Heard) + Send) -> DbError {
        match &mut self.driver {
            Driver::Redis(c) => c.listen(names, on_heard).await,
            _ => self.no_channels(),
        }
    }

    /// The channels of Redis that somebody listens to.
    pub async fn channels(&mut self) -> Result<ResultSet> {
        match &mut self.driver {
            Driver::Redis(c) => c.channels().await,
            _ => Err(self.no_channels()),
        }
    }

    /// Sends a message through a channel of Redis. Returns how many have got it.
    pub async fn publish(&mut self, channel: &[u8], text: &str) -> Result<u64> {
        match &mut self.driver {
            Driver::Redis(c) => c.publish(channel, text).await,
            _ => Err(self.no_channels()),
        }
    }

    fn no_channels(&self) -> DbError {
        DbError::query(format!("{} has no channels", self.engine.label()))
    }

    /// Reads the groups of a stream of Redis, and what is in the one that is `wanted`.
    pub async fn stream_groups(&mut self, key: &[u8], wanted: Option<&[u8]>) -> Result<StreamGroups> {
        match &mut self.driver {
            Driver::Redis(c) => c.stream_groups(key, wanted).await,
            _ => Err(DbError::query(format!("{} has no streams", self.engine.label()))),
        }
    }

    /// Groups the keys of Redis by their names. It can take several calls, each from where the last
    /// one has ended.
    pub async fn key_folders(&mut self, from: Option<Vec<u8>>) -> Result<(Folder, Option<Vec<u8>>)> {
        match &mut self.driver {
            Driver::Redis(c) => c.folders(from).await,
            _ => Err(DbError::query(format!("{} has no keys to group", self.engine.label()))),
        }
    }

    /// Measures keys of Redis, `most` at the most. It takes several calls, each with what the last one has found.
    pub async fn key_memory(&mut self, found: KeyMemory, most: u64) -> Result<KeyMemory> {
        match &mut self.driver {
            Driver::Redis(c) => c.measure(found, most).await,
            _ => Err(DbError::query(format!("{} has no keys to measure", self.engine.label()))),
        }
    }

    /// Asks Redis about a key.
    pub async fn key_facts(&mut self, key: &[u8], kind: KeyKind) -> Result<KeyFacts> {
        match &mut self.driver {
            Driver::Redis(c) => c.facts(key, kind).await,
            _ => Err(DbError::query(format!("{} has no keys to look at", self.engine.label()))),
        }
    }

    /// Runs commands of Redis that make this key. If it exists already, nothing changes.
    pub async fn make_key(&mut self, name: &[u8], commands: &[String]) -> Result<()> {
        match &mut self.driver {
            Driver::Redis(c) => c.make(name, commands).await,
            _ => Err(DbError::query(format!("{} has no keys to make", self.engine.label()))),
        }
    }

    /// Writes the edits of a grid, or finds the cells that are not as they were loaded. See [`Self::submit`].
    async fn write(&mut self, Edits { statements, over }: &Edits) -> Result<Vec<OutdatedCell>> {
        // They name tables of the loaded structure, and none of them says in which database that is.
        if !self.is_home().await? {
            return Err(DbError::query("The session is in another database now, so nothing was changed"));
        }
        if let Driver::Mysql(connection) = &self.driver
            && let Some(name) = statements.iter().find_map(|sql| connection.hidden_table(sql))
        {
            return Err(DbError::query(format!("A temporary table hides {name} here, so nothing was changed")));
        }
        let over = over.as_ref().filter(|over| !over.rows.is_empty());
        if self.engine.has_transactions() {
            return match over {
                Some(over) => self.write_over(statements, over).await,
                None => self.run_together(statements, true).await.map(|()| Vec::new()),
            };
        }
        if let Some(over) = over {
            let outdated = match self.engine {
                Engine::ClickHouse => self.quietly(async |session| session.outdated_cells(over, false).await).await??,
                _ => self.quietly(async |session| session.outdated_items(over).await).await?,
            };
            if !outdated.is_empty() {
                return Ok(outdated);
            }
        }
        let (all, started) = (statements.join(";\n"), Instant::now());
        if let Some(log) = &self.log {
            log.begin(&all, started);
        }
        let applied = match &mut self.driver {
            Driver::DynamoDb(connection) => connection.apply(statements).await,
            Driver::MongoDb(connection) => connection.apply(statements).await,
            Driver::ClickHouse(connection) => connection.apply(statements).await,
            _ => Ok(()),
        };
        if let Some(log) = &self.log {
            log.add(&all, started, applied.as_ref().map(|()| Answer::Done));
        }
        applied.map(|()| Vec::new())
    }

    async fn first_schema(&mut self, source: &DataSource) -> Result<Option<String>> {
        // Without startup SQL, there is no need to ask.
        let is_told = source.startup.trim().is_empty();
        match source.engine {
            Engine::Mysql | Engine::ClickHouse if is_told && !source.database.is_empty() => {
                Ok(Some(source.database.clone()))
            }
            Engine::Mysql if is_told => Ok(None),
            engine if engine.is_postgres_like() && is_told => Ok(None),
            engine if engine.is_postgres_like() => {
                let rows = self.quiet_rows("SELECT current_setting('search_path')").await?;
                Ok(rows.first().and_then(|row| row.first()).and_then(Value::display))
            }
            _ => self.current_schema().await,
        }
    }

    /// The loaded structure is about the database in which a session starts, and the startup SQL can choose one. All
    /// databases of a server have the same startup SQL, so for the others it is the user who has chosen.
    async fn make_home(&mut self, source: &DataSource) -> Result<()> {
        let has_left = match &mut self.driver {
            Driver::SqlServer(connection) => !connection.is_home(),
            Driver::Postgres(connection) => connection.has_left(source).await?,
            _ => false,
        };
        if has_left && source.parent.is_some() {
            self.exec(&format!("USE {}", edit::quote(self.engine, &source.database))).await?;
        }
        match &mut self.driver {
            Driver::SqlServer(connection) => self.database = connection.make_home(),
            Driver::Postgres(connection) => connection.make_home(self.engine).await?,
            _ => {}
        }
        Ok(())
    }

    /// Whether a name without a database still stands for a table of the data source. A `USE` of the user changes that.
    /// Names have the database in MySQL.
    async fn is_home(&mut self) -> Result<bool> {
        match &mut self.driver {
            Driver::SqlServer(connection) => Ok(connection.is_home()),
            Driver::Postgres(connection) => connection.is_home().await,
            _ => Ok(true),
        }
    }

    /// Runs statements that change the structure: either all of them, or none.
    ///
    /// MySQL, CockroachDB and Oracle commit each of these by itself, so there the ones before an error stay.
    /// Neither do Redis, MongoDB and ClickHouse undo anything.
    pub async fn execute(&mut self, statements: &[String]) -> Result<()> {
        if let Driver::Redis(connection) = &mut self.driver {
            return connection.execute(statements).await;
        }
        if self.engine == Engine::Cockroach {
            let result = self.run_each(statements, false).await;
            return result.and(self.follow_transaction().await);
        }
        if self.engine == Engine::Oracle {
            let was_open = self.in_transaction;
            let result = self.run_each(statements, false).await;
            if was_open && !self.in_transaction {
                self.transaction_over(false);
            }
            return result;
        }
        if self.engine == Engine::Redshift {
            return self.execute_in_redshift(statements).await;
        }
        if matches!(self.engine, Engine::MongoDb | Engine::ClickHouse) {
            for (index, statement) in statements.iter().enumerate() {
                self.query(statement, Window::first(1)).await.map_err(|error| mongodb::after(index, error))?;
            }
            return Ok(());
        }
        if let Some((first, rest)) = statements.split_first()
            && first == rebuild::KEYS_OFF
        {
            return self.execute_without_keys(rest).await;
        }
        // These statements cannot be in one transaction.
        if change::commits_each(self.engine, statements) && matches!(self.engine, Engine::Postgres | Engine::DuckDb) {
            return self.run_each(statements, false).await;
        }
        // PostgreSQL only lets others use a new value of a type once it is committed.
        let is_value = |sql: &&String| sql.starts_with("ALTER TYPE ") && sql.contains(" ADD VALUE ");
        if self.engine == Engine::Postgres && !self.in_transaction && statements.iter().any(|sql| is_value(&sql)) {
            let (values, others): (Vec<String>, Vec<String>) =
                statements.iter().cloned().partition(|sql| is_value(&sql));
            self.run_each(&values, false).await?;
            return if others.is_empty() { Ok(()) } else { self.run_together(&others, false).await };
        }
        self.run_together(statements, false).await
    }

    /// Redshift refuses to change the size of a column in a transaction, so this comes first and is on its
    /// own. An error after it leaves the new size.
    async fn execute_in_redshift(&mut self, statements: &[String]) -> Result<()> {
        let (alone, together) = statements.split_at(statements.iter().take_while(|sql| design::is_resize(sql)).count());
        self.run_each(alone, false).await?;
        if !together.is_empty() {
            self.run_together(together, false).await?;
        }
        if together.iter().any(|sql| transaction_control(sql, self.engine) == Some(false)) {
            self.in_transaction = false;
        }
        Ok(())
    }

    /// Runs statements of SQLite that put a new table in the place of an old one. Meanwhile it does not
    /// look after the foreign keys, so this does it at the end.
    async fn execute_without_keys(&mut self, statements: &[String]) -> Result<()> {
        self.exec(rebuild::KEYS_OFF).await?;
        // With them, the old table would take rows of other tables along.
        if self.number("PRAGMA foreign_keys").await? != "0" {
            return Err(DbError::query("Commit or roll back the open transaction first"));
        }
        // Those that were broken before are not the fault of this change.
        let broken = "SELECT count(*) FROM pragma_foreign_key_check";
        let count = |number: String| number.parse::<u64>().unwrap_or_default();
        let before = self.number(broken).await.ok().map(count);
        self.exec("BEGIN").await?;
        let result = async {
            let last = statements.len() - usize::from(statements.last().is_some_and(|sql| sql == rebuild::KEYS_ON));
            self.run_each(&statements[..last], false).await?;
            if let Some(before) = before
                && count(self.number(broken).await?) > before
            {
                return Err(DbError::query("Rows would refer to others that do not exist, so nothing was changed"));
            }
            self.exec("COMMIT").await
        };
        let result = result.await;
        if result.is_err() {
            let _ = self.exec("ROLLBACK").await;
            self.exec(rebuild::LEGACY_OFF).await?;
        }
        self.exec(rebuild::KEYS_ON).await?;
        result
    }

    async fn number(&mut self, sql: &str) -> Result<String> {
        Ok(self.rows(sql).await?.first().map(|row| text(row, 0)).unwrap_or_default())
    }

    async fn run_together(&mut self, statements: &[String], one_row_each: bool) -> Result<()> {
        self.begin_if_manual().await?;
        let [begin, accept, undo] = self.step().await?;
        self.exec(&begin).await?;
        match self.run_each(statements, one_row_each).await {
            Ok(()) => self.accept_step(&accept, &undo).await,
            Err(error) => Err(self.undo_step(&undo, error).await),
        }
    }

    /// Keeps what a [step](Self::step) has done. If the server refuses that, the step is undone.
    pub(crate) async fn accept_step(&mut self, accept: &str, undo: &str) -> Result<()> {
        let Err(error) = self.exec(accept).await else { return Ok(()) };
        if error.kind == ErrorKind::Connection && accept.ends_with("COMMIT") {
            return Err(maybe_saved(error));
        }
        // SQLite only looks at deferred foreign keys now, and leaves the transaction open if one is broken.
        // PostgreSQL ends it all the same, and would warn that there is nothing to undo.
        let is_over = accept == "COMMIT" && self.engine.is_postgres_like();
        if self.in_transaction && !is_over {
            return Err(self.undo_step(undo, error).await);
        }
        Err(error)
    }

    /// Undoes a [step](Self::step) because of an error, and returns what the user has to know.
    pub(crate) async fn undo_step(&mut self, undo: &str, error: DbError) -> DbError {
        if !self.engine.has_transactions() {
            let message =
                format!("{} has no transactions, so what was done before that has stayed.", self.engine.label());
            return DbError::new(ErrorKind::Partial, format!("{}\n{message}", error.message));
        }
        let undoes_all = undo == UNDO_ALL;
        let is_part = !undoes_all && !undo.ends_with("ROLLBACK");
        // The first error explains the problem. A failing rollback after it only
        // means that the transaction is gone, or the connection with it.
        let is_undone = self.exec(undo).await.is_ok();
        if is_part && !(is_undone && self.in_transaction) {
            self.in_transaction = false;
            self.transaction_over(true);
            return if self.in_own_step { error } else { all_undone(error) };
        }
        if self.has_rows_left().await {
            let message = "The table has no transactions, so the rows before that have stayed.";
            return DbError::new(ErrorKind::Partial, format!("{}\n{message}", error.message));
        }
        if !undoes_all {
            return error;
        }
        self.in_transaction = false;
        self.transaction_over(true);
        let name = self.engine.label();
        let message = format!("{name} cannot undo a part of a transaction, so all of it was rolled back.");
        DbError { message: format!("{}\n{message}", error.message), ..error }
    }

    /// Whether the last statement was to undo rows that are in the table for good. MySQL has such tables, for
    /// example those of MyISAM, and only gives a warning.
    async fn has_rows_left(&mut self) -> bool {
        const NOT_UNDONE: &str = "1196";
        self.engine == Engine::Mysql
            && self.rows("SHOW WARNINGS").await.is_ok_and(|rows| rows.iter().any(|row| text(row, 1) == NOT_UNDONE))
    }

    /// Puts every record of a file into a table, or none if one does not fit.
    ///
    /// `progress` gets the number of rows so far. It can stop the import by returning
    /// `false`.
    pub async fn import(&mut self, import: &Import, mut progress: impl FnMut(usize) -> bool) -> Result<Outcome> {
        let table = import.table_name(self.engine);
        self.keep_values().await?;
        let fill = async |session: &mut Session| {
            let columns: Vec<&str> = import.columns.iter().map(|(column, _)| column.name.as_str()).collect();
            session.take_numbers(&table, &columns, true).await?;
            let count = session.import_all(import, &mut progress).await?;
            let warning = session.pass_numbers(&table, &columns).await?;
            Ok(Outcome { count, warning })
        };
        self.make_and_fill(&import.create, &table, fill).await
    }

    /// Puts the documents of a file into a collection of MongoDB, or none of them. `progress` is as above.
    pub async fn import_documents(
        &mut self,
        import: &DocumentImport,
        mut progress: impl FnMut(usize) -> bool + Send,
    ) -> Result<Outcome> {
        let Driver::MongoDb(connection) = &mut self.driver else {
            return Err(DbError::query("Only MongoDB has documents"));
        };
        let (started, statement) = (Instant::now(), import.statement());
        if let Some(log) = &self.log {
            log.begin(&statement, started);
        }
        let count = connection.import(import, &mut progress).await;
        if let Some(log) = &self.log {
            log.add(&statement, started, count.as_ref().map(|count| Answer::Affected(*count as u64)));
        }
        Ok(Outcome { count: count?, warning: None })
    }

    async fn import_all(&mut self, import: &Import, progress: &mut impl FnMut(usize) -> bool) -> Result<usize> {
        let mut reader = Records::open_again(&import.path, &import.layout, &import.fields)?;
        let head = import.head(self.engine);
        let (most_rows, most_bytes) = import::batch(self.engine);
        let mut count = 0;
        loop {
            let (mut rows, mut lines, mut size) = (Vec::new(), Vec::new(), 0);
            while rows.len() < most_rows
                && size < most_bytes
                && let Some((line, record)) = reader.read()?
            {
                if let Some(problem) = import.misfit(self.engine, &record) {
                    let [first, place] = [lines.first().unwrap_or(&line), &line].map(|line| import.layout.place(*line));
                    return Err(DbError::query(format!("{first} and after: {place}: {problem}")));
                }
                let row = import.row(self.engine, &record);
                size += row.len();
                rows.push(row);
                lines.push(line);
            }
            if rows.is_empty() {
                return Ok(count);
            }
            self.import_batch(import, &head, &rows, |index| import.layout.place(lines[index])).await?;
            count += rows.len();
            if !progress(count) {
                return Err(DbError::new(ErrorKind::Cancelled, "The import was stopped"));
            }
        }
    }

    async fn import_batch(
        &mut self,
        import: &Import,
        head: &str,
        rows: &[String],
        place: impl Fn(usize) -> String,
    ) -> Result<()> {
        let [begin, accept, undo] = self.savepoint("ripgrip_batch");
        self.exec(&begin).await?;
        let Err(error) = self.add_rows(head, rows).await else {
            return self.exec(&accept).await;
        };
        if error.kind != ErrorKind::Query {
            return Err(error);
        }
        // The database does not say which row it was. One by one, they tell. After an error, Redshift takes
        // nothing more in this transaction.
        if self.engine == Engine::Redshift || self.exec(&undo).await.is_err() {
            return Err(error);
        }
        if self.has_rows_left().await || !self.engine.has_transactions() {
            // The first rows would get in twice.
            return Err(DbError { message: format!("{} and after: {}", place(0), error.message), ..error });
        }
        // A value that does not fit its type makes SQL Server undo everything, maybe also the table.
        let head = match self.engine {
            Engine::SqlServer if !self.in_transaction => import.head_of_trial(),
            // Only now, as it takes nothing more in a transaction with an error.
            Engine::DuckDb => {
                self.exec(&import.create_trial()).await?;
                "INSERT INTO temp.ripgrip_trial VALUES ".to_owned()
            }
            _ => head.to_owned(),
        };
        for (index, row) in rows.iter().enumerate() {
            if let Err(error) = self.exec(&format!("{head}{row}")).await {
                return Err(DbError {
                    message: format!("{}: {}", place(index), error.message),
                    position: None,
                    ..error
                });
            }
        }
        Err(error)
    }

    /// Adds several rows. `head` is the `INSERT` up to the first row.
    pub(crate) async fn add_rows(&mut self, head: &str, rows: &[String]) -> Result<()> {
        if self.engine != Engine::Oracle {
            return self.exec(&format!("{head}{}", rows.join(", "))).await;
        }
        if let Driver::Oracle(connection) = &mut self.driver
            && connection.add_rows(head, rows).await?
        {
            return Ok(());
        }
        // Older versions only take one row at a time, and newer ones want the same kind of value in each row. In a
        // block, they need not wait for each other. Only large values cannot be sent with one.
        for same in rows.chunk_by(|one, other| !has_large_value(one) && !has_large_value(other)) {
            match same {
                [row] => self.exec(&format!("{head}{row}")).await?,
                rows => {
                    let rows: String = rows.iter().map(|row| format!("{head}{row};\n")).collect();
                    self.exec(&format!("BEGIN\n{rows}END;")).await?;
                }
            }
        }
        Ok(())
    }

    /// Makes PostgreSQL and Oracle go on behind the numbers that came from the file. The other
    /// databases do this by themselves.
    ///
    /// The rows are worth keeping if this fails, for example because the user may not
    /// change the sequence. Then it returns the reason.
    pub(crate) async fn pass_numbers(&mut self, table: &str, columns: &[&str]) -> Result<Option<String>> {
        self.take_numbers(table, columns, false).await?;
        if self.engine == Engine::Oracle {
            return self.pass_identities(table, columns).await;
        }
        // Redshift has no sequences, and takes care of its numbers itself.
        if !self.engine.is_postgres_like() || self.engine == Engine::Redshift {
            return Ok(None);
        }
        self.exec("SAVEPOINT ripgrip_numbers").await?;
        match self.move_sequences(table, columns).await {
            Ok(()) => self.exec("RELEASE SAVEPOINT ripgrip_numbers").await.map(|()| None),
            Err(error) if error.kind == ErrorKind::Query => {
                let warning = format!("New rows may get numbers that are taken: {}", error.message);
                self.exec("ROLLBACK TO SAVEPOINT ripgrip_numbers").await.map(|()| Some(warning))
            }
            Err(error) => Err(error),
        }
    }

    /// Lets SQL Server take numbers for a column that it numbers by itself. It only does so for one table
    /// at a time, and then each new row needs a number.
    pub(crate) async fn take_numbers(&mut self, table: &str, columns: &[&str], is_on: bool) -> Result<()> {
        if self.engine != Engine::SqlServer {
            return Ok(());
        }
        let literal = |text: &str| edit::literal(self.engine, &Value::Text(text.to_owned()));
        let numbered = format!("SELECT name FROM sys.identity_columns WHERE object_id = OBJECT_ID({})", literal(table));
        let numbered = self.rows(&numbered).await?;
        if !numbered.iter().any(|row| columns.contains(&text(row, 0).as_str())) {
            return Ok(());
        }
        self.exec(&format!("SET IDENTITY_INSERT {table} {}", if is_on { "ON" } else { "OFF" })).await
    }

    async fn move_sequences(&mut self, table: &str, columns: &[&str]) -> Result<()> {
        for row in self.rows(&import::sequences(table, columns)).await? {
            let (column, sequence) = (edit::quote(self.engine, &text(&row, 0)), text(&row, 1));
            // On its own, as it can take a while. Others may take numbers in the meantime,
            // and the sequence must never go back.
            let largest = self.rows(&format!("SELECT max({column}) FROM {table}")).await?;
            let Some(Value::Number(largest)) = largest.first().and_then(|row| row.first()) else { continue };
            let name = edit::literal(self.engine, &Value::Text(sequence.clone()));
            // Without `is_called`, the last value is the next number and not a used one.
            self.exec(&format!(
                "SELECT setval({name}, {largest}) FROM {sequence} WHERE last_value + is_called::int <= {largest}"
            ))
            .await?;
        }
        Ok(())
    }

    /// The commands that start, keep and undo a step. In an open transaction the step is
    /// only a part of it, except in Redshift and DuckDB. Use [`Self::undo_step`] to undo it.
    pub(crate) async fn step(&mut self) -> Result<[String; 3]> {
        let [begin, accept, undo] = self.step_of_user();
        Ok(match self.reading().await? {
            Some([own, before]) => {
                [format!("{own}; {begin}"), format!("{before}; {accept}"), format!("{before}; {undo}")]
            }
            None => [begin, accept, undo],
        })
    }

    /// The setting with which the server reads values as the app writes them, and the one that it has now. `None` if
    /// they already are the same.
    ///
    /// The server, the login, the startup SQL and each statement of the user can change it. The server would then
    /// swap day and month, or keep another number of `\`, and nobody would notice. So this asks each time.
    async fn reading(&mut self) -> Result<Option<[String; 2]>> {
        let question = match self.engine {
            Engine::SqlServer => "SELECT date_format FROM sys.dm_exec_sessions WHERE session_id = @@SPID",
            Engine::Mysql => "SELECT @@sql_mode",
            _ => return Ok(None),
        };
        let answer = self.quietly(async |session| session.rows(question).await).await?;
        let now = answer.first().map(|row| text(row, 0)).unwrap_or_default();
        Ok(match self.engine {
            Engine::SqlServer if matches!(now.as_str(), "dmy" | "dym" | "ydm") => {
                Some(["SET DATEFORMAT ymd".into(), format!("SET DATEFORMAT {now}")])
            }
            Engine::Mysql if now.contains("NO_BACKSLASH_ESCAPES") => {
                let others =
                    now.split(',').filter(|mode| *mode != "NO_BACKSLASH_ESCAPES").collect::<Vec<_>>().join(",");
                Some([others, now].map(|mode| format!("SET SESSION sql_mode = '{mode}'")))
            }
            _ => None,
        })
    }

    /// The same for statements that the user has written for the settings of this session.
    fn step_of_user(&self) -> [String; 3] {
        match self.engine {
            engine if !engine.has_transactions() => [const { String::new() }; 3],
            _ if self.in_transaction => self.savepoint("ripgrip_step"),
            // Some errors undo the transaction by themselves.
            Engine::SqlServer => ["BEGIN TRANSACTION", "COMMIT", "IF @@TRANCOUNT > 0 ROLLBACK"].map(str::to_owned),
            // In its usual mode, it can ask to start all over because of what others do at the same time. The
            // other databases do not use such a mode either, unless they are told to.
            Engine::Cockroach => ["BEGIN ISOLATION LEVEL READ COMMITTED", "COMMIT", "ROLLBACK"].map(str::to_owned),
            _ => ["BEGIN", "COMMIT", "ROLLBACK"].map(str::to_owned),
        }
    }

    fn savepoint(&self, name: &str) -> [String; 3] {
        match self.engine {
            engine if !engine.has_transactions() => [const { String::new() }; 3],
            // There it stays until the end of the transaction, or until another one takes its name.
            Engine::SqlServer => {
                let undo = format!("IF XACT_STATE() = 1 ROLLBACK TRANSACTION {name}");
                [format!("SAVE TRANSACTION {name}"), String::new(), undo]
            }
            Engine::Oracle => [format!("SAVEPOINT {name}"), String::new(), format!("ROLLBACK TO SAVEPOINT {name}")],
            engine if !engine.has_savepoints() => [String::new(), String::new(), UNDO_ALL.to_owned()],
            _ => ["SAVEPOINT", "RELEASE SAVEPOINT", "ROLLBACK TO SAVEPOINT"].map(|word| format!("{word} {name}")),
        }
    }

    /// Asks how the database would run a statement.
    ///
    /// With `analyze` it does run, to measure each part. Its changes are undone, but
    /// not what lies outside of transactions, such as the next number of a sequence.
    pub async fn explain(&mut self, sql: &str, analyze: bool) -> Result<Plan> {
        if matches!(self.driver, Driver::Joined(_)) {
            return Err(DbError::query("There are no plans for queries over several data sources"));
        }
        if matches!(self.engine, Engine::Redshift | Engine::ClickHouse | Engine::Oracle) {
            // It never runs the statement, and there would be no way to protect an open transaction.
            return self.read_plan(sql, analyze).await;
        }
        if self.engine == Engine::DuckDb && self.in_transaction {
            if analyze && statement_kind(sql, self.engine.dialect()) != StatementKind::Query {
                let message = "This would run the statement, and DuckDB cannot undo it in an open transaction. \
                               End the transaction first.";
                return Err(DbError::query(message));
            }
            return self.read_plan(sql, analyze).await;
        }
        // Also without `analyze`: in Postgres, a mistake in the SQL would otherwise
        // break the open transaction.
        let [begin, _, undo] = self.step_of_user();
        self.exec(&begin).await?;
        let plan = self.read_plan(sql, analyze).await;
        let undone = self.exec(&undo).await;
        let plan = plan?;
        undone.map(|()| plan)
    }

    async fn read_plan(&mut self, sql: &str, analyze: bool) -> Result<Plan> {
        if self.engine == Engine::Mysql
            && self.rows("SELECT VERSION()").await?.first().is_some_and(|row| text(row, 0).contains("MariaDB"))
        {
            let command = if analyze { "ANALYZE FORMAT=JSON" } else { "EXPLAIN FORMAT=JSON" };
            let rows = self.rows(&format!("{command} {sql}")).await?;
            return plan::mariadb(rows.first().map(|row| text(row, 0)).unwrap_or_default(), analyze);
        }
        if self.engine == Engine::SqlServer {
            return self.read_mssql_plan(sql, analyze).await;
        }
        if self.engine == Engine::Oracle {
            return self.read_oracle_plan(sql).await;
        }
        if self.engine == Engine::Cockroach {
            let command = if analyze { "EXPLAIN ANALYZE " } else { "EXPLAIN " };
            let lines = self.rows(&format!("{command}{sql}")).await.map_err(|error| behind(command, error))?;
            return Ok(plan::cockroach(lines.iter().map(|row| text(row, 0)).collect::<Vec<_>>().join("\n")));
        }
        if self.engine == Engine::Redshift {
            let command = "EXPLAIN ";
            let lines = self.rows(&format!("{command}{sql}")).await.map_err(|error| behind(command, error))?;
            return Ok(plan::redshift(lines.iter().map(|row| text(row, 0)).collect::<Vec<_>>().join("\n")));
        }
        let command = match (self.engine, analyze) {
            (Engine::Postgres, false) => "EXPLAIN (FORMAT JSON) ",
            (Engine::Postgres, true) => "EXPLAIN (ANALYZE, FORMAT JSON) ",
            (Engine::Mysql, false) => "EXPLAIN FORMAT=TREE ",
            (Engine::Mysql, true) => "EXPLAIN ANALYZE ",
            (Engine::Sqlite, _) => "EXPLAIN QUERY PLAN ",
            (Engine::DuckDb, false) => "EXPLAIN (FORMAT JSON) ",
            (Engine::DuckDb, true) => "EXPLAIN (ANALYZE, FORMAT JSON) ",
            (Engine::ClickHouse, _) => "EXPLAIN PLAN json = 1, actions = 1, indexes = 1 ",
            (
                Engine::Cockroach
                | Engine::Redshift
                | Engine::SqlServer
                | Engine::Oracle
                | Engine::Redis
                | Engine::DynamoDb
                | Engine::MongoDb,
                _,
            ) => return Err(not_relational(self.engine)),
        };
        let rows = self.rows(&format!("{command}{sql}")).await;
        // Older servers have no trees.
        let no_tree = self.engine == Engine::Mysql && rows.as_ref().is_err_and(|e| e.kind == ErrorKind::Query);
        if no_tree && !analyze {
            return self.read_plan_table(sql).await;
        }
        let rows = rows.map_err(|error| behind(command, error))?;
        let cell = rows.first().map(|row| text(row, 0)).unwrap_or_default();
        match self.engine {
            Engine::Postgres => plan::postgres(cell),
            Engine::Sqlite => Ok(plan::sqlite(&rows)),
            Engine::ClickHouse => plan::clickhouse(cell),
            // The first column only says which plan it is.
            Engine::DuckDb => plan::duckdb(rows.first().map(|row| text(row, 1)).unwrap_or_default(), analyze),
            Engine::Cockroach
            | Engine::Redshift
            | Engine::SqlServer
            | Engine::Oracle
            | Engine::Redis
            | Engine::DynamoDb
            | Engine::MongoDb => Err(not_relational(self.engine)),
            Engine::Mysql => match plan::mysql_tree(cell) {
                Some(plan) => Ok(plan),
                None if analyze => {
                    Err(DbError::query("MySQL cannot measure this statement. Explain it without running it."))
                }
                None => self.read_plan_table(sql).await,
            },
        }
    }

    /// There it is a setting of the session. The plan then comes in place of the rows, or behind them.
    async fn read_mssql_plan(&mut self, sql: &str, analyze: bool) -> Result<Plan> {
        let setting = if analyze { "STATISTICS XML" } else { "SHOWPLAN_XML" };
        self.exec(&format!("SET {setting} ON")).await?;
        let mut last = LastRow::default();
        let run = self.fetch(sql, Window::ALL, &mut last, false).await;
        let off = self.exec(&format!("SET {setting} OFF")).await;
        run.and_then(|_| off.and_then(|()| plan::mssql(text(&last.0, 0))))
    }

    /// The server writes its plan into a table that each session has for itself.
    async fn read_oracle_plan(&mut self, sql: &str) -> Result<Plan> {
        let command = "EXPLAIN PLAN SET STATEMENT_ID = 'ripgrip' FOR ";
        self.exec(&format!("{command}{sql}")).await.map_err(|error| behind(command, error))?;
        let steps = self.rows(plan::ORACLE).await?;
        Ok(plan::oracle(&steps, &self.rows(plan::ORACLE_TEXT).await?))
    }

    async fn read_plan_table(&mut self, sql: &str) -> Result<Plan> {
        let mut collector = Collector::new(Window::ALL);
        self.fetch(&format!("EXPLAIN {sql}"), Window::ALL, &mut collector, false).await?;
        Ok(plan::mysql_table(&collector.results.pop().unwrap_or_default()))
    }

    pub(crate) async fn run_each(&mut self, statements: &[String], one_row_each: bool) -> Result<()> {
        for sql in statements {
            let mut ignore = Collector::new(Window::ALL);
            let finish = self.fetch(sql, Window::ALL, &mut ignore, false).await?;
            if let Finish::Affected(count) = finish
                && one_row_each
                && count != 1
            {
                return Err(not_one_row(count, sql));
            }
        }
        Ok(())
    }

    pub async fn introspect(&mut self) -> Result<Catalog> {
        self.introspect_with(&Wanted::default()).await
    }

    pub async fn introspect_with(&mut self, wanted: &Wanted) -> Result<Catalog> {
        match self.read_structure(wanted).await {
            // Somebody else has just dropped what the query was reading. The next one does not find it any more.
            Err(error)
                if self.engine.is_postgres_like()
                    && !self.in_transaction
                    && error.message.contains("cache lookup failed") =>
            {
                self.read_structure(wanted).await
            }
            result => result,
        }
    }

    async fn read_structure(&mut self, wanted: &Wanted) -> Result<Catalog> {
        if let Some(catalog) = self.catalog_of_files(wanted).await {
            return catalog;
        }
        match &mut self.driver {
            // It has no tables of its own. See [`joined::catalog`].
            Driver::Joined(_) => return Ok(Catalog::default()),
            Driver::Redis(c) => return c.introspect().await,
            Driver::DynamoDb(c) => {
                let (started, catalog) = (Instant::now(), c.introspect().await);
                if let Some(log) = &self.log {
                    log.add("-- ListTables, DescribeTable", started, catalog.as_ref().map(|_| Answer::Done));
                }
                return catalog;
            }
            Driver::MongoDb(c) => {
                let (started, catalog) = (Instant::now(), c.introspect(wanted).await);
                if let Some(log) = &self.log {
                    log.add("// listCollections, listIndexes", started, catalog.as_ref().map(|_| Answer::Done));
                }
                return catalog;
            }
            _ => {}
        }
        let database = self.database.clone();
        let scope = Scope { engine: self.engine, database: &database, wanted };
        let schemas = self.rows(&CatalogQueries::new(&scope, &[]).schemas).await?;
        let loaded = schemas.iter().filter(|row| catalog::flag(row, 1));
        let names: Vec<String> = loaded.map(|row| text(row, 0)).collect();
        // Oracle finds the columns several times faster if it gets the names instead of a question for them. It takes
        // no more than 1,000 in a list.
        let by_name = (self.engine == Engine::Oracle && (1..=1000).contains(&names.len()))
            .then(|| Wanted { only: Some(names.iter().cloned().collect()), ..wanted.clone() });
        let scope = Scope { wanted: by_name.as_ref().unwrap_or(wanted), ..scope };
        let queries = CatalogQueries::new(&scope, &names);
        let default = self.rows(&queries.default_schema).await?;
        let default = default.first().map(|row| text(row, 0)).filter(|name| !name.is_empty());

        let mut assembler = Assembler::default();
        assembler.schemas(&schemas);
        let tables = self.rows(&queries.tables).await?;
        assembler.tables(&tables);
        let counts = assembler.counts();
        let full = wanted.in_full(&counts, default.as_deref(), crate::Depth::limit(self.engine));
        let of_full = Wanted { only: Some(full.clone()), ..wanted.clone() };
        let large = match full.len() == counts.len() {
            true => &queries,
            // The rest comes when somebody needs it.
            false => &CatalogQueries::new(&Scope { wanted: &of_full, ..scope }, &Vec::from_iter(full.clone())),
        };
        let columns = match self.rows_unless(full.is_empty(), &large.columns).await {
            // One view of a table that is gone is enough for this. The others are still fine.
            Err(_) if self.engine == Engine::Sqlite => {
                let mut columns = Vec::new();
                for table in tables.iter().filter(|table| full.contains(&text(table, 0))) {
                    let query = catalog::sqlite_columns(&text(table, 0), &text(table, 1));
                    columns.extend(self.rows(&query).await.unwrap_or_default());
                }
                columns
            }
            columns => columns?,
        };
        let mut columns = columns;
        if self.engine == Engine::Oracle {
            oracle_catalog::complete_columns(&mut columns);
            self.complete_vectors(&mut columns, [0, 1, 2, 3]).await?;
        }
        assembler.columns(&columns);
        if self.engine == Engine::Redshift {
            self.add_redshift_extras(&mut assembler).await?;
        }
        let is_mariadb = self.engine == Engine::Mysql && self.is_mariadb().await?;
        if is_mariadb {
            assembler.checks(&self.rows(catalog::MARIADB_CHECKS).await.unwrap_or_default());
        } else if self.engine == Engine::Mysql {
            self.complete_binary_defaults(&mut assembler).await;
        } else if self.engine == Engine::SqlServer {
            assembler.masks(&self.mssql_masks().await);
        }
        assembler.brief_outside(&full);
        assembler.indexes(&self.rows_unless(full.is_empty(), &large.indexes).await?);
        assembler.foreign_keys(&self.rows(&queries.foreign_keys).await?);
        if self.engine == Engine::Sqlite {
            assembler.spell_targets();
        }
        if let Some(routines) = queries.routines.as_ref().filter(|_| wanted.tables.is_none()) {
            let rows = self.rows(routines).await?;
            match self.engine {
                Engine::Oracle => assembler.routines(&oracle_catalog::routines(&rows)),
                _ => assembler.routines(&rows),
            }
        }
        for query in others::queries(&scope, &names, is_mariadb) {
            // The tree is still good without them.
            match self.rows(&query).await {
                Ok(rows) => assembler.others(&rows),
                Err(error) => log::debug!("other objects: {}", error.message),
            }
        }
        let databases = match &queries.databases {
            Some(databases) => self.rows(databases).await?,
            None => Vec::new(),
        };
        Ok(Catalog { is_mariadb, ..assembler.finish(default, &databases)? })
    }

    pub(crate) async fn is_mariadb(&mut self) -> Result<bool> {
        let rows = self.rows("SELECT VERSION() LIKE '%MariaDB%'").await?;
        Ok(rows.first().is_some_and(|row| text(row, 0) == "1"))
    }

    async fn rows_unless(&mut self, is_needless: bool, sql: &str) -> Result<Vec<Vec<Value>>> {
        if is_needless { Ok(Vec::new()) } else { self.rows(sql).await }
    }

    pub(crate) async fn rows(&mut self, sql: &str) -> Result<Vec<Vec<Value>>> {
        let mut collector = Collector::new(Window::ALL);
        self.fetch(sql, Window::ALL, &mut collector, false).await?;
        Ok(collector.results.pop().map(|r| r.rows).unwrap_or_default())
    }

    /// An empty text stands for nothing to do.
    pub(crate) async fn exec(&mut self, sql: &str) -> Result<()> {
        if sql.is_empty() {
            return Ok(());
        }
        self.fetch(sql, Window::ALL, &mut Collector::new(Window::ALL), false).await.map(|_| ())
    }

    /// Runs a statement of a script. Its rows are not wanted.
    pub(crate) async fn run_quietly(&mut self, sql: &str) -> Result<()> {
        self.fetch(sql, Window::ALL, &mut Ignore, false).await?;
        match transaction_control(sql, self.engine) {
            Some(open) => self.in_transaction = open,
            None if statement_kind(sql, self.engine.dialect()) == StatementKind::Other => {
                self.follow_transaction().await?;
            }
            None => {}
        }
        Ok(())
    }

    /// Runs a `COPY … FROM stdin` with the data that `next` returns until it has no more.
    pub(crate) async fn copy_in(
        &mut self,
        sql: &str,
        next: impl FnMut() -> Result<Option<Vec<u8>>> + Send,
    ) -> Result<()> {
        let started = Instant::now();
        if let Some(log) = &self.log {
            log.begin(sql, started);
        }
        let copied = match &mut self.driver {
            Driver::Postgres(c) => c.copy_in(sql, next).await,
            _ => Err(DbError::query("Only PostgreSQL reads data this way")),
        };
        if let Some(log) = &self.log {
            log.add(sql, started, copied.as_ref().map(|()| Answer::Done));
        }
        copied
    }

    /// A statement `of_user` gets [`Column::origin`], which takes extra work on PostgreSQL.
    /// Its rows come through a cursor, and that can open and commit a transaction. The
    /// statements of the app itself must not do this, as they can be a part of a step.
    pub(crate) async fn fetch(
        &mut self,
        sql: &str,
        window: Window,
        sink: &mut dyn Sink,
        of_user: bool,
    ) -> Result<Finish> {
        let refusal = if self.read_only { changing::refusal(sql, self.engine) } else { None };
        let refusal = refusal.or_else(|| crate::script::refused_copy(sql).filter(|_| self.engine.is_postgres_like()));
        if let Some(error) = refusal {
            if let Some(log) = &mut self.log {
                log.add(sql, Instant::now(), Err(&error));
            }
            return Err(error);
        }
        let with_cursor = of_user && statement_kind(sql, self.engine.dialect()) == StatementKind::Query;
        let started = Instant::now();
        let sink = &mut Counting { sink, limit: window.limit, counts: Vec::new(), first_row: None };
        if let Some(log) = &self.log {
            log.begin(sql, started);
        }
        let finish = match &mut self.driver {
            Driver::Postgres(c) => c.fetch(sql, with_cursor, of_user, self.in_transaction, window, sink).await,
            Driver::Mysql(c) => c.fetch(sql, window, sink).await,
            Driver::Sqlite(c) => {
                let finish = c.fetch(sql, window, sink);
                // Some errors end a transaction, and others keep it from ending.
                self.in_transaction = c.in_transaction();
                finish
            }
            Driver::DuckDb(c) => {
                let finish = c.fetch(sql, of_user, window, sink);
                self.in_transaction = c.in_transaction();
                finish
            }
            Driver::ClickHouse(c) => c.fetch(sql, window, sink).await,
            Driver::Joined(c) => c.fetch(sql, window, sink).await,
            Driver::Redis(c) => c.fetch(sql, window, sink).await,
            Driver::DynamoDb(c) => c.fetch(sql, window, sink).await,
            Driver::MongoDb(c) => c.fetch(sql, window, sink).await,
            Driver::Files(_) => Err(files::no_database()),
            Driver::SqlServer(c) => {
                let finish = c.fetch(sql, with_cursor, window, sink).await;
                // It says so itself. Some errors also end a transaction.
                self.in_transaction = c.in_transaction();
                finish
            }
            Driver::Oracle(c) => {
                let finish = c.fetch(sql, of_user, window, sink).await;
                self.in_transaction = c.in_transaction();
                finish
            }
        };
        self.tell_notices();
        if let Some(log) = &self.log {
            let answer = |finish: &Finish| match finish {
                Finish::Rows => Answer::Rows {
                    counts: std::mem::take(&mut sink.counts),
                    offset: window.offset,
                    waited: sink.first_row.map_or_else(|| started.elapsed(), |first| first - started),
                },
                Finish::Affected(count) => Answer::Affected(*count),
                Finish::Done => Answer::Done,
            };
            log.add(sql, started, finish.as_ref().map(answer));
        }
        finish
    }
}

#[derive(Default)]
struct LastRow(Vec<Value>);

impl Sink for LastRow {
    fn begin(&mut self, _: Vec<Column>) -> Result<()> {
        self.0.clear();
        Ok(())
    }

    fn row(&mut self, row: Vec<Value>) -> Result<Flow> {
        self.0 = row;
        Ok(Flow::Continue)
    }
}

/// Counts the rows for the log.
struct Counting<'a> {
    sink: &'a mut dyn Sink,
    /// One row more is read, only to know that it exists.
    limit: Option<usize>,
    counts: Vec<u64>,
    first_row: Option<Instant>,
}

impl Sink for Counting<'_> {
    fn begin(&mut self, columns: Vec<Column>) -> Result<()> {
        self.counts.push(0);
        self.sink.begin(columns)
    }

    fn row(&mut self, row: Vec<Value>) -> Result<Flow> {
        self.first_row.get_or_insert_with(Instant::now);
        if let Some(count) =
            self.counts.last_mut().filter(|count| self.limit.is_none_or(|limit| **count < limit as u64))
        {
            *count += 1;
        }
        self.sink.row(row)
    }
}

/// PostgreSQL does not call it an error when a `COMMIT` comes too late.
/// How to undo a step where there are no savepoints.
const UNDO_ALL: &str = "ROLLBACK TRANSACTION";

const UNDONE: &str = "There was an error in the transaction, so the server has undone it instead";

/// Whether a statement for SQL Server starts or ends a transaction by itself.
fn controls_transaction(sql: &str) -> bool {
    let mut words = tokenize(sql, Engine::SqlServer.dialect()).into_iter().filter(|token| !token.is_trivia());
    let mut next = || words.next().map(|token| sql[token.range()].to_ascii_uppercase()).unwrap_or_default();
    match next().as_str() {
        "BEGIN" => matches!(next().as_str(), "TRAN" | "TRANSACTION" | "DISTRIBUTED"),
        first => matches!(first, "COMMIT" | "ROLLBACK"),
    }
}

/// Some settings of SQLite do nothing inside of a transaction, so they do not open one. Those of Oracle are about the
/// whole session.
fn is_setting(sql: &str, engine: Engine) -> bool {
    match engine {
        Engine::Sqlite => first_word(sql, engine) == "PRAGMA",
        Engine::Oracle => oracle::is_about_session(sql),
        _ => false,
    }
}

/// The place of an error in the statement of the user, which the server has got behind this command.
fn behind(command: &str, error: DbError) -> DbError {
    DbError { position: error.position.and_then(|position| position.checked_sub(command.len())), ..error }
}

/// Whether a row for Oracle has a value that is written in pieces, or as many digits.
fn has_large_value(row: &str) -> bool {
    row.contains("TO_CLOB('") || row.len() > 4_000 && row.contains("HEXTORAW('")
}

fn first_word(sql: &str, engine: Engine) -> String {
    let first = tokenize(sql, engine.dialect()).into_iter().find(|token| !token.is_trivia());
    first.map(|token| sql[token.range()].to_ascii_uppercase()).unwrap_or_default()
}

fn not_one_row(count: u64, sql: &str) -> DbError {
    DbError::query(format!("Nothing was saved: a change matched {count} rows instead of 1.\n{sql}"))
}

/// What the user has to know if an error has ended the transaction, as a deadlock does.
fn all_undone(error: DbError) -> DbError {
    const MESSAGE: &str = "The open transaction was undone.";
    // A lost connection tells enough, and after a `COMMIT` nobody knows.
    if error.kind == ErrorKind::Connection || error.message.ends_with(MESSAGE) {
        return error;
    }
    DbError { message: format!("{}\n{MESSAGE}", error.message), ..error }
}

/// Whether a batch for SQL Server may have committed something before its error.
pub(crate) fn can_commit(sql: &str) -> bool {
    let mut tokens = tokenize(sql, Engine::SqlServer.dialect()).into_iter();
    tokens.any(|token| sql[token.range()].eq_ignore_ascii_case("COMMIT"))
}

/// What the user has to know after a `COMMIT`. If the connection is gone, only the answer may be missing, and saving
/// new rows again would make them twice.
pub(crate) fn maybe_saved(error: DbError) -> DbError {
    if error.kind != ErrorKind::Connection {
        return error;
    }
    let message = "The changes may already be saved. Reload before you try again.";
    DbError { message: format!("{}\n{message}", error.message), ..error }
}

/// Whether a transaction is open after this statement. `None` if the statement
/// does not start or end one.
fn transaction_control(sql: &str, engine: Engine) -> Option<bool> {
    // There `BEGIN` can also start a block, and one `COMMIT` can be for another inside of it. The
    // server tells what is open.
    if engine == Engine::SqlServer {
        return None;
    }
    let words: Vec<String> = tokenize(sql, engine.dialect())
        .into_iter()
        .filter(|t| matches!(t.kind, TokenKind::Keyword | TokenKind::Ident))
        .take(3)
        .map(|t| sql[t.range()].to_ascii_uppercase())
        .collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words.as_slice() {
        // There it starts a block.
        ["BEGIN", ..] if engine == Engine::Oracle => None,
        ["SET", "TRANSACTION", ..] if engine == Engine::Oracle => Some(true),
        ["BEGIN", ..] | ["START", "TRANSACTION", ..] => Some(true),
        ["COMMIT" | "ROLLBACK" | "END" | "ABORT", ..] if begins_next(sql, engine) => Some(true),
        // It belongs to no session any more.
        ["PREPARE", "TRANSACTION", ..] if engine.is_postgres_like() => Some(false),
        // Rolling back to a savepoint keeps the transaction open.
        ["ROLLBACK", "TO", ..] | ["ROLLBACK", _, "TO"] => Some(true),
        ["END" | "ABORT", ..] if engine == Engine::Oracle => None,
        ["COMMIT" | "ROLLBACK" | "END" | "ABORT", ..] => Some(false),
        // There it commits what is open, and itself.
        ["TRUNCATE", ..] if engine == Engine::Redshift => Some(false),
        _ => None,
    }
}

/// Whether the next transaction begins right after the end of this one, as in `COMMIT AND CHAIN`.
fn begins_next(sql: &str, engine: Engine) -> bool {
    let tokens = tokenize(sql, engine.dialect()).into_iter().filter(|token| !token.is_trivia());
    let words: Vec<String> = tokens.take(6).map(|token| sql[token.range()].to_ascii_uppercase()).collect();
    matches!(words.first().map(String::as_str), Some("COMMIT" | "ROLLBACK" | "END" | "ABORT"))
        && words.windows(2).any(|pair| pair == ["AND", "CHAIN"])
}

/// For what the app does not offer on Redis.
impl Session {
    /// How to make a table of DynamoDB again, as JSON for the tools of AWS, or a collection of MongoDB.
    pub(crate) async fn definition(&mut self, object: &DbObject) -> Result<String> {
        match &mut self.driver {
            Driver::DynamoDb(c) => c.definition(&object.name).await,
            Driver::MongoDb(c) => c.definition(&object.schema, &object.name).await,
            _ => Err(DbError::query(format!("{} describes its tables in SQL", self.engine.label()))),
        }
    }
}

pub(crate) fn not_relational(engine: Engine) -> DbError {
    DbError::query(format!("{} has nothing like that", engine.label()))
}

pub(crate) fn connection_error(error: impl std::fmt::Display) -> DbError {
    let text = error.to_string();
    // The TLS library explains at length that the other side has gone without a goodbye.
    let text = if text.contains("close_notify") { "The server closed the connection".into() } else { text };
    DbError::new(ErrorKind::Connection, text)
}
