//! Writes the edits of a grid, unless somebody else has changed the same cells since they were loaded.

use std::slice;

use super::{Driver, Session, not_one_row};
use crate::{
    DbError, Engine, ErrorKind, Result, Value, Window,
    edit::{Edits, LoadedCells, LoadedRow, OutdatedCell, qualified, quote, table_query},
    undo::{Keeper, Kept},
};

/// How many rows are read again with one query.
const BATCH: usize = 200;

/// What has become of the edits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Submitted {
    Saved(Option<Kept>),
    /// Nothing was written, as these cells have other values now.
    Outdated(Vec<OutdatedCell>),
}

impl Session {
    /// Submits grid edits: either all of them, or none.
    ///
    /// They become part of an open transaction, and commit by themselves if there is none. Each statement is meant for
    /// exactly one row. If one changes none (somebody else has deleted the row) or several (a table without a primary
    /// key holds duplicates), everything is undone. The keeper gets the rows as they were.
    pub async fn submit(&mut self, edits: &Edits, keeper: Option<&Keeper>) -> Result<Submitted> {
        let mut outdated = Vec::new();
        let kept = match keeper {
            Some(keeper) => {
                let statements: Vec<&str> = edits.statements.iter().map(String::as_str).collect();
                // The keeper must not take what others have changed for a change of these statements.
                let work = async |session: &mut Session| {
                    outdated = session.write(edits).await?;
                    if outdated.is_empty() { Ok(((), None)) } else { Err(DbError::query("Outdated")) }
                };
                let worked = self.keeping(&statements, true, keeper, work).await;
                if outdated.is_empty() { worked?.1 } else { None }
            }
            None => {
                outdated = self.write(edits).await?;
                None
            }
        };
        Ok(if outdated.is_empty() { Submitted::Saved(kept) } else { Submitted::Outdated(outdated) })
    }

    /// Looks for outdated cells in the transaction that also writes, so that nobody can change them in between.
    pub(super) async fn write_over(&mut self, statements: &[String], over: &LoadedCells) -> Result<Vec<OutdatedCell>> {
        let mut locks = matches!(self.engine, Engine::Postgres | Engine::Cockroach | Engine::Mysql | Engine::SqlServer);
        loop {
            self.begin_if_manual().await?;
            let was_open = self.in_transaction;
            let [begin, accept, undo] = self.step().await?;
            // SQLite refuses to write after it has read if somebody else is writing, and does not wait for that.
            let is_own = self.engine == Engine::Sqlite && begin == "BEGIN";
            self.exec(if is_own { "BEGIN IMMEDIATE" } else { &begin }).await?;
            let found = self.quietly(async |session| session.outdated_cells(over, locks).await).await;
            let written = match found {
                Ok(Ok(outdated)) if outdated.is_empty() => self.run_each(statements, true).await.map(|()| outdated),
                Ok(Ok(outdated)) => {
                    // To undo also gives up the locks. Redshift has none, and could only undo the whole transaction.
                    let end = if begin.is_empty() { &accept } else { &undo };
                    return self.exec(end).await.map(|()| outdated);
                }
                // Some tables cannot be locked, and some users may not do it.
                Err(error) if locks && error.kind == ErrorKind::Query && !is_held(&error) => {
                    locks = false;
                    let error = self.undo_step(&undo, error).await;
                    if was_open && !self.in_transaction {
                        return Err(error);
                    }
                    continue;
                }
                Ok(Err(error)) | Err(error) => Err(error),
            };
            return match written {
                Ok(outdated) => self.accept_step(&accept, &undo).await.map(|()| outdated),
                Err(error) => Err(self.undo_step(&undo, error).await),
            };
        }
    }

