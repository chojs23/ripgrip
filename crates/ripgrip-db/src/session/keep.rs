//! Reads the rows that a statement changes, before and after it. See [`crate::undo`].

use std::collections::{HashMap, HashSet};

use ripgrip_sql::RowsBefore;

use super::{Driver, Finish, Flow, Session, Sink, all_undone, first_word};
use crate::{
    Catalog, Column, ColumnInfo, DbError, Engine, ErrorKind, Result, ResultSet, Table, Value, Window,
    edit::{EditTarget, RowKey, qualified},
    floats::{Floats, exactly},
    undo::{Keeper, Kept, KeptRow, MOST_BYTES, MOST_ROWS, NewChange, key_of},
};

/// How many rows are read again with one query.
const BATCH: usize = 200;

/// The rows of a table as they are now.
pub(crate) struct Now {
    pub columns: Vec<Column>,
    /// By [`key_of`].
    pub rows: HashMap<Vec<u8>, Vec<Value>>,
}

/// The rows that a statement is going to change.
struct Before {
    target: EditTarget,
    columns: Vec<ColumnInfo>,
    rows: Vec<Vec<Value>>,
    /// All rows that are gone were deleted.
    deletes: bool,
}

impl Session {
    /// Like [`Self::query`]. If it updates or deletes rows, the keeper gets them as they were.
    ///
    /// Without a transaction it gets one, so that nobody changes the rows between the reading and the
    /// writing. It does not fail because of the keeping: then it runs as usual, and the reason comes back.
    pub async fn query_keeping(
        &mut self,
        sql: &str,
        window: Window,
        keeper: &Keeper,
    ) -> Result<((Vec<ResultSet>, Finish), Option<Kept>)> {
        let work = async |session: &mut Session| {
            let done = session.query(sql, window).await?;
            let count = match &done {
                (_, Finish::Affected(count)) => Some(*count),
                // Of `RETURNING`. If the page is full, there are more.
                (results, _) => results.last().filter(|rows| !rows.has_more).map(|rows| rows.rows.len() as u64),
            };
            Ok((done, count))
        };
        self.keeping(&[sql], false, keeper, work).await
    }

    /// Like [`Self::apply`], also with the rows as they were.
    pub async fn apply_keeping(&mut self, statements: &[String], keeper: &Keeper) -> Result<Option<Kept>> {
        let all: Vec<&str> = statements.iter().map(String::as_str).collect();
        let work = async |session: &mut Session| Ok((session.apply(statements).await?, None));
        self.keeping(&all, true, keeper, work).await.map(|((), kept)| kept)
    }

    /// Forgets the rows of a transaction that is over. If it was undone, there is nothing to put back.
    pub(super) fn transaction_over(&mut self, is_undone: bool) {
        for (store, change) in std::mem::take(&mut self.kept) {
            if is_undone && let Err(error) = store.forget_change(change) {
                log::warn!("{}", error.message);
            }
        }
    }

