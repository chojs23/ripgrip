//! Finds out which sessions wait for a lock, and which other sessions hold them up.
//!
//! The tables of locks are the most expensive ones to ask, and a server with a long queue has no
//! time to spare. So where the servers have a cheap way to tell that nobody waits, that is asked first.

use std::collections::{HashMap, HashSet};

use super::{Session, oracle};
use crate::{Column, DbError, Engine, Result, ResultSet, Value, ValueKind};

// Each of these has a row for each pair of a session that waits and one that holds it up: the numbers of
// both, the table, and the kind of lock.

/// The table is not known while a session waits for the end of a transaction, as it does for a row that
/// somebody else has changed. But then it has a lock on that row, and this one names the table.
///
/// Everybody may read these locks, unlike what the sessions wait for.
const POSTGRES: &str = "\
WITH locks AS (SELECT * FROM pg_locks)
SELECT w.pid, b.pid,
       (SELECT c.oid::regclass::text FROM locks l JOIN pg_class c ON c.oid = l.relation
        WHERE l.pid = w.pid AND (NOT l.granted OR l.locktype = 'tuple')
          AND l.database IN (0, (SELECT oid FROM pg_database WHERE datname = current_database()))
        ORDER BY l.granted LIMIT 1),
       w.mode || ' (' || w.locktype || ')'
FROM locks w LEFT JOIN LATERAL unnest(pg_blocking_pids(w.pid)) b (pid) ON true
WHERE NOT w.granted";

/// This asks every node of the cluster.
const COCKROACH: &str = "\
WITH locks AS (SELECT * FROM crdb_internal.cluster_locks WHERE contended),
     sessions AS (SELECT session_id, kv_txn FROM crdb_internal.cluster_sessions WHERE kv_txn IS NOT NULL)
SELECT DISTINCT ws.session_id, hs.session_id,
       CASE WHEN w.database_name = current_database() THEN '' ELSE w.database_name || '.' END
           || w.schema_name || '.' || w.table_name,
       w.lock_strength
FROM locks w JOIN sessions ws ON ws.kv_txn = w.txn_id::string
LEFT JOIN locks h ON h.lock_key = w.lock_key AND h.granted AND h.txn_id <> w.txn_id
LEFT JOIN sessions hs ON hs.kv_txn = h.txn_id::string
WHERE NOT w.granted";

/// It has no function that knows who is in the way, but only three modes: reading is only held up by
/// `AccessExclusiveLock`, and writing by everything except for reading.
const REDSHIFT: &str = "\
SELECT DISTINCT w.pid, h.pid, trim(n.nspname) || '.' || trim(c.relname), w.mode
FROM pg_locks w
LEFT JOIN pg_locks h ON h.relation = w.relation AND h.granted AND h.pid <> w.pid
    AND (w.mode = 'AccessExclusiveLock' OR h.mode = 'AccessExclusiveLock'
         OR w.mode <> 'AccessShareLock' AND h.mode <> 'AccessShareLock')
LEFT JOIN pg_class c ON c.oid = w.relation
LEFT JOIN pg_namespace n ON n.oid = c.relnamespace
WHERE NOT w.granted";

/// Locks on rows, since MySQL 8. A transaction that waits for its second phase keeps the number of its thread, which
/// can have ended.
const MYSQL_ROWS: &str = "\
SELECT DISTINCT r.PROCESSLIST_ID, IF(b.THREAD_ID IS NULL, 0, b.PROCESSLIST_ID), CONCAT(l.OBJECT_SCHEMA, '.', l.OBJECT_NAME),
       CONCAT(l.LOCK_MODE, ' (', LOWER(l.LOCK_TYPE), ')')
FROM performance_schema.data_lock_waits w
JOIN performance_schema.data_locks l
    ON l.ENGINE_LOCK_ID = w.REQUESTING_ENGINE_LOCK_ID AND l.ENGINE = w.ENGINE
