use std::{borrow::Cow, path::PathBuf, time::Duration};

use ripgrip_sql::Dialect;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Canceller, ColumnInfo, DbError, Depth, ErrorKind, MongoLogin, MongoOptions, MssqlOptions, NamePattern, OnChange,
    Result, Ssh, mongo_options::is_default, source_url::host_and_port,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    Postgres,
    /// Speaks the language of PostgreSQL, but keeps its data in another way.
    Cockroach,
    /// Also speaks that language, as far as PostgreSQL 8.0 knew it. It has no indexes, and does not check
    /// its keys.
    Redshift,
    Mysql,
    Sqlite,
    /// A file as well, but made for counting over many rows. It also reads Parquet, CSV and JSON.
    DuckDb,
    /// A server for counting over many rows. It has no transactions, and no key that only one row can have.
    ClickHouse,
    /// Has keys in place of tables, and no SQL.
    Redis,
    /// Has tables, but only their keys have fixed columns. It knows a small part of SQL.
    DynamoDb,
    SqlServer,
    /// Each user is a schema there, and an empty text is no value at all.
    Oracle,
    /// Has collections of documents, which can all have other fields. Its commands are those of its
    /// own shell.
    MongoDb,
}

impl Engine {
    pub const ALL: [Engine; 12] = [
        Engine::Postgres,
        Engine::Mysql,
        Engine::SqlServer,
        Engine::Oracle,
        Engine::Sqlite,
        Engine::DuckDb,
        Engine::ClickHouse,
        Engine::Cockroach,
        Engine::Redshift,
        Engine::MongoDb,
        Engine::Redis,
        Engine::DynamoDb,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Engine::Postgres => "PostgreSQL",
            Engine::Cockroach => "CockroachDB",
            Engine::Redshift => "Amazon Redshift",
            Engine::Mysql => "MySQL / MariaDB",
            Engine::Sqlite => "SQLite",
            Engine::DuckDb => "DuckDB",
            Engine::ClickHouse => "ClickHouse",
            Engine::Redis => "Redis",
            Engine::DynamoDb => "DynamoDB",
            Engine::SqlServer => "SQL Server",
            Engine::Oracle => "Oracle",
            Engine::MongoDb => "MongoDB",
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            Engine::Postgres => 5432,
            Engine::Cockroach => 26257,
            Engine::Redshift => 5439,
            Engine::Mysql => 3306,
            Engine::Sqlite | Engine::DuckDb | Engine::DynamoDb => 0,
            // That of its interface over HTTP
            Engine::ClickHouse => 8123,
            Engine::Redis => 6379,
            Engine::SqlServer => 1433,
            Engine::Oracle => 1521,
            Engine::MongoDb => 27017,
        }
    }

    pub fn dialect(self) -> Dialect {
        match self {
            Engine::Postgres | Engine::Cockroach => Dialect::Postgres,
            Engine::Redshift => Dialect::Redshift,
            Engine::Mysql => Dialect::Mysql,
            Engine::Sqlite => Dialect::Sqlite,
            Engine::DuckDb => Dialect::DuckDb,
            Engine::ClickHouse => Dialect::ClickHouse,
            Engine::Redis => Dialect::Redis,
            Engine::DynamoDb => Dialect::PartiQl,
            Engine::SqlServer => Dialect::TSql,
            Engine::Oracle => Dialect::Oracle,
            Engine::MongoDb => Dialect::Mongo,
        }
    }

    /// Whether it has the protocol, the SQL and the system tables of PostgreSQL.
    pub fn is_postgres_like(self) -> bool {
        matches!(self, Engine::Postgres | Engine::Cockroach | Engine::Redshift)
    }

    /// Whether several changes can be kept or undone together.
    pub fn has_transactions(self) -> bool {
        self.is_relational() && self != Engine::ClickHouse
    }

    /// Whether a change of the structure commits the open transaction and is then on its own.
    pub fn commits_changes_of_structure(self) -> bool {
        matches!(self, Engine::Mysql | Engine::Cockroach | Engine::Oracle)
    }

    /// Whether [`Session::structure`](crate::Session::structure) can read a whole schema, to compare it or
    /// to write it into a file.
    pub fn has_structure(self) -> bool {
        self.is_relational() && !matches!(self, Engine::Redshift | Engine::ClickHouse)
    }

    /// Whether its tables can have indexes as the others know them. Those of ClickHouse only tell which parts of a table
    /// have nothing to find.
    pub fn has_indexes(self) -> bool {
        !matches!(self, Engine::Redshift | Engine::ClickHouse)
    }

    /// Whether `UNIQUE` is something else than a unique index.
    pub fn has_unique_constraints(self) -> bool {
        matches!(self, Engine::Postgres | Engine::Sqlite | Engine::SqlServer | Engine::Oracle | Engine::DuckDb)
    }

    pub fn has_checks(self) -> bool {
        self.is_relational() && !matches!(self, Engine::Redshift | Engine::ClickHouse)
    }

    pub fn has_foreign_keys(self) -> bool {
        self.is_relational() && self != Engine::ClickHouse
    }

    /// Whether the name of a primary key can be chosen and changed.
    pub fn names_primary_keys(self) -> bool {
        matches!(self, Engine::Postgres | Engine::Cockroach | Engine::SqlServer | Engine::Oracle)
    }

    /// What a foreign key can do when the row that it refers to changes.
    pub fn on_changes(self) -> &'static [OnChange] {
        const ALL: &[OnChange] = &OnChange::ALL;
        match self {
            Engine::Postgres | Engine::Cockroach | Engine::Sqlite => ALL,
            Engine::Mysql => &[OnChange::NoAction, OnChange::Restrict, OnChange::Cascade, OnChange::SetNull],
            Engine::SqlServer => &[OnChange::NoAction, OnChange::Cascade, OnChange::SetNull, OnChange::SetDefault],
            // It only knows them for deleted rows.
            Engine::Oracle => &[OnChange::NoAction, OnChange::Cascade, OnChange::SetNull],
            Engine::DuckDb => &[OnChange::NoAction],
            Engine::Redshift | Engine::ClickHouse | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => &[],
        }
    }

    /// Whether a foreign key can wait for the end of the transaction.
    pub fn can_defer_keys(self) -> bool {
        matches!(self, Engine::Postgres | Engine::Oracle | Engine::Sqlite)
    }

    /// The kinds of indexes besides the usual one.
    pub fn index_methods(self) -> &'static [&'static str] {
        match self {
            Engine::Postgres => &["hash", "gin", "gist", "spgist", "brin"],
            Engine::Cockroach => &["INVERTED"],
            Engine::Mysql => &["FULLTEXT", "SPATIAL"],
            Engine::SqlServer => &["CLUSTERED"],
            Engine::Oracle => &["BITMAP"],
            _ => &[],
        }
    }

    /// Whether an index can hold columns that it is not sorted by.
    pub fn can_include_columns(self) -> bool {
        matches!(self, Engine::Postgres | Engine::Cockroach | Engine::SqlServer)
    }

    pub fn has_partial_indexes(self) -> bool {
        self.has_indexes() && self.is_relational() && !matches!(self, Engine::Mysql | Engine::Oracle | Engine::DuckDb)
    }

    pub fn has_index_comments(self) -> bool {
        matches!(self, Engine::Postgres | Engine::Cockroach | Engine::Mysql | Engine::DuckDb)
    }

    /// Whether a session can choose the schema that names without one mean.
    pub fn enters_schemas(self) -> bool {
        self.is_postgres_like()
            || matches!(self, Engine::Mysql | Engine::Oracle | Engine::MongoDb | Engine::DuckDb | Engine::ClickHouse)
    }

    pub fn has_tables(self) -> bool {
        self != Engine::Redis
    }

    /// Whether its tables have fixed columns, and all of SQL works with them. Transactions,
    /// plans, edits and changes of the structure are only for such engines.
    pub fn is_relational(self) -> bool {
        self.dialect().is_sql() && self != Engine::DynamoDb
    }

    /// Whether the old rows of a statement can be kept, to undo it later. Keys of Redshift are only a hint, so
    /// several rows can have the same one, and ClickHouse only has keys of that kind.
    pub fn can_undo(self) -> bool {
        self.is_relational() && !matches!(self, Engine::Redshift | Engine::ClickHouse)
    }

    /// Whether a [checkup](crate::Session::checkup) can find something. DuckDB reads whole columns, so an index rarely
    /// helps it.
    pub fn can_check_up(self) -> bool {
        self.is_relational() && self.has_indexes() && self != Engine::DuckDb
    }

    /// Whether its tables can be sorted and counted by the server.
    pub fn can_sort(self) -> bool {
        self.is_relational() || self == Engine::MongoDb
    }

    /// Whether a plan can hold measured times.
    pub fn can_analyze(self) -> bool {
        matches!(self, Engine::Postgres | Engine::Cockroach | Engine::Mysql | Engine::SqlServer | Engine::DuckDb)
    }

    /// What the server puts into a column of a new row by itself, so that an `INSERT` without a list of
    /// columns has no value for it.
    pub(crate) fn leaves_out(self, column: &ColumnInfo) -> bool {
        match self {
            Engine::Sqlite | Engine::DuckDb => column.generated,
            // A `rowversion` wants the word `DEFAULT`.
            Engine::SqlServer => {
                column.identity || column.generated && !column.type_name.eq_ignore_ascii_case("rowversion")
            }
            _ => false,
        }
    }

    /// Whether each connection is for one database, and the server has others.
    pub fn has_databases(self) -> bool {
        self.is_postgres_like() || self == Engine::SqlServer
    }

    /// Whether it has users that get rights with SQL.
    ///
    /// Those of Redshift are left out: its roles are not in the tables where PostgreSQL has them. In Oracle, a user is
    /// a schema, and most of them may not see the others.
    pub fn has_users(self) -> bool {
        matches!(self, Engine::Postgres | Engine::Cockroach | Engine::Mysql | Engine::SqlServer)
    }

    /// Whether a column can number the rows by itself. In SQLite, each whole number that is the key does.
    pub fn has_identity_columns(self) -> bool {
        self.is_relational() && !matches!(self, Engine::Sqlite | Engine::DuckDb | Engine::ClickHouse)
    }

    /// Whether a part of a transaction can be undone on its own.
    pub(crate) fn has_savepoints(self) -> bool {
        !matches!(self, Engine::Redshift | Engine::DuckDb | Engine::ClickHouse)
    }

    /// Whether most changes of a table need a new one that takes the rows, as there is no statement for them.
    pub fn replaces_tables(self) -> bool {
        matches!(self, Engine::Sqlite | Engine::DuckDb)
    }

    /// Whether the database is a file, without a host, user or password.
    pub fn is_file(self) -> bool {
        matches!(self, Engine::Sqlite | Engine::DuckDb)
    }

    /// Whether sessions hold a connection to a server. DynamoDB answers each request by itself.
    pub fn stays_connected(self) -> bool {
        !matches!(self, Engine::Sqlite | Engine::DuckDb | Engine::DynamoDb)
    }

    /// Whether a server on this computer can be reached through a file, without the network.
    pub fn has_sockets(self) -> bool {
        matches!(self, Engine::Postgres | Engine::Cockroach | Engine::Mysql)
    }

    /// Whether several servers can belong together, and one of them leads to the others.
    pub fn has_several_hosts(self) -> bool {
        matches!(self, Engine::MongoDb | Engine::Redis)
    }

    /// Whether the times that a session shows depend on its time zone.
    pub fn has_time_zones(self) -> bool {
        self.is_postgres_like() || matches!(self, Engine::Mysql | Engine::Oracle | Engine::DuckDb | Engine::ClickHouse)
    }

    /// What a session can ask for. Amazon Redshift has one setting for the whole database, and SQLite and DuckDB only
    /// know one.
    pub fn isolations(self) -> &'static [Isolation] {
        use Isolation::*;
        match self {
            // It takes "read uncommitted" too, and then does the same as for "read committed".
            Engine::Postgres => &[ReadCommitted, RepeatableRead, Serializable],
            Engine::Cockroach => &[ReadCommitted, Serializable],
            Engine::Mysql => &[ReadUncommitted, ReadCommitted, RepeatableRead, Serializable],
            Engine::SqlServer => &[ReadUncommitted, ReadCommitted, RepeatableRead, Snapshot, Serializable],
            Engine::Oracle => &[ReadCommitted, Serializable],
            Engine::Sqlite
            | Engine::DuckDb
            | Engine::Redshift
            | Engine::ClickHouse
            | Engine::Redis
            | Engine::DynamoDb
            | Engine::MongoDb => &[],
        }
    }

    /// Whether a server can say that it wants encryption. The others have another port for it, so there is nothing to
    /// prefer.
    fn offers_tls(self) -> bool {
        !matches!(self, Engine::Redis | Engine::ClickHouse | Engine::Oracle)
    }

    /// What can be chosen for the encryption.
    pub fn tls_modes(self) -> impl Iterator<Item = TlsMode> {
        TlsMode::ALL.into_iter().filter(move |mode| self.offers_tls() || *mode != TlsMode::Prefer)
    }

    pub fn default_tls(self) -> TlsMode {
        if self.offers_tls() { TlsMode::Prefer } else { TlsMode::Disable }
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
    /// Always encrypt, and check the certificate. Databases in a cloud and MySQL itself often
    /// have one without the name of the host.
    VerifyCa,
    /// Always encrypt, and check the certificate and host name.
    VerifyFull,
}