    /// `work` returns how many rows it has changed, if it knows.
    async fn keeping<T>(
        &mut self,
        statements: &[&str],
        by_app: bool,
        keeper: &Keeper,
        work: impl AsyncFnOnce(&mut Session) -> Result<(T, Option<u64>)>,
    ) -> Result<(T, Option<Kept>)> {
        let rows = match self.plan(statements, keeper) {
            None => return work(self).await.map(|(done, _)| (done, None)),
            Some(Err(reason)) => return work(self).await.map(|(done, _)| (done, Some(Kept::Nothing(reason)))),
            Some(Ok(rows)) => rows,
        };
        self.begin_if_manual().await?;
        let can_begin = self.quietly(async |session| session.look_for_transaction().await).await?;
        if !can_begin {
            let reason = "autocommit is off, or a procedure has left a transaction open";
            return work(self).await.map(|(done, _)| (done, Some(Kept::Nothing(reason.into()))));
        }
        // It ends right after the statement.
        let own = (!self.in_transaction).then(|| {
            let [begin, accept, undo] = self.step_of_user();
            // Otherwise somebody else could write between the reading and the writing, which SQLite refuses.
            [if self.engine == Engine::Sqlite { "BEGIN IMMEDIATE".into() } else { begin }, accept, undo]
        });
        if let Some([begin, ..]) = &own {
            match self.quietly(async |session| session.exec(begin).await).await {
                Ok(()) => self.in_transaction = true,
                Err(error) if error.kind != ErrorKind::Query => return Err(error),
                Err(error) => {
                    return work(self).await.map(|(done, _)| (done, Some(Kept::Nothing(unreadable(&error)))));
                }
            }
        }
        let undo = own.as_ref().map(|[.., undo]| undo.as_str());

        let is_alone = own.is_some();
        let before = self.quietly(async |session| match is_alone {
            true => Ok(session.read_before(&rows, keeper).await),
            false => session.in_step(by_app, async |session| session.read_before(&rows, keeper).await).await,
        });
        let before = match before.await? {
            Ok(Ok(before)) => before,
            // Somebody has pressed Stop, or the server is gone.
            Err(error) if error.kind != ErrorKind::Query => {
                self.end_own(undo).await;
                return Err(error);
            }
            Ok(Err(reason)) => {
                self.end_own(undo).await;
                return work(self).await.map(|(done, _)| (done, Some(Kept::Nothing(reason))));
            }
            Err(error) => {
                self.end_own(undo).await;
                let reason = unreadable(&error);
                return work(self).await.map(|(done, _)| (done, Some(Kept::Nothing(reason))));
            }
        };

        self.in_own_step = is_alone;
        let worked = work(self).await;
        self.in_own_step = false;
        let (done, count) = match worked {
            Ok(done) => done,
            Err(error) => {
                self.end_own(undo).await;
                return Err(error);
            }
        };

        // An error here must not end the transaction, as the change of the user would go with it.
        let reading = async |session: &mut Session| session.read_after(before, count, &statements.join(";\n")).await;
        let after = match self.quietly(async |session| session.in_step(true, reading).await).await {
            Ok(after) => after,
            Err(error) => {
                self.end_own(undo).await;
                return Err(error);
            }
        };
        let (kept, id) = match after {
            Err(error) if is_alone && error.kind != ErrorKind::Query => {
                self.end_own(undo).await;
                return Err(error);
            }
            Err(error) => (Some(Kept::Nothing(unreadable(&error))), None),
            Ok(change) if change.rows.is_empty() => {
                let reason = "somebody else has changed them at the same time";
                ((change.missed > 0).then(|| Kept::Nothing(reason.into())), None)
            }
            // This comes before the commit. A crash in between leaves rows that are still as before, and the
            // other way round they would be lost.
            Ok(change) => match keeper.keep(&change) {
                Ok(id) => (Some(Kept::Rows { count: change.rows.len(), missed: change.missed }), Some(id)),
                Err(error) => (Some(Kept::Nothing(error.message)), None),
            },
        };
        match &own {
            Some([_, accept, undo]) => {
                let ended = self.quietly(async |session| session.accept_step(accept, undo).await).await;
                self.in_transaction = false;
                if let Err(error) = ended {
                    // After a lost connection, nobody knows whether the server has kept the change.
                    if let Some(id) = id.filter(|_| error.kind != ErrorKind::Connection) {
                        let _ = keeper.store.forget_change(id);
                    }
                    return Err(error);
                }
            }
            None => self.kept.extend(id.map(|id| (keeper.store.clone(), id))),
        }
        Ok((done, kept))
    }

    /// Asks the server what is open, where the session can be wrong about it. `false` if this transaction is
    /// not to be touched: starting another one would commit it.
    pub(crate) async fn look_for_transaction(&mut self) -> Result<bool> {
        match &mut self.driver {
            Driver::Mysql(connection) => {
                let is_free = connection.is_free().await?;
                // A change of the structure has committed what the user had started.
                if is_free && self.in_transaction {
                    self.in_transaction = false;
                    self.transaction_over(false);
                }
                Ok(is_free || self.in_transaction)
            }
            Driver::SqlServer(_) if !self.in_transaction => Ok(self.number("SELECT @@OPTIONS & 2").await? == "0"),
            _ => Ok(true),
        }
    }

