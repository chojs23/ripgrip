//! Asks the relational engines how they are doing.
//!
//! These questions have to be cheap, as they are asked again and again, and most of all when a
//! server has too much to do already. So they only read what a server counts anyway. The one
//! exception is the size of a PostgreSQL database, for which it adds up its files.

use std::collections::HashMap;

use super::{Driver, Outcome, Session};
use crate::{
    DbError, Engine, ErrorKind, Result, ResultSet, Value, Window,
    edit::quote,
    status::{ListedSession, Measure, ServerStatus, StatusList, Stop, fact, share},
};

/// How many statements a list has at most. They start with those that take the most time.
const MAX_STATEMENTS: usize = 100;

const STOPS: &[Stop] = &[Stop::Query, Stop::Session];

const POSTGRES_FACTS: &str = "\
SELECT current_setting('server_version'),
       extract(epoch FROM now() - pg_postmaster_start_time())::bigint,
       CASE WHEN pg_is_in_recovery() THEN 'Replica' ELSE 'Primary' END,
       pg_database_size(current_database()),
       (SELECT count(*) FROM pg_stat_activity WHERE datname IS NOT NULL),
       current_setting('max_connections')::bigint,
       (SELECT count(*) FROM pg_stat_activity WHERE state = 'active' AND pid <> pg_backend_pid()),
       (SELECT count(*) FROM pg_stat_activity WHERE wait_event_type = 'Lock'),
       xact_commit + xact_rollback, blks_hit, blks_read, deadlocks
FROM pg_stat_database WHERE datname = current_database()";

/// `seconds` is how long a session has been in its state. What works or holds locks comes first.
const POSTGRES_SESSIONS: &str = "\
SELECT pid, usename AS \"user\", datname AS \"database\", state,
       round(extract(epoch FROM clock_timestamp()
             - CASE WHEN state = 'active' THEN query_start ELSE state_change END)::numeric, 1) AS seconds,
       query, wait_event_type || ': ' || wait_event AS \"waiting for\",
       application_name AS application, host(client_addr) || ':' || client_port AS client
FROM pg_stat_activity WHERE datname IS NOT NULL AND pid <> pg_backend_pid()
ORDER BY state = 'active' DESC NULLS LAST, state LIKE 'idle in%' DESC NULLS LAST, seconds DESC NULLS LAST";

const MYSQL_SESSIONS: &str = "\
SELECT ID AS id, USER AS `user`, DB AS `database`, COMMAND AS command, TIME AS seconds, INFO AS query,
       STATE AS state, HOST AS client
FROM information_schema.PROCESSLIST WHERE ID <> CONNECTION_ID()
ORDER BY COMMAND IN ('Sleep', 'Daemon'), TIME DESC";

const SQLITE_FACTS: &str = "\
SELECT sqlite_version(), page_count * page_size, freelist_count * page_size, journal_mode, encoding,
       (SELECT count(*) FROM sqlite_master WHERE type = 'table')
FROM pragma_page_count, pragma_page_size, pragma_freelist_count, pragma_journal_mode, pragma_encoding";

impl Session {
    pub async fn status(&mut self) -> Result<ServerStatus> {
        match &mut self.driver {
            Driver::Redis(connection) => return connection.status().await,
            Driver::DynamoDb(connection) => return connection.status().await,
            _ => {}
        }
        match self.engine {
            Engine::Postgres => self.postgres_status().await,
            Engine::Mysql => self.mysql_status().await,
            Engine::Sqlite => self.sqlite_status().await,
            Engine::Redis | Engine::DynamoDb => {
                Err(DbError::query(format!("{} does not tell how it is doing", self.engine.label())))
            }
        }
    }

    /// Stops sessions from the list, or only what they run. An error means that nothing was stopped.
    pub async fn stop(&mut self, sessions: &[ListedSession], stop: Stop) -> Result<Outcome> {
        if self.read_only {
            return Err(DbError::query("This data source is read-only, so its sessions cannot be stopped"));
        }
        // Time has passed since the user saw the list. This connection can even be a new one, which
        // leads to another server of a cluster.
        let now = self.sessions().await?;
        let mut outcome = Outcome::default();
        for session in sessions {
            let problem = match now.iter().find(|other| other.is_same(session)) {
                None => "The session has already ended".into(),
                Some(other) if stop == Stop::Query && (!other.is_running || other.query != session.query) => {
                    "The query has already ended".into()
                }
                Some(_) => match self.stop_one(session, stop).await {
                    Ok(true) => {
                        outcome.count += 1;
                        continue;
                    }
                    Ok(false) => "The session has already ended".into(),
                    Err(error) if error.kind == ErrorKind::Connection => return Err(error),
                    Err(error) => error.message,
                },
            };
            outcome.warning.get_or_insert(problem);
        }
        match outcome {
            Outcome { count: 0, warning: Some(problem) } => Err(DbError::query(problem)),
            outcome => Ok(outcome),
        }
    }