impl TlsMode {
    pub const ALL: [TlsMode; 5] =
        [TlsMode::Disable, TlsMode::Prefer, TlsMode::Require, TlsMode::VerifyCa, TlsMode::VerifyFull];

    pub fn label(self) -> &'static str {
        match self {
            TlsMode::Disable => "Disable",
            TlsMode::Prefer => "Prefer",
            TlsMode::Require => "Require",
            TlsMode::VerifyCa => "Verify certificate",
            TlsMode::VerifyFull => "Verify certificate and host",
        }
    }

    /// Whether there is no connection without encryption.
    pub fn insists(self) -> bool {
        self == TlsMode::Require || self.verifies()
    }

    /// Whether the server has to show a certificate that is trusted.
    pub fn verifies(self) -> bool {
        matches!(self, TlsMode::VerifyCa | TlsMode::VerifyFull)
    }
}

/// Certificates of the user, as paths of PEM files. An empty path stands for none. They only
/// matter if the mode [insists](TlsMode::insists) on encryption.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TlsFiles {
    /// Who the server's certificate has to come from, instead of those that the system
    /// trusts. Only matters if the mode [verifies](TlsMode::verifies) that.
    pub ca: String,
    /// Shows the server who the user is.
    pub certificate: String,
    /// The private key of `certificate`.
    pub key: String,
}

