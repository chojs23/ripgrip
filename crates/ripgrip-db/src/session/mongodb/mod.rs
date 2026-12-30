//! MongoDB, with the commands of its shell.

mod changes;
mod commands;
mod cursor;
mod import;
mod logins;
mod server;
mod status;
mod structure;
pub(crate) mod types;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use bson::{Bson, Document, Timestamp, Uuid, doc};
use ripgrip_sql::{Dialect, StatementKind, statement_kind};
use tokio::sync::Notify;

pub use self::commands::after;
use self::server::{Need, Server, Stream, accepted, is_logged_out, is_no_primary};
use super::{Finish, Sink};
use crate::{
    DataSource, DbError, ErrorKind, ProxyLogin, ReadsFrom, Result, Window,
    shell::{self, Call, Statement},
    ways::{Place, Ways},
};
pub(crate) use logins::forget_tokens;

pub struct Connection {
    server: Arc<Server>,
    /// `None` after a command was cancelled, as its reply may still come.
    stream: Option<Stream>,
    /// Goes to the primary, if `stream` leads to another server with the same data.
    writer: Option<Stream>,
    /// The last change. Others only get it a bit later, and what is read next should have it.
    changed_at: Option<ChangedAt>,
    /// Where a command runs now, or did so last.
    at: Arc<Mutex<Option<Place>>>,
    /// What the server knows this connection by. Everything that runs for it can be stopped with that.
    session: Uuid,
    /// How many transactions there were.
    transactions: i64,
    /// Is added to each command while there is one.
    transaction: Document,
    /// The one that `db` stands for.
    database: String,
    /// The explorer shows nothing else.
    only: Option<String>,
    read_only: bool,
    cancelled: Arc<Notify>,
    notices: Vec<String>,
}

/// A time in the words of the servers, which they sign.
struct ChangedAt {
    operation: Timestamp,
    cluster: Document,
}

#[derive(Clone)]
pub struct Canceller {
    server: Arc<Server>,
    at: Arc<Mutex<Option<Place>>>,
    session: Uuid,
    cancelled: Arc<Notify>,
}

impl Canceller {
    pub async fn cancel(&self) -> Result<()> {
        self.cancelled.notify_waiters();
        // Without this, a server works on until it has something to say and finds nobody there.
        let Some(place) = self.at.lock().unwrap().clone() else { return Ok(()) };
        let mut stream = self.server.connect_to(place).await?;
        if stream.has_sessions {
            stream.exchange(&doc! { "killSessions": [{ "id": self.session }], "$db": "admin" }).await?;
        }
        Ok(())
    }
}

/// The databases of the server itself.
fn is_internal(database: &str) -> bool {
    matches!(database, "admin" | "config" | "local")
}

impl Connection {
    /// The proxy is for the way to AWS.
    pub async fn open(
        source: &DataSource,
        password: Option<&str>,
        ways: Ways,
        proxy: Option<&ProxyLogin>,
    ) -> Result<Self> {
        let server = Arc::new(Server::new(source, password, ways, proxy).await?);
        let stream = Some(server.connect(Need::Reads).await?);
        let only = Some(source.database.trim().to_owned()).filter(|name| !name.is_empty());
        let mut connection = Self {
            server,
            stream,
            writer: None,
            changed_at: None,
            at: Arc::default(),
            session: Uuid::new(),
            transactions: 0,
            transaction: Document::new(),
            database: only.clone().unwrap_or_default(),
            only,
            read_only: source.read_only,
            cancelled: Arc::default(),
            notices: Vec::new(),
        };
        if connection.database.is_empty() {
            // The shell would start in `test`, which hardly anybody has.
            let databases = connection.databases().await.unwrap_or_default();
            let mut own = databases.into_iter().filter(|name| !is_internal(name));
            connection.database = match (own.next(), own.next()) {
                (Some(name), None) => name,
                _ => "test".into(),
            };
        }
        Ok(connection)
    }

