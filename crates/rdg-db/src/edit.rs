//! Turns grid edits into SQL.

use crate::{ColumnInfo, Engine, Value, value::hex};

/// One pending change to a table row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowChange {
    /// Columns that are left out get their default value.
    Insert {
        values: Vec<(String, Value)>,
    },
    Update {
        key: RowKey,
        set: Vec<(String, Value)>,
    },
    Delete {
        key: RowKey,
    },
}

/// The column values that pick out exactly one row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowKey {
    columns: Vec<(String, Value)>,
    /// No primary key: every column is compared, as text.
    ///
    /// This can match duplicate rows. [`crate::Session::apply`] therefore undoes
    /// the whole submit when a statement changes more or fewer rows than one.
    whole_row: bool,
}

impl RowKey {
    pub fn new(columns: &[ColumnInfo], row: &[Value]) -> Self {
        let pairs = || columns.iter().zip(row).map(|(c, v)| (c, (c.name.clone(), v.clone())));
        let primary: Vec<_> = pairs().filter(|(c, _)| c.primary_key).map(|(_, pair)| pair).collect();
        if primary.is_empty() {
            Self { columns: pairs().map(|(_, pair)| pair).collect(), whole_row: true }
        } else {
            Self { columns: primary, whole_row: false }
        }
    }

    fn condition(&self, engine: Engine) -> String {
        let conditions: Vec<String> = self
            .columns
            .iter()
            .map(|(name, value)| {
                let (name, literal) = (quote(engine, name), literal(engine, value));
                match (value, engine) {
                    (Value::Null, _) => format!("{name} IS NULL"),
                    // Types like json have no equality operator in Postgres.
                    (_, Engine::Postgres) if self.whole_row => {
                        format!("{name}::text = {literal_text}", literal_text = text_literal(engine, value))
                    }
                    _ => format!("{name} = {literal}"),
                }
            })
            .collect();
        conditions.join(" AND ")
    }
}

impl RowChange {
    pub fn to_sql(&self, engine: Engine, schema: &str, table: &str) -> String {
        let table = qualified(engine, schema, table);
        match self {
            RowChange::Insert { values } if values.is_empty() => match engine {
                Engine::Mysql => format!("INSERT INTO {table} () VALUES ()"),
                _ => format!("INSERT INTO {table} DEFAULT VALUES"),
            },
            RowChange::Insert { values } => insert(engine, &table, values.iter().map(|(n, v)| (n.as_str(), v))),
            RowChange::Update { key, set } => {
                let set: Vec<String> =
                    set.iter().map(|(n, v)| format!("{} = {}", quote(engine, n), literal(engine, v))).collect();
                format!("UPDATE {table} SET {} WHERE {}", set.join(", "), key.condition(engine))
            }
            RowChange::Delete { key } => format!("DELETE FROM {table} WHERE {}", key.condition(engine)),
        }
    }
}

pub(crate) fn insert<'a>(engine: Engine, table: &str, values: impl Iterator<Item = (&'a str, &'a Value)>) -> String {
    let (names, values): (Vec<_>, Vec<_>) = values.map(|(n, v)| (quote(engine, n), literal(engine, v))).unzip();
    format!("INSERT INTO {table} ({}) VALUES ({})", names.join(", "), values.join(", "))
}

pub fn quote(engine: Engine, name: &str) -> String {
    match engine {
        Engine::Mysql => format!("`{}`", name.replace('`', "``")),
        Engine::Postgres | Engine::Sqlite => format!("\"{}\"", name.replace('"', "\"\"")),
    }
}

pub fn qualified(engine: Engine, schema: &str, table: &str) -> String {
    format!("{}.{}", quote(engine, schema), quote(engine, table))
}

/// Writes a value as an SQL literal.
pub fn literal(engine: Engine, value: &Value) -> String {
    match value {
        Value::Null => "NULL".into(),
        Value::Number(text) if crate::value::is_plain_number(text) => text.clone(),
        Value::Bytes(bytes) if engine != Engine::Postgres => format!("X'{}'", hex(bytes)),
        _ => text_literal(engine, value),
    }
}

fn text_literal(engine: Engine, value: &Value) -> String {
    let text = match value {
        Value::Null => return "NULL".into(),
        Value::Number(text) | Value::Text(text) => text.replace('\'', "''"),
        Value::Bytes(bytes) => format!("\\x{}", hex(bytes)),
    };
    // Sessions never turn on NO_BACKSLASH_ESCAPES, so MySQL always reads `\` as an escape.
    if engine == Engine::Mysql { format!("'{}'", text.replace('\\', "\\\\")) } else { format!("'{text}'") }
}

/// The query behind a data tab. `filter` and `order` are SQL the user typed.
///
/// They go on lines of their own, so a trailing `-- comment` cannot swallow the
/// rest of the query.
pub fn table_query(engine: Engine, schema: &str, table: &str, filter: &str, order: &str) -> String {
    let mut sql = format!("SELECT * FROM {}", qualified(engine, schema, table));
    push_clauses(&mut sql, filter, order);
    sql
}

pub fn count_query(engine: Engine, schema: &str, table: &str, filter: &str) -> String {
    let mut sql = format!("SELECT COUNT(*) FROM {}", qualified(engine, schema, table));
    push_clauses(&mut sql, filter, "");
    sql
}

fn push_clauses(sql: &mut String, filter: &str, order: &str) {
    for (keyword, clause) in [("WHERE", filter.trim()), ("ORDER BY", order.trim())] {
        if !clause.is_empty() {
            sql.push_str(&format!("\n{keyword} {clause}"));
        }
    }
}