/// Marks a data source in the tree and tabs, so production stands out. Rows can have them, too.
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
    /// Where it is in the explorer, such as `work/billing`. Empty for the top level.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
    pub engine: Engine,
    /// For DynamoDB the URL, or nothing for that of AWS. It can have [several](Self::hosts) names.
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: u16,
    /// The host is the name of a whole cluster of MongoDB, as in `mongodb+srv://`. The port does not count
    /// then, as each server behind the name has its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_cluster: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub mongo: MongoOptions,
    #[serde(default, skip_serializing_if = "is_default")]
    pub mssql: MssqlOptions,
    /// For DynamoDB the id of an access key, whose secret is the password.
    #[serde(default)]
    pub user: String,
    /// Where the credentials for DynamoDB are, if there is no access key: one of the profiles
    /// that the tools of AWS know.
    #[serde(default)]
    pub aws_profile: String,
    /// Database name, the file path for SQLite and DuckDB, the number of a Redis database, or the region of
    /// DynamoDB.
    #[serde(default)]
    pub database: String,
    pub tls: TlsMode,
    #[serde(default)]
    pub tls_files: TlsFiles,
    /// The way to a server that cannot be reached from here.
    #[serde(default)]
    pub ssh: Option<Ssh>,
    #[serde(default)]
    pub read_only: bool,
    /// Only this copy is read-only, and the user may write at the same time. See [`Self::to_read`].
    #[serde(skip)]
    pub is_lent: bool,
    /// Whether the user wants to agree to each change. [`Self::asks_first`] tells whether that matters.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asks_before_changes: bool,
    /// This is no database, but queries here can use the tables of all other data sources. See
    /// [`joined`](crate::joined).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub joins: bool,
    /// SQL files and folders with them. With any, this is no database, but what these files create, see
    /// [`ddl_files`](crate::ddl_files). The engine is only the dialect then, and `database` the schema of names without
    /// one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<PathBuf>,
    /// Of its sessions, such as `Asia/Seoul` or `+09:00`. Empty for that of the server.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub time_zone: String,
    /// SQL that each new session runs first, such as `SET ROLE reader`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub startup: String,
    /// Whether the consoles start with transactions that the user ends, instead of keeping each
    /// change at once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manual_commit: bool,
    /// For the transactions of its sessions, and `None` for what the server does by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isolation: Option<Isolation>,
    #[serde(default, skip_serializing_if = "Times::is_default")]
    pub times: Times,
    #[serde(default, skip_serializing_if = "is_default")]
    pub depth: Depth,
    /// Which schemas are loaded, without those that the user has unticked.
    #[serde(default, skip_serializing_if = "NamePattern::is_empty")]
    pub schemas: NamePattern,
    /// The same for the databases on the server, if each of them needs its own connection.
    #[serde(default, skip_serializing_if = "NamePattern::is_empty")]
    pub databases: NamePattern,
    #[serde(default)]
    pub color: Option<SourceColor>,
    /// What the user wants to remember about it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub comment: String,
    /// Keep the password in the system keychain instead of only in memory.
    #[serde(default)]
    pub save_password: bool,
}