    async fn end_own(&mut self, undo: Option<&str>) {
        if let Some(undo) = undo {
            // The error before it says more.
            let _ = self.quietly(async |session| session.exec(undo).await).await;
            self.in_transaction = false;
        }
    }

    /// The output is for what the user has run. The log still has all of it.
    pub(super) async fn quietly<T>(&mut self, work: impl AsyncFnOnce(&mut Session) -> T) -> T {
        let told = self.log.as_mut().and_then(|log| log.on_step.take());
        let done = work(self).await;
        if let Some(log) = &mut self.log {
            log.on_step = told;
        }
        done
    }

    /// The error of `work` leaves the open transaction as it was. The outer error means that the transaction is
    /// gone, as after a deadlock, so nothing may run as if it were still there.
    async fn in_step<T>(
        &mut self,
        by_app: bool,
        work: impl AsyncFnOnce(&mut Session) -> Result<T>,
    ) -> Result<Result<T>> {
        let [begin, accept, undo] = if by_app { self.step().await? } else { self.step_of_user() };
        let is_own = !self.in_transaction;
        self.exec(&begin).await?;
        let was_open = self.in_transaction;
        self.in_own_step = is_own;
        let done = work(self).await;
        self.in_own_step = false;
        let error = match done {
            Ok(done) => return self.accept_step(&accept, &undo).await.map(|()| Ok(done)),
            Err(error) => error,
        };
        let is_undone = self.exec(&undo).await.is_ok();
        // It does not fail to undo a step of a transaction that is gone.
        let is_open = self.engine != Engine::SqlServer
            || self.number("SELECT XACT_STATE()").await.is_ok_and(|state| state == "1");
        if is_undone && is_open {
            return Ok(Err(error));
        }
        let error = if is_own {
            error
        } else {
            self.in_transaction = false;
            all_undone(error)
        };
        if was_open && !self.in_transaction {
            self.transaction_over(true);
        }
        Err(error)
    }

    /// `None` if there are no rows to keep, or why they cannot be kept.
    fn plan(&self, statements: &[&str], keeper: &Keeper) -> Option<Result<RowsBefore, String>> {
        if !self.engine.can_undo() || self.read_only || matches!(self.driver, Driver::Joined(_)) {
            return None;
        }
        let mut all: Option<RowsBefore> = None;
        for sql in statements {
            let rows = match RowsBefore::new(sql, self.engine.dialect()) {
                None => continue,
                Some(Err(reason)) => return Some(Err(reason.into())),
                Some(Ok(rows)) => rows,
            };
            let is_added = all.as_mut().is_none_or(|all| all.add(&rows));
            if !is_added {
                return Some(Err("they are in several tables".into()));
            }
            all.get_or_insert(rows);
        }
        let rows = all?;
        Some(self.can_keep(&rows, keeper).map(|()| rows))
    }

    /// Looks for what can be known without asking the server.
    fn can_keep(&self, rows: &RowsBefore, keeper: &Keeper) -> Result<(), String> {
        let Some(catalog) = &keeper.catalog else {
            return Err("the structure of the data source is not loaded yet".into());
        };
        if self.locks_tables {
            return Err("a transaction would end LOCK TABLES".into());
        }
        let mut routines = catalog.schemas.iter().flat_map(|schema| &schema.routines);
        if let Some(routine) = routines.find(|routine| rows.functions.contains(&routine.name.to_lowercase())) {
            return Err(format!("calling {} once more could change something", routine.name));
        }
        if let [.., database, _, _] = &rows.table[..]
            && !database.eq_ignore_ascii_case(&self.database)
        {
            return Err("the table is in another database".into());
        }
        // The server may find another table of this name, so this is asked again with what it says.
        named(rows, catalog).map_or(Ok(()), |(_, table)| fits(rows, table))
    }

