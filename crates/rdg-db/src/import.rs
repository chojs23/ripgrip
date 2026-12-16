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

impl Import {
    /// The start of an `INSERT`, up to the rows.
    pub(crate) fn head(&self, engine: Engine) -> String {
        let table = edit::qualified(engine, &self.schema, &self.table);
        let names: Vec<String> = self.columns.iter().map(|(column, _)| edit::quote(engine, &column.name)).collect();
        format!("INSERT INTO {table} ({}) VALUES ", names.join(", "))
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
