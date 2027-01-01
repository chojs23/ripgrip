//! Writes the rows into an SQL file.

use std::{
    fs::File,
    io::{BufWriter, Write},
    path::Path,
};

use super::{Choice, Masking, Place, Related, RelatedTable, mask::Mask, order::Order, places};
use crate::{
    Engine, Outcome, Value,
    complete::identifier,
    document::is_json_document,
    dump::Modes,
    edit::{RowKey, literal, literal_of, overriding, qualified, quote},
    error::Result,
    import::{BATCH_BYTES, rows_together},
    structure::name_inside,
    unfinished::Unfinished,
};

impl Related {
    /// Writes a file that adds the rows to another database, or changes nothing if one of them does not fit.
    pub fn write(&self, choice: &Choice, path: &Path) -> Result<Outcome> {
        let file = Unfinished::new(path)?;
        let mut out = BufWriter::new(File::create(file.part())?);
        let count = self.write_rows(choice, &mut out)?;
        out.into_inner().map_err(|error| error.into_error())?.sync_all()?;
        file.keep()?;
        Ok(Outcome { count, warning: None })
    }

    fn write_rows(&self, choice: &Choice, out: &mut impl Write) -> Result<usize> {
        let engine = self.engine;
        let included = self.included(&choice.left_out);
        let order = self.order(&included);
        let start = &self.tables[self.chosen.0].info.name;
        // A name can hold a line break. What follows it must not turn into SQL.
        writeln!(
            out,
            "-- Rows of {} and what belongs to them, from {}\n",
            start.replace(['\n', '\r'], " "),
            engine.label()
        )?;
        for sql in settings_to_run(engine) {
            writeln!(out, "{sql};")?;
        }
        if engine == Engine::Mysql {
            // As in a dump: rows can hold what a strict server refuses, such as the date 0000-00-00.
            let mode = Modes::new(self.mode.clone()).lax;
            writeln!(out, "SET sql_mode = {};", literal(engine, &Value::Text(mode)))?;
        }
        writeln!(out)?;

        let mut writer =
            Writer { related: self, choice, order: &order, names: self.names(&included), mask: Mask::default() };
        for rows in order.rows.chunk_by(|a, b| a.0 == b.0) {
            writer.insert(rows, out)?;
        }
        for &place in order.rows.iter().filter(|place| order.late.contains_key(place)) {
            writer.fill_in(place, out)?;
        }
        writer.move_counters(&included, out)?;
        writeln!(out, "COMMIT;")?;
        Ok(order.rows.len())
    }

    /// The names of the tables as SQL. Without a schema, the file can be run in any.
    fn names(&self, included: &[Vec<bool>]) -> Vec<String> {
        let mut schemas: Vec<_> = places(included).map(|(table, _)| &self.tables[table].schema).collect();
        schemas.dedup();
        let is_one = schemas.iter().all(|schema| *schema == schemas[0]);
        let name = |table: &RelatedTable| match is_one {
            true => name_inside(self.engine, &table.schema, &table.info.name),
            false => qualified(self.engine, &table.schema, &table.info.name),
        };
        self.tables.iter().map(name).collect()
    }
}

/// Unlike those of a dump, these leave the check of the foreign keys on: the rows are in the right order, and a missing one
/// should not go unnoticed.
fn settings_to_run(engine: Engine) -> &'static [&'static str] {
    match engine {
        Engine::Postgres => &[
            "BEGIN",
            "SET LOCAL client_encoding = 'UTF8'",
            "SET LOCAL standard_conforming_strings = on",
            "SET LOCAL intervalstyle = 'postgres'",
            "SET LOCAL xmloption = content",
            "SET CONSTRAINTS ALL DEFERRED",
        ],
        Engine::Cockroach => &["BEGIN", "SET LOCAL client_encoding = 'UTF8'"],
        Engine::Mysql => &["SET NAMES utf8mb4", "SET time_zone = '+00:00'", "START TRANSACTION"],
        Engine::Sqlite => &["BEGIN", "PRAGMA defer_foreign_keys = ON"],
        Engine::DuckDb => &["BEGIN"],
        // The language of a login can swap day and month.
        Engine::SqlServer => &["SET XACT_ABORT ON", "SET DATEFORMAT ymd", "BEGIN TRANSACTION"],
        Engine::Redshift | Engine::ClickHouse | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => &[],
    }
}

