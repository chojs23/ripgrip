//! How the server is doing, and what the checkup asks about its indexes.
//!
//! Most of this is in views that only some users may read. The facts that are missing for the others stay away, and a list
//! says what the server has answered.

use std::collections::HashMap;

use crate::{
    DbError, Result, Session,
    oracle::{INDEXES, own},
    session::{locks::waiting, status::Row},
    status::{Measure, ServerStatus, StatusList, Stop, fact, share},
};

const STOPS: &[Stop] = &[Stop::Query, Stop::Session];

/// The name of the product is long, as in `Oracle Database 19c Enterprise Edition Release 19.0.0.0.0 - Production`.
const EDITION: &str = "\
SELECT REGEXP_SUBSTR(banner, '(Free|Express|Standard|Enterprise|Personal)( Edition)?( 2)?( High Perf| Extreme Perf)?')
FROM v$version WHERE banner LIKE 'Oracle%'";

const FACTS: &str = "\
SELECT ROUND((SYSDATE - i.startup_time) * 86400),
       (SELECT SUM(bytes) FROM v$datafile),
       (SELECT COUNT(*) FROM v$session WHERE type = 'USER'),
       (SELECT TO_NUMBER(value) FROM v$parameter WHERE name = 'sessions'),
       (SELECT COUNT(*) FROM v$session
        WHERE type = 'USER' AND status = 'ACTIVE' AND sid <> SYS_CONTEXT('USERENV', 'SID')),
       (SELECT COUNT(*) FROM v$session WHERE blocking_session IS NOT NULL),
       (SELECT SUM(value) FROM v$sga)
FROM v$instance i";

const COUNTERS: &str = "\
SELECT name, value FROM v$sysstat
WHERE name IN ('user commits', 'user rollbacks', 'execute count', 'enqueue deadlocks',
               'consistent gets from cache', 'db block gets from cache', 'physical reads cache')";

/// The short text of a statement ends after some bytes, which can be in the middle of a letter. So this takes the long one.
///
/// `seconds` is how long a session has been in its state. What works or holds locks comes first.
pub(in crate::session) const SESSIONS: &str = "\
SELECT s.sid || ',' || s.serial# AS \"id\", s.username AS \"user\", s.schemaname AS \"schema\",
       CASE WHEN s.status = 'ACTIVE' THEN 'active' WHEN s.taddr IS NOT NULL THEN 'idle in transaction'
            ELSE LOWER(s.status) END AS \"state\",
       s.last_call_et AS \"seconds\",
       (SELECT MAX(TO_CHAR(SUBSTR(q.sql_fulltext, 1, 1000))) FROM v$sql q
        WHERE q.sql_id = COALESCE(s.sql_id, s.prev_sql_id)
          AND q.child_number = CASE WHEN s.sql_id IS NULL THEN s.prev_child_number ELSE s.sql_child_number END)
           AS \"query\",
       CASE WHEN s.status = 'ACTIVE' AND s.wait_class <> 'Idle' THEN s.wait_class || ': ' || s.event END
           AS \"waiting for\",
       s.program AS \"application\", s.machine || CASE WHEN s.port > 0 THEN ':' || s.port END AS \"client\"
FROM v$session s
WHERE s.type = 'USER' AND s.sid <> SYS_CONTEXT('USERENV', 'SID')
ORDER BY CASE WHEN s.status = 'ACTIVE' THEN 0 WHEN s.taddr IS NOT NULL THEN 1 ELSE 2 END, s.last_call_et DESC";

pub(in crate::session) const LOCKS: &str = "\
SELECT s.sid || ',' || s.serial#, b.sid || ',' || b.serial#, o.owner || NVL2(o.owner, '.', '') || o.object_name,
       REPLACE(s.event, 'enq: ')
FROM v$session s
LEFT JOIN v$session b ON b.sid = s.blocking_session
LEFT JOIN all_objects o ON o.object_id = s.row_wait_obj#
WHERE s.blocking_session IS NOT NULL";

const STATEMENTS: &str = "\
SELECT executions AS \"calls\", ROUND(elapsed_time / 1000 / GREATEST(executions, 1), 2) AS \"mean ms\",
       ROUND(elapsed_time / 1000) AS \"total ms\", TO_CHAR(SUBSTR(sql_fulltext, 1, 1000)) AS \"query\", rows_processed AS \"rows\",
       buffer_gets AS \"blocks read\"
FROM v$sqlstats ORDER BY elapsed_time DESC FETCH FIRST 100 ROWS ONLY";