JOIN performance_schema.threads r ON r.THREAD_ID = w.REQUESTING_THREAD_ID
LEFT JOIN performance_schema.threads b ON b.THREAD_ID = w.BLOCKING_THREAD_ID";

/// The same for MariaDB and older versions of MySQL. Without the cast, MariaDB cuts the text off.
const MARIADB_ROWS: &str = "\
SELECT DISTINCT r.trx_mysql_thread_id, b.trx_mysql_thread_id, REPLACE(l.lock_table, '`', ''),
       CONCAT(l.lock_mode, ' (', LOWER(CAST(l.lock_type AS CHAR(20))), ')')
FROM information_schema.INNODB_LOCK_WAITS w
JOIN information_schema.INNODB_TRX r ON r.trx_id = w.requesting_trx_id
JOIN information_schema.INNODB_TRX b ON b.trx_id = w.blocking_trx_id
LEFT JOIN information_schema.INNODB_LOCKS l ON l.lock_id = w.requested_lock_id";

/// Locks on the structure of a table. An `ALTER TABLE` needs one that nobody else has, so it waits for every
/// open transaction that has only read the table. And while it waits, everybody else waits for it.
///
/// The server does not tell who is in the way, so this repeats its rules for which kinds exclude each other.
const MYSQL_STRUCTURE: &str = "\
SELECT DISTINCT r.PROCESSLIST_ID, b.PROCESSLIST_ID,
       COALESCE(NULLIF(CONCAT_WS('.', w.OBJECT_SCHEMA, w.OBJECT_NAME), ''), LOWER(w.OBJECT_TYPE)),
       CONCAT(w.LOCK_TYPE, IF(w.OBJECT_TYPE = 'USER LEVEL LOCK', ' (named)', ' (structure)'))
FROM performance_schema.metadata_locks w
JOIN performance_schema.metadata_locks h
    ON h.OBJECT_TYPE = w.OBJECT_TYPE AND h.OBJECT_SCHEMA <=> w.OBJECT_SCHEMA AND h.OBJECT_NAME <=> w.OBJECT_NAME
    AND h.OWNER_THREAD_ID <> w.OWNER_THREAD_ID
    AND (h.LOCK_STATUS = 'GRANTED' AND w.LOCK_TYPE IN ('EXCLUSIVE', 'SHARED_NO_READ_WRITE')
         OR w.LOCK_TYPE NOT IN ('EXCLUSIVE', 'SHARED_NO_READ_WRITE')
            AND h.LOCK_TYPE IN ('EXCLUSIVE', 'SHARED_NO_READ_WRITE')
         OR h.LOCK_STATUS = 'GRANTED' AND (w.LOCK_TYPE, h.LOCK_TYPE) IN (
            ('SHARED_WRITE', 'SHARED_READ_ONLY'), ('SHARED_WRITE', 'SHARED_NO_WRITE'),
            ('SHARED_UPGRADABLE', 'SHARED_UPGRADABLE'), ('SHARED_UPGRADABLE', 'SHARED_NO_WRITE'),
            ('SHARED_NO_WRITE', 'SHARED_WRITE'), ('SHARED_NO_WRITE', 'SHARED_UPGRADABLE'),
            ('SHARED_NO_WRITE', 'SHARED_NO_WRITE'), ('SHARED_READ_ONLY', 'SHARED_WRITE'),
            ('INTENTION_EXCLUSIVE', 'SHARED'), ('SHARED', 'INTENTION_EXCLUSIVE')))
JOIN performance_schema.threads r ON r.THREAD_ID = w.OWNER_THREAD_ID
JOIN performance_schema.threads b ON b.THREAD_ID = h.OWNER_THREAD_ID
WHERE w.LOCK_STATUS = 'PENDING' AND b.PROCESSLIST_ID IS NOT NULL";

