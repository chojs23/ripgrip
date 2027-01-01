//! Gathers the rows.

use std::collections::{HashMap, HashSet, VecDeque};

use super::{ChosenRows, Place, Reference, Related, RelatedTable, Row};
use crate::{
    Catalog, Collector, ColumnInfo, DbError, Engine, ErrorKind, ForeignKey, ResultSet, Session, Table, TableKind,
    Value, VirtualKeys, Window,
    catalog::{Wanted, text},
    dump::settings_to_read,
    edit::{first_rows, literal, qualified, quote, sides_of_key},
    error::Result,
    floats::{Floats, as_double, exactly, is_cut},
    value::pack,
};

/// Beyond this, no more rows are added only because they refer to others.
const MOST_ROWS: usize = 100_000;
/// The same for one table. The orders of a large customer should not keep everything else out.
const MOST_OF_TABLE: usize = 10_000;
const MOST_BYTES: usize = 256 << 20;
/// How many rows one statement looks for.
const BATCH: usize = 500;

/// A foreign key by the schema, the table and its own name.
type KeyName = (String, String, String);

/// The rows with certain values in these columns of a table, to find those that others refer to.
type Lookup = HashMap<Vec<u8>, usize>;

struct Finder {
    engine: Engine,
    tables: Vec<RelatedTable>,
    /// Where each row is, by its primary key. A table without one is known by all of its values.
    known: Vec<HashMap<Vec<u8>, usize>>,
    /// By table and columns.
    lookups: HashMap<(usize, Vec<usize>), Lookup>,
    count: usize,
    bytes: usize,
}

impl Session {
    /// Finds everything that belongs to the chosen rows, as it was at one moment.
    ///
    /// Only use this session to read afterwards, as it changes settings. `progress` gets the number of rows so far,
    /// and stops the search by returning `false`.
    pub async fn find_related(
        &mut self,
        chosen: &ChosenRows,
        virtual_keys: &VirtualKeys,
        mut progress: impl FnMut(usize) -> bool + Send,
    ) -> Result<Related> {
        let engine = self.engine();
        let mut catalog = self.introspect_with(&Wanted::with(&chosen.target.schema)).await?;
        catalog.set_virtual_keys(virtual_keys);
        let (mut start, mut inherited) = ((chosen.target.schema.clone(), chosen.target.table.clone()), HashSet::new());
        if engine == Engine::Postgres {
            start = self.whole_table(&start).await?;
            inherited = self.inherited_keys().await?;
        }
        let mode = match engine {
            Engine::Mysql => self.rows("SELECT @@sql_mode").await?.first().map(|row| text(row, 0)).unwrap_or_default(),
            _ => String::new(),
        };
        let mut finder = Finder::new(engine, catalog, &inherited);
        if engine == Engine::Oracle {
            for row in self.rows("SELECT owner, table_name, generation_type FROM all_tab_identity_cols").await? {
                let place = (text(&row, 0), text(&row, 1));
                let named = |table: &&mut RelatedTable| (&table.schema, &table.info.name) == (&place.0, &place.1);
                if let Some(table) = finder.tables.iter_mut().find(named) {
                    table.numbering = text(&row, 2);
                }
            }
        }
        let is_start = |table: &RelatedTable| (&table.schema, &table.info.name) == (&start.0, &start.1);
        let start = finder.tables.iter().position(is_start);
        let start = start.ok_or_else(|| DbError::query(format!("The table {} does not exist", chosen.target.table)))?;

        for sql in settings(engine) {
            self.exec(sql).await?;
        }
        let gathered = self.gather(&mut finder, start, chosen, &mut progress).await;
        let _ = self.exec("ROLLBACK").await;
        let count = gathered?;
        Ok(finder.finish(mode, (start, count)))
    }

