//! Turns grid edits into SQL.

use crate::{
    Catalog, Column, ColumnInfo, Engine, Origin, ResultSet, Value, ValueKind,
    document::{Node, is_json_document, json_problem},
    value::{hex, unhex},
};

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
    columns: Vec<KeyColumn>,
    /// No primary key: every column is compared, as text.
    ///
    /// This can match duplicate rows. [`crate::Session::apply`] therefore undoes
    /// the whole submit when a statement changes more or fewer rows than one.
    whole_row: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct KeyColumn {
    name: String,
    type_name: String,
    value: Value,
}

impl RowKey {
    pub fn new<'a>(row: impl Iterator<Item = (&'a ColumnInfo, &'a Value)> + Clone) -> Self {
        let column = |(info, value): (&ColumnInfo, &Value)| KeyColumn {
            name: info.name.clone(),
            type_name: info.type_name.clone(),
            value: value.clone(),
        };
        let primary: Vec<_> = row.clone().filter(|(info, _)| info.primary_key).map(column).collect();
        if primary.is_empty() {
            Self { columns: row.map(column).collect(), whole_row: true }
        } else {
            Self { columns: primary, whole_row: false }
        }
    }

    fn condition(&self, engine: Engine) -> String {
        let conditions: Vec<String> = self
            .columns
            .iter()
            .map(|KeyColumn { name, type_name, value }| {
                let (name, literal) = (quote(engine, name), literal(engine, value));
                match (value, engine) {
                    (Value::Null, _) => format!("{name} IS NULL"),
                    // Types like json have no equality operator in Postgres.
                    (_, Engine::Postgres) if self.whole_row => {
                        format!("{name}::text = {literal_text}", literal_text = text_literal(engine, value))
                    }
                    // These cannot be compared as they are.
                    (_, Engine::SqlServer) => match type_name.as_str() {
                        "xml" | "text" | "ntext" => format!("CAST({name} AS nvarchar(max)) = {literal}"),
                        "image" | "geography" | "geometry" => format!("CAST({name} AS varbinary(max)) = {literal}"),
                        _ => format!("{name} = {literal}"),
                    },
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
        if engine == Engine::DynamoDb {
            return self.to_partiql(&table);
        }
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

    /// An item does not have to have an attribute, so one without a value is left out.
    fn to_partiql(&self, table: &str) -> String {
        let engine = Engine::DynamoDb;
        let value = |value: &NewValue| match value {
            NewValue::Value(value) if *value != Value::Null => Some(Node::from(value)),
            _ => None,
        };
        match self {
            RowChange::Insert { values, .. } => {
                let item = values.iter().filter_map(|(name, new)| Some((name.clone(), value(new)?))).collect();
                format!("INSERT INTO {table} VALUE {}", Node::Map(item).to_partiql())
            }
            RowChange::Update { key, set } => {
                let set = set.iter().map(|(name, new)| match value(new) {
                    Some(node) => format!("SET {} = {}", quote(engine, name), node.to_partiql()),
                    None => format!("REMOVE {}", quote(engine, name)),
                });
                format!("UPDATE {table} {} WHERE {}", set.collect::<Vec<_>>().join(" "), key.condition(engine))
            }
            RowChange::Delete { key } => format!("DELETE FROM {table} WHERE {}", key.condition(engine)),
        }
    }
}

// ----------------------------------------------------------------------------
// Cells without a type of the column
// ----------------------------------------------------------------------------

/// The type that a cell has to keep. `old` is the value that was loaded, if there was one.
///
/// A server without types for its columns accepts everything. A typing error in a number would
/// make a text of it, and nobody would notice before some program fails to read it.
fn type_to_keep<'a>(column: &'a Column, old: Option<&Value>) -> &'a str {
    match old {
        None | Some(Value::Null) => &column.type_name,
        Some(old) => Node::from(old).type_name(),
    }
}

/// Whether a new value of this cell should be bytes and not a text.
pub fn holds_bytes(column: &Column, old: Option<&Value>) -> bool {
    column.kind == ValueKind::Binary || matches!(old, Some(Value::Bytes(_))) || type_to_keep(column, old) == "binary"
}

/// Reads what the user typed into a cell. If it does not fit the type, it stays a text, which
/// [`misfit`] finds later. So nothing that was typed gets lost.
pub fn read_cell(text: &str, column: &Column, old: Option<&Value>) -> Value {
    let kept = || Value::Text(text.to_owned());
    match type_to_keep(column, old) {
        "number" => Value::parse(text, ValueKind::Number),
        "binary" => text.strip_prefix("0x").and_then(unhex).map_or_else(kept, Value::Bytes),
        "boolean" | "list" | "map" | "set" if text.trim().is_empty() => Value::Null,
        "boolean" | "list" | "map" | "set" => match Node::parse(text) {
            Some(node @ (Node::Bool(_) | Node::List(_) | Node::Map(_) | Node::Set(_))) => node.into(),
            _ => kept(),
        },
        _ => kept(),
    }
}

/// Many programs keep JSON in a text, and cannot read it with a missing quote. Another kind of text
/// in its place is no accident.
fn broken_json(column: &Column, old: Option<&Value>, new: &Value) -> Option<String> {
    let Value::Text(new) = new else { return None };
    let was_json = matches!(old, Some(Value::Text(old)) if is_json_document(old));
    let has_to_be = column.kind == ValueKind::Json && column.type_name == "json";
    let still_looks_like_it = was_json && new.trim_start().starts_with(['{', '[']);
    if has_to_be || still_looks_like_it { json_problem(new) } else { None }
}

/// Why a cell cannot be saved like this.
pub fn misfit(column: &Column, old: Option<&Value>, new: &Value) -> Option<String> {
    if let Some(problem) = broken_json(column, old, new) {
        return Some(format!("{} is no valid JSON any more: {problem}", column.name));
    }
    let kept = type_to_keep(column, old);
    let fits = match kept {
        "number" | "binary" | "boolean" | "list" | "map" | "set" => Node::from(new).type_name() == kept,
        _ => true,
    };
    if fits || *new == Value::Null {
        return None;
    }
    let text = new.display().unwrap_or_default();
    let is_long = text.chars().count() > 60;
    let start: String = text.chars().take(60).collect();
    Some(format!("{} is a {kept} here, so it cannot be: {start}{}", column.name, if is_long { "…" } else { "" }))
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
    let insert = format!("INSERT INTO {table} ({}){overriding} VALUES ({})", names.join(", "), values.join(", "));
    if sets_identity && engine == Engine::SqlServer { with_identity(table, &insert) } else { insert }
}

/// SQL Server only takes numbers for such a column while this is on, and only for one table at a time.
pub(crate) fn with_identity(table: &str, insert: &str) -> String {
    format!("SET IDENTITY_INSERT {table} ON; {insert}; SET IDENTITY_INSERT {table} OFF")
}

pub fn quote(engine: Engine, name: &str) -> String {
    match engine {
        Engine::Mysql => format!("`{}`", name.replace('`', "``")),
        Engine::SqlServer => format!("[{}]", name.replace(']', "]]")),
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
        _ if engine == Engine::DynamoDb => Node::from(value).to_partiql(),
        Value::Null => "NULL".into(),
        Value::Number(text) if crate::value::is_plain_number(text) => text.clone(),
        // SQLite has no name for infinity, but reads a number that is too large as one.
        Value::Number(text) if engine == Engine::Sqlite && text == "inf" => "9e999".into(),
        Value::Number(text) if engine == Engine::Sqlite && text == "-inf" => "-9e999".into(),
        Value::Bytes(bytes) if engine == Engine::SqlServer => format!("0x{}", hex(bytes)),
        Value::Bytes(bytes) if engine != Engine::Postgres => format!("X'{}'", hex(bytes)),
        _ => text_literal(engine, value),
    }
}

fn text_literal(engine: Engine, value: &Value) -> String {
    let text = match value {
        Value::Null => return "NULL".into(),
        Value::Number(text) | Value::Text(text) | Value::Document(text) => text.replace('\'', "''"),
        Value::Bytes(bytes) => format!("\\x{}", hex(bytes)),
    };
    // Sessions never turn on NO_BACKSLASH_ESCAPES, so MySQL always reads `\` as an escape.
    match engine {
        Engine::Mysql => format!("'{}'", text.replace('\\', "\\\\")),
        // Without the N, letters that the code page of the server does not have get lost.
        Engine::SqlServer => format!("N'{text}'"),
        _ => format!("'{text}'"),
    }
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
    // The other one of SQL Server ends at two billion rows.
    let count = if engine == Engine::SqlServer { "COUNT_BIG(*)" } else { "COUNT(*)" };
    let mut sql = format!("SELECT {count} FROM {}", qualified(engine, schema, table));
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