/// The last statements of sessions that do nothing now. Their list only has those that are running.
const MYSQL_LAST_STATEMENTS: &str = "\
SELECT t.PROCESSLIST_ID, s.SQL_TEXT
FROM performance_schema.threads t JOIN performance_schema.events_statements_current s ON s.THREAD_ID = t.THREAD_ID
WHERE s.SQL_TEXT IS NOT NULL AND t.PROCESSLIST_ID IN ";

/// Names are only known for the tables of this database.
///
/// `OBJECT_NAME` would be shorter, but it waits for a table whose structure somebody changes. Then this question
/// would stand in the same queue that it asks about. The time limit is for what else there may be of that kind.
const MSSQL: &str = "\
SET LOCK_TIMEOUT 1000;
SELECT r.session_id, r.blocking_session_id, s.name + '.' + o.name,
       COALESCE(l.request_mode + ' (' + LOWER(l.resource_type) + ')', r.wait_type)
FROM sys.dm_exec_requests r
OUTER APPLY (SELECT TOP 1 *, CASE resource_database_id WHEN DB_ID() THEN resource_associated_entity_id END AS own
             FROM sys.dm_tran_locks
             WHERE request_session_id = r.session_id AND request_status IN ('WAIT', 'CONVERT')) l
LEFT JOIN sys.partitions p WITH (NOLOCK) ON p.hobt_id = l.own AND l.resource_type <> 'OBJECT'
LEFT JOIN sys.objects o WITH (NOLOCK)
    ON o.object_id = CASE l.resource_type WHEN 'OBJECT' THEN l.own ELSE p.object_id END
LEFT JOIN sys.schemas s WITH (NOLOCK) ON s.schema_id = o.schema_id
WHERE r.blocking_session_id <> 0 AND r.blocking_session_id <> r.session_id";

impl Session {
    /// `sessions` is the list of all of them, which was read just before.
    pub(super) async fn locks(&mut self, sessions: &ResultSet) -> Result<ResultSet> {
        let pairs = match self.engine {
            Engine::Postgres => self.rows(POSTGRES).await?,
            // Without somebody who runs something, nobody waits.
            Engine::Cockroach if !has(sessions, "state", |state| state == "active") => Vec::new(),
            Engine::Cockroach => self.rows(COCKROACH).await?,
            Engine::Redshift => self.rows(REDSHIFT).await?,
            Engine::SqlServer => self.rows(MSSQL).await?,
            Engine::Oracle => self.rows(oracle::LOCKS).await?,
            Engine::Mysql
            | Engine::Sqlite
            | Engine::DuckDb
            | Engine::ClickHouse
            | Engine::Redis
            | Engine::DynamoDb
            | Engine::MongoDb => Vec::new(),
        };
        Ok(queue(sessions, &pairs))
    }