struct Writer<'a> {
    related: &'a Related,
    choice: &'a Choice,
    order: &'a Order,
    names: Vec<String>,
    mask: Mask,
}

impl Writer<'_> {
    fn engine(&self) -> Engine {
        self.related.engine
    }

    /// The end of a statement, or of several.
    fn end(&self) -> &'static str {
        if self.engine() == Engine::SqlServer { "\nGO\n" } else { ";\n" }
    }

    /// Adds rows of one table.
    fn insert(&mut self, rows: &[Place], out: &mut impl Write) -> Result<()> {
        let engine = self.engine();
        let related = self.related;
        let table = rows[0].0;
        let info = &related.tables[table].info;
        let written: Vec<usize> = (0..info.columns.len()).filter(|&column| !info.columns[column].generated).collect();
        let columns: Vec<_> = written.iter().map(|&column| identifier(engine, &info.columns[column].name)).collect();
        let Some(first) = columns.first() else { return Ok(()) };
        let name = &self.names[table].clone();
        let has_key = info.columns.iter().any(|column| column.primary_key);
        let head = format!("INSERT INTO {name} ({}){} VALUES", columns.join(", "), overriding(engine));
        let is_numbered = engine == Engine::SqlServer && info.columns.iter().any(|column| column.identity);
        let skips = self.choice.skips_existing;
        // It has no words for this, so each row asks by itself.
        let asks = skips && has_key && engine == Engine::SqlServer;
        let tail = match engine {
            _ if !skips || asks => String::new(),
            // `INSERT IGNORE` would also hide other errors, such as a missing row that this one refers to.
            Engine::Mysql => format!("\nON DUPLICATE KEY UPDATE {first} = {name}.{first}"),
            Engine::SqlServer => String::new(),
            // It refuses this where nothing can be in conflict.
            Engine::DuckDb if !has_key && !info.indexes.iter().any(|index| index.unique) => String::new(),
            _ => "\nON CONFLICT DO NOTHING".to_owned(),
        };

        if is_numbered {
            writeln!(out, "SET IDENTITY_INSERT {name} ON\nGO\n")?;
        }
        let most = rows_together(engine, &related.tables[table].schema, info);
        let (mut batch, mut size) = (0, 0);
        for &(_, row) in rows {
            let values = self.values((table, row));
            let texts: Vec<_> = written
                .iter()
                .map(|&column| literal_of(engine, &info.columns[column].type_name, &values[column]))
                .collect();
            let texts = texts.join(", ");
            size += texts.len();
            if asks {
                let key = RowKey::new(info.columns.iter().zip(&values)).condition(engine);
                writeln!(out, "IF NOT EXISTS (SELECT 1 FROM {name} WHERE {key})\n    {head} ({texts});")?;
            } else {
                write!(out, "{}({texts})", if batch == 0 { format!("{head}\n") } else { ",\n".into() })?;
            }
            batch += 1;
            if batch == most || size >= BATCH_BYTES {
                writeln!(out, "{tail}{}", self.end())?;
                (batch, size) = (0, 0);
            }
        }
        if batch > 0 {
            writeln!(out, "{tail}{}", self.end())?;
        }
        if is_numbered {
            writeln!(out, "SET IDENTITY_INSERT {name} OFF\nGO\n")?;
        }
        Ok(())
    }

    /// The values as they are written.
    fn values(&mut self, (table, row): Place) -> Vec<Value> {
        let related = self.related;
        let found = &related.tables[table];
        let mut values = found.values(row);
        for (column, value) in values.iter_mut().enumerate() {
            if *value == Value::Null || !self.choice.masked.contains(&(table, column)) {
                continue;
            }
            *value = match (related.masking(table, column), &value) {
                // With other letters, it would be no JSON any more, and some servers check that.
                (Some(Masking::Scramble), Value::Text(text)) if is_json_document(text) => {
                    Value::Text(if text.trim_start().starts_with('[') { "[]" } else { "{}" }.into())
                }
                (Some(Masking::Scramble), Value::Text(text)) => {
                    Value::Text(self.mask.hide(text, length(&found.info.columns[column].type_name)))
                }
                (Some(_), _) => Value::Null,
                (None, _) => continue,
            };
        }
        let late = self.order.late.get(&(table, row)).into_iter().flatten();
        late.flat_map(|&reference| found.emptied(reference)).for_each(|column| values[column] = Value::Null);
        values
    }

    /// Lets a row refer to another one that is there by now.
    fn fill_in(&mut self, place: Place, out: &mut impl Write) -> Result<()> {
        let engine = self.engine();
        let related = self.related;
        let found = &related.tables[place.0];
        let (old, new) = (self.values(place), found.values(place.1));
        let columns = self.order.late[&place].iter().flat_map(|&reference| found.emptied(reference));
        let mut columns: Vec<_> = columns.collect();
        columns.sort_unstable();
        columns.dedup();
        let name = |column: usize| quote(engine, &found.info.columns[column].name);
        let set: Vec<_> =
            columns.iter().map(|&column| format!("{} = {}", name(column), literal(engine, &new[column]))).collect();
        // A row that was there before has a value of its own.
        let mut conditions = vec![RowKey::new(found.info.columns.iter().zip(&old)).condition(engine)];
        if found.info.columns.iter().any(|column| column.primary_key) {
            conditions.extend(columns.iter().map(|&column| format!("{} IS NULL", name(column))));
        }
        let (table, end) = (&self.names[place.0], self.end());
        writeln!(out, "UPDATE {table} SET {} WHERE {}{end}", set.join(", "), conditions.join(" AND "))?;
        Ok(())
    }

    /// These would give new rows the numbers of the ones here. The others see the numbers for themselves.
    fn move_counters(&self, included: &[Vec<bool>], out: &mut impl Write) -> Result<()> {
        if !matches!(self.engine(), Engine::Postgres | Engine::Cockroach | Engine::DuckDb) {
            return Ok(());
        }
        let tables = self.related.tables.iter().enumerate().filter(|(table, _)| included[*table].contains(&true));
        for (table, found) in tables {
            let is_numbered = |default: &String| default.starts_with("nextval(");
            let numbered = found
                .info
                .columns
                .iter()
                .filter(|column| column.identity || column.default.as_ref().is_some_and(is_numbered));
            for column in numbered {
                let text = |text: &str| literal(self.engine(), &Value::Text(text.to_owned()));
                let usual = format!("{}_{}_seq", found.info.name, column.name);
                let is_shared = column.default.as_ref().is_some_and(|default| !default.contains(&usual));
                let (table, name) = (&self.names[table], identifier(self.engine(), &column.name));
                if self.engine() == Engine::DuckDb {
                    let next = column.default.as_deref().unwrap_or_default();
                    let sequence = next.trim_start_matches("nextval(").trim_end_matches(')');
                    writeln!(out, "SELECT setval({sequence}, GREATEST(max({name}), {next})) FROM {table};")?;
                    continue;
                }
                if is_shared && self.engine() == Engine::Postgres {
                    // The sequence belongs to no column, and can be in another schema where the file is run.
                    let columns = "SELECT attrelid, attnum FROM pg_attribute";
                    let default = format!(
                        "SELECT d.refobjid::regclass AS sequence FROM pg_attrdef f\n    \
                         JOIN pg_depend d ON d.classid = 'pg_attrdef'::regclass AND d.objid = f.oid\n    \
                         JOIN pg_sequence s ON d.refclassid = 'pg_class'::regclass AND s.seqrelid = d.refobjid\n    \
                         WHERE (f.adrelid, f.adnum) IN ({columns} WHERE attrelid = {}::regclass AND attname = {})",
                        text(table),
                        text(&column.name)
                    );
                    writeln!(
                        out,
                        "SELECT setval(sequence, GREATEST(max({name}), nextval(sequence))) FROM {table}, (\n    \
                         {default}\n) used GROUP BY sequence;"
                    )?;
                    continue;
                }
                let sequence = format!("pg_get_serial_sequence({}, {})", text(table), text(&column.name));
                writeln!(out, "SELECT setval({sequence}, GREATEST(max({name}), nextval({sequence}))) FROM {table};")?;
            }
        }
        writeln!(out)?;
        Ok(())
    }
}

/// How many characters a type takes, such as 20 for `varchar(20)`.
fn length(type_name: &str) -> Option<usize> {
    type_name.split_once('(')?.1.split(')').next()?.trim().parse().ok()
}