/// How much a transaction sees of what others do at the same time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Isolation {
    ReadUncommitted,
    ReadCommitted,
    RepeatableRead,
    Snapshot,
    Serializable,
}

impl Isolation {
    pub fn label(self) -> &'static str {
        match self {
            Isolation::ReadUncommitted => "Read Uncommitted",
            Isolation::ReadCommitted => "Read Committed",
            Isolation::RepeatableRead => "Repeatable Read",
            Isolation::Snapshot => "Snapshot",
            Isolation::Serializable => "Serializable",
        }
    }
}

/// How long the sessions of a data source work and wait, in seconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Times {
    /// Gives up connecting to a server that has not let the user in by then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connect: Option<u32>,
    /// Stops a query that takes longer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query: Option<u32>,
    /// Sends the server a sign of life so often while there is nothing to do.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_alive: Option<u32>,
    /// Closes a connection that nobody has used for so long.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idle: Option<u32>,
}

impl Times {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// How long to wait for a connection, where this much is enough without a wish of the user.
    pub(crate) fn to_connect(self, usual: Duration) -> Duration {
        self.connect.map_or(usual, |seconds| Duration::from_secs(seconds.into()))
    }

    /// Waits for a query of the session with this canceller, for as long as a query may take.
    pub async fn limit<T>(self, canceller: Canceller, query: impl Future<Output = Result<T>>) -> Result<T> {
        let Some(seconds) = self.query else { return query.await };
        let message = format!("Stopped after {seconds} s, the time limit of this data source");
        canceller.within(Duration::from_secs(seconds.into()), message, query).await
    }
}