    async fn read_before(&mut self, rows: &RowsBefore, keeper: &Keeper) -> Result<Result<Before, String>> {
        // Then the loaded structure is about another table. After a `USE` in MySQL, the name of the schema tells.
        if !self.is_home().await? {
            return Ok(Err("the table is in another database".into()));
        }
        if let Driver::Mysql(connection) = &self.driver
            && rows.table.last().is_some_and(|name| connection.has_temporary(name))
        {
            return Ok(Err("the table is temporary".into()));
        }
        let mut found = Few::default();
        for sql in rows.queries(MOST_ROWS + 1) {
            self.fetch(&sql, Window::ALL, &mut found, true).await?;
            if found.rows.len() > MOST_ROWS {
                return Ok(Err(format!("there are more than {MOST_ROWS} rows")));
            }
            if found.bytes > MOST_BYTES {
                return Ok(Err(format!("the rows have more than {} MB", MOST_BYTES >> 20)));
            }
        }
        let Some(catalog) = &keeper.catalog else { return Ok(Err(String::new())) };
        // Only the server knows which schema a name without one is in.
        let origin = found.columns.iter().find_map(|column| column.origin.as_ref());
        let by_origin = origin.and_then(|origin| {
            let schema = catalog.schemas.iter().find(|schema| schema.name == origin.schema)?;
            Some((schema.name.as_str(), schema.tables.iter().find(|table| table.name == origin.table)?))
        });
        let by_name = || named(rows, catalog).filter(|_| origin.is_none());
        let Some((schema, table)) = by_origin.or_else(by_name) else {
            return Ok(Err("the table is new. Refresh the data source".into()));
        };
        if let Err(reason) = fits(rows, table) {
            return Ok(Err(reason));
        }
        let names: Vec<&str> = found.columns.iter().map(|column| column.name.as_str()).collect();
        let columns = names.iter().map(|name| table.columns.iter().find(|column| column.name == *name).cloned());
        let columns: Option<Vec<ColumnInfo>> = columns.collect();
        let is_read = |column: &ColumnInfo| column.generated || names.contains(&column.name.as_str());
        let Some(columns) = columns.filter(|_| table.columns.iter().all(is_read)) else {
            return Ok(Err("the table has other columns now. Refresh the data source".into()));
        };
        // A join can find a row several times.
        let mut seen = HashSet::new();
        found.rows.retain(|row| seen.insert(key_of(&columns, row)));
        let target = EditTarget { engine: self.engine, schema: schema.to_owned(), table: table.name.clone() };
        if !Floats::of(self.engine, columns.iter()).is_empty() {
            let mut exact = self.rows_by_key(&target, &columns, found.rows.iter().map(|row| &row[..])).await?;
            found.rows.iter_mut().for_each(|row| *row = exact.rows.remove(&key_of(&columns, row)).unwrap_or_default());
            found.rows.retain(|row| !row.is_empty());
        }
        Ok(Ok(Before { target, columns, rows: found.rows, deletes: rows.deletes }))
    }

    async fn read_after(&mut self, before: Before, count: Option<u64>, sql: &str) -> Result<NewChange> {
        let Before { target, columns, rows, deletes } = before;
        let mut now = self.rows_by_key(&target, &columns, rows.iter().map(|row| &row[..])).await?;
        let found = rows.len() as u64;
        let mut lost = 0;
        let mut kept = Vec::new();
        for old in rows {
            match now.rows.remove(&key_of(&columns, &old)) {
                Some(new) if new == old => {}
                Some(new) => kept.push(KeptRow { old, new: Some(new) }),
                None if deletes => kept.push(KeptRow { old, new: None }),
                // Its key does not find it again, such as one with a number that is not exact.
                None => lost += 1,
            }
        }
        let time_zone = match self.engine {
            Engine::Mysql if !kept.is_empty() => Some(self.number("SELECT @@session.time_zone").await?),
            _ => None,
        };
        let missed = count.unwrap_or(0).saturating_sub(found) + lost;
        let columns = columns.into_iter().map(|column| column.name).collect();
        Ok(NewChange { sql: sql.to_owned(), target, columns, time_zone, rows: kept, missed })
    }

