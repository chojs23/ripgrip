//! Questions of somebody who must not change anything, such as an AI tool.
//!
//! The mode of a read-only data source protects users from their own mistakes, and one `SET` ends it. Here the
//! text comes from somebody else, so two things stand in the way of a change. Only a statement that reads is
//! sent at all, and the server runs it in a transaction that cannot write and is always undone.
//!
//! What a routine of the user does outside of the transaction is still possible, as nobody can see it from
//! here. So the best protection is a login that may only read.

use std::time::{Duration, Instant};

use ripgrip_sql::{StatementKind, TokenKind, redis_command, statement_kind, tokenize, unquote};

use super::{Canceller, Driver, Finish, Session, Sink, once::one_statement};
use crate::{Catalog, DbError, Engine, ErrorKind, Plan, Result, Window, sql_log::SessionLog};

/// A session that only reads.
pub struct Reader(Session);

/// For a moment, a read-only transaction of Oracle does not see a table that was just made or changed.
const NEW_TABLE_SECONDS: usize = 5;
const SECOND: Duration = Duration::from_secs(1);

impl Reader {
    /// Takes a session of a read-only data source. For some engines, the checks are part of the connection.
    pub fn new(session: Session) -> Result<Self> {
        match session.read_only {
            true => Ok(Self(session)),
            false => Err(DbError::query("This session can write")),
        }
    }

    /// The log tells from now on who has asked.
    pub fn on_behalf_of(&mut self, asker: &str) {
        if let Some(log) = self.0.log_mut() {
            log.asker = Some(asker.into());
        }
    }

    /// Runs one statement. It is stopped after this time, and when nobody waits for it any more.
    ///
    /// The limit only tells the server what to prepare for. The sink says when it has enough.
    pub async fn read(&mut self, sql: &str, limit: usize, sink: &mut dyn Sink, time: Duration) -> Result<Finish> {
        let sql = self.0.check_reading(sql).await?;
        let work = self.0.canceller();
        let window = Window::first(limit);
        let reading = async {
            for _ in 0..NEW_TABLE_SECONDS {
                let read = self.0.without_writing(async |session| session.fetch(sql, window, sink, true).await).await;
                match read {
                    Err(error) if error.message.starts_with("ORA-01466") => tokio::time::sleep(SECOND).await,
                    read => return read,
                }
            }
            self.0.without_writing(async |session| session.fetch(sql, window, sink, true).await).await
        };
        within(work, time, reading).await
    }

    /// Asks how the server would run a statement, without running it.
    pub async fn plan(&mut self, sql: &str, time: Duration) -> Result<Plan> {
        let sql = self.0.check_reading(sql).await?;
        let work = self.0.canceller();
        if self.0.engine == Engine::Oracle {
            // It writes the plan into a table of the session, which a read-only transaction does not allow.
            return within(work, time, self.0.explain(sql, false)).await;
        }
        within(work, time, self.0.without_writing(async |session| session.explain(sql, false).await)).await
    }

    pub async fn catalog(&mut self, time: Duration) -> Result<Catalog> {
        within(self.0.canceller(), time, self.0.introspect()).await
    }

    /// Whether the server is still there.
    pub async fn is_connected(&mut self) -> bool {
        self.0.ping().await.is_ok()
    }
}

pub(super) async fn within<T>(
    canceller: Canceller,
    time: Duration,
    work: impl Future<Output = Result<T>>,
) -> Result<T> {
    let mut stop = StopOnDrop(Some(canceller.clone()));
    let result = canceller.within(time, format!("Stopped after {} s", time.as_secs()), work).await;
    stop.0 = None;
    result
}

/// Without this, the server would go on with a query whose answer nobody waits for.
struct StopOnDrop(Option<Canceller>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        if let Some(canceller) = self.0.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(async move { canceller.cancel().await });
        }
    }
}

impl Session {
    pub(super) fn log_mut(&mut self) -> Option<&mut SessionLog> {
        match &mut self.driver {
            Driver::Redis(connection) => connection.log.as_mut(),
            _ => self.log.as_mut(),
        }
    }