    pub fn canceller(&self) -> Canceller {
        Canceller {
            server: self.server.clone(),
            at: self.at.clone(),
            session: self.session,
            cancelled: self.cancelled.clone(),
        }
    }

    pub async fn ping(&mut self) -> Result<()> {
        self.command("admin", doc! { "ping": 1 }).await.map(|_| ())
    }

    pub fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    pub fn database(&self) -> &str {
        &self.database
    }

    pub fn enter(&mut self, database: &str) {
        self.database = database.to_owned();
    }

    pub async fn fetch(&mut self, statement: &str, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        match shell::statement(statement)? {
            Statement::Use(name) => {
                self.notices.push(format!("db is the database {name} now"));
                self.database = name;
                Ok(Finish::Done)
            }
            Statement::Show(what) => self.show(&what, window, sink).await,
            Statement::Chain(chain) => self.run(chain, window, sink).await,
        }
    }

    async fn command(&mut self, database: &str, command: Document) -> Result<Document> {
        accepted(self.send(database, command, Duration::ZERO).await?)
    }

    /// Sends one command, and returns what the server says to it. This is the only way to the server, so
    /// nothing gets around the check for read-only data sources.
    ///
    /// `patience` is for how long this still waits for the reply after it was cancelled.
    async fn send(&mut self, database: &str, command: Document, patience: Duration) -> Result<Document> {
        let only_reads = only_reads(&command);
        let name = command.keys().next().cloned().unwrap_or_default();
        if self.read_only && !only_reads {
            return Err(DbError::query(format!("{name} can change data, and this data source is read-only")));
        }
        // The list of what runs is that of the server that is read from.
        let is_change = !self.transaction.is_empty() || !only_reads && name != "killOp";
        let is_whole = self.transaction.is_empty() || self.transaction.contains_key("startTransaction");
        let mut can_repeat = is_whole && !self.server.is_direct();
        let mut can_log_in = true;
        loop {
            // It stays away if this does not come to its end.
            let mut stream = self.stream_for(is_change).await?;
            *self.at.lock().unwrap() = Some(stream.place.clone());
            let mut command = command.clone();
            command.insert("$db", database);
            if stream.has_sessions {
                command.insert("lsid", doc! { "id": self.session });
            }
            if !stream.takes_changes || stream.is_router && only_reads && !self.server.reads_from_primary() {
                let mode = match self.server.reads_from() {
                    // It is the only one that is there.
                    ReadsFrom::Primary => ReadsFrom::PrimaryPreferred,
                    chosen => chosen,
                };
                command.insert("$readPreference", doc! { "mode": mode.mode() });
            }
            if !is_change && matches!(&*name, "find" | "aggregate" | "count" | "distinct") {
                self.changed_at.iter().for_each(|changed_at| changed_at.wait_for(&mut command));
            }
            command.extend(self.transaction.clone());
            let mut exchange = Box::pin(stream.exchange(&command));
            let reply = tokio::select! {
                reply = &mut exchange => reply?,
                () = self.cancelled.notified() => tokio::time::timeout(patience, &mut exchange)
                    .await
                    .map_err(|_| cancelled())??,
            };
            drop(exchange);
            if can_log_in && is_logged_out(&reply) {
                can_log_in = false;
                logins::expire_token(&self.server).await;
                tokio::select! {
                    done = self.server.log_in(&mut stream) => done?,
                    () = self.cancelled.notified() => return Err(cancelled()),
                }
                self.keep(stream, is_change);
                continue;
            }
            // Another one is the primary now. This one has done nothing.
            if is_no_primary(&reply) && can_repeat {
                can_repeat = false;
                continue;
            }
            // Only the first command of a transaction starts it.
            self.transaction.remove("startTransaction");
            if is_change && !self.server.reads_from_primary() {
                self.changed_at = ChangedAt::of(&reply);
            }
            self.keep(stream, is_change);
            return Ok(reply);
        }
    }