impl DataSource {
    pub fn new(engine: Engine) -> Self {
        Self {
            id: Uuid::new_v4(),
            parent: None,
            name: String::new(),
            folder: String::new(),
            engine,
            host: if engine.is_file() || engine == Engine::DynamoDb { String::new() } else { "localhost".into() },
            port: engine.default_port(),
            is_cluster: false,
            mongo: MongoOptions::default(),
            mssql: MssqlOptions::default(),
            user: String::new(),
            aws_profile: String::new(),
            database: String::new(),
            tls: engine.default_tls(),
            tls_files: TlsFiles::default(),
            ssh: None,
            read_only: false,
            is_lent: false,
            asks_before_changes: false,
            joins: false,
            files: Vec::new(),
            time_zone: String::new(),
            startup: String::new(),
            manual_commit: false,
            isolation: None,
            times: Times::default(),
            depth: Depth::default(),
            schemas: NamePattern::default(),
            databases: NamePattern::default(),
            color: None,
            comment: String::new(),
            save_password: true,
        }
    }

    /// Brings all others together. To the user, it speaks the SQL of SQLite.
    pub fn joining(name: &str) -> Self {
        Self { name: name.to_owned(), joins: true, read_only: true, ..Self::new(Engine::Sqlite) }
    }

    /// For somebody who must not change anything, such as an AI tool.
    pub fn to_read(&self) -> Self {
        Self { read_only: true, is_lent: !self.read_only, manual_commit: false, ..self.clone() }
    }

