//! Keeps the rows that statements change or delete, so that the user can put them back later.
//!
//! Each row is read twice in the transaction of the statement: right before it, and right after it. The
//! first is what to go back to. The second tells later whether the row is still as the statement has left
//! it, or somebody has changed it since. See [`Session::query_keeping`] for the first half, and
//! [`Session::find_undo`] for the second.

use std::{
    collections::HashSet,
    path::Path,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, params};
use uuid::Uuid;

use crate::{
    Catalog, ColumnInfo, DataSource, DbError, ErrorKind, Outcome, Result, Session, Store, Table, Value,
    compare_rows::{RowChanges, RowDifference, RowDifferences, is_same},
    edit::EditTarget,
    loggable,
    value::{pack, unpack},
};

/// Older ones go away. This is for mistakes, and not a backup.
pub const DAYS: u64 = 7;
/// A statement that changes more than this is no slip of the hand, and reading so much would take long.
pub(crate) const MOST_ROWS: usize = 10_000;
pub(crate) const MOST_BYTES: usize = 32 << 20;
/// Of all statements together.
const ALL_BYTES: i64 = 256 << 20;

/// What it takes to keep the rows that the statements of a session change.
#[derive(Clone)]
pub struct Keeper {
    pub(crate) store: Store,
    source: DataSource,
    /// `None` if nobody has loaded it yet.
    pub(crate) catalog: Option<Arc<Catalog>>,
}

/// What came of keeping the rows of a statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kept {
    Rows {
        count: usize,
        /// The statement has changed so many more, which others have added at the same time.
        missed: u64,
    },
    /// With the reason.
    Nothing(String),
}

/// A statement whose rows can be put back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub id: i64,
    pub source: Uuid,
    pub database: String,
    /// Where the data source was at that time.
    place: String,
    /// Seconds since 1970.
    pub at: u64,
    pub sql: String,
    pub schema: String,
    pub table: String,
    /// Of the kept rows.
    columns: Vec<String>,
    /// MySQL writes a `timestamp` in the time zone of the session, without naming it.
    time_zone: Option<String>,
    pub changed: usize,
    pub deleted: usize,
    pub missed: u64,
    /// The user has put the rows back.
    pub is_undone: bool,
}

/// A row before the statement, and after it if it was not deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeptRow {
    pub old: Vec<Value>,
    pub new: Option<Vec<Value>>,
}

/// What a session has found out about a statement.
pub(crate) struct NewChange {
    pub sql: String,
    pub target: EditTarget,
    pub columns: Vec<String>,
    pub time_zone: Option<String>,
    pub rows: Vec<KeptRow>,
    pub missed: u64,
}

/// What it takes to put the rows of a statement back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Undo {
    pub target: EditTarget,
    pub columns: Vec<ColumnInfo>,
    /// The model is the table before the statement.
    pub found: RowDifferences,
    /// Rows that somebody has changed since. They are only a part of `found` if the user wants that.
    pub newer: usize,
}

impl Keeper {
    pub fn new(store: Store, source: DataSource, catalog: Option<Arc<Catalog>>) -> Self {
        Self { store, source, catalog }
    }

    pub(crate) fn keep(&self, change: &NewChange) -> Result<i64> {
        self.store.keep_change(&self.source, change)
    }
}

/// The same data source can lead to another server later, where the rows would be wrong.
fn place(source: &DataSource) -> String {
    if source.engine.is_file() {
        return source.database.clone();
    }
    let gate = source.ssh.as_ref().map(|ssh| format!(" via {}", ssh.server)).unwrap_or_default();
    format!("{}/{}{gate}", source.address(), source.database)
}

impl Change {
    pub fn count(&self) -> usize {
        self.changed + self.deleted
    }

    /// Why the rows cannot go into this data source.
    fn misplaced(&self, source: &DataSource) -> Option<DbError> {
        let now = place(source);
        (self.place != now)
            .then(|| DbError::query(format!("The rows are from {}, but this data source is at {now} now", self.place)))
    }
}

// ----------------------------------------------------------------------------
// On this computer
// ----------------------------------------------------------------------------