    /// Reads these columns of the rows that have the same keys as the given ones.
    pub(crate) async fn rows_by_key(
        &mut self,
        target: &EditTarget,
        columns: &[ColumnInfo],
        rows: impl Iterator<Item = &[Value]>,
    ) -> Result<Now> {
        let names: Vec<String> = columns.iter().map(|column| exactly(target.engine, column)).collect();
        let table = qualified(target.engine, &target.schema, &target.table);
        let conditions = rows.map(|row| format!("({})", RowKey::new(columns.iter().zip(row)).condition(target.engine)));
        let conditions: Vec<String> = conditions.collect();
        let floats = Floats::of(target.engine, columns.iter());
        let mut now = Now { columns: Vec::new(), rows: HashMap::new() };
        for conditions in conditions.chunks(BATCH) {
            let sql = format!("SELECT {} FROM {table}\nWHERE {}", names.join(", "), conditions.join("\nOR "));
            let mut found = Few::default();
            self.fetch(&sql, Window::ALL, &mut found, false).await?;
            found.rows.iter_mut().for_each(|row| floats.shorten(row));
            now.rows.extend(found.rows.into_iter().map(|row| (key_of(columns, &row), row)));
            now.columns = found.columns;
        }
        Ok(now)
    }

    /// Makes MySQL read and write a `timestamp` as the session that the values are from.
    pub(crate) async fn use_time_zone_of_rows(&mut self, zone: Option<&str>) -> Result<()> {
        let Some(zone) = zone else { return Ok(()) };
        if self.number("SELECT @@session.time_zone").await? != zone {
            self.use_time_zone(zone).await?;
            // A new session would read the values in another way.
            self.has_traces = true;
        }
        Ok(())
    }

    /// `LOCK TABLES` of MySQL lasts until a transaction starts, so none may start by itself.
    pub(super) fn follow_locks(&mut self, sql: &str) {
        if self.engine == Engine::Mysql {
            match first_word(sql, self.engine).as_str() {
                "LOCK" => self.locks_tables = true,
                "UNLOCK" | "BEGIN" | "START" => self.locks_tables = false,
                _ => {}
            }
        }
    }
}

/// The table that a statement names, as far as the loaded structure tells.
fn named<'a>(rows: &RowsBefore, catalog: &'a Catalog) -> Option<(&'a str, &'a Table)> {
    let (name, before) = rows.table.split_last()?;
    let (schema, table) = catalog.table(before.last().map(String::as_str), name)?;
    Some((&schema.name, table))
}

fn fits(rows: &RowsBefore, table: &Table) -> Result<(), String> {
    if table.kind.is_view() {
        return Err(format!("{} is a view", table.name));
    }
    let mut key = table.columns.iter().filter(|column| column.primary_key).peekable();
    if key.peek().is_none() {
        return Err(format!("{} has no primary key", table.name));
    }
    match key.any(|key| rows.columns.iter().any(|column| column.eq_ignore_ascii_case(&key.name))) {
        true => Err("it changes the primary key".into()),
        false => Ok(()),
    }
}

fn unreadable(error: &DbError) -> String {
    format!("the rows cannot be read: {}", error.message)
}

/// Gathers rows until there are too many of them.
#[derive(Default)]
struct Few {
    columns: Vec<Column>,
    rows: Vec<Vec<Value>>,
    bytes: usize,
}

impl Sink for Few {
    fn begin(&mut self, columns: Vec<Column>) -> Result<()> {
        self.columns = columns;
        Ok(())
    }

    fn row(&mut self, row: Vec<Value>) -> Result<Flow> {
        let size = |value: &Value| match value {
            Value::Null => 0,
            Value::Number(text) | Value::Text(text) | Value::Document(text) => text.len(),
            Value::Bytes(bytes) => bytes.len(),
        };
        self.bytes += row.iter().map(size).sum::<usize>();
        self.rows.push(row);
        Ok(if self.rows.len() > MOST_ROWS || self.bytes > MOST_BYTES { Flow::Stop } else { Flow::Continue })
    }
}