    /// What SQL files create, without a database. Nobody knows the files yet.
    pub fn of_files(engine: Engine) -> Self {
        Self { files: vec![PathBuf::new()], database: String::new(), read_only: true, ..Self::new(engine) }
    }

    /// Whether this stands for [SQL files](Self::files), so that there is nothing to connect to.
    pub fn is_written(&self) -> bool {
        !self.files.is_empty()
    }

    /// The paths of the files, one in each line.
    pub fn files_text(&self) -> String {
        self.files.iter().map(|path| path.to_string_lossy()).collect::<Vec<_>>().join("\n")
    }

    pub fn set_files(&mut self, text: &str) {
        let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        self.files = lines.map(expand).collect();
        if self.files.is_empty() {
            self.files.push(PathBuf::new());
        }
    }

    /// The schema of a name without one in the [files](Self::files).
    pub fn first_schema(&self) -> String {
        match self.engine {
            _ if !self.database.is_empty() && !self.engine.is_file() => self.database.clone(),
            Engine::Sqlite | Engine::DuckDb => "main".into(),
            Engine::SqlServer => "dbo".into(),
            Engine::Mysql => "default".into(),
            Engine::Oracle => "MAIN".into(),
            _ => "public".into(),
        }
    }

    /// Another database on the same server.
    ///
    /// A connection to PostgreSQL only sees one database. One to SQL Server sees all, but their
    /// lists of tables are apart. So each of them works like a data source of its own. The id is always the same for the same name.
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

    /// Whether a password can be of use for the login.
    pub fn takes_password(&self) -> bool {
        let has_server = !self.engine.is_file() && !self.is_written();
        has_server && self.mongo.login.has_password()
            && self.mssql.login.has_password()
            // AWS knows the owner of a profile.
            && !(self.mongo.login == MongoLogin::Aws && self.user.is_empty())
    }

    /// Whether the user has to agree to a change. A read-only data source refuses it anyway.
    pub fn asks_first(&self) -> bool {
        self.asks_before_changes && !self.read_only
    }

    /// Whether a connection to one also reaches the tables of the other.
    pub fn is_same_database(&self, other: &DataSource) -> bool {
        let file = |source: &DataSource| std::fs::canonicalize(&source.database).ok();
        let is_same_file = || file(self).is_some_and(|path| file(other) == Some(path));
        self.id == other.id || self.engine.is_file() && other.engine.is_file() && is_same_file()
    }

    /// Whether a session of one does for the other, as they only differ in what a session can follow
    /// or does not notice.
    pub fn connects_like(&self, other: &DataSource) -> bool {
        let settings = |source: &DataSource| DataSource {
            name: String::new(),
            folder: String::new(),
            comment: String::new(),
            color: None,
            asks_before_changes: false,
            manual_commit: false,
            times: Times::default(),
            depth: Depth::default(),
            schemas: NamePattern::default(),
            databases: NamePattern::default(),
            save_password: false,
            ..source.clone()
        };
        settings(self) == settings(other)
    }

    /// Whether rows that were read with one of them can be changed with the other.
    pub fn reads_like(&self, other: &DataSource) -> bool {
        DataSource { read_only: other.read_only, ..self.clone() }.connects_like(other)
    }

    pub fn title(&self) -> String {
        match self.parent {
            Some(_) => format!("{} / {}", self.name, self.database),
            None => self.name.clone(),
        }
    }

    /// Where the server is, for somebody to read.
    pub fn address(&self) -> String {
        match self.socket() {
            Some(file) => file,
            None if self.is_cluster || self.has_several_hosts() => self.host.clone(),
            None => format!("{}:{}", self.host, self.port),
        }
    }

    /// The servers that the host names. For MongoDB and a Redis Cluster that can be several, as in
    /// `one,two:27018`, so that it does not matter which of them is away. Those without a port have
    /// that of the data source.
    pub fn hosts(&self) -> Result<Vec<(String, u16)>> {
        if !self.has_several_hosts() {
            return Ok(vec![(self.host.clone(), self.port)]);
        }
        let hosts = self.host.split(',').map(str::trim).filter(|host| !host.is_empty());
        let place = |host| match host_and_port(host) {
            (host, None) => Ok((host.to_owned(), self.port)),
            (host, Some(port)) => {
                let number = port.parse().ok().filter(|port| *port > 0);
                Ok((host.to_owned(), number.ok_or_else(|| DbError::query(format!("{port} is not a port")))?))
            }
        };
        hosts.map(place).collect()
    }

