//! Turns grid edits into SQL.

use crate::{Catalog, ColumnInfo, Engine, Origin, ResultSet, Value, value::hex};

/// The table that edits are written to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditTarget {
    pub engine: Engine,
    pub schema: String,
    pub table: String,
}

/// One pending change to a table row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowChange {
    /// Columns that are left out get their default value.
    Insert {
        values: Vec<(String, NewValue)>,
        /// One of the values is for a column that the database numbers by itself.
        sets_identity: bool,
    },
    Update {
        key: RowKey,
        set: Vec<(String, NewValue)>,
    },
    Delete {
        key: RowKey,
    },
}

/// What an update writes into a column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewValue {
    Value(Value),
    /// The default of the column, with its SQL if there is any.
    Default(Option<String>),
}

impl NewValue {
    fn to_sql(&self, engine: Engine) -> String {
        match self {
            NewValue::Value(value) => literal(engine, value),
            // SQLite only knows `DEFAULT VALUES`, and no default for a single column.
            NewValue::Default(sql) if engine == Engine::Sqlite => {
                sql.as_ref().map_or_else(|| "NULL".into(), |sql| format!("({sql})"))
            }
            NewValue::Default(_) => "DEFAULT".into(),
        }
    }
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
    pub fn new<'a>(row: impl Iterator<Item = (&'a ColumnInfo, &'a Value)> + Clone) -> Self {
        let pairs = || row.clone().map(|(c, v)| (c, (c.name.clone(), v.clone())));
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
    pub fn to_sql(&self, target: &EditTarget) -> String {
        let engine = target.engine;
        let table = qualified(engine, &target.schema, &target.table);
        match self {
            RowChange::Insert { values, .. } if values.is_empty() => match engine {
                Engine::Mysql => format!("INSERT INTO {table} () VALUES ()"),
                _ => format!("INSERT INTO {table} DEFAULT VALUES"),
            },
            RowChange::Insert { values, sets_identity } => {
                let values = values.iter().map(|(n, v)| (n.as_str(), v.to_sql(engine)));
                insert(engine, &table, values, *sets_identity)
            }
            RowChange::Update { key, set } => {
                let set: Vec<String> =
                    set.iter().map(|(n, v)| format!("{} = {}", quote(engine, n), v.to_sql(engine))).collect();
                format!("UPDATE {table} SET {} WHERE {}", set.join(", "), key.condition(engine))
            }
            RowChange::Delete { key } => format!("DELETE FROM {table} WHERE {}", key.condition(engine)),
        }
    }
}

pub(crate) fn insert<'a>(
    engine: Engine,
    table: &str,
    values: impl Iterator<Item = (&'a str, String)>,
    sets_identity: bool,
) -> String {
    let (names, values): (Vec<_>, Vec<_>) = values.map(|(name, value)| (quote(engine, name), value)).unzip();
    // Otherwise PostgreSQL refuses numbers for a column that is always numbered by itself.
    let overriding = if sets_identity && engine == Engine::Postgres { " OVERRIDING SYSTEM VALUE" } else { "" };
    format!("INSERT INTO {table} ({}){overriding} VALUES ({})", names.join(", "), values.join(", "))
}

pub fn quote(engine: Engine, name: &str) -> String {
    match engine {
        Engine::Mysql => format!("`{}`", name.replace('`', "``")),
        Engine::Postgres | Engine::Sqlite | Engine::Redis | Engine::DynamoDb => {
            format!("\"{}\"", name.replace('"', "\"\""))
        }
    }
}

pub fn qualified(engine: Engine, schema: &str, table: &str) -> String {
    // Its schema is only the region. What stands there in a statement is a table and its index.
    if engine == Engine::DynamoDb {
        return quote(engine, table);
    }
    format!("{}.{}", quote(engine, schema), quote(engine, table))
}

/// Writes a value as an SQL literal.
pub fn literal(engine: Engine, value: &Value) -> String {
    match value {
        Value::Null => "NULL".into(),
        Value::Number(text) if crate::value::is_plain_number(text) => text.clone(),
        // SQLite has no name for infinity, but reads a number that is too large as one.
        Value::Number(text) if engine == Engine::Sqlite && text == "inf" => "9e999".into(),
        Value::Number(text) if engine == Engine::Sqlite && text == "-inf" => "-9e999".into(),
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

/// Finds the table behind the result of a query, if its rows can be edited, and
/// the table column behind each result column.
///
/// That takes a query on one table, and a result with the whole primary key: every
/// change has to find its row again.
pub fn query_target(
    sql: &str,
    result: &ResultSet,
    engine: Engine,
    catalog: &Catalog,
) -> Option<(EditTarget, Vec<Option<ColumnInfo>>)> {
    let relation = rdg_sql::single_table(sql, engine.dialect())?;
    let Origin { schema, table, .. } = result.columns.iter().find_map(|c| c.origin.as_ref())?;
    // Through a view, SQLite reports the tables that the view reads.
    if !relation.name.eq_ignore_ascii_case(table) {
        return None;
    }
    let schema = catalog.schemas.iter().find(|s| s.name == *schema)?;
    let table = schema.tables.iter().find(|t| t.name == *table && !t.kind.is_view())?;

    // In `SELECT id, name, name` only the first `name` can be edited.
    let mut left: Vec<&ColumnInfo> = table.columns.iter().collect();
    let columns = result.columns.iter().map(|column| {
        let origin = column.origin.as_ref()?;
        let position = left.iter().position(|info| info.name == origin.column)?;
        Some(left.swap_remove(position).clone())
    });
    let columns: Vec<_> = columns.collect();
    let has_key = table.columns.iter().any(|c| c.primary_key) && !left.iter().any(|c| c.primary_key);
    let target = EditTarget { engine, schema: schema.name.clone(), table: table.name.clone() };
    has_key.then_some((target, columns))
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

pub(crate) fn push_clauses(sql: &mut String, filter: &str, order: &str) {
    for (keyword, clause) in [("WHERE", filter.trim()), ("ORDER BY", order.trim())] {
        if !clause.is_empty() {
            sql.push_str(&format!("\n{keyword} {clause}"));
        }
    }
}