    async fn sessions(&mut self) -> Result<Vec<ListedSession>> {
        let list = match &mut self.driver {
            Driver::Redis(connection) => connection.clients().await?,
            Driver::Postgres(_) => self.table(POSTGRES_SESSIONS).await?,
            Driver::Mysql(_) => self.table(MYSQL_SESSIONS).await?,
            Driver::Sqlite(_) | Driver::Joined(_) | Driver::DynamoDb(_) => ResultSet::default(),
        };
        let session = |row: &Vec<Value>| ListedSession::read(self.engine, &list.columns, |column| &row[column]);
        Ok(list.rows.iter().filter_map(session).collect())
    }

    /// Returns `false` if there is no such session any more.
    async fn stop_one(&mut self, session: &ListedSession, stop: Stop) -> Result<bool> {
        let command = session.command(stop);
        match &mut self.driver {
            Driver::Redis(connection) => connection.kill(&command).await,
            Driver::Mysql(connection) => connection.kill(&command).await,
            _ => Ok(self.first_row(&command).await?.text(0).starts_with('t')),
        }
    }

    async fn first_row(&mut self, sql: &str) -> Result<Row> {
        Ok(Row(self.rows(sql).await?.into_iter().next().unwrap_or_default()))
    }

    async fn table(&mut self, sql: &str) -> Result<ResultSet> {
        let (results, _) = self.query(sql, Window::ALL).await?;
        Ok(results.into_iter().next().unwrap_or_default())
    }

    async fn postgres_status(&mut self) -> Result<ServerStatus> {
        let row = self.first_row(POSTGRES_FACTS).await?;
        let mut facts = vec![
            fact("Version", Measure::Text(row.text(0))),
            fact("Running for", Measure::Seconds(row.number(1))),
            fact("Role", Measure::Text(row.text(2))),
            fact("Database Size", Measure::Bytes(row.number(3))),
            fact("Connections", Measure::CountOf(row.number(4), row.number(5))),
            fact("Active Sessions", Measure::Count(row.number(6))),
            fact("Waiting for Locks", Measure::Count(row.number(7))),
            fact("Transactions per Second", Measure::Total(row.number(8))),
        ];
        facts.extend(share(row.number(9), row.number(10)).map(|hits| fact("Cache Hits", hits)));
        facts.push(fact("Deadlocks", Measure::Count(row.number(11))));
        let sessions = StatusList { name: "Sessions", rows: self.table(POSTGRES_SESSIONS).await, stops: STOPS };
        let statements = StatusList { name: "Top Statements", rows: self.postgres_statements().await, stops: &[] };
        Ok(ServerStatus { facts, lists: vec![sessions, statements] })
    }

