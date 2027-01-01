//! Asks the relational engines how they are doing.
//!
//! These questions have to be cheap, as they are asked again and again, and most of all when a
//! server has too much to do already. So they only read what a server counts anyway. The one
//! exception is the size of a PostgreSQL database, for which it adds up its files.

use std::collections::HashMap;

use super::{Driver, Outcome, Session, locks::waiting, oracle};
use crate::{
    DbError, Engine, ErrorKind, Finish, Result, ResultSet, Value, Window,
    edit::quote,
    script::Ignore,
    status::{Fact, LOCKS, ListedSession, Measure, ServerStatus, StatusList, Stop, fact, share},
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

/// Those of the whole cluster. While nothing runs, only a transaction can hold others up.
const COCKROACH_SESSIONS: &str = "\
SELECT session_id AS id, user_name AS \"user\",
       CASE WHEN active_queries <> '' THEN 'active' WHEN kv_txn IS NOT NULL THEN 'idle in transaction'
            ELSE 'idle' END AS state,
       CASE WHEN active_queries <> ''
            THEN round(extract(epoch FROM clock_timestamp() - active_query_start::timestamptz)::numeric, 1) END
           AS seconds,
       CASE WHEN active_queries <> '' THEN active_queries ELSE last_active_query END AS query,
       application_name AS application, client_address AS client, node_id AS node
FROM crdb_internal.cluster_sessions
WHERE session_id <> current_setting('session_id') AND session_end IS NULL
ORDER BY active_queries <> '' DESC, kv_txn IS NOT NULL DESC, active_query_start, session_start";

/// Of the node that this session is connected to. Not every user may see them.
const COCKROACH_COUNTERS: &str = "\
SELECT name, value::bigint FROM crdb_internal.node_metrics
WHERE name IN ('sys.uptime', 'sql.query.count', 'capacity', 'capacity.used', 'sql.failure.count')
UNION ALL
SELECT 'live nodes', count(*) FROM crdb_internal.gossip_nodes WHERE is_live
UNION ALL
SELECT 'nodes', count(*) FROM crdb_internal.gossip_nodes";

/// Without the session that asks, which has to be put in: `pg_backend_pid` is a function of the leader node,
/// and these tables are on all of them.
const REDSHIFT_SESSIONS: &str = "\
SELECT s.process AS pid, trim(s.user_name) AS \"user\", trim(s.db_name) AS \"database\",
       CASE WHEN r.pid IS NULL THEN 'idle' ELSE 'active' END AS state,
       datediff(second, r.starttime, getdate()) AS seconds, trim(r.query) AS query, s.starttime AS since
FROM stv_sessions s LEFT JOIN stv_recents r ON r.pid = s.process AND trim(r.status) = 'Running'
WHERE s.process <> {own}
ORDER BY 4, 5 DESC, 7";

/// The same for Redshift Serverless, which does not have those tables.
const REDSHIFT_SERVERLESS_SESSIONS: &str = "\
SELECT s.session_id AS pid, trim(s.user_id) AS \"user id\", trim(s.database_name) AS \"database\",
       CASE WHEN q.session_id IS NULL THEN 'idle' ELSE 'active' END AS state,
       datediff(second, q.start_time, getdate()) AS seconds, trim(q.query_text) AS query, s.start_time AS since
FROM sys_session_history s
LEFT JOIN sys_query_history q
    ON q.session_id = s.session_id AND trim(q.status) IN ('planning', 'queued', 'running', 'returning')
WHERE trim(s.status) = 'active' AND s.session_id <> {own}
ORDER BY 4, 5 DESC, 7";

const MYSQL_SESSIONS: &str = "\
SELECT ID AS id, USER AS `user`, DB AS `database`, COMMAND AS command, TIME AS seconds, INFO AS query,
       STATE AS state, HOST AS client
FROM information_schema.PROCESSLIST WHERE ID <> CONNECTION_ID()
ORDER BY COMMAND IN ('Sleep', 'Daemon'), TIME DESC";

const MSSQL_FACTS: &str = "\
SELECT CAST(SERVERPROPERTY('ProductVersion') AS nvarchar(100)), CAST(SERVERPROPERTY('Edition') AS nvarchar(200)),
       (SELECT SUM(CAST(size AS bigint)) * 8192 FROM sys.database_files),
       (SELECT COUNT(*) FROM sys.dm_exec_sessions WHERE is_user_process = 1), @@MAX_CONNECTIONS";

/// Only for those with the right to see the state of the server.
const MSSQL_COUNTERS: &str = "\
SELECT RTRIM(counter_name), cntr_value FROM sys.dm_os_performance_counters
WHERE counter_name IN ('Batch Requests/sec', 'Total Server Memory (KB)', 'Processes blocked',
                       'Buffer cache hit ratio', 'Buffer cache hit ratio base')
   OR counter_name = 'Number of Deadlocks/sec' AND instance_name = '_Total'
UNION ALL
SELECT 'uptime', DATEDIFF(second, sqlserver_start_time, SYSDATETIME()) FROM sys.dm_os_sys_info
UNION ALL
SELECT 'active', COUNT(*) FROM sys.dm_exec_requests r JOIN sys.dm_exec_sessions s ON s.session_id = r.session_id
WHERE s.is_user_process = 1 AND r.session_id <> @@SPID";

const MSSQL_SESSIONS: &str = "\
SELECT s.session_id AS id, s.login_name AS [user], DB_NAME(s.database_id) AS [database],
       COALESCE(r.status, s.status) AS state,
       -- While a session begins, any of these can be in the year 1900, and so many seconds are an error.
       DATEDIFF(second, COALESCE((SELECT MAX(time) FROM (VALUES (r.start_time), (s.last_request_end_time),
                                                                (s.login_time)) times (time)
                                  WHERE time > '20000101'), GETDATE()), GETDATE()) AS seconds,
       COALESCE(SUBSTRING(t.text, r.statement_start_offset / 2 + 1,
           CASE WHEN r.statement_end_offset = -1 THEN 2147483647
                ELSE (r.statement_end_offset - r.statement_start_offset) / 2 + 1 END), t.text) AS query,
       CASE WHEN r.blocking_session_id > 0 THEN 'session ' + CAST(r.blocking_session_id AS varchar(10))
            ELSE r.wait_type END AS [waiting for],
       s.open_transaction_count AS transactions, s.program_name AS application,
       s.host_name + COALESCE(' ' + c.client_net_address + ':' + CAST(c.client_tcp_port AS varchar(10)), '') AS client
FROM sys.dm_exec_sessions s
LEFT JOIN sys.dm_exec_requests r ON r.session_id = s.session_id
LEFT JOIN sys.dm_exec_connections c ON c.session_id = s.session_id AND c.parent_connection_id IS NULL
OUTER APPLY sys.dm_exec_sql_text(COALESCE(r.sql_handle, c.most_recent_sql_handle)) t
WHERE s.is_user_process = 1 AND s.session_id <> @@SPID
ORDER BY CASE WHEN r.session_id IS NULL THEN 1 ELSE 0 END, s.open_transaction_count DESC, seconds DESC";

const DUCKDB_FACTS: &str = "\
SELECT ltrim(version(), 'v'), size.total_blocks * size.block_size, size.free_blocks * size.block_size,
       (SELECT count(*) FROM duckdb_tables() WHERE database_name = current_database()),
       (SELECT sum(memory_usage_bytes)::BIGINT FROM duckdb_memory()),
       current_setting('memory_limit'), current_setting('threads')
FROM pragma_database_size() size WHERE size.database_name = current_database()";

const SQLITE_FACTS: &str = "\
SELECT sqlite_version(), page_count * page_size, freelist_count * page_size, journal_mode, encoding,
       (SELECT count(*) FROM sqlite_master WHERE type = 'table')
FROM pragma_page_count, pragma_page_size, pragma_freelist_count, pragma_journal_mode, pragma_encoding";

impl Session {
    /// The name and the version of the server, such as `MariaDB 11.4.2`. For DynamoDB, the region.
    pub async fn server(&mut self) -> Result<String> {
        let version = match &mut self.driver {
            Driver::Redis(connection) => connection.version().await?,
            Driver::MongoDb(connection) => connection.version().await?,
            Driver::DynamoDb(connection) => return Ok(format!("DynamoDB {}", connection.place().await)),
            // The other way, it tells which version of PostgreSQL it is like.
            Driver::Postgres(_) if self.engine == Engine::Cockroach => self.cockroach_version().await?,
            Driver::Postgres(_) if self.engine == Engine::Redshift => self.redshift_version().await?,
            Driver::Postgres(_) => self.first_row("SHOW server_version").await?.text(0),
            Driver::Mysql(_) => self.first_row("SELECT version()").await?.text(0),
            Driver::Files(_) => return Ok("SQL files".into()),
            Driver::Sqlite(_) | Driver::Joined(_) => self.first_row("SELECT sqlite_version()").await?.text(0),
            Driver::DuckDb(_) => self.first_row("SELECT ltrim(version(), 'v')").await?.text(0),
            Driver::ClickHouse(_) => self.first_row("SELECT version()").await?.text(0),
            Driver::Oracle(connection) => connection.full_version(),
            Driver::SqlServer(_) => {
                self.first_row("SELECT CAST(SERVERPROPERTY('ProductVersion') AS nvarchar(100))").await?.text(0)
            }
        };
        let name = match self.engine {
            Engine::Mysql if version.contains("MariaDB") => "MariaDB",
            Engine::Mysql => "MySQL",
            engine => engine.label(),
        };
        // What follows is how it was built, such as `16.4 (Debian 16.4-1.pgdg120+1)`.
        let version = version.split([' ', '-']).next().unwrap_or_default();
        Ok(format!("{name} {version}").trim_end().to_owned())
    }

    pub async fn status(&mut self) -> Result<ServerStatus> {
        match &mut self.driver {
            Driver::Redis(connection) => return connection.status().await,
            Driver::DynamoDb(connection) => return connection.status().await,
            Driver::MongoDb(connection) => return connection.status().await,
            _ => {}
        }
        match self.engine {
            Engine::Postgres => self.postgres_status().await,
            Engine::Cockroach => self.cockroach_status().await,
            Engine::Redshift => self.redshift_status().await,
            Engine::Mysql => self.mysql_status().await,
            Engine::Sqlite => self.sqlite_status().await,
            Engine::DuckDb => self.duckdb_status().await,
            Engine::ClickHouse => self.clickhouse_status().await,
            Engine::SqlServer => self.mssql_status().await,
            Engine::Oracle => self.oracle_status().await,
            Engine::Redis | Engine::DynamoDb | Engine::MongoDb => {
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
            Driver::MongoDb(connection) => connection.operations().await?,
            Driver::Postgres(_) if self.engine == Engine::Cockroach => self.table(COCKROACH_SESSIONS).await?,
            Driver::Postgres(_) if self.engine == Engine::Redshift => self.redshift_sessions().await?,
            Driver::Postgres(_) => self.table(POSTGRES_SESSIONS).await?,
            Driver::Mysql(_) => self.table(MYSQL_SESSIONS).await?,
            Driver::SqlServer(_) => self.table(MSSQL_SESSIONS).await?,
            Driver::ClickHouse(_) => self.clickhouse_sessions().await?,
            Driver::Oracle(_) => self.table(oracle::SESSIONS).await?,
            Driver::Sqlite(_) | Driver::DuckDb(_) | Driver::Joined(_) | Driver::DynamoDb(_) | Driver::Files(_) => {
                ResultSet::default()
            }
        };
        let session = |row: &Vec<Value>| ListedSession::read(self.engine, &list.columns, |column| &row[column]);
        Ok(list.rows.iter().filter_map(session).collect())
    }

    /// Returns `false` if there is no such session any more.
    async fn stop_one(&mut self, session: &ListedSession, stop: Stop) -> Result<bool> {
        let command = session.command(stop);
        match &mut self.driver {
            Driver::Redis(connection) => connection.kill(&command, session.server.as_deref()).await,
            Driver::MongoDb(connection) => connection.stop(&session.id).await,
            Driver::Mysql(connection) => connection.kill(&command).await,
            Driver::SqlServer(connection) => connection.kill(&command).await,
            Driver::ClickHouse(_) => self.clickhouse_stop(&command).await,
            Driver::Oracle(_) => self.oracle_stop(&command).await,
            Driver::Postgres(_) if self.engine == Engine::Cockroach => {
                let finish = self.fetch(&command, Window::ALL, &mut Ignore, false).await?;
                Ok(matches!(finish, Finish::Affected(count) if count > 0))
            }
            // The documentation knows no answer to it, only errors.
            Driver::Postgres(_) if self.engine == Engine::Redshift => self.first_row(&command).await.map(|_| true),
            _ => Ok(self.first_row(&command).await?.text(0).starts_with('t')),
        }
    }

    pub(super) async fn first_row(&mut self, sql: &str) -> Result<Row> {
        Ok(Row(self.rows(sql).await?.into_iter().next().unwrap_or_default()))
    }

    pub(super) async fn table(&mut self, sql: &str) -> Result<ResultSet> {
        let (results, _) = self.query(sql, Window::ALL).await?;
        Ok(results.into_iter().next().unwrap_or_default())
    }

    pub(super) async fn lock_list(&mut self, sessions: &Result<ResultSet>, stops: &'static [Stop]) -> StatusList {
        let rows = match sessions {
            Ok(sessions) => self.locks(sessions).await,
            Err(error) => Err(error.clone()),
        };
        StatusList { name: LOCKS, rows, stops }
    }

    async fn postgres_status(&mut self) -> Result<ServerStatus> {
        let row = self.first_row(POSTGRES_FACTS).await?;
        let sessions = self.table(POSTGRES_SESSIONS).await;
        let locks = self.lock_list(&sessions, STOPS).await;
        // What others wait for needs a right, but not who is in the queue.
        let waits = locks.rows.as_ref().map_or(row.number(7), waiting);
        let mut facts = vec![
            fact("Version", Measure::Text(row.text(0))),
            fact("Running for", Measure::Seconds(row.number(1))),
            fact("Role", Measure::Text(row.text(2))),
            fact("Database Size", Measure::Bytes(row.number(3))),
            fact("Connections", Measure::CountOf(row.number(4), row.number(5))),
            fact("Active Sessions", Measure::Count(row.number(6))),
            fact("Waiting for Locks", Measure::Count(waits)),
            fact("Transactions per Second", Measure::Total(row.number(8))),
        ];
        facts.extend(share(row.number(9), row.number(10)).map(|hits| fact("Cache Hits", hits)));
        facts.push(fact("Deadlocks", Measure::Count(row.number(11))));
        let sessions = StatusList { name: "Sessions", rows: sessions, stops: STOPS };
        let statements = StatusList { name: "Top Statements", rows: self.postgres_statements().await, stops: &[] };
        Ok(ServerStatus { facts, lists: vec![sessions, locks, statements] })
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

    /// Such as `v25.4.24`, out of `CockroachDB CCL v25.4.24 (aarch64-unknown-linux-gnu, …)`.
    async fn cockroach_version(&mut self) -> Result<String> {
        let version = self.first_row("SELECT version()").await?.text(0);
        let version = version.split(' ').find(|word| word.starts_with('v') && word.contains('.'));
        Ok(version.unwrap_or_default().trim_start_matches('v').to_owned())
    }

    async fn cockroach_status(&mut self) -> Result<ServerStatus> {
        let mut facts = vec![fact("Version", Measure::Text(self.cockroach_version().await?))];
        let sessions = self.table(COCKROACH_SESSIONS).await;
        if let Ok(sessions) = &sessions {
            let is_active = |row: &&Vec<Value>| row[2].display().as_deref() == Some("active");
            let active = sessions.rows.iter().filter(is_active).count();
            facts.push(fact("Connections", Measure::Count(sessions.rows.len() as u64 + 1)));
            facts.push(fact("Active Sessions", Measure::Count(active as u64)));
        }
        if let Ok(counters) = self.rows(COCKROACH_COUNTERS).await {
            let counters: HashMap<String, u64> =
                counters.into_iter().map(Row).map(|row| (row.text(0), row.number(1))).collect();
            let count = |name: &str| counters.get(name).copied().unwrap_or_default();
            facts.insert(1, fact("Running for", Measure::Seconds(count("sys.uptime"))));
            facts.insert(2, fact("Live Nodes", Measure::CountOf(count("live nodes"), count("nodes"))));
            facts.extend([
                fact("Queries per Second", Measure::Total(count("sql.query.count"))),
                fact("Failed Statements", Measure::Count(count("sql.failure.count"))),
                fact("Storage", Measure::BytesOf(count("capacity.used"), count("capacity"))),
            ]);
        }
        let locks = self.lock_list(&sessions, STOPS).await;
        facts.extend(waiting_fact(&locks));
        let sessions = StatusList { name: "Sessions", rows: sessions, stops: STOPS };
        let statements = StatusList { name: "Top Statements", rows: self.cockroach_statements().await, stops: &[] };
        Ok(ServerStatus { facts, lists: vec![sessions, locks, statements] })
    }

    /// The server keeps the numbers of each hour for days. To read them all would be too much work for a
    /// list that comes again and again, so these are only those of the last one or two hours.
    async fn cockroach_statements(&mut self) -> Result<ResultSet> {
        self.table(&format!(
            "SELECT sum(calls)::int AS calls, round((sum(seconds) / sum(calls) * 1000)::numeric, 2) AS \"mean ms\",
                    round((sum(seconds) * 1000)::numeric) AS \"total ms\", query,
                    round(sum(read)::numeric) AS \"rows read\", database
             FROM (SELECT (statistics->'statistics'->>'cnt')::float AS calls,
                          (statistics->'statistics'->>'cnt')::float
                              * (statistics->'statistics'->'svcLat'->>'mean')::float AS seconds,
                          (statistics->'statistics'->>'cnt')::float
                              * (statistics->'statistics'->'rowsRead'->>'mean')::float AS read,
                          metadata->>'query' AS query, metadata->>'db' AS database
                   FROM crdb_internal.statement_statistics
                   WHERE aggregated_ts > now() - INTERVAL '2 hours' AND app_name NOT LIKE '$ internal%') statements
             GROUP BY query, database ORDER BY sum(seconds) DESC LIMIT {MAX_STATEMENTS}"
        ))
        .await
    }

    /// Such as `1.0.12103`, out of `PostgreSQL 8.0.2 on i686-pc-linux-gnu, …, Redshift 1.0.12103`.
    async fn redshift_version(&mut self) -> Result<String> {
        let version = self.first_row("SELECT version()").await?.text(0);
        let own = version.split_once("Redshift ").map(|(_, own)| own.split([' ', ',']).next().unwrap_or_default());
        Ok(own.unwrap_or(&version).to_owned())
    }

    async fn redshift_status(&mut self) -> Result<ServerStatus> {
        let mut facts = vec![fact("Version", Measure::Text(self.redshift_version().await?))];
        let sessions = self.redshift_sessions().await;
        if let Ok(sessions) = &sessions {
            let is_active = |row: &&Vec<Value>| row[3].display().as_deref() == Some("active");
            let active = sessions.rows.iter().filter(is_active).count();
            facts.push(fact("Connections", Measure::Count(sessions.rows.len() as u64 + 1)));
            facts.push(fact("Active Sessions", Measure::Count(active as u64)));
        }
        // Only for superusers, and not there at all in Redshift Serverless.
        let storage =
            "SELECT sum(used)::bigint * 1048576, sum(capacity)::bigint * 1048576 FROM stv_node_storage_capacity";
        if let Some(storage) = self.rows(storage).await.ok().and_then(|rows| rows.into_iter().next()).map(Row) {
            facts.push(fact("Storage", Measure::BytesOf(storage.number(0), storage.number(1))));
        }
        let locks = self.lock_list(&sessions, STOPS).await;
        facts.extend(waiting_fact(&locks));
        let sessions = StatusList { name: "Sessions", rows: sessions, stops: STOPS };
        let statements = StatusList { name: "Top Statements", rows: self.redshift_statements().await, stops: &[] };
        Ok(ServerStatus { facts, lists: vec![sessions, locks, statements] })
    }

    async fn redshift_sessions(&mut self) -> Result<ResultSet> {
        let own = self.first_row("SELECT pg_backend_pid()").await?.number(0).to_string();
        match self.table(&REDSHIFT_SESSIONS.replace("{own}", &own)).await {
            Err(error) if error.kind == ErrorKind::Query => {
                self.table(&REDSHIFT_SERVERLESS_SESSIONS.replace("{own}", &own)).await
            }
            sessions => sessions,
        }
    }

    /// The server keeps every single run for days, so these are only the last two hours.
    async fn redshift_statements(&mut self) -> Result<ResultSet> {
        self.table(&format!(
            "SELECT count(*) AS calls, (sum(elapsed_time) / 1000.0 / count(*))::numeric(18, 2) AS \"mean ms\",
                    (sum(elapsed_time) / 1000.0)::bigint AS \"total ms\", max(trim(query_text)) AS query,
                    sum(returned_rows) AS rows, max(trim(database_name)) AS \"database\"
             FROM sys_query_history WHERE start_time > dateadd(hour, -2, getdate())
             GROUP BY generic_query_hash ORDER BY 3 DESC LIMIT {MAX_STATEMENTS}"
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
        let waits = count("innodb_row_lock_current_waits");
        let locks = self.mysql_locks(&sessions, waits, &settings.text(0), settings.number(4) > 0).await;
        // The server only counts those that wait for rows, and not those that wait for a whole table.
        let waits = locks.as_ref().map_or(waits, |locks| waiting(locks).max(waits));
        let locks = StatusList { name: LOCKS, rows: locks, stops: STOPS };
        let sessions = StatusList { name: "Sessions", rows: Ok(sessions), stops: STOPS };
        let mut facts = vec![
            fact("Version", Measure::Text(settings.text(0))),
            fact("Running for", Measure::Seconds(count("uptime"))),
            fact("Mode", Measure::Text(mode.into())),
            fact("Connections", Measure::CountOf(count("threads_connected"), settings.number(2))),
            fact("Active Sessions", Measure::Count(active as u64)),
            fact("Waiting for Locks", Measure::Count(waits)),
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
        let statements = StatusList { name: "Top Statements", rows, stops: &[] };
        Ok(ServerStatus { facts, lists: vec![sessions, locks, statements] })
    }

    async fn mssql_status(&mut self) -> Result<ServerStatus> {
        let row = self.first_row(MSSQL_FACTS).await?;
        let mut facts = vec![
            fact("Version", Measure::Text(row.text(0))),
            fact("Edition", Measure::Text(row.text(1))),
            fact("Database Size", Measure::Bytes(row.number(2))),
            fact("Connections", Measure::CountOf(row.number(3), row.number(4))),
        ];
        let sessions = self.table(MSSQL_SESSIONS).await;
        let locks = self.lock_list(&sessions, &[Stop::Session]).await;
        if let Ok(counters) = self.rows(MSSQL_COUNTERS).await {
            let counters: HashMap<String, u64> =
                counters.into_iter().map(Row).map(|row| (row.text(0), row.number(1))).collect();
            let count = |name: &str| counters.get(name).copied().unwrap_or_default();
            // The counter comes some time after the list.
            let waits = locks.rows.as_ref().map_or(count("Processes blocked"), waiting);
            facts.insert(2, fact("Running for", Measure::Seconds(count("uptime"))));
            let (hits, all) = (count("Buffer cache hit ratio"), count("Buffer cache hit ratio base"));
            facts.extend([
                fact("Active Sessions", Measure::Count(count("active"))),
                fact("Waiting for Locks", Measure::Count(waits)),
                fact("Queries per Second", Measure::Total(count("Batch Requests/sec"))),
                fact("Memory", Measure::Bytes(count("Total Server Memory (KB)") * 1024)),
            ]);
            facts.extend(share(hits, all.saturating_sub(hits)).map(|hits| fact("Cache Hits", hits)));
            facts.push(fact("Deadlocks", Measure::Count(count("Number of Deadlocks/sec"))));
        }
        let sessions = StatusList { name: "Sessions", rows: sessions, stops: &[Stop::Session] };
        // The server forgets a statement when it needs the memory of its plan.
        let statements = format!(
            "SELECT TOP {MAX_STATEMENTS} s.execution_count AS calls,
                    CAST(s.total_elapsed_time / 1000. / s.execution_count AS decimal(18, 2)) AS [mean ms],
                    s.total_elapsed_time / 1000 AS [total ms],
                    SUBSTRING(t.text, s.statement_start_offset / 2 + 1,
                        CASE WHEN s.statement_end_offset = -1 THEN 2147483647
                             ELSE (s.statement_end_offset - s.statement_start_offset) / 2 + 1 END) AS query,
                    s.total_rows AS rows, s.total_logical_reads AS [pages read], DB_NAME(t.dbid) AS [database]
             FROM sys.dm_exec_query_stats s CROSS APPLY sys.dm_exec_sql_text(s.sql_handle) t
             ORDER BY s.total_elapsed_time DESC"
        );
        let statements = StatusList { name: "Top Statements", rows: self.table(&statements).await, stops: &[] };
        Ok(ServerStatus { facts, lists: vec![sessions, locks, statements] })
    }

    /// There is no server, so this is about the file.
    async fn duckdb_status(&mut self) -> Result<ServerStatus> {
        let row = self.first_row(DUCKDB_FACTS).await?;
        let facts = vec![
            fact("DuckDB Version", Measure::Text(row.text(0))),
            fact("Database Size", Measure::Bytes(row.number(1))),
            fact("Unused Space", Measure::Bytes(row.number(2))),
            fact("Tables", Measure::Count(row.number(3))),
            fact("Memory", Measure::Bytes(row.number(4))),
            fact("Memory Limit", Measure::Text(row.text(5))),
            fact("Threads", Measure::Count(row.number(6))),
        ];
        Ok(ServerStatus { facts, lists: Vec::new() })
    }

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

fn waiting_fact(locks: &StatusList) -> Option<Fact> {
    let locks = locks.rows.as_ref().ok()?;
    Some(fact("Waiting for Locks", Measure::Count(waiting(locks))))
}

pub(super) struct Row(pub Vec<Value>);

impl Row {
    pub fn text(&self, column: usize) -> String {
        self.0.get(column).and_then(Value::display).unwrap_or_default()
    }

    pub fn number(&self, column: usize) -> u64 {
        self.text(column).parse().unwrap_or_default()
    }
}
