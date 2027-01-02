//! How a server of ClickHouse is doing. It has no list of sessions, only one of what runs.

use crate::{
    DbError, Result, ResultSet, Session,
    catalog::text,
    session::status::Row,
    status::{Fact, Measure, ServerStatus, StatusList, Stop, fact},
};

const SESSIONS: &str = "\
SELECT query_id AS id, user, current_database AS database, round(elapsed, 1) AS seconds, query,
       read_rows AS `rows read`, formatReadableSize(memory_usage) AS memory,
       if(client_name = '', http_user_agent, client_name) AS application,
       concat(replaceOne(toString(address), '::ffff:', ''), ':', toString(port)) AS client
FROM system.processes WHERE query_id <> queryID() ORDER BY elapsed DESC";

/// Changes of rows that still go on, or that cannot go on.
const MUTATIONS: &str = "\
SELECT database, table, command, create_time AS since, parts_to_do AS `parts to do`,
       latest_fail_reason AS error, mutation_id AS id
FROM system.mutations WHERE NOT is_done ORDER BY create_time";

/// The server writes each statement into this table. Those of the last hour are enough, and quick to read.
const STATEMENTS: &str = "\
SELECT count() AS calls, round(avg(query_duration_ms), 2) AS `mean ms`, sum(query_duration_ms) AS `total ms`,
       normalizeQuery(any(query)) AS query, sum(read_rows) AS `rows read`, any(current_database) AS database
FROM system.query_log
WHERE event_date >= toDate(now() - 3600) AND event_time > now() - 3600 AND type = 'QueryFinish' AND is_initial_query
GROUP BY normalized_query_hash ORDER BY sum(query_duration_ms) DESC LIMIT 100";

/// The name of the error if the query has ended meanwhile.
const NOTHING_TO_STOP: &str = "(NOTHING_TO_KILL)";

impl Session {
    pub(in crate::session) async fn clickhouse_sessions(&mut self) -> Result<ResultSet> {
        self.table(SESSIONS).await
    }

    /// Most of it takes a right of its own, so what is missing is left out.
    pub(in crate::session) async fn clickhouse_status(&mut self) -> Result<ServerStatus> {
        let row = self.first_row("SELECT version(), uptime()").await?;
        let mut facts =
            vec![fact("Version", Measure::Text(row.text(0))), fact("Running for", Measure::Seconds(row.number(1)))];
        for (sql, read) in FACTS {
            if let Ok(row) = self.first_row(sql).await {
                facts.extend(read(&row));
            }
        }
        let lists = [("Queries", SESSIONS), ("Mutations", MUTATIONS), ("Top Statements", STATEMENTS)];
        let mut shown = Vec::new();
        for (name, sql) in lists {
            let stops: &[Stop] = if name == "Queries" { &[Stop::Query] } else { &[] };
            shown.push(StatusList { name, rows: self.table(sql).await, stops });
        }
        Ok(ServerStatus { facts, lists: shown })
    }

    /// Returns `false` if the query has ended by itself.
    pub(in crate::session) async fn clickhouse_stop(&mut self, command: &str) -> Result<bool> {
        let rows = match self.rows(command).await {
            Err(error) if error.message.ends_with(NOTHING_TO_STOP) => return Ok(false),
            rows => rows?,
        };
        if rows.iter().any(|row| text(row, 0) == "cant_cancel") {
            return Err(DbError::query("The server cannot stop this query"));
        }
        Ok(!rows.is_empty())
    }
}

type Read = fn(&Row) -> Vec<Fact>;

/// Each question on its own, as a user can have the right for one table and not for another.
const FACTS: [(&str, Read); 3] = [
    (
        "SELECT sumIf(value, metric = 'Query'), sumIf(value, metric IN ('TCPConnection', 'HTTPConnection')),
                sumIf(value, metric = 'MemoryTracking'), sumIf(value, metric = 'Merge')
         FROM system.metrics",
        |row| {
            vec![
                fact("Connections", Measure::Count(row.number(1))),
                // The one that asks is among them.
                fact("Running Queries", Measure::Count(row.number(0).saturating_sub(1))),
                fact("Memory", Measure::Bytes(row.number(2))),
                fact("Running Merges", Measure::Count(row.number(3))),
            ]
        },
    ),
    ("SELECT sumIf(value, event = 'Query'), sumIf(value, event = 'FailedQuery') FROM system.events", |row| {
        vec![
            fact("Queries per Second", Measure::Total(row.number(0))),
            fact("Failed Statements", Measure::Count(row.number(1))),
        ]
    }),
    ("SELECT sum(total_space - free_space), sum(total_space) FROM system.disks WHERE type = 'Local'", |row| {
        vec![fact("Storage", Measure::BytesOf(row.number(0), row.number(1)))]
    }),
];