    /// The inner error is about a row that is gone. Another look without a lock could still find it, as MySQL shows a
    /// transaction the rows as they were at its start.
    pub(super) async fn outdated_cells(
        &mut self,
        over: &LoadedCells,
        locks: bool,
    ) -> Result<Result<Vec<OutdatedCell>>> {
        let engine = self.engine;
        let table = qualified(engine, &over.target.schema, &over.target.table);
        let [hint, lock] = match engine {
            _ if !locks => ["", ""],
            Engine::SqlServer => [" WITH (UPDLOCK)", ""],
            Engine::Mysql => ["", "\nFOR UPDATE"],
            // Like the `UPDATE`, it does not hold up others that only refer to the row.
            _ => ["", "\nFOR NO KEY UPDATE"],
        };
        let mut outdated = Vec::new();
        for rows in over.rows.chunks(BATCH) {
            let mut names: Vec<&str> = rows[0].key.cells().map(|(name, _)| name).collect();
            let keys = names.len();
            for cell in rows.iter().flat_map(|row| &row.cells) {
                if !names.contains(&cell.name.as_str()) {
                    names.push(&cell.name);
                }
            }
            let columns: Vec<String> = names.iter().map(|name| quote(engine, name)).collect();
            let columns = columns.join(", ");
            let question = |rows: &[LoadedRow]| {
                let keys: Vec<String> = rows.iter().map(|row| format!("({})", row.key.condition(engine))).collect();
                format!("SELECT {columns} FROM {table}{hint}\nWHERE {}{lock}", keys.join("\nOR "))
            };
            let found = self.rows(&question(rows)).await?;
            for row in rows {
                let is_it = |values: &&Vec<Value>| row.key.cells().map(|(_, value)| value).eq(&values[..keys]);
                let alone;
                let values = match found.iter().find(is_it) {
                    Some(values) => values,
                    None => {
                        // For the database, keys can be the same that are not, such as `a` and `A`.
                        let question = question(slice::from_ref(row));
                        alone = self.rows(&question).await?;
                        // Another row can get this key from the same edits, and would then be taken for this one.
                        let Some(values) = alone.first() else { return Ok(Err(not_one_row(0, &question))) };
                        values
                    }
                };
                let now = |name: &str| names.iter().position(|other| *other == name).map(|place| &values[place]);
                let cells = row.cells.iter().filter_map(|cell| cell.outdated(engine, None, now(&cell.name)?));
                outdated.extend(cells);
            }
        }
        Ok(Ok(outdated))
    }

    /// The same for items and documents, which have no columns. Nothing keeps others from changing them right after.
    pub(super) async fn outdated_items(&mut self, over: &LoadedCells) -> Result<Vec<OutdatedCell>> {
        let engine = self.engine;
        let mut outdated = Vec::new();
        for row in &over.rows {
            if let Driver::DynamoDb(connection) = &mut self.driver {
                connection.want_newest();
            }
            let sql = table_query(engine, &over.target.schema, &over.target.table, &row.key.filter(engine), "");
            let (results, _) = self.query(&sql, Window::ALL).await?;
            let Some((found, values)) = results.first().and_then(|found| Some((found, found.rows.first()?))) else {
                return Err(not_one_row(0, &sql));
            };
            let cells = row.cells.iter().filter_map(|cell| {
                let place = found.columns.iter().position(|column| column.name == cell.name);
                let (column, now) = place.map(|place| (&found.columns[place], &values[place])).unzip();
                cell.outdated(engine, column, now.unwrap_or(&Value::Null))
            });
            outdated.extend(cells);
        }
        Ok(outdated)
    }
}

/// Whether somebody else holds the row, and the server has given up waiting. Without a lock, the edit would then write
/// over what they are about to commit.
fn is_held(error: &DbError) -> bool {
    const POSTGRES: [&str; 3] = ["[55P03]", "[40P01]", "[40001]"];
    const OTHERS: [&str; 3] = ["[1205]", "[1213]", "[1222]"];
    POSTGRES.iter().chain(&OTHERS).any(|code| error.message.contains(code))
}