    /// Returns the statement without what is around it, or why it does not run. The log has both.
    async fn check_reading<'a>(&mut self, sql: &'a str) -> Result<&'a str> {
        let error = match only_reading(sql, self.engine) {
            Ok(sql) => match &mut self.driver {
                // This connection can send several statements at once, and the server may see more of them than
                // we do, as its settings decide where a text ends. It prepares only one.
                Driver::Mysql(connection) if sql.contains(';') => match connection.prepare(sql).await {
                    Ok(()) => return Ok(sql),
                    Err(error) => error,
                },
                Driver::Oracle(connection) if !connection.only_reads() => {
                    match connection.refuse_functions(sql).await {
                        Ok(()) => return Ok(sql),
                        Err(error) => error,
                    }
                }
                Driver::DuckDb(connection) => match connection.refuse_files(sql) {
                    Ok(()) => return Ok(sql),
                    Err(error) => error,
                },
                Driver::ClickHouse(connection) => match connection.refuse_other_places(sql).await {
                    Ok(()) => return Ok(sql),
                    Err(error) => error,
                },
                _ => return Ok(sql),
            },
            Err(reason) => DbError::query(reason),
        };
        if let Some(log) = self.log_mut() {
            log.add(sql, Instant::now(), Err(&error));
        }
        Err(error)
    }

    async fn without_writing<T>(&mut self, work: impl AsyncFnOnce(&mut Session) -> Result<T>) -> Result<T> {
        if matches!(&self.driver, Driver::Oracle(connection) if connection.only_reads()) {
            return work(self).await;
        }
        let (begin, undo) = match self.engine {
            Engine::Postgres | Engine::Cockroach | Engine::Redshift => ("BEGIN READ ONLY", "ROLLBACK"),
            Engine::DuckDb => ("BEGIN TRANSACTION READ ONLY", "ROLLBACK"),
            Engine::Mysql => ("START TRANSACTION READ ONLY", "ROLLBACK"),
            Engine::Oracle => ("SET TRANSACTION READ ONLY", "ROLLBACK"),
            // The file is only open for reading.
            Engine::Sqlite => ("BEGIN", "ROLLBACK"),
            // It has no such transactions, so what comes past the checks is at least undone.
            Engine::SqlServer => ("BEGIN TRANSACTION", "IF @@TRANCOUNT > 0 ROLLBACK"),
            // The server itself refuses everything else then.
            Engine::ClickHouse => {
                let Driver::ClickHouse(connection) = &mut self.driver else { return work(self).await };
                let only_read_before = connection.only_read().await?;
                let result = work(self).await;
                if let (Driver::ClickHouse(connection), false) = (&mut self.driver, only_read_before) {
                    connection.write_again();
                }
                return result;
            }
            // Their connections look at each command.
            Engine::Redis | Engine::DynamoDb | Engine::MongoDb => return work(self).await,
        };
        self.exec(begin).await?;
        self.in_transaction = true;
        let ready = match self.engine {
            // Otherwise the server could find the end of a text somewhere else than the check.
            Engine::Postgres => self.exec("SET LOCAL standard_conforming_strings = on").await,
            _ => Ok(()),
        };
        let result = match ready {
            Ok(()) => work(self).await,
            Err(error) => Err(error),
        };
        let undone = self.exec(undo).await;
        self.in_transaction = false;
        match undone {
            Ok(()) => result,
            // A session that cannot end its transaction is of no use any more. The first error explains why.
            Err(error) => Err(DbError { kind: ErrorKind::Connection, ..result.err().unwrap_or(error) }),
        }
    }
}

/// Functions of PostgreSQL that start with `pg_` and only tell something. The others can stop sessions, read
/// files of the server or keep a lock.
const TELLING: &[&str] = &[
    "pg_blocking_pids",
    "pg_char_to_encoding",
    "pg_client_encoding",
    "pg_collation_",
    "pg_column_",
    "pg_conf_load_time",
    "pg_conversion_is_visible",
    "pg_current_",
    "pg_database_",
    "pg_describe_object",
    "pg_encoding_",
    "pg_function_is_visible",
    "pg_get_",
    "pg_has_role",
    "pg_identify_",
    "pg_index",
    "pg_is_",
    "pg_last_",
    "pg_my_temp_schema",
    "pg_op",
    "pg_partition_",
    "pg_postmaster_start_time",
    "pg_relation_",
    "pg_size_",
    "pg_sleep",
    "pg_stat_get_",
    "pg_statistics_obj_is_visible",
    "pg_table",
    "pg_total_relation_size",
    "pg_ts_",
    "pg_type",
    "pg_wal_lsn_diff",
    "pg_xact_",
];

