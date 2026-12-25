use rdg_sql::Dialect;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::Ssh;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    Postgres,
    Mysql,
    Sqlite,
}

impl Engine {
    pub const ALL: [Engine; 3] = [Engine::Postgres, Engine::Mysql, Engine::Sqlite];

    pub fn label(self) -> &'static str {
        match self {
            Engine::Postgres => "PostgreSQL",
            Engine::Mysql => "MySQL / MariaDB",
            Engine::Sqlite => "SQLite",
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            Engine::Postgres => 5432,
            Engine::Mysql => 3306,
            Engine::Sqlite => 0,
        }
    }

    pub fn dialect(self) -> Dialect {
        match self {
            Engine::Postgres => Dialect::Postgres,
            Engine::Mysql => Dialect::Mysql,
            Engine::Sqlite => Dialect::Sqlite,
        }
    }

    /// Whether a plan can hold measured times.
    pub fn can_analyze(self) -> bool {
        self != Engine::Sqlite
    }

    /// SQLite is a file: it has no host, user or password.
    pub fn is_file(self) -> bool {
        self == Engine::Sqlite
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TlsMode {
    Disable,
    /// Encrypt when the server offers it, without checking its certificate.
    Prefer,
    /// Always encrypt, without checking the certificate.
    Require,
    /// Always encrypt, and check the certificate and host name.
    VerifyFull,
}

impl TlsMode {
    pub const ALL: [TlsMode; 4] = [TlsMode::Disable, TlsMode::Prefer, TlsMode::Require, TlsMode::VerifyFull];

    pub fn label(self) -> &'static str {
        match self {
            TlsMode::Disable => "Disable",
            TlsMode::Prefer => "Prefer",
            TlsMode::Require => "Require",
            TlsMode::VerifyFull => "Verify certificate and host",
        }
    }

    pub(crate) fn verifies(self) -> bool {
        self == TlsMode::VerifyFull
    }
}

/// Marks a data source in the tree and tabs, so production stands out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceColor {
    Red,
    Orange,
    Green,
    Blue,
    Violet,
}

impl SourceColor {
    pub const ALL: [SourceColor; 5] =
        [SourceColor::Red, SourceColor::Orange, SourceColor::Green, SourceColor::Blue, SourceColor::Violet];
}

/// Where a database is and how to connect to it.
///
/// The passwords are deliberately not fields. They live in a [`crate::SecretStore`],
/// so that saving or logging a data source can never leak it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataSource {
    pub id: Uuid,
    /// The data source that this one was made from, see [`DataSource::for_database`].
    #[serde(skip)]
    pub parent: Option<Uuid>,
    pub name: String,
    pub engine: Engine,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub user: String,
    /// Database name, or the file path for SQLite.
    #[serde(default)]
    pub database: String,
    pub tls: TlsMode,
    /// The way to a server that cannot be reached from here.
    #[serde(default)]
    pub ssh: Option<Ssh>,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub color: Option<SourceColor>,
    /// Keep the password in the system keychain instead of only in memory.
    #[serde(default)]
    pub save_password: bool,
}

impl DataSource {
    pub fn new(engine: Engine) -> Self {
        Self {
            id: Uuid::new_v4(),
            parent: None,
            name: String::new(),
            engine,
            host: if engine.is_file() { String::new() } else { "localhost".into() },
            port: engine.default_port(),
            user: String::new(),
            database: String::new(),
            tls: TlsMode::Prefer,
            ssh: None,
            read_only: false,
            color: None,
            save_password: true,
        }
    }

    /// Another database on the same server.
    ///
    /// A PostgreSQL connection only sees one database, so each of them works like a data
    /// source of its own. The id is always the same for the same name.
    pub fn for_database(&self, name: &str) -> Self {
        Self {
            id: Uuid::new_v5(&self.id, name.as_bytes()),
            parent: Some(self.id),
            database: name.to_owned(),
            ..self.clone()
        }
    }

    /// The id of the data source that the user has set up. It has the password, the
    /// consoles and the history.
    pub fn root(&self) -> Uuid {
        self.parent.unwrap_or(self.id)
    }

    /// Whether a connection to one also reaches the tables of the other.
    pub fn is_same_database(&self, other: &DataSource) -> bool {
        let file = |source: &DataSource| std::fs::canonicalize(&source.database).ok();
        self.id == other.id || self.engine.is_file() && other.engine.is_file() && file(self) == file(other)
    }

    pub fn title(&self) -> String {
        match self.parent {
            Some(_) => format!("{} / {}", self.name, self.database),
            None => self.name.clone(),
        }
    }

    /// The name DataGrip would suggest: `shop@localhost`, or the file name.
    pub fn suggested_name(&self) -> String {
        if self.engine.is_file() {
            return std::path::Path::new(&self.database)
                .file_name()
                .map_or_else(|| "SQLite".into(), |name| name.to_string_lossy().into_owned());
        }
        if self.database.is_empty() { self.host.clone() } else { format!("{}@{}", self.database, self.host) }
    }
}