impl Store {
    /// The statements of a data source and of all databases on its server. The newest comes first.
    pub fn changes(&self, root: Uuid) -> Result<Vec<Change>> {
        if !self.has_changes() {
            return Ok(Vec::new());
        }
        let database = self.changes_database()?;
        let query = "SELECT id, source, database, place, at, sql, schema, name, columns, time_zone, changed, deleted,
                missed, undone
            FROM changes WHERE root = ?1 AND at >= ?2 ORDER BY id DESC";
        let mut query = database.prepare(query).map_err(problem)?;
        let number = |row: &rusqlite::Row, column| row.get::<_, i64>(column).map(|number| number as usize);
        let change = |row: &rusqlite::Row| {
            Ok(Change {
                id: row.get(0)?,
                source: row.get::<_, String>(1)?.parse().unwrap_or_default(),
                database: row.get(2)?,
                place: row.get(3)?,
                at: number(row, 4)? as u64,
                sql: row.get(5)?,
                schema: row.get(6)?,
                table: row.get(7)?,
                columns: serde_json::from_str(&row.get::<_, String>(8)?).unwrap_or_default(),
                time_zone: row.get(9)?,
                changed: number(row, 10)?,
                deleted: number(row, 11)?,
                missed: number(row, 12)? as u64,
                is_undone: row.get(13)?,
            })
        };
        let changes = query.query_map(params![root.to_string(), oldest()], change).map_err(problem)?;
        changes.collect::<rusqlite::Result<_>>().map_err(problem)
    }

    pub fn mark_undone(&self, change: i64) -> Result<()> {
        let mark = "UPDATE changes SET undone = 1 WHERE id = ?1";
        self.changes_database()?.execute(mark, [change]).map(|_| ()).map_err(problem)
    }

    /// Takes all kept rows away, or those of one data source.
    pub fn forget_changes(&self, root: Option<Uuid>) -> Result<()> {
        if !self.has_changes() {
            return Ok(());
        }
        let root = root.map(|root| root.to_string());
        let forget = "DELETE FROM changes WHERE ?1 IS NULL OR root = ?1";
        self.changes_database()?.execute(forget, [root]).map(|_| ()).map_err(problem)
    }

    /// Takes away what is too old. Otherwise it would stay for as long as nobody changes anything.
    pub fn forget_old_changes(&self) -> Result<()> {
        if !self.has_changes() {
            return Ok(());
        }
        shorten(&self.changes_database()?)
    }

    pub(crate) fn forget_change(&self, change: i64) -> Result<()> {
        let forget = "DELETE FROM changes WHERE id = ?1";
        self.changes_database()?.execute(forget, [change]).map(|_| ()).map_err(problem)
    }

    fn keep_change(&self, source: &DataSource, new: &NewChange) -> Result<i64> {
        let mut database = self.changes_database()?;
        let work = database.transaction().map_err(problem)?;
        let packed = new.rows.iter().map(|row| (pack(&row.old), row.new.as_deref().map(pack)));
        let packed: Vec<_> = packed.collect();
        let bytes: usize = packed.iter().map(|(old, new)| old.len() + new.as_ref().map_or(0, Vec::len)).sum();
        let deleted = new.rows.iter().filter(|row| row.new.is_none()).count();
        let add = "INSERT INTO changes (root, source, database, place, at, sql, schema, name, columns, time_zone,
                changed, deleted, missed, bytes)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)";
        let values = params![
            source.root().to_string(),
            source.id.to_string(),
            source.database,
            place(source),
            now() as i64,
            loggable(&new.sql, source.engine),
            new.target.schema,
            new.target.table,
            serde_json::to_string(&new.columns)?,
            new.time_zone,
            (new.rows.len() - deleted) as i64,
            deleted as i64,
            new.missed as i64,
            bytes as i64,
        ];
        work.execute(add, values).map_err(problem)?;
        let id = work.last_insert_rowid();
        {
            let add = "INSERT INTO old_rows (change, old, new) VALUES (?1, ?2, ?3)";
            let mut add = work.prepare(add).map_err(problem)?;
            for (old, new) in packed {
                add.execute(params![id, old, new]).map_err(problem)?;
            }
        }
        shorten(&work)?;
        work.commit().map_err(problem)?;
        Ok(id)
    }

    fn change_rows(&self, change: i64) -> Result<Vec<KeptRow>> {
        let database = self.changes_database()?;
        let query = "SELECT old, new FROM old_rows WHERE change = ?1 ORDER BY id";
        let mut query = database.prepare(query).map_err(problem)?;
        let row = |row: &rusqlite::Row| {
            let (old, new): (Vec<u8>, Option<Vec<u8>>) = (row.get(0)?, row.get(1)?);
            Ok(KeptRow { old: unpack(&old), new: new.as_deref().map(unpack) })
        };
        let rows = query.query_map([change], row).map_err(problem)?;
        rows.collect::<rusqlite::Result<_>>().map_err(problem)
    }

    fn has_changes(&self) -> bool {
        Path::new(&self.root).join("changes.db").exists()
    }

    fn changes_database(&self) -> Result<Connection> {
        let database = Connection::open(self.private_file("changes.db")?).map_err(problem)?;
        // Rows of customers should not stay in the free parts of the file.
        let start = "PRAGMA auto_vacuum = FULL;
            PRAGMA journal_mode = WAL;
            PRAGMA secure_delete = ON;
            PRAGMA foreign_keys = ON;
            PRAGMA busy_timeout = 5000;
            CREATE TABLE IF NOT EXISTS changes (
                id INTEGER PRIMARY KEY, root TEXT NOT NULL, source TEXT NOT NULL, database TEXT NOT NULL,
                place TEXT NOT NULL, at INTEGER NOT NULL, sql TEXT NOT NULL, schema TEXT NOT NULL, name TEXT NOT NULL,
                columns TEXT NOT NULL, time_zone TEXT, changed INTEGER NOT NULL, deleted INTEGER NOT NULL,
                missed INTEGER NOT NULL, bytes INTEGER NOT NULL, undone INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS old_rows (
                id INTEGER PRIMARY KEY, change INTEGER NOT NULL REFERENCES changes ON DELETE CASCADE,
                old BLOB NOT NULL, new BLOB
            );
            CREATE INDEX IF NOT EXISTS old_rows_change ON old_rows (change);";
        database.execute_batch(start).map_err(problem)?;
        Ok(database)
    }
}

