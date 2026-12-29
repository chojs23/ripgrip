//! MongoDB, with the commands of its shell.

mod changes;
mod commands;
mod cursor;
mod import;
mod server;
mod status;
mod structure;
pub(crate) mod types;

use std::{sync::Arc, time::Duration};

use bson::{Bson, Document, Uuid, doc};
use ripgrip_sql::{Dialect, StatementKind, statement_kind};
use tokio::sync::Notify;

pub use self::commands::after;
use self::server::{Server, Stream, accepted};
use super::{Finish, Sink};
use crate::{
    DataSource, DbError, ErrorKind, Result, Window,
    shell::{self, Call, Statement},
};

pub struct Connection {
    server: Arc<Server>,
    /// `None` after a command was cancelled, as its reply may still come.
    stream: Option<Stream>,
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

#[derive(Clone)]
pub struct Canceller {
    server: Arc<Server>,
    session: Uuid,
    cancelled: Arc<Notify>,
}

impl Canceller {
    pub async fn cancel(&self) -> Result<()> {
        self.cancelled.notify_waiters();
        // Without this, a server works on until it has something to say and finds nobody there.
        let mut stream = self.server.connect().await?;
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
    /// `tunnel` is the local port that leads to the server, if there is one.
    pub async fn open(source: &DataSource, password: Option<&str>, tunnel: Option<u16>) -> Result<Self> {
        let server = Arc::new(Server::new(source, password, tunnel).await?);
        let stream = Some(server.connect().await?);
        let only = Some(source.database.trim().to_owned()).filter(|name| !name.is_empty());
        let mut connection = Self {
            server,
            stream,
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

    /// Whether this is one of the servers of a cluster that do not take changes.
    pub fn only_reads(&self) -> bool {
        self.stream.as_ref().is_some_and(|stream| stream.is_secondary)
    }

    pub fn canceller(&self) -> Canceller {
        Canceller { server: self.server.clone(), session: self.session, cancelled: self.cancelled.clone() }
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
    async fn send(&mut self, database: &str, mut command: Document, patience: Duration) -> Result<Document> {
        if self.read_only && !only_reads(&command) {
            let name = command.keys().next().cloned().unwrap_or_default();
            return Err(DbError::query(format!("{name} can change data, and this data source is read-only")));
        }
        // It stays away if this does not come to its end.
        let mut stream = match self.stream.take() {
            Some(stream) => stream,
            None => self.server.connect().await?,
        };
        command.insert("$db", database);
        if stream.has_sessions {
            command.insert("lsid", doc! { "id": self.session });
        }
        if stream.is_secondary {
            command.insert("$readPreference", doc! { "mode": "primaryPreferred" });
        }
        command.extend(self.transaction.clone());
        // Only the first command of a transaction starts it.
        self.transaction.remove("startTransaction");
        let mut exchange = Box::pin(stream.exchange(&command));
        let reply = tokio::select! {
            reply = &mut exchange => reply?,
            () = self.cancelled.notified() => tokio::time::timeout(patience, &mut exchange)
                .await
                .map_err(|_| DbError::new(ErrorKind::Cancelled, "Cancelled"))??,
        };
        drop(exchange);
        self.stream = Some(stream);
        Ok(reply)
    }

    async fn databases(&mut self) -> Result<Vec<String>> {
        let found = self.command("admin", doc! { "listDatabases": 1, "nameOnly": true }).await?;
        let found = found.get_array("databases").cloned().unwrap_or_default();
        let name = |found: &bson::Bson| Some(found.as_document()?.get_str("name").ok()?.to_owned());
        Ok(found.iter().filter_map(name).collect())
    }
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