/// Packages of Oracle that only tell something, or compute it from what they get.
const TELLING_PACKAGES: &[&str] = &[
    "dbms_crypto",
    "dbms_lob",
    "dbms_metadata",
    "dbms_random",
    "dbms_rowid",
    "dbms_xplan",
    "utl_encode",
    "utl_i18n",
    "utl_match",
    "utl_raw",
];

/// Takes the one statement out of a text, or says why it does not run.
pub(super) fn only_reading(text: &str, engine: Engine) -> std::result::Result<&str, String> {
    let dialect = engine.dialect();
    let sql = one_statement(text, engine).map_err(|error| error.message)?;
    if engine == Engine::Redis {
        return redis_reading(sql).map(|()| sql);
    }
    let tokens: Vec<_> = tokenize(sql, dialect).into_iter().filter(|token| !token.is_trivia()).collect();
    let word =
        |index: usize| tokens.get(index).map(|token| sql[token.range()].to_ascii_uppercase()).unwrap_or_default();
    let first = (0..).map(word).find(|word| word != "(").unwrap_or_default();
    let reads = match &*first {
        "DESC" | "DESCRIBE" => matches!(engine, Engine::Mysql | Engine::DuckDb | Engine::ClickHouse),
        "SHOW" => matches!(engine, Engine::Mysql | Engine::DuckDb | Engine::ClickHouse) || engine.is_postgres_like(),
        "EXISTS" => engine == Engine::ClickHouse,
        "FROM" if engine == Engine::ClickHouse => true,
        "FROM" | "PIVOT" | "SUMMARIZE" | "UNPIVOT" => engine == Engine::DuckDb,
        // The kind alone is not enough. It passes over words that it does not know, as in `KILL (SELECT 1)`.
        "SELECT" | "TABLE" | "VALUES" | "WITH" => statement_kind(sql, dialect) == StatementKind::Query,
        _ => !engine.is_relational() && statement_kind(sql, dialect) == StatementKind::Query,
    };
    if !reads {
        return Err("Only statements that read run here".into());
    }
    if !engine.is_relational() {
        return Ok(sql);
    }
    if engine == Engine::Mysql {
        // The server runs what is in the first two. The others work with its files, which no transaction
        // prevents. They are looked for in texts too, as settings of the server decide where a text ends.
        let capitals = sql.to_ascii_uppercase();
        if let Some(found) =
            ["/*!", "/*M!", "OUTFILE", "DUMPFILE", "LOAD_FILE"].iter().find(|part| capitals.contains(**part))
        {
            return Err(more_than_reading(found));
        }
    }
    if engine == Engine::Oracle && matches!(&*word(1), "FUNCTION" | "PROCEDURE") {
        return Err(more_than_reading(&word(1)));
    }
    for (index, token) in tokens.iter().enumerate() {
        if matches!(token.kind, TokenKind::String | TokenKind::Number | TokenKind::Punct) {
            continue;
        }
        let (plain, next) = (word(index), word(index + 1));
        // In Oracle, the package says what its functions are about.
        let is_called = next == "(" || engine == Engine::Oracle && next == ".";
        let is_function = is_called && does_more(&unquote(&sql[token.range()]).to_ascii_lowercase(), engine);
        // The name of its schema is enough: it has functions that stop the whole server.
        let is_internal = engine == Engine::Cockroach && plain == "CRDB_INTERNAL" && word(index + 3) == "(";
        // Such a name can be written with numbers for its letters, as in `U&"pg\\005f"`.
        let is_hidden = engine.is_postgres_like() && sql[token.start..].to_ascii_uppercase().starts_with("U&\"");
        let is_word = match &*plain {
            // Makes a table or a file.
            "INTO" => true,
            // Takes a number that is then gone.
            "NEXTVAL" => engine == Engine::Oracle,
            "NEXT" => next == "VALUE" && word(index + 2) == "FOR",
            // Locks the rows for others.
            "FOR" => matches!(&*next, "UPDATE" | "SHARE" | "NO" | "KEY"),
            "LOCK" => next == "IN",
            // SQL Server needs no sign between two statements. These would change the session or its user, end the
            // transaction that protects the rest, or write into the log of the server. The connection itself
            // refuses those that change data.
            "BEGIN" | "COMMIT" | "DECLARE" | "RAISERROR" | "RECEIVE" | "REVERT" | "ROLLBACK" | "SAVE" | "SEND"
            | "SET" | "SETUSER" | "USE" | "TABLOCKX" | "UPDLOCK" | "XLOCK" => engine == Engine::SqlServer,
            _ => false,
        };
        if is_function || is_internal || is_hidden || is_word {
            return Err(more_than_reading(&sql[token.range()]));
        }
    }
    Ok(sql)
}

