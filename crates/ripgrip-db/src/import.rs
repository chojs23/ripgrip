//! Puts the records of a file into a table.

use std::path::PathBuf;

use crate::{
    ColumnInfo, Engine, Table, Value, clickhouse,
    copy::{Family, is_datetime, mssql_time},
    edit, oracle,
    records::{Layout, Record},
    value::unhex,
};

/// One statement takes up to this many rows, or this much text. Larger ones are hardly
/// faster, and servers limit their size.
pub(crate) const BATCH_ROWS: usize = 500;
pub(crate) const BATCH_BYTES: usize = 256 << 10;

/// The same for a database that is filled, as rows and bytes.
///
/// Newer versions of ClickHouse wait 50 ms for more rows before they answer, however many they have got.
pub(crate) fn batch(engine: Engine) -> (usize, usize) {
    if engine == Engine::ClickHouse { (20_000, 4 << 20) } else { (BATCH_ROWS, BATCH_BYTES) }
}

/// How many rows of a table one `INSERT` can have. DuckDB looks for the row that another one refers to before any of the
/// statement is there.
pub(crate) fn rows_together(engine: Engine, schema: &str, table: &Table) -> usize {
    let refers_to_itself =
        table.foreign_keys.iter().any(|key| (key.target_schema.as_str(), &key.target_table) == (schema, &table.name));
    match engine {
        // Before version 23, a statement takes one row.
        Engine::Oracle => 1,
        Engine::DuckDb if refers_to_itself => 1,
        _ => BATCH_ROWS,
    }
}

#[derive(Debug, Clone)]
pub struct Import {
    pub path: PathBuf,
    pub layout: Layout,
    /// All fields of the file, as they were when the user chose from them.
    pub fields: Vec<String>,
    pub schema: String,
    pub table: String,
    /// Makes the table. Empty if it is there.
    pub create: Vec<String>,
    /// The columns to fill, each with the position of its field in the file.
    pub columns: Vec<(ColumnInfo, usize)>,
    /// Empty fields become NULL. Otherwise they are an empty text, as if in quotes.
    pub empty_is_null: bool,
}

impl Import {
    /// The start of an `INSERT`, up to the rows.
    pub(crate) fn head(&self, engine: Engine) -> String {
        let table = self.table_name(engine);
        let names: Vec<String> = self.columns.iter().map(|(column, _)| edit::quote(engine, &column.name)).collect();
        format!("INSERT INTO {table} ({}) VALUES ", names.join(", "))
    }

    /// The start of an `INSERT` into a table that only this statement knows, with the same types.
    pub(crate) fn head_of_trial(&self) -> String {
        let columns = self.columns.iter().enumerate();
        let columns = columns.map(|(index, (column, _))| format!("c{index} {}", column.type_name));
        format!("DECLARE @trial TABLE ({}); INSERT INTO @trial VALUES ", columns.collect::<Vec<_>>().join(", "))
    }

    /// The same for DuckDB, where it is a table of this session.
    pub(crate) fn create_trial(&self) -> String {
        let columns = self.columns.iter().enumerate();
        let columns = columns.map(|(index, (column, _))| format!("c{index} {}", column.type_name));
        format!("CREATE OR REPLACE TEMP TABLE ripgrip_trial ({})", columns.collect::<Vec<_>>().join(", "))
    }

    pub(crate) fn table_name(&self, engine: Engine) -> String {
        edit::qualified(engine, &self.schema, &self.table)
    }

    /// Why a value of this row has no place in its column, if the server would not say so.
    pub(crate) fn misfit(&self, engine: Engine, record: &Record) -> Option<String> {
        self.columns.iter().filter(|_| engine == Engine::ClickHouse).find_map(|(column, field)| {
            let value = Value::Text(record[*field].clone()?);
            clickhouse::misfit(&column.name, &column.type_name, &value)
        })
    }