    /// `waiting` is how many sessions wait for rows, which the server counts anyway.
    pub(super) async fn mysql_locks(
        &mut self,
        sessions: &ResultSet,
        waiting: u64,
        version: &str,
        has_performance_schema: bool,
    ) -> Result<ResultSet> {
        let has_old_tables = version.contains("MariaDB") || version.starts_with("5.");
        let mut pairs = Vec::new();
        if waiting > 0 {
            if !has_old_tables && !has_performance_schema {
                return Err(DbError::query(
                    "This server does not tell who holds its locks, as performance_schema is off.",
                ));
            }
            pairs = self.rows(if has_old_tables { MARIADB_ROWS } else { MYSQL_ROWS }).await?;
        }
        // The second one waits in `GET_LOCK`.
        let waits_for_structure =
            |state: &str| state.starts_with("Waiting for") && state.ends_with("lock") || state == "User lock";
        if has(sessions, "state", waits_for_structure) {
            // MariaDB only counts these if somebody has turned that on, so what is missing comes from the list.
            pairs.extend(self.rows(MYSQL_STRUCTURE).await.unwrap_or_default());
            let known: HashSet<Value> = pairs.iter().map(|pair| pair[0].clone()).collect();
            let state = position(sessions, "state").unwrap_or_default();
            let is_left = |row: &&Vec<Value>| {
                !known.contains(&row[0]) && row[state].display().is_some_and(|state| waits_for_structure(&state))
            };
            let left = sessions.rows.iter().filter(is_left);
            pairs.extend(left.map(|row| vec![row[0].clone(), Value::Null, Value::Null, row[state].clone()]));
        }
        let mut locks = queue(sessions, &pairs);
        if has_performance_schema && let Some(query) = position(&locks, "query") {
            let idle = locks.rows.iter().filter(|row| row[query] == Value::Null).filter_map(|row| number(&row[0]));
            let idle: Vec<String> = idle.map(|id| id.to_string()).collect();
            if !idle.is_empty() {
                let last = self.rows(&format!("{MYSQL_LAST_STATEMENTS}({})", idle.join(", "))).await;
                let last: HashMap<Value, Value> =
                    last.unwrap_or_default().into_iter().map(|mut row| (row.remove(0), row.remove(0))).collect();
                for row in &mut locks.rows {
                    if let Some(text) = last.get(&row[0]).filter(|_| row[query] == Value::Null) {
                        row[query] = text.clone();
                    }
                }
            }
        }
        Ok(locks)
    }
}

/// How many sessions of the queue wait for others.
pub(super) fn waiting(locks: &ResultSet) -> u64 {
    locks.rows.iter().filter(|row| row[1] != Value::Null).count() as u64
}

fn position(list: &ResultSet, name: &str) -> Option<usize> {
    list.columns.iter().position(|column| column.name == name)
}

fn has(list: &ResultSet, name: &str, is_wanted: impl Fn(&str) -> bool) -> bool {
    let Some(column) = position(list, name) else { return false };
    list.rows.iter().any(|row| row[column].display().is_some_and(|text| is_wanted(&text)))
}

fn number(id: &Value) -> Option<i64> {
    id.display()?.parse().ok()
}