/// The newest one stays, however large it is.
fn shorten(database: &Connection) -> Result<()> {
    let forget = "DELETE FROM changes WHERE at < ?1 OR id IN (
            SELECT id FROM (
                SELECT id, row_number() OVER newest AS place, sum(bytes) OVER newest AS bytes
                FROM changes WINDOW newest AS (ORDER BY id DESC)
            ) WHERE place > 1 AND bytes > ?2
        )";
    database.execute(forget, params![oldest(), ALL_BYTES]).map(|_| ()).map_err(problem)
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

fn oldest() -> i64 {
    now().saturating_sub(DAYS * 24 * 60 * 60) as i64
}

fn problem(error: rusqlite::Error) -> DbError {
    DbError::new(ErrorKind::Io, format!("Old rows: {error}"))
}

// ----------------------------------------------------------------------------
// Back into the table
// ----------------------------------------------------------------------------

impl Session {
    /// Compares the rows of a statement with those that are in the table now.
    ///
    /// Only the cells that the statement has changed go back, so later changes of the others stay. Where
    /// somebody has changed the same cells since, the row is only counted, unless `with_newer` is set.
    pub async fn find_undo(
        &mut self,
        store: &Store,
        source: &DataSource,
        change: &Change,
        table: &Table,
        with_newer: bool,
    ) -> Result<Undo> {
        if let Some(error) = change.misplaced(source) {
            return Err(error);
        }
        let target = EditTarget { engine: source.engine, schema: change.schema.clone(), table: table.name.clone() };
        // The table can have other columns now. One that the server computes takes no value.
        let known = |name: &String| table.columns.iter().find(|column| column.name == *name && !column.generated);
        let (places, columns): (Vec<usize>, Vec<ColumnInfo>) =
            change.columns.iter().enumerate().filter_map(|(place, name)| Some((place, known(name)?.clone()))).unzip();
        let has_key = table.columns.iter().any(|column| column.primary_key);
        let is_there = |key: &ColumnInfo| columns.iter().any(|column| column.name == key.name);
        if !has_key || !table.columns.iter().filter(|column| column.primary_key).all(is_there) {
            return Err(DbError::query(format!("{} has another primary key now", table.name)));
        }
        let keep = |row: Vec<Value>| -> Vec<Value> { places.iter().map(|&place| row[place].clone()).collect() };
        let rows = store.change_rows(change.id)?.into_iter();
        let rows: Vec<KeptRow> = rows.map(|row| KeptRow { old: keep(row.old), new: row.new.map(keep) }).collect();
        let rows = parents_first(rows, &columns, table, &change.schema);

        self.use_time_zone_of_rows(change.time_zone.as_deref()).await?;
        let now = self.rows_by_key(&target, &columns, rows.iter().map(|row| &row.old[..])).await?;
        let mut undo =
            Undo { target, found: RowDifferences { columns: now.columns, ..Default::default() }, columns, newer: 0 };
        for KeptRow { old, new } in rows {
            let key = key_of(&undo.columns, &old);
            let is_same = |a: &[Value], b: &[Value], index: usize| {
                is_same(source.engine, &undo.columns[index].type_name, &a[index], &b[index])
            };
            let all = || 0..undo.columns.len();
            // What goes back, and whether the row is still as the statement has left it.
            let (difference, is_newer) = match (now.rows.get(&key), new) {
                (None, None) => (RowDifference::Missing(old), false),
                (None, Some(_)) => (RowDifference::Missing(old), true),
                (Some(row), new) => {
                    let places = all().filter(|&index| new.as_ref().is_none_or(|new| !is_same(&old, new, index)));
                    let places: Vec<usize> = places.collect();
                    let is_newer = places.iter().any(|&index| new.as_ref().is_none_or(|new| !is_same(row, new, index)));
                    let changes = places.into_iter().filter(|&index| !is_same(row, &old, index));
                    let changes: Vec<_> = changes.map(|index| (index, old[index].clone())).collect();
                    if changes.is_empty() {
                        undo.found.same += 1;
                        continue;
                    }
                    (RowDifference::Changed { row: row.clone(), changes }, is_newer)
                }
            };
            undo.newer += usize::from(is_newer);
            if is_newer && !with_newer {
                continue;
            }
            match difference {
                RowDifference::Missing(_) => undo.found.missing += 1,
                _ => undo.found.changed += 1,
            }
            undo.found.rows.push(difference);
        }
        Ok(undo)
    }
}