    pub(crate) fn row(&self, engine: Engine, record: &Record) -> String {
        let values = self.columns.iter().map(|(column, field)| match &record[*field] {
            Some(text) => value(engine, column, text),
            None if self.empty_is_null => "NULL".into(),
            None => "''".into(),
        });
        format!("({})", values.collect::<Vec<_>>().join(", "))
    }
}

/// Finds the PostgreSQL sequences that number the filled columns, each with its column.
///
/// Such a column is an identity, or its default takes the next number of a sequence.
/// Sequences that count down are left out, as the largest number does not matter there.
pub(crate) fn sequences(table: &str, columns: &[&str]) -> String {
    let literal = |text: &str| edit::literal(Engine::Postgres, &Value::Text(text.to_owned()));
    let names: Vec<String> = columns.iter().map(|name| literal(name)).collect();
    format!(
        "SELECT a.attname, s.seqrelid::regclass::text
         FROM pg_attribute a
         CROSS JOIN LATERAL (
             SELECT pg_get_serial_sequence({table}, a.attname)::regclass::oid AS id
             UNION
             SELECT d.refobjid
             FROM pg_attrdef f
             JOIN pg_depend d ON d.classid = 'pg_attrdef'::regclass AND d.objid = f.oid
             WHERE f.adrelid = a.attrelid AND f.adnum = a.attnum AND d.refclassid = 'pg_class'::regclass
         ) used
         JOIN pg_sequence s ON s.seqrelid = used.id AND s.seqincrement > 0
         WHERE a.attrelid = {table}::regclass AND a.attname IN ({})
             AND a.atttypid IN ('int2'::regtype, 'int4'::regtype, 'int8'::regtype)",
        names.join(", "),
        table = literal(table)
    )
}

/// Columns that hold yes or no as a number.
pub(crate) fn is_flag(engine: Engine, type_name: &str) -> bool {
    let name = type_name.to_ascii_lowercase();
    !engine.is_postgres_like() && (name.starts_with("bool") || matches!(&*name, "tinyint(1)" | "bit(1)" | "number(1)"))
}

/// The database turns text into the type of the column. It only needs help where files
/// write a value in another way.
pub(crate) fn value(engine: Engine, column: &ColumnInfo, text: &str) -> String {
    let type_name = column.type_name.to_ascii_lowercase();
    let shapes: &[&str] = match engine {
        Engine::Mysql => &["point", "line", "polygon", "vector", "bit", "geom"],
        Engine::SqlServer => &["geometry", "geography", "hierarchyid"],
        Engine::Oracle => &["raw"],
        _ => &[],
    };
    let binary = ["blob", "binary", "bytea", "varbyte", "image"];
    // An `enum` can have such a word among its values.
    let base = type_name.split('(').next().unwrap_or_default();
    let is_binary = binary.iter().chain(shapes).any(|name| base.contains(name));
    if let Some(bytes) = text.strip_prefix("0x").filter(|_| is_binary).and_then(unhex) {
        return edit::literal(engine, &Value::Bytes(bytes));
    }
    // As a text, it would be the bits of the letters.
    if engine == Engine::Mysql && base == "bit" && text.parse::<u64>().is_ok() {
        return text.to_owned();
    }
    if engine == Engine::Sqlite && matches!(text, "inf" | "-inf") && Family::of(engine, &type_name).is_number() {
        return edit::literal(engine, &Value::Number(text.to_owned()));
    }
    let is_flag = is_flag(engine, &type_name);
    match text.to_ascii_lowercase().as_str() {
        "true" if is_flag => "1".into(),
        "false" if is_flag => "0".into(),
        _ if engine == Engine::SqlServer && Family::of(engine, &type_name).is_time() => {
            edit::literal(engine, &Value::Text(mssql_time(text, is_datetime(&type_name))))
        }
        _ if engine == Engine::Oracle => {
            edit::literal_of(engine, &column.type_name, &Value::Text(oracle::time(&column.type_name, text)))
        }
        _ if engine == Engine::Redshift => {
            edit::literal(engine, &edit::super_value(&type_name, Value::Text(text.to_owned())))
        }
        _ => edit::literal(engine, &Value::Text(text.to_owned())),
    }
}