    /// An extension counts these. It can be in any schema, and its columns have other names since
    /// version 1.8.
    async fn postgres_statements(&mut self) -> Result<ResultSet> {
        let found = self
            .rows(
                "SELECT n.nspname, (SELECT count(*) FROM pg_attribute WHERE attname = 'total_exec_time'
                         AND attrelid = to_regclass(quote_ident(n.nspname) || '.pg_stat_statements'))
                 FROM pg_extension e JOIN pg_namespace n ON n.oid = e.extnamespace
                 WHERE e.extname = 'pg_stat_statements'",
            )
            .await?;
        let Some(row) = found.into_iter().next().map(Row) else {
            return Err(DbError::query(
                "PostgreSQL only counts statements with the extension pg_stat_statements, which this database does \
                 not have.",
            ));
        };
        let view = format!("{}.pg_stat_statements", quote(Engine::Postgres, &row.text(0)));
        let time = if row.number(1) > 0 { "total_exec_time" } else { "total_time" };
        self.table(&format!(
            "SELECT calls, round(({time} / nullif(calls, 0))::numeric, 2) AS \"mean ms\",
                    round({time}::numeric) AS \"total ms\", query, rows
             FROM {view} WHERE dbid = (SELECT oid FROM pg_database WHERE datname = current_database())
             ORDER BY {time} DESC LIMIT {MAX_STATEMENTS}"
        ))
        .await
    }

    async fn mysql_status(&mut self) -> Result<ServerStatus> {
        let settings = "SELECT version(), @@global.read_only, @@max_connections, @@innodb_buffer_pool_size, \
                        @@performance_schema, @@innodb_read_only";
        let settings = self.first_row(settings).await?;
        let counts = self
            .rows(
                "SHOW GLOBAL STATUS WHERE Variable_name IN ('Uptime', 'Threads_connected', 'Questions', \
                 'Slow_queries', 'Innodb_row_lock_current_waits', 'Innodb_buffer_pool_reads', \
                 'Innodb_buffer_pool_read_requests')",
            )
            .await?;
        let counts: HashMap<String, u64> =
            counts.into_iter().map(Row).map(|row| (row.text(0).to_lowercase(), row.number(1))).collect();
        let count = |name: &str| counts.get(name).copied().unwrap_or_default();
        let (reads, wanted) = (count("innodb_buffer_pool_reads"), count("innodb_buffer_pool_read_requests"));
        // Newer versions of MariaDB have more than two answers here. A replica of Aurora is only
        // known by the second one.
        let is_open = matches!(settings.text(1).as_str(), "0" | "OFF") && settings.number(5) == 0;
        let mode = if is_open { "Read and write" } else { "Read-only" };
        // The server also has a number for this, but adds threads of its own.
        let sessions = self.table(MYSQL_SESSIONS).await?;
        let is_active = |row: &&Vec<Value>| !matches!(row[3].display().as_deref(), Some("Sleep" | "Daemon"));
        let active = sessions.rows.iter().filter(is_active).count();
        let sessions = StatusList { name: "Sessions", rows: Ok(sessions), stops: STOPS };
        let mut facts = vec![
            fact("Version", Measure::Text(settings.text(0))),
            fact("Running for", Measure::Seconds(count("uptime"))),
            fact("Mode", Measure::Text(mode.into())),
            fact("Connections", Measure::CountOf(count("threads_connected"), settings.number(2))),
            fact("Active Sessions", Measure::Count(active as u64)),
            fact("Waiting for Locks", Measure::Count(count("innodb_row_lock_current_waits"))),
            fact("Queries per Second", Measure::Total(count("questions"))),
            fact("Slow Queries", Measure::Count(count("slow_queries"))),
            fact("Buffer Pool", Measure::Bytes(settings.number(3))),
        ];
        facts.extend(share(wanted.saturating_sub(reads), reads).map(|hits| fact("Buffer Pool Hits", hits)));

        // When its table is full, the server counts all further statements in one row without text.
        let statements = format!(
            "SELECT COUNT_STAR AS calls, ROUND(AVG_TIMER_WAIT / 1e9, 2) AS `mean ms`,
                    ROUND(SUM_TIMER_WAIT / 1e9) AS `total ms`, DIGEST_TEXT AS query,
                    SUM_ROWS_EXAMINED AS `rows read`, SUM_ROWS_SENT AS `rows sent`, SCHEMA_NAME AS `database`
             FROM performance_schema.events_statements_summary_by_digest
             WHERE DIGEST_TEXT IS NOT NULL
             ORDER BY SUM_TIMER_WAIT DESC LIMIT {MAX_STATEMENTS}"
        );
        let rows = match settings.number(4) {
            0 => Err(DbError::query("This server does not count its statements, as performance_schema is off.")),
            _ => self.table(&statements).await,
        };
        Ok(ServerStatus { facts, lists: vec![sessions, StatusList { name: "Top Statements", rows, stops: &[] }] })
    }

    /// There is no server, so this is about the file.
    async fn sqlite_status(&mut self) -> Result<ServerStatus> {
        let row = self.first_row(SQLITE_FACTS).await?;
        let facts = vec![
            fact("SQLite Version", Measure::Text(row.text(0))),
            fact("Database Size", Measure::Bytes(row.number(1))),
            fact("Unused Space", Measure::Bytes(row.number(2))),
            fact("Tables", Measure::Count(row.number(5))),
            fact("Journal Mode", Measure::Text(row.text(3))),
            fact("Encoding", Measure::Text(row.text(4))),
        ];
        Ok(ServerStatus { facts, lists: Vec::new() })
    }
}

struct Row(Vec<Value>);

impl Row {
    fn text(&self, column: usize) -> String {
        self.0.get(column).and_then(Value::display).unwrap_or_default()
    }

    fn number(&self, column: usize) -> u64 {
        self.text(column).parse().unwrap_or_default()
    }
}