impl Session {
    /// Writes what [`Self::find_undo`] has found, or a part of it. It is all of it or nothing, as with
    /// [`Self::change_rows`].
    pub async fn put_back(
        &mut self,
        change: &Change,
        changes: &RowChanges,
        progress: impl FnMut(usize) -> bool,
    ) -> Result<Outcome> {
        self.use_time_zone_of_rows(change.time_zone.as_deref()).await?;
        self.change_rows(changes, progress).await
    }
}

/// The values that tell a row from the others, as bytes.
pub(crate) fn key_of(columns: &[ColumnInfo], row: &[Value]) -> Vec<u8> {
    let key = columns.iter().zip(row).filter(|(column, _)| column.primary_key);
    pack(&key.map(|(_, value)| value.clone()).collect::<Vec<_>>())
}

/// Puts a deleted row behind the one that it refers to, if both are in the same table. Such as an employee
/// behind the manager: the other way round, the server would refuse the first of them.
fn parents_first(mut rows: Vec<KeptRow>, columns: &[ColumnInfo], table: &Table, schema: &str) -> Vec<KeptRow> {
    let places = |names: &[String]| -> Option<Vec<usize>> {
        names.iter().map(|name| columns.iter().position(|column| column.name == *name)).collect()
    };
    let to_itself =
        table.foreign_keys.iter().filter(|key| key.target_table == table.name && key.target_schema == schema);
    let links: Vec<_> =
        to_itself.filter_map(|key| Some((places(&key.columns)?, places(&key.target_columns)?))).collect();
    let values = |row: &KeptRow, places: &[usize]| -> Vec<u8> {
        pack(&places.iter().map(|&place| row.old[place].clone()).collect::<Vec<_>>())
    };
    for (from, to) in &links {
        let mut sorted = Vec::new();
        while !rows.is_empty() {
            let waiting: HashSet<Vec<u8>> = rows.iter().map(|row| values(row, to)).collect();
            let is_ready = |row: &KeptRow| {
                let parent = values(row, from);
                !waiting.contains(&parent) || parent == values(row, to)
            };
            let (ready, rest): (Vec<_>, Vec<_>) = rows.into_iter().partition(is_ready);
            // They refer to each other in a circle, and only the server knows what to do.
            if ready.is_empty() {
                sorted.extend(rest);
                break;
            }
            sorted.extend(ready);
            rows = rest;
        }
        rows = sorted;
    }
    rows
}
