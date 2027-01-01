//! How a server is doing at this moment.

use crate::{Column, Engine, Result, ResultSet, Value, edit::literal};

#[derive(Debug)]
pub struct ServerStatus {
    pub facts: Vec<Fact>,
    pub lists: Vec<StatusList>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Fact {
    pub name: &'static str,
    pub measure: Measure,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Measure {
    Text(String),
    Count(u64),
    Bytes(u64),
    Seconds(u64),
    Percent(f64),
    /// Such as the connections, of those that are allowed.
    CountOf(u64, u64),
    BytesOf(u64, u64),
    /// Counts up since the server has started. Two of these tell how many there are in a second.
    Total(u64),
}

/// The name of the list of sessions that wait for each other.
pub const LOCKS: &str = "Locks";

/// Such as what is running now.
#[derive(Debug)]
pub struct StatusList {
    pub name: &'static str,
    /// Not every user may see everything, so each list can fail by itself.
    pub rows: Result<ResultSet>,
    /// What can be done with each row, if they are sessions.
    pub stops: &'static [Stop],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// Only what a session runs. It stays connected.
    Query,
    /// The session, by closing its connection.
    Session,
}

/// A session of a server, as its list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedSession {
    engine: Engine,
    /// A number, or a longer one of CockroachDB in hexadecimal digits. A command has it as it is, so
    /// nothing else may be in it.
    pub(crate) id: String,
    pub user: Option<String>,
    pub client: Option<String>,
    /// When it began, if the server does not know the client.
    pub(crate) since: Option<String>,
    /// What it runs now, or has run last.
    pub query: Option<String>,
    pub is_running: bool,
    /// The one of a Redis Cluster that it is connected to.
    pub(crate) server: Option<String>,
}

impl ListedSession {
    /// Reads a row of the list. There is nothing for a row that is a part of the server itself, or
    /// that feeds a replica: nobody should stop those by accident.
    pub fn read<'a>(engine: Engine, columns: &[Column], cell: impl Fn(usize) -> &'a Value) -> Option<Self> {
        let text = |name: &str| {
            let column = columns.iter().position(|column| column.name == name)?;
            cell(column).display()
        };
        let (id, query, is_running) = match engine {
            Engine::Cockroach => ("id", "query", text("state").as_deref() == Some("active")),
            Engine::Postgres => {
                if text("query").is_some_and(|query| query.starts_with("START_REPLICATION")) {
                    return None;
                }
                ("pid", "query", text("state").as_deref() == Some("active"))
            }
            Engine::Mysql => {
                let command = text("command")?;
                if command == "Daemon" || command.starts_with("Binlog Dump") {
                    return None;
                }
                ("id", "query", matches!(&*command, "Query" | "Execute"))
            }
            Engine::Redis => {
                if matches!(text("type").as_deref(), Some("primary" | "replica")) {
                    return None;
                }
                ("id", "last command", false)
            }
            Engine::SqlServer => ("id", "query", text("state").is_some_and(|state| state != "sleeping")),
            Engine::Oracle => ("id", "query", text("state").as_deref() == Some("active")),
            Engine::Redshift => ("pid", "query", text("state").as_deref() == Some("active")),
            Engine::MongoDb => ("id", "query", text("state").as_deref() == Some("active")),
            Engine::ClickHouse => ("id", "query", true),
            Engine::Sqlite | Engine::DuckDb | Engine::DynamoDb => return None,
        };
        let user = text("user");
        if engine == Engine::Mysql && matches!(user.as_deref(), Some("system user" | "event_scheduler")) {
            return None;
        }
        // In ClickHouse, a program can choose any name for its query. It goes into the command as a text.
        let is_safe = |id: &String| {
            engine == Engine::ClickHouse
                || id.chars().all(|digit| digit.is_ascii_hexdigit() || digit == ',' && engine == Engine::Oracle)
        };
        let id = text(id).filter(|id| !id.is_empty() && is_safe(id))?;
        let server = text("server").filter(|_| engine == Engine::Redis);
        let (client, since, query) = (text("client"), text("since"), text(query));
        Some(Self { engine, id, user, client, since, query, is_running, server })
    }

    /// The statement that stops it.
    pub fn command(&self, stop: Stop) -> String {
        let id = &self.id;
        match (self.engine, stop) {
            (Engine::Cockroach, Stop::Query) => {
                format!(
                    "CANCEL QUERIES IF EXISTS (SELECT query_id FROM [SHOW CLUSTER STATEMENTS] WHERE session_id = '{id}')"
                )
            }
            (Engine::Cockroach, Stop::Session) => format!("CANCEL SESSION IF EXISTS '{id}'"),
            (Engine::Mysql, Stop::Query) => format!("KILL QUERY {id}"),
            (Engine::Mysql, Stop::Session) => format!("KILL CONNECTION {id}"),
            (Engine::Redis, _) => format!("CLIENT KILL ID {id}"),
            (Engine::MongoDb, _) => format!("db.killOp({id})"),
            (Engine::ClickHouse, _) => {
                format!("KILL QUERY WHERE query_id = {}", literal(self.engine, &Value::Text(id.clone())))
            }
            // It cannot stop the query of somebody else without the session.
            (Engine::SqlServer, _) => format!("KILL {id}"),
            (Engine::Oracle, Stop::Query) => format!("ALTER SYSTEM CANCEL SQL '{id}'"),
            (Engine::Oracle, Stop::Session) => format!("ALTER SYSTEM KILL SESSION '{id}' IMMEDIATE"),
            (_, Stop::Query) => format!("SELECT pg_cancel_backend({id})"),
            (_, Stop::Session) => format!("SELECT pg_terminate_backend({id})"),
        }
    }

    /// Whether both are the same connection. The number alone does not tell: it can be used again,
    /// and each server of a cluster has its own. The client has its port with it.
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        let own = (&self.id, &self.user, &self.client, &self.since, &self.server);
        own == (&other.id, &other.user, &other.client, &other.since, &other.server)
    }
}

pub(crate) fn fact(name: &'static str, measure: Measure) -> Fact {
    Fact { name, measure }
}

/// `None` if nothing was counted yet.
pub(crate) fn share(part: u64, rest: u64) -> Option<Measure> {
    let all = part + rest;
    (all > 0).then(|| Measure::Percent(part as f64 * 100. / all as f64))
}