/// The sessions that wait or are waited for. Each one that is in the way comes in front of those behind it,
/// so the one to look at first is at the top.
///
/// They keep the columns of their list, and get four more behind the first one.
fn queue(sessions: &ResultSet, pairs: &[Vec<Value>]) -> ResultSet {
    let known: HashMap<&Value, &Vec<Value>> = sessions.rows.iter().map(|row| (&row[0], row)).collect();
    let mut waits: HashMap<&Value, Vec<&Vec<Value>>> = HashMap::new();
    for pair in pairs {
        waits.entry(&pair[0]).or_default().push(pair);
    }
    // The servers tell the pairs in any order. The list of sessions starts with those that take the longest.
    let ids = || sessions.rows.iter().map(|row| &row[0]);
    let waiting: Vec<&Value> = ids().filter(|id| waits.contains_key(id)).collect();
    let blockers = |id: &Value| waits.get(id).into_iter().flatten().map(|pair| &pair[1]);

    // Of several that are in the way, one that waits for nobody itself is the reason for all of it.
    let before = |id: &Value| {
        let mut own = blockers(id).filter(|blocker| known.contains_key(blocker));
        own.clone().find(|blocker| !waits.contains_key(blocker)).or_else(|| own.next())
    };
    let before: HashMap<&Value, &Value> = waiting.iter().filter_map(|id| Some((*id, before(id)?))).collect();
    let in_the_way: HashSet<&Value> = pairs.iter().map(|pair| &pair[1]).collect();
    let first = ids().filter(|id| !waits.contains_key(id) && in_the_way.contains(id));
    let alone = waiting.iter().copied().filter(|id| !before.contains_key(id));
    // The rest waits in a circle, until the server finds out and stops one of them.
    let starts: Vec<&Value> = first.chain(alone).chain(waiting.iter().copied()).collect();
    let (mut order, mut seen): (Vec<&Value>, HashSet<&Value>) = (Vec::new(), HashSet::new());
    for start in starts {
        let mut next = vec![start];
        while let Some(id) = next.pop() {
            if seen.insert(id) {
                order.push(id);
                next.extend(waiting.iter().rev().filter(|other| before.get(*other) == Some(&id)));
            }
        }
    }

    // In a queue, everybody waits for all of those ahead, so a thousand sessions have half a million pairs. Each
    // step here has to be a small one.
    let places: HashMap<&Value, usize> = ids().enumerate().map(|(place, id)| (id, place)).collect();
    let mut behind = vec![Vec::new(); sessions.rows.len()];
    for pair in pairs {
        if let (Some(&other), Some(&blocker)) = (places.get(&pair[0]), places.get(&pair[1])) {
            behind[blocker].push(other);
        }
    }
    let count_behind = |id: &Value| {
        let (mut is_found, mut next) = (vec![false; sessions.rows.len()], vec![places[id]]);
        is_found[places[id]] = true;
        while let Some(place) = next.pop() {
            next.extend(behind[place].iter().filter(|other| !std::mem::replace(&mut is_found[**other], true)));
        }
        is_found.iter().filter(|is_found| **is_found).count() - 1
    };
    let row = |id: &Value| {
        let names: Vec<String> = blockers(id).map(|blocker| name(blocker, known.contains_key(blocker))).collect();
        let behind = count_behind(id);
        let wait = waits.get(id).map(|pairs| pairs[0]);
        let more = [
            if names.is_empty() { Value::Null } else { Value::Text(names.join(", ")) },
            if behind == 0 { Value::Null } else { Value::Number(behind.to_string()) },
            wait.map_or(Value::Null, |pair| pair[2].clone()),
            wait.map_or(Value::Null, |pair| pair[3].clone()),
        ];
        let (id, rest) = known[id].split_first().expect("the first column is the number of the session");
        std::iter::once(id).cloned().chain(more).chain(rest.iter().cloned()).collect()
    };
    let more = [
        ("blocked by", ValueKind::Text),
        ("blocks", ValueKind::Number),
        ("table", ValueKind::Text),
        ("lock", ValueKind::Text),
    ];
    let more = more.map(|(name, kind)| Column { name: name.into(), type_name: String::new(), kind, origin: None });
    let mut columns = sessions.columns.clone();
    if !columns.is_empty() {
        columns.splice(1..1, more);
    }
    ResultSet { columns, rows: order.into_iter().map(row).collect(), ..ResultSet::default() }
}

fn name(blocker: &Value, is_session: bool) -> String {
    match blocker.display() {
        Some(id) if is_session => id,
        // The servers have this number for a transaction that waits for its second phase, without a session.
        Some(id) if id == "0" => "prepared transaction".into(),
        _ => "unknown".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This takes minutes if the work grows with more than the number of pairs.
    #[test]
    fn puts_hundreds_of_waiting_sessions_in_a_queue() {
        const COUNT: usize = 400;
        let number = |number: usize| Value::Number(number.to_string());
        let column = Column { name: "id".into(), type_name: String::new(), kind: ValueKind::Number, origin: None };
        let rows = (0..COUNT).map(|id| vec![number(id)]).collect();
        let sessions = ResultSet { columns: vec![column], rows, ..ResultSet::default() };
        // Each of them waits for all of those before it.
        let pair = |id, blocker| vec![number(id), number(blocker), Value::Null, Value::Null];
        let pairs: Vec<_> = (0..COUNT).flat_map(|id| (0..id).map(move |blocker| pair(id, blocker))).collect();
        let found = queue(&sessions, &pairs);
        assert_eq!(found.rows[0], [number(0), Value::Null, number(COUNT - 1), Value::Null, Value::Null]);
        assert_eq!(waiting(&found), COUNT as u64 - 1);
    }
}