pub(super) fn more_than_reading(word: &str) -> String {
    format!("{word} can do more than read, so it does not run here")
}

/// Whether a function changes something that is no part of a transaction, or runs a text that nobody has
/// looked at.
fn does_more(name: &str, engine: Engine) -> bool {
    match engine {
        Engine::Postgres | Engine::Cockroach | Engine::Redshift => {
            let starts = |parts: &[&str]| parts.iter().any(|part| name.starts_with(part));
            let runs_text = ["connectby", "crosstab", "dblink", "query_to_", "ts_rewrite", "ts_stat", "xpath_table"];
            name.starts_with("pg_") && !starts(TELLING)
                || name == "set_config"
                || starts(&["lo_"])
                || starts(&runs_text)
        }
        Engine::Mysql => {
            let locks = ["get_lock", "release_lock", "release_all_locks"];
            let others = ["nextval", "setval", "sys_eval", "sys_exec", "sys_set"];
            locks.contains(&name) || others.contains(&name)
        }
        // Packages of the server can write files, keep locks, ask other servers and run a text.
        Engine::Oracle => {
            let is_package = ["dbms_", "utl_", "ctx_", "apex_", "owa_"].iter().any(|start| name.starts_with(start));
            is_package && !TELLING_PACKAGES.contains(&name)
                || matches!(name, "dburitype" | "ftpuritype" | "httpuritype" | "sys_eval" | "urifactory" | "xdburitype")
        }
        Engine::DuckDb => matches!(name, "nextval" | "setval" | "checkpoint" | "force_checkpoint"),
        // They read from elsewhere, and a part of the query goes there: another server could write it down.
        Engine::ClickHouse => {
            let name = name.trim_end_matches("cluster");
            let places = [
                "azureblobstorage",
                "deltalake",
                "executable",
                "file",
                "filesystem",
                "gcs",
                "hdfs",
                "hudi",
                "iceberg",
                "input",
                "jdbc",
                "mongodb",
                "mysql",
                "odbc",
                "paimon",
                "postgresql",
                "redis",
                "remote",
                "remotesecure",
                "s3",
                "sqlite",
                "url",
                "ytsaurus",
            ];
            places.contains(&name) || ["deltalake", "iceberg", "paimon"].iter().any(|place| name.starts_with(place))
        }
        _ => false,
    }
}

fn redis_reading(text: &str) -> std::result::Result<(), String> {
    let words: Vec<String> = text.split_ascii_whitespace().take(2).map(str::to_ascii_uppercase).collect();
    let name = words.first().map(String::as_str).unwrap_or_default();
    match name {
        // Nobody else gets an answer meanwhile, and there can be millions of keys.
        "KEYS" => return Err("KEYS holds up the server while it goes through all keys. Use SCAN instead".into()),
        "ACL" | "CONFIG" => return Err(format!("{name} can show passwords, so it does not run here")),
        // A script can hold up the server too, and then it cannot be stopped either.
        "EVAL_RO" | "EVALSHA_RO" | "FCALL_RO" => return Err(more_than_reading(name)),
        _ => {}
    }
    // The server is asked about those of modules when they run.
    let is_known = redis_command(words.iter().map(String::as_str)).is_some();
    match is_known && statement_kind(text, Engine::Redis.dialect()) != StatementKind::Query {
        true => Err("Only statements that read run here".into()),
        false => Ok(()),
    }
}
