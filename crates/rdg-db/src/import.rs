//! Puts the records of a file into a table.

use std::path::PathBuf;

use crate::{
    ColumnInfo, Engine, Value,
    csv::{CsvFormat, Record},
    edit,
    value::unhex,
};

/// One statement takes up to this many rows, or this much text. Larger ones are hardly
/// faster, and servers limit their size.
pub(crate) const BATCH_ROWS: usize = 500;
pub(crate) const BATCH_BYTES: usize = 256 << 10;

#[derive(Debug, Clone)]
pub struct Import {
    pub path: PathBuf,
    pub format: CsvFormat,
    pub schema: String,
    pub table: String,
    /// The columns to fill, each with the position of its field in the file.
    pub columns: Vec<(ColumnInfo, usize)>,
    /// Empty fields become NULL. Otherwise they are an empty text, as if in quotes.
    pub empty_is_null: bool,
}

/// What an import has done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    pub rows: usize,
    /// Why the next new row may get a number that a row of the file already has.
    pub warning: Option<String>,
}

impl Import {
    /// The start of an `INSERT`, up to the rows.
    pub(crate) fn head(&self, engine: Engine) -> String {
        let table = self.table_name(engine);
        let names: Vec<String> = self.columns.iter().map(|(column, _)| edit::quote(engine, &column.name)).collect();
        format!("INSERT INTO {table} ({}) VALUES ", names.join(", "))
    }

    /// Finds the PostgreSQL sequences that number the filled columns, each with its column.
    ///
    /// Such a column is an identity, or its default takes the next number of a sequence.
    /// Sequences that count down are left out, as the largest number does not matter there.
    pub(crate) fn sequences(&self) -> String {
        let table = edit::literal(Engine::Postgres, &Value::Text(self.table_name(Engine::Postgres)));
        let names = self.columns.iter().map(|(column, _)| Value::Text(column.name.clone()));
        let names: Vec<String> = names.map(|name| edit::literal(Engine::Postgres, &name)).collect();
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
            names.join(", ")
        )
    }

    pub(crate) fn table_name(&self, engine: Engine) -> String {
        edit::qualified(engine, &self.schema, &self.table)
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

/// The database turns text into the type of the column. It only needs help where files
/// write a value in another way.
fn value(engine: Engine, column: &ColumnInfo, text: &str) -> String {
    let type_name = column.type_name.to_ascii_lowercase();
    let is_binary = ["blob", "binary", "bytea"].iter().any(|name| type_name.contains(name));
    if let Some(bytes) = text.strip_prefix("0x").filter(|_| is_binary).and_then(unhex) {
        return edit::literal(engine, &Value::Bytes(bytes));
    }
    let is_flag = engine != Engine::Postgres && (type_name.starts_with("bool") || type_name == "tinyint(1)");
    match text.to_ascii_lowercase().as_str() {
        "true" if is_flag => "1".into(),
        "false" if is_flag => "0".into(),
        _ => edit::literal(engine, &Value::Text(text.to_owned())),
    }
}