    pub fn has_several_hosts(&self) -> bool {
        self.engine.has_several_hosts() && !self.is_cluster && self.host.contains(',')
    }

    /// The file that leads to a server on this computer, if the host is a path and not a name.
    ///
    /// For PostgreSQL the path is a folder, as for its own programs. Each server has a file with its port in there.
    pub fn socket(&self) -> Option<String> {
        let path = Some(&self.host).filter(|host| host.starts_with('/') && self.engine.has_sockets())?;
        Some(match self.engine {
            Engine::Mysql => path.clone(),
            _ => format!("{}/.s.PGSQL.{}", path.trim_end_matches('/'), self.port),
        })
    }

    /// The settings that count for a connection. Nobody can listen in on a socket, so there is no encryption
    /// for it, and a tunnel leads elsewhere.
    pub(crate) fn to_connect(&self) -> crate::Result<Cow<'_, Self>> {
        if self.socket().is_none() {
            return Ok(Cow::Borrowed(self));
        }
        if cfg!(not(unix)) {
            let problem = "Windows has no Unix sockets. Write the name of the host instead of a path.";
            return Err(DbError::new(ErrorKind::Connection, problem));
        }
        Ok(Cow::Owned(Self { tls: TlsMode::Disable, ssh: None, ..self.clone() }))
    }

    /// The host, and the name of one of several SQL Servers on it, as in `localhost\SQLEXPRESS`.
    pub fn server(&self) -> (&str, Option<&str>) {
        match self.host.split_once('\\') {
            Some((host, name)) if self.engine == Engine::SqlServer => (host, Some(name.trim())),
            _ => (&self.host, None),
        }
    }

    /// The host for somebody who only gets there through a tunnel, and so cannot ask it for the port
    /// that belongs to a name.
    pub(crate) fn host_behind_tunnel(&self) -> crate::Result<&str> {
        match self.server() {
            (_, Some(name)) if self.port == self.engine.default_port() => Err(DbError::new(
                ErrorKind::Connection,
                format!("The port of {name} is not known on this side of the tunnel. Write it next to the host."),
            )),
            (host, _) => Ok(host),
        }
    }

    /// The number of a Redis database. It starts with the first one.
    pub fn database_number(&self) -> &str {
        if self.database.is_empty() { "0" } else { &self.database }
    }

    /// Who asks which DynamoDB: `my-profile@eu-west-1`.
    pub fn aws_place(&self) -> String {
        let who = if self.user.is_empty() { &self.aws_profile } else { &self.user };
        let place = if self.host.is_empty() { &self.database } else { &self.host };
        let parts = [who, place].into_iter().filter(|part| !part.is_empty()).map(String::as_str);
        let place = parts.collect::<Vec<_>>().join("@");
        if place.is_empty() { "DynamoDB".into() } else { place }
    }

    /// The name DataGrip would suggest: `shop@localhost`, or the file name.
    pub fn suggested_name(&self) -> String {
        if self.joins {
            return "all".into();
        }
        if self.is_written() {
            let name = self.files[0].file_name();
            return name.map_or_else(|| "DDL".into(), |name| name.to_string_lossy().into_owned());
        }
        if self.engine.is_file() {
            return std::path::Path::new(&self.database)
                .file_name()
                .map_or_else(|| "SQLite".into(), |name| name.to_string_lossy().into_owned());
        }
        if self.engine == Engine::DynamoDb {
            return self.aws_place();
        }
        let host = if self.socket().is_some() { "localhost" } else { &self.host };
        if self.database.is_empty() { host.to_owned() } else { format!("{}@{host}", self.database) }
    }
}

/// The file that the user means. Like a shell, this knows `~` as the home folder.
pub(crate) fn expand(path: &str) -> PathBuf {
    let home = || Some(directories::UserDirs::new()?.home_dir().to_owned());
    match path.strip_prefix("~/").and_then(|rest| Some(home()?.join(rest))) {
        Some(path) => path,
        None => path.into(),
    }
}