    /// Takes the connection for a command out of here, or makes a new one.
    async fn stream_for(&mut self, is_change: bool) -> Result<Stream> {
        if let Some(stream) = self.stream.take_if(|stream| !is_change || stream.takes_changes) {
            return Ok(stream);
        }
        if let Some(stream) = self.writer.take_if(|_| is_change) {
            return Ok(stream);
        }
        tokio::select! {
            stream = self.server.connect(if is_change { Need::Changes } else { Need::Reads }) => stream,
            () = self.cancelled.notified() => Err(cancelled()),
        }
    }

    fn keep(&mut self, stream: Stream, is_change: bool) {
        let does_for_both = match self.server.fits(Need::Reads, &stream) {
            Some(false) => self.stream.is_none(),
            fits => fits.is_some(),
        };
        match is_change && !does_for_both {
            true => self.writer = Some(stream),
            false => self.stream = Some(stream),
        }
    }

    async fn databases(&mut self) -> Result<Vec<String>> {
        let found = self.command("admin", doc! { "listDatabases": 1, "nameOnly": true }).await?;
        let found = found.get_array("databases").cloned().unwrap_or_default();
        let name = |found: &bson::Bson| Some(found.as_document()?.get_str("name").ok()?.to_owned());
        Ok(found.iter().filter_map(name).collect())
    }
}

impl ChangedAt {
    fn of(reply: &Document) -> Option<Self> {
        let cluster = reply.get_document("$clusterTime").ok()?.clone();
        Some(Self { operation: reply.get_timestamp("operationTime").ok()?, cluster })
    }

    /// Lets a server only answer once it has the change.
    fn wait_for(&self, command: &mut Document) {
        let mut concern = command.get_document("readConcern").cloned().unwrap_or_default();
        concern.insert("afterClusterTime", self.operation);
        command.insert("readConcern", concern);
        command.insert("$clusterTime", self.cluster.clone());
    }
}

fn cancelled() -> DbError {
    DbError::new(ErrorKind::Cancelled, "Cancelled")
}

/// Whether a statement can change something on the server.
pub fn may_change(statement: &str) -> bool {
    match shell::statement(statement) {
        Ok(Statement::Use(_) | Statement::Show(_)) => return false,
        Ok(Statement::Chain(chain)) => {
            // `rs` can only be asked here.
            if chain.of_replica_set {
                return false;
            }
            if let [Call { name, arguments, .. }] = &chain.calls[..]
                && matches!(&**name, "runCommand" | "adminCommand")
            {
                let command = arguments.first().cloned().map(types::bson);
                return !matches!(command, Some(Ok(Bson::Document(command))) if only_reads(&command));
            }
        }
        // A value that is still missing can make it complete.
        Err(_) => {}
    }
    statement_kind(statement, Dialect::Mongo) != StatementKind::Query
}

/// Whether a command leaves everything as it is. One that is not known here may do anything.
fn only_reads(command: &Document) -> bool {
    let Some((name, _)) = command.iter().next() else { return true };
    if name == "aggregate" {
        let stages = command.get_array("pipeline").cloned().unwrap_or_default();
        let writes = |stage: &bson::Bson| {
            stage.as_document().is_some_and(|stage| stage.contains_key("$out") || stage.contains_key("$merge"))
        };
        return !stages.iter().any(writes);
    }
    const READING: &[&str] = &[
        "buildInfo",
        "collStats",
        "connectionStatus",
        "count",
        "currentOp",
        "dbStats",
        "distinct",
        "explain",
        "find",
        "getCmdLineOpts",
        "getLog",
        "getMore",
        "getParameter",
        "hello",
        "hostInfo",
        "isMaster",
        "killCursors",
        "listCollections",
        "listCommands",
        "listDatabases",
        "listIndexes",
        "ping",
        "replSetGetConfig",
        "replSetGetStatus",
        "rolesInfo",
        "serverStatus",
        "top",
        "usersInfo",
        "whatsmyuri",
    ];
    READING.iter().any(|known| known.eq_ignore_ascii_case(name))
}