/// Two expressions never share the hidden column that stands for them. An index that the optimizer may not use, or that
/// is out of date, finds nothing.
pub(in crate::session) fn indexes() -> String {
    // Here the indexes of constraints count, too.
    let not_of_constraint = INDEXES.split("AND NOT EXISTS").next().unwrap_or_default();
    format!(
        "SELECT i.table_owner, i.table_name, i.index_name,
                CASE WHEN c.column_name NOT LIKE 'SYS\\_NC%$' ESCAPE '\\' THEN c.column_name END,
                CASE WHEN i.index_type LIKE '%BITMAP' THEN 'BITMAP ' END || c.column_name || ' ' || c.descend,
                CASE i.uniqueness WHEN 'UNIQUE' THEN 1 ELSE 0 END,
                CASE WHEN k.index_name IS NOT NULL OR i.index_type LIKE 'IOT%' OR i.index_type LIKE '%DOMAIN'
                     THEN 1 ELSE 0 END,
                CASE WHEN i.status = 'UNUSABLE' OR i.visibility = 'INVISIBLE' THEN 1 ELSE 0 END,
                CASE WHEN i.status = 'UNUSABLE' OR i.visibility = 'INVISIBLE' OR i.index_type LIKE '%DOMAIN'
                     THEN 0 ELSE 1 END,
                0
         FROM all_indexes i
         JOIN all_ind_columns c ON c.index_owner = i.owner AND c.index_name = i.index_name
         LEFT JOIN (SELECT DISTINCT owner, table_name, index_name FROM all_constraints
                    WHERE constraint_type IN ('P', 'U') AND index_name IS NOT NULL) k
                ON k.owner = i.table_owner AND k.table_name = i.table_name AND k.index_name = i.index_name
         WHERE {not_of_constraint} AND {}
         ORDER BY 1, 2, 3, c.column_position",
        own("i.table_owner")
    )
}

/// Everybody may see how large their own are.
pub(in crate::session) const INDEX_BYTES: &str = "\
SELECT USER, i.table_name, i.index_name, SUM(s.bytes)
FROM user_segments s JOIN user_indexes i ON i.index_name = s.segment_name
WHERE s.segment_type LIKE 'INDEX%' GROUP BY i.table_name, i.index_name";

/// It is NULL as long as nobody has counted.
pub(in crate::session) const TABLE_ROWS: &str = "\
SELECT owner, table_name, num_rows, 0 FROM all_tables
WHERE owner IN (SELECT username FROM all_users WHERE oracle_maintained = 'N')";

impl Session {
    pub(in crate::session) async fn oracle_status(&mut self) -> Result<ServerStatus> {
        let version = self.server().await?;
        let mut facts = vec![fact("Version", Measure::Text(version.trim_start_matches("Oracle ").to_owned()))];
        if let Ok(edition) = self.first_row(EDITION).await {
            facts.push(fact("Edition", Measure::Text(edition.text(0))));
        }
        let all = self.first_row(FACTS).await;
        let sessions = self.table(SESSIONS).await.map_err(needs_rights);
        let locks = self.lock_list(&sessions, STOPS).await;
        if let Ok(row) = all {
            // The counter comes some time before the list.
            let waits = locks.rows.as_ref().map_or(row.number(5), waiting);
            facts.extend([
                fact("Running for", Measure::Seconds(row.number(0))),
                fact("Database Size", Measure::Bytes(row.number(1))),
                fact("Connections", Measure::CountOf(row.number(2), row.number(3))),
                fact("Active Sessions", Measure::Count(row.number(4))),
                fact("Waiting for Locks", Measure::Count(waits)),
                fact("Memory", Measure::Bytes(row.number(6))),
            ]);
        }
        if let Ok(counters) = self.rows(COUNTERS).await {
            let counters: HashMap<String, u64> =
                counters.into_iter().map(Row).map(|row| (row.text(0), row.number(1))).collect();
            let count = |name: &str| counters.get(name).copied().unwrap_or_default();
            facts.extend([
                fact("Queries per Second", Measure::Total(count("execute count"))),
                fact("Transactions per Second", Measure::Total(count("user commits") + count("user rollbacks"))),
            ]);
            let (all, missed) = (
                count("consistent gets from cache") + count("db block gets from cache"),
                count("physical reads cache"),
            );
            facts.extend(share(all.saturating_sub(missed), missed).map(|hits| fact("Cache Hits", hits)));
            facts.push(fact("Deadlocks", Measure::Count(count("enqueue deadlocks"))));
        }
        let statements = self.table(STATEMENTS).await.map_err(needs_rights);
        let lists = vec![
            StatusList { name: "Sessions", rows: sessions, stops: STOPS },
            locks,
            StatusList { name: "Top Statements", rows: statements, stops: &[] },
        ];
        Ok(ServerStatus { facts, lists })
    }

    /// Returns `false` if there is no such session any more.
    pub(in crate::session) async fn oracle_stop(&mut self, command: &str) -> Result<bool> {
        match self.exec(command).await {
            Ok(()) => Ok(true),
            // It ends as soon as it has undone its work.
            Err(error) if error.message.contains("ORA-00031") => Ok(true),
            Err(error) if error.message.contains("ORA-00030") => Ok(false),
            // That came with version 18.
            Err(error) if error.message.contains("ORA-02065") && command.contains("CANCEL SQL") => {
                Err(DbError::query("This version of Oracle can only stop whole sessions"))
            }
            Err(error) => Err(error),
        }
    }
}

/// Without the right to read a view, the server acts as if it were not there.
fn needs_rights(error: DbError) -> DbError {
    if error.message.contains("ORA-00942") {
        return DbError::query("This list needs the right SELECT ANY DICTIONARY or the role SELECT_CATALOG_ROLE");
    }
    error
}