    /// Returns how many of the chosen rows are still there.
    async fn gather(
        &mut self,
        finder: &mut Finder,
        start: usize,
        chosen: &ChosenRows,
        progress: &mut (dyn FnMut(usize) -> bool + Send),
    ) -> Result<usize> {
        let mut go_on = |finder: &Finder| match progress(finder.count) {
            true => Ok(()),
            false => Err(DbError::new(ErrorKind::Cancelled, "The search was stopped")),
        };
        for keys in chosen.keys.chunks(BATCH) {
            let conditions: Vec<_> = keys.iter().map(|key| format!("({})", key.condition(finder.engine))).collect();
            self.read(finder, start, &conditions.join(" OR "), None).await?;
        }
        let count = finder.tables[start].rows.len();

        // Those that refer to a row, step by step.
        let mut open = VecDeque::from([(start, 0..count)]);
        while let Some((table, rows)) = open.pop_front() {
            for (child, columns, target_columns) in finder.referring(table) {
                for values in finder.different(table, rows.clone(), &target_columns).chunks(BATCH) {
                    go_on(finder)?;
                    let (room, before) = (finder.room(child), finder.tables[child].rows.len());
                    let condition = finder.condition(child, &columns, values);
                    self.read(finder, child, &condition, Some(room)).await?;
                    open.push_back((child, before..finder.tables[child].rows.len()));
                    if finder.tables[child].is_cut {
                        break;
                    }
                }
            }
        }

        // Those that the rows refer to, until each of them has all that it needs.
        let mut done = vec![0; finder.tables.len()];
        loop {
            let wanted = finder.missing(&mut done);
            if wanted.is_empty() {
                return Ok(count);
            }
            for ((table, columns), values) in wanted {
                for values in values.chunks(BATCH) {
                    go_on(finder)?;
                    let condition = finder.condition(table, &columns, values);
                    let read = self.read(finder, table, &condition, None).await?;
                    if finder.bytes > 2 * MOST_BYTES {
                        return Err(DbError::query("The related rows are too large. Choose fewer rows."));
                    }
                    let place = (table, columns.clone());
                    let unknown = values.iter().filter(|values| !finder.lookups[&place].contains_key(&plain(values)));
                    let unknown: Vec<_> = unknown.cloned().collect();
                    // The server found rows whose values look different here, such as `a` for `A`. Only it knows
                    // which belong together.
                    if read.len() > values.len() - unknown.len() {
                        for values in unknown {
                            let condition = finder.condition(table, &columns, std::slice::from_ref(&values));
                            if let Some(&row) = self.read(finder, table, &condition, None).await?.first() {
                                finder.lookups.entry(place.clone()).or_default().insert(plain(&values), row);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Reads as many rows as there is room for, and notes whether there are more. Returns where they are now. Some
    /// of them can have been there before.
    async fn read(
        &mut self,
        finder: &mut Finder,
        table: usize,
        condition: &str,
        room: Option<usize>,
    ) -> Result<Vec<usize>> {
        let mut collector = Collector::new(Window::ALL);
        let query = finder.query(table, condition, room.map(|room| room + 1));
        self.fetch(&query, Window::ALL, &mut collector, false).await?;
        let mut result = collector.results.pop().unwrap_or_default();
        if let Some(room) = room.filter(|room| result.rows.len() > *room) {
            result.rows.truncate(room);
            finder.tables[table].is_cut = true;
        }
        Ok(finder.add(table, result))
    }

    /// The partitioned table that a partition belongs to. The rows of all partitions are in there.
    async fn whole_table(&mut self, (schema, table): &(String, String)) -> Result<(String, String)> {
        let text_of = |text: &str| literal(Engine::Postgres, &Value::Text(text.to_owned()));
        let sql = format!(
            "WITH RECURSIVE up (id, depth) AS (
                 SELECT c.oid, 0 FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
                 WHERE n.nspname = {} AND c.relname = {}
                 UNION ALL
                 SELECT i.inhparent, up.depth + 1
                 FROM up JOIN pg_class c ON c.oid = up.id AND c.relispartition JOIN pg_inherits i ON i.inhrelid = c.oid
             )
             SELECT n.nspname, c.relname
             FROM up JOIN pg_class c ON c.oid = up.id JOIN pg_namespace n ON n.oid = c.relnamespace
             ORDER BY up.depth DESC LIMIT 1",
            text_of(schema),
            text_of(table)
        );
        let found = self.rows(&sql).await?;
        Ok(found.first().map_or_else(|| (schema.clone(), table.clone()), |row| (text(row, 0), text(row, 1))))
    }

    /// The foreign keys that a partition has from its table, or that lead to a partition because they lead to its
    /// table. The same rows would come twice through them.
    async fn inherited_keys(&mut self) -> Result<HashSet<KeyName>> {
        // PostgreSQL 10 does not have the column yet.
        let sql = "SELECT n.nspname, c.relname, f.conname
                   FROM pg_constraint f
                   JOIN pg_class c ON c.oid = f.conrelid
                   JOIN pg_namespace n ON n.oid = c.relnamespace
                   WHERE f.contype = 'f' AND COALESCE(to_jsonb(f) ->> 'conparentid', '0') <> '0'";
        Ok(self.rows(sql).await?.iter().map(|row| (text(row, 0), text(row, 1), text(row, 2))).collect())
    }
}

/// As for a dump, with one difference: SQL Server must not make others wait only for a few rows.
fn settings(engine: Engine) -> &'static [&'static str] {
    match engine {
        Engine::SqlServer => &[
            "IF (SELECT snapshot_isolation_state FROM sys.databases WHERE database_id = DB_ID()) = 1
                 SET TRANSACTION ISOLATION LEVEL SNAPSHOT",
            "BEGIN TRANSACTION",
        ],
        _ => settings_to_read(engine),
    }
}

impl Finder {
    fn new(engine: Engine, catalog: Catalog, inherited: &HashSet<KeyName>) -> Self {
        let same = |a: &str, b: &str| if engine.is_postgres_like() { a == b } else { a.eq_ignore_ascii_case(b) };
        let tables = catalog.schemas.into_iter().flat_map(|schema| {
            let tables = schema.tables.into_iter().filter(|table| table.kind == TableKind::Table);
            tables.map(move |info| (schema.name.clone(), info))
        });
        let tables: Vec<_> = tables.collect();
        let places = |table: usize, names: &[String]| -> Option<Vec<usize>> {
            let columns = &tables[table].1.columns;
            names.iter().map(|name| columns.iter().position(|column| same(&column.name, name))).collect()
        };
        let references = |table: usize| {
            let (schema, info) = &tables[table];
            let own = info.relations().filter(|key| {
                inherited.is_empty() || !inherited.contains(&(schema.clone(), info.name.clone(), key.name.clone()))
            });
            let reference = |key: &ForeignKey| {
                let is_target = |(schema, info): &(String, Table)| {
                    same(schema, &key.target_schema) && same(&info.name, &key.target_table)
                };
                let target = tables.iter().position(is_target)?;
                // SQLite does not say which columns `REFERENCES customers` means.
                let target_columns = match key.target_columns.is_empty() {
                    true => primary_key(&tables[target].1.columns),
                    false => places(target, &key.target_columns)?,
                };
                let columns = places(table, &key.columns)?;
                let is_virtual = info.virtual_keys.contains(key);
                (columns.len() == target_columns.len()).then_some(Reference {
                    columns,
                    target,
                    target_columns,
                    is_virtual,
                })
            };
            own.filter_map(reference).collect::<Vec<_>>()
        };
        let references: Vec<_> = (0..tables.len()).map(references).collect();
        let lookups = references.iter().flatten().map(|reference| {
            let place = (reference.target, reference.target_columns.clone());
            (place, Lookup::new())
        });
        let lookups = lookups.collect();
        let known = vec![HashMap::new(); tables.len()];
        let tables = tables.into_iter().zip(references).map(|((schema, info), references)| RelatedTable {
            schema,
            info,
            columns: Vec::new(),
            references,
            rows: Vec::new(),
            numbering: String::new(),
            is_optional: false,
            is_cut: false,
        });
        Self { engine, tables: tables.collect(), known, lookups, count: 0, bytes: 0 }
    }

    fn query(&self, table: usize, condition: &str, limit: Option<usize>) -> String {
        let RelatedTable { schema, info, .. } = &self.tables[table];
        let columns: Vec<_> = info.columns.iter().map(|column| exactly(self.engine, column)).collect();
        let (columns, name) = (columns.join(", "), qualified(self.engine, schema, &info.name));
        match limit {
            None => format!("SELECT {columns} FROM {name} WHERE {condition}"),
            Some(limit) if self.engine == Engine::SqlServer => {
                format!("SELECT TOP ({limit}) {columns} FROM {name} WHERE {condition}")
            }
            Some(limit) => {
                format!("SELECT {columns} FROM {name} WHERE {condition} {}", first_rows(self.engine, limit))
            }
        }
    }

    /// Finds the rows with any of these values, as SQL.
    fn condition(&self, table: usize, columns: &[usize], values: &[Vec<Value>]) -> String {
        let sides = |column: usize, value: &Value| {
            let info = &self.tables[table].info.columns[column];
            let name = quote(self.engine, &info.name);
            match as_double(value).filter(|_| is_cut(self.engine, info)) {
                Some(value) => (name, value),
                None => sides_of_key(self.engine, &name, &info.type_name, value),
            }
        };
        if let ([column], [first, ..]) = (columns, values) {
            let name = sides(*column, &first[0]).0;
            let values: Vec<_> = values.iter().map(|values| sides(*column, &values[0]).1).collect();
            return format!("{name} IN ({})", values.join(", "));
        }
        let one = |values: &Vec<Value>| {
            let parts = columns.iter().zip(values).map(|(&column, value)| {
                let (name, value) = sides(column, value);
                format!("{name} = {value}")
            });
            format!("({})", parts.collect::<Vec<_>>().join(" AND "))
        };
        values.iter().map(one).collect::<Vec<_>>().join(" OR ")
    }

    /// How many more rows the table may get because they refer to others.
    fn room(&self, table: usize) -> usize {
        if self.bytes >= MOST_BYTES {
            return 0;
        }
        MOST_OF_TABLE.saturating_sub(self.tables[table].rows.len()).min(MOST_ROWS.saturating_sub(self.count))
    }

    /// The tables with a foreign key to this one: the columns of the key, and those that they lead to.
    fn referring(&self, target: usize) -> Vec<(usize, Vec<usize>, Vec<usize>)> {
        let all =
            self.tables.iter().enumerate().flat_map(|(table, found)| found.references.iter().map(move |r| (table, r)));
        let to_this = all.filter(|(_, reference)| reference.target == target);
        to_this.map(|(table, r)| (table, r.columns.clone(), r.target_columns.clone())).collect()
    }

    /// The values that some rows have in these columns. A row without one of them refers to nothing.
    fn different(&self, table: usize, rows: std::ops::Range<usize>, columns: &[usize]) -> Vec<Vec<Value>> {
        let mut seen = HashSet::new();
        let values = rows.filter_map(|row| picked(&self.tables[table].values(row), columns));
        values.filter(|values| seen.insert(plain(values))).collect()
    }

    /// What the new rows refer to and is not here. `done` says which rows of each table are not new.
    fn missing(&self, done: &mut [usize]) -> HashMap<(usize, Vec<usize>), Vec<Vec<Value>>> {
        let mut missing: HashMap<_, Vec<Vec<Value>>> = HashMap::new();
        let mut seen = HashSet::new();
        for (table, found) in self.tables.iter().enumerate() {
            let new = std::mem::replace(&mut done[table], found.rows.len())..found.rows.len();
            for row in new.filter(|_| !found.references.is_empty()) {
                let values = found.values(row);
                for reference in &found.references {
                    let Some(values) = picked(&values, &reference.columns) else { continue };
                    let place = (reference.target, reference.target_columns.clone());
                    let key = plain(&values);
                    if !self.lookups[&place].contains_key(&key) && seen.insert((place.clone(), key)) {
                        missing.entry(place).or_default().push(values);
                    }
                }
            }
        }
        missing
    }

    fn add(&mut self, table: usize, result: ResultSet) -> Vec<usize> {
        let found = &mut self.tables[table];
        let mut key = primary_key(&found.info.columns);
        if key.is_empty() {
            key = (0..found.info.columns.len()).collect();
        }
        found.columns = result.columns;
        let mut places = Vec::new();
        let floats = Floats::of(self.engine, found.info.columns.iter());
        for mut values in result.rows {
            floats.shorten(&mut values);
            let name = pack(&key.iter().map(|&column| values[column].clone()).collect::<Vec<_>>());
            let next = found.rows.len();
            let row = *self.known[table].entry(name).or_insert(next);
            places.push(row);
            if row < next {
                continue;
            }
            for ((_, columns), lookup) in self.lookups.iter_mut().filter(|((target, _), _)| *target == table) {
                if let Some(values) = picked(&values, columns) {
                    lookup.insert(plain(&values), row);
                }
            }
            let values = pack(&values);
            (self.count, self.bytes) = (self.count + 1, self.bytes + values.len());
            found.rows.push(Row { values, parents: Vec::new(), children: Vec::new() });
        }
        places
    }

    /// Joins the rows with each other.
    fn finish(mut self, mode: String, chosen: Place) -> Related {
        for table in 0..self.tables.len() {
            for row in 0..self.tables[table].rows.len() {
                let found = &self.tables[table];
                let values = found.values(row);
                let parent = |(index, reference): (usize, &Reference)| {
                    let lookup = &self.lookups[&(reference.target, reference.target_columns.clone())];
                    let parent = lookup.get(&plain(&picked(&values, &reference.columns)?))?;
                    Some((index, (reference.target, *parent)))
                };
                let parents: Vec<_> = found.references.iter().enumerate().filter_map(parent).collect();
                for &(index, (target, parent)) in &parents {
                    self.tables[target].rows[parent].children.push((index, (table, row)));
                }
                self.tables[table].rows[row].parents = parents;
            }
        }
        let mut related = Related { engine: self.engine, mode, tables: self.tables, chosen };
        let referring = related.referring(&HashSet::new());
        for (table, rows) in referring.iter().enumerate() {
            let own = if table == chosen.0 { chosen.1 } else { 0 };
            related.tables[table].is_optional = rows[own..].contains(&true);
        }
        related
    }
}

fn primary_key(columns: &[ColumnInfo]) -> Vec<usize> {
    columns.iter().enumerate().filter(|(_, column)| column.primary_key).map(|(index, _)| index).collect()
}

/// The values of these columns, if all of them are there.
fn picked(values: &[Value], columns: &[usize]) -> Option<Vec<Value>> {
    columns.iter().map(|&column| Some(values[column].clone()).filter(|value| *value != Value::Null)).collect()
}

/// Makes values equal that only look different because their columns have different types, such as 7 and 7.00.
fn plain(values: &[Value]) -> Vec<u8> {
    let one = |value: &Value| match value {
        Value::Number(text) if text.contains('.') && !text.contains(['e', 'E']) => {
            Value::Text(text.trim_end_matches('0').trim_end_matches('.').to_owned())
        }
        Value::Number(text) => Value::Text(text.clone()),
        value => value.clone(),
    };
    pack(&values.iter().map(one).collect::<Vec<_>>())
}
