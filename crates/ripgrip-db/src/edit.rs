//! Turns grid edits into SQL.

use ripgrip_sql::{
    expression_problem,
    mongo::{DATABASE_METHODS, is_plain_name},
};

use crate::{
    Catalog, Column, ColumnInfo, Engine, Origin, ResultSet, Value, ValueKind, VirtualColumn, clickhouse,
    compare_rows::Reading,
    copy::Family,
    document::{Node, is_json_document, json_problem},
    oracle,
    rounding::written_out,
    session::clickhouse::map_literal,
    shell,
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
    /// The default of the column, with its SQL if there is any. For MongoDB, no field at all.
    Default(Option<String>),
    /// The server computes it. [`Self::sql`] makes sure that it fits into a statement.
    Sql(String),
}

impl NewValue {
    /// SQL that the user has typed for a column, or why it cannot be a part of a statement.
    pub fn sql(engine: Engine, column: &str, sql: &str) -> Result<Self, String> {
        match expression_problem(sql, engine.dialect()) {
            Some(problem) => Err(format!("The SQL for {column} cannot be used: {problem}")),
            None => Ok(Self::Sql(sql.to_owned())),
        }
    }

    fn to_sql(&self, engine: Engine) -> String {
        match self {
            NewValue::Value(value) => literal(engine, value),
            // SQLite only knows `DEFAULT VALUES`, and no default for a single column.
            NewValue::Default(sql) if engine == Engine::Sqlite => {
                sql.as_ref().map_or_else(|| "NULL".into(), |sql| format!("({sql})"))
            }
            NewValue::Default(_) => "DEFAULT".into(),
            NewValue::Sql(sql) => format!("({sql})"),
        }
    }
}

/// The edits of a grid, for [`crate::Session::submit`].
#[derive(Debug, Clone, Default)]
pub struct Edits {
    pub statements: Vec<String>,
    /// The cells that they write over. Without them, whatever is there now goes away.
    pub over: Option<LoadedCells>,
}

/// Cells of a table as they were when they were loaded.
#[derive(Debug, Clone)]
pub struct LoadedCells {
    pub target: EditTarget,
    pub rows: Vec<LoadedRow>,
}

#[derive(Debug, Clone)]
pub struct LoadedRow {
    pub key: RowKey,
    pub cells: Vec<LoadedCell>,
}

#[derive(Debug, Clone)]
pub struct LoadedCell {
    /// The row and the column by which the grid knows it.
    pub place: (usize, usize),
    /// Of the column in the table.
    pub name: String,
    pub column: Column,
    pub value: Value,
    /// `None` if only the server knows it.
    pub new: Option<Value>,
}

/// A cell that somebody else has changed since it was loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutdatedCell {
    pub place: (usize, usize),
    pub now: Value,
}

impl LoadedCell {
    /// Compares it with what is there now. It does not matter if others have made the same change as the user.
    ///
    /// `column` is the one of `now`. For a server without columns, its type depends on the other rows that were loaded
    /// with it, and the way a cell shows a value depends on the type.
    pub(crate) fn outdated(&self, engine: Engine, column: Option<&Column>, now: &Value) -> Option<OutdatedCell> {
        let shown = |value: &Value| match engine {
            Engine::MongoDb => shell::cell(Node::from(value), &self.column.type_name),
            _ => value.clone(),
        };
        let [now, loaded] = [(column.unwrap_or(&self.column), now), (&self.column, &self.value)]
            .map(|(column, value)| shown(&exact(engine, column, Some(value), value)));
        // After a submit, the grid can still have a number as it was typed, such as `5` for `5.00`.
        let is_now = |value: &Value| {
            let are_numbers = matches!([value, &now], [Value::Number(_), Value::Number(_)]);
            *value == now || are_numbers && Reading::Number.is_same(value, &now)
        };
        let is_mine = |new: Value| is_now(&new) || new.display() == now.display();
        if is_now(&loaded) || self.new.as_ref().map(shown).is_some_and(is_mine) {
            return None;
        }
        Some(OutdatedCell { place: self.place, now })
    }
}

/// The column values that pick out exactly one row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowKey {
    columns: Vec<KeyColumn>,
    /// No primary key: every column is compared, as text.
    ///
    /// This can match duplicate rows. [`crate::Session::submit`] therefore undoes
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

    /// Whether these are the values of a primary key.
    pub fn is_primary(&self) -> bool {
        !self.whole_row
    }

    pub(crate) fn cells(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.columns.iter().map(|column| (column.name.as_str(), &column.value))
    }

    /// The condition as a query of this database has it.
    pub(crate) fn filter(&self, engine: Engine) -> String {
        if engine != Engine::MongoDb {
            return self.condition(engine);
        }
        let columns = self.columns.iter().map(|column| (column.name.clone(), Node::from(&column.value)));
        Node::Map(columns.collect()).to_shell()
    }

    pub(crate) fn condition(&self, engine: Engine) -> String {
        let can_be_compared = |column: &&KeyColumn| match engine {
            // This is kept to be added up later.
            Engine::ClickHouse => !column.type_name.starts_with("AggregateFunction("),
            Engine::Oracle => oracle::can_be_compared(&column.type_name),
            _ => true,
        };
        let conditions: Vec<String> = self
            .columns
            .iter()
            .filter(can_be_compared)
            .map(|KeyColumn { name, type_name, value }| {
                let is_loose = self.whole_row && matches!(engine, Engine::Postgres | Engine::Cockroach);
                match (value, engine) {
                    // The cell shows an empty one in the same way.
                    (Value::Null, Engine::Oracle) if matches!(type_name.as_str(), "BLOB" | "CLOB" | "NCLOB") => {
                        format!("NVL(DBMS_LOB.GETLENGTH({}), 0) = 0", quote(engine, name))
                    }
                    (Value::Null, _) => format!("{} IS NULL", quote(engine, name)),
                    // Not every type becomes a text there. But a text without a type becomes whatever it is
                    // compared with, and a number would have to be exactly the same.
                    (Value::Number(_) | Value::Text(_), Engine::Redshift)
                        if self.whole_row && !matches!(type_name.as_str(), "super" | "geometry") =>
                    {
                        format!("{} = {}", quote(engine, name), text_literal(engine, value))
                    }
                    // Any type can be without an equality operator there. As a text, these two are not what the
                    // cell shows: one loses its spaces, the other one gets a netmask.
                    _ if is_loose && !is_padded(type_name) && type_name != "inet" => {
                        format!("{}::text = {}", quote(engine, name), text_literal(engine, value))
                    }
                    _ => compare(engine, name, type_name, "=", value),
                }
            })
            .collect();
        conditions.join(" AND ")
    }
}

/// The end of a query for its first rows. SQL Server has a word at the start instead.
pub(crate) fn first_rows(engine: Engine, count: usize) -> String {
    match engine {
        Engine::Oracle => format!("FETCH FIRST {count} ROWS ONLY"),
        _ => format!("LIMIT {count}"),
    }
}

/// Without this, ClickHouse only notes the change down and makes it later. It does not wait for other copies of the
/// table, as one of them may be away.
const WAITING: &str = " SETTINGS mutations_sync = 1";

impl RowChange {
    pub fn to_sql(&self, target: &EditTarget) -> String {
        let engine = target.engine;
        let table = qualified(engine, &target.schema, &target.table);
        match engine {
            Engine::DynamoDb => return self.to_partiql(&table),
            Engine::MongoDb => return self.to_shell(&table),
            _ => {}
        }
        match self {
            RowChange::Insert { values, .. } if values.is_empty() => match engine {
                Engine::Mysql => format!("INSERT INTO {table} () VALUES ()"),
                Engine::ClickHouse => format!("INSERT INTO {table} FORMAT JSONEachRow {{}}"),
                _ => format!("INSERT INTO {table} DEFAULT VALUES"),
            },
            RowChange::Insert { values, sets_identity } => {
                let values = values.iter().map(|(n, v)| (n.as_str(), v.to_sql(engine)));
                insert(engine, &table, values, *sets_identity)
            }
            RowChange::Update { key, set } if engine == Engine::ClickHouse => {
                let value = |name: &str, new: &NewValue| match new {
                    NewValue::Default(Some(sql)) => format!("({sql})"),
                    NewValue::Default(None) => format!("defaultValueOfArgumentType({})", quote(engine, name)),
                    new => new.to_sql(engine),
                };
                let set: Vec<String> =
                    set.iter().map(|(n, v)| format!("{} = {}", quote(engine, n), value(n, v))).collect();
                format!("ALTER TABLE {table} UPDATE {} WHERE {}{WAITING}", set.join(", "), key.condition(engine))
            }
            RowChange::Delete { key } if engine == Engine::ClickHouse => {
                format!("ALTER TABLE {table} DELETE WHERE {}{WAITING}", key.condition(engine))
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

    /// A field without a value stays away from a new document, but it can also hold nothing.
    fn to_shell(&self, collection: &str) -> String {
        let fields = |values: &[(String, NewValue)]| -> Vec<(String, Node)> {
            let value = |(name, new): &(String, NewValue)| match new {
                NewValue::Value(value) => Some((name.clone(), Node::from(value))),
                NewValue::Default(_) | NewValue::Sql(_) => None,
            };
            values.iter().filter_map(value).collect()
        };
        let filter = |key: &RowKey| key.filter(Engine::MongoDb);
        match self {
            RowChange::Insert { values, .. } => {
                format!("{collection}.insertOne({})", Node::Map(fields(values)).to_shell())
            }
            RowChange::Update { key, set } => {
                let is_removed = |(_, new): &&(String, NewValue)| matches!(new, NewValue::Default(_));
                let removed: Vec<&String> = set.iter().filter(is_removed).map(|(name, _)| name).collect();
                // For `$set`, a dot leads into another document.
                let is_plain = |name: &String| !name.contains('.') && !name.starts_with('$');
                let update = if set.iter().all(|(name, _)| is_plain(name)) {
                    let removed = removed.into_iter().map(|name| (name.clone(), Node::String(String::new())));
                    let parts = [("$set", fields(set)), ("$unset", removed.collect())];
                    let parts = parts.into_iter().filter(|(_, fields)| !fields.is_empty());
                    Node::Map(parts.map(|(name, fields)| (name.into(), Node::Map(fields))).collect())
                } else {
                    let removed = removed.into_iter().map(|name| unset_exactly(name.clone()));
                    Node::List(fields(set).into_iter().map(set_exactly).chain(removed).collect())
                };
                format!("{collection}.updateOne({}, {})", filter(key), update.to_shell())
            }
            RowChange::Delete { key } => format!("{collection}.deleteOne({})", filter(key)),
        }
    }
}

fn map<const N: usize>(parts: [(&str, Node); N]) -> Node {
    Node::Map(parts.map(|(name, node)| (name.into(), node)).into())
}

/// The stage that writes a field of this very name.
fn set_exactly((name, value): (String, Node)) -> Node {
    let [name, value] = [Node::String(name), value].map(|node| map([("$literal", node)]));
    let field = map([("field", name), ("input", Node::String("$$ROOT".into())), ("value", value)]);
    map([("$replaceWith", map([("$setField", field)]))])
}

fn unset_exactly(name: String) -> Node {
    let name = map([("$literal", Node::String(name))]);
    let field = map([("field", name), ("input", Node::String("$$ROOT".into()))]);
    map([("$replaceWith", map([("$unsetField", field)]))])
}

// ----------------------------------------------------------------------------
// Cells without a type of the column
// ----------------------------------------------------------------------------

/// The type that a cell has to keep. `old` is the value that was loaded, if there was one.
///
/// A server without types for its columns accepts everything. A typing error in a number would
/// make a text of it, and nobody would notice before some program fails to read it.
///
/// The types of MongoDB go by the names of the others here, as far as there are any.
fn type_to_keep<'a>(column: &'a Column, old: Option<&Value>) -> &'a str {
    family(exact_type(column, old))
}

fn exact_type<'a>(column: &'a Column, old: Option<&Value>) -> &'a str {
    // If all values of a column have such a type, its cells do not show it.
    if matches!(&*column.type_name, "objectId" | "date" | "uuid" | "int" | "long" | "double" | "decimal") {
        return &column.type_name;
    }
    match old {
        None | Some(Value::Null) => &column.type_name,
        Some(old) => Node::from(old).type_name(),
    }
}

fn family(type_name: &str) -> &str {
    match type_name {
        "int" | "long" | "double" | "decimal" => "number",
        "bool" => "boolean",
        "array" => "list",
        "object" => "map",
        other => other,
    }
}

/// The value with the type that its cell does not show, for a statement.
pub fn exact(engine: Engine, column: &Column, old: Option<&Value>, value: &Value) -> Value {
    match engine {
        Engine::MongoDb => shell::exact(exact_type(column, old), value).into(),
        Engine::Redshift => super_value(&column.type_name, value.clone()),
        Engine::ClickHouse if is_map(&column.type_name) => map_value(value.clone()),
        _ => value.clone(),
    }
}

/// What a cell writes into its column, see [`exact`].
pub fn new_value(engine: Engine, column: &Column, old: Option<&Value>, value: &Value) -> NewValue {
    let value = exact(engine, column, old, value);
    match engine {
        Engine::ClickHouse if holds_times(&column.type_name) && value != Value::Null => {
            NewValue::Sql(format!("CAST({} AS {})", literal(engine, &value), column.type_name))
        }
        _ => NewValue::Value(value),
    }
}

/// A type `SUPER` takes a text as it is, and not as the JSON that is in it.
pub(crate) fn super_value(type_name: &str, value: Value) -> Value {
    match value {
        Value::Text(json) if type_name.eq_ignore_ascii_case("super") => Value::Document(json),
        value => value,
    }
}

/// A map of ClickHouse, which takes no text either. Its cell shows the map as `{'a':1}`.
pub(crate) fn map_value(value: Value) -> Value {
    match value {
        Value::Text(map) => Value::Document(map),
        value => value,
    }
}

pub(crate) fn is_map(type_name: &str) -> bool {
    type_name.starts_with("Map(")
}

/// Whether a new value of this cell should be bytes and not a text.
pub fn holds_bytes(column: &Column, old: Option<&Value>) -> bool {
    column.kind == ValueKind::Binary || matches!(old, Some(Value::Bytes(_))) || type_to_keep(column, old) == "binary"
}

/// Reads what the user typed into a cell of a table whose columns have types.
pub fn read_typed_cell(engine: Engine, text: &str, column: &Column, old: Option<&Value>) -> Value {
    // In SQLite, each value has its own type. A column without one would take the new number for a text.
    let kind = match old {
        Some(Value::Number(_)) if engine == Engine::Sqlite => ValueKind::Number,
        Some(Value::Bytes(_)) if engine == Engine::Sqlite => ValueKind::Binary,
        // Its columns without a known type take every text, also an empty one.
        _ if engine == Engine::Sqlite && column.kind == ValueKind::Other => ValueKind::Text,
        _ => column.kind,
    };
    if engine == Engine::Sqlite && kind == ValueKind::Number && matches!(text, "inf" | "-inf") {
        return Value::Number(text.to_owned());
    }
    Value::parse(text, kind)
}

/// Reads what the user typed into a cell. If it does not fit the type, it stays a text, which
/// [`misfit`] finds later. So nothing that was typed gets lost.
pub fn read_cell(text: &str, column: &Column, old: Option<&Value>) -> Value {
    if let Some(old) = old.filter(|old| old.display().as_deref() == Some(text)) {
        return old.clone();
    }
    let kept = || Value::Text(text.to_owned());
    match type_to_keep(column, old) {
        // DynamoDB has no such numbers.
        "number" if matches!(text, "NaN" | "Infinity" | "-Infinity") => match exact_type(column, old) {
            "double" | "decimal" => Value::Number(text.to_owned()),
            _ => kept(),
        },
        // One can ask for a type, as in `NumberLong("5")`.
        "number" => match Node::parse(text) {
            Some(node @ Node::Call { .. }) if family(node.type_name()) == "number" => {
                shell::cell(node, &column.type_name)
            }
            _ => Value::parse(text, ValueKind::Number),
        },
        "binary" => text.strip_prefix("0x").and_then(unhex).map_or_else(kept, Value::Bytes),
        "boolean" | "list" | "map" | "set" if text.trim().is_empty() => Value::Null,
        "boolean" | "list" | "map" | "set" => match Node::parse(text) {
            Some(node @ (Node::Bool(_) | Node::List(_) | Node::Map(_) | Node::Set(_))) => node.into(),
            _ => kept(),
        },
        // `ISODate("2026-01-02")` also works where the cells only show the date.
        type_name => match Node::parse(text) {
            Some(node @ Node::Call { .. }) if node.type_name() == type_name => shell::cell(node, &column.type_name),
            _ => kept(),
        },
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
pub fn misfit(engine: Engine, column: &Column, old: Option<&Value>, new: &Value) -> Option<String> {
    if engine == Engine::ClickHouse {
        return clickhouse::misfit(&column.name, &column.type_name, new);
    }
    if let Some(problem) = broken_json(column, old, new) {
        return Some(format!("{} is no valid JSON any more: {problem}", column.name));
    }
    let kept = type_to_keep(column, old);
    let fits = match kept {
        "number" | "binary" | "boolean" | "list" | "map" | "set" => family(Node::from(new).type_name()) == kept,
        _ => shell::fits(new, kept),
    };
    if fits || *new == Value::Null {
        return None;
    }
    Some(no_room(&column.name, kept, &new.display().unwrap_or_default()))
}

pub(crate) fn no_room(name: &str, type_name: &str, value: &str) -> String {
    let is_long = value.chars().count() > 60;
    let start: String = value.chars().take(60).collect();
    format!("{name} is a {type_name} here, so it cannot be: {start}{}", if is_long { "…" } else { "" })
}

pub(crate) fn insert<'a>(
    engine: Engine,
    table: &str,
    values: impl Iterator<Item = (&'a str, String)>,
    sets_identity: bool,
) -> String {
    let (names, values): (Vec<_>, Vec<_>) = values.map(|(name, value)| (quote(engine, name), value)).unzip();
    let overriding = if sets_identity { overriding(engine) } else { "" };
    let insert = format!("INSERT INTO {table} ({}){overriding} VALUES ({})", names.join(", "), values.join(", "));
    if sets_identity && engine == Engine::SqlServer { with_identity(table, &insert) } else { insert }
}

/// Without this, PostgreSQL refuses numbers for a column that is always numbered by itself. CockroachDB does
/// not know it, and has no other way either.
pub(crate) fn overriding(engine: Engine) -> &'static str {
    if engine == Engine::Postgres { " OVERRIDING SYSTEM VALUE" } else { "" }
}

/// SQL Server only takes numbers for such a column while this is on, and only for one table at a time.
pub(crate) fn with_identity(table: &str, insert: &str) -> String {
    format!("SET IDENTITY_INSERT {table} ON; {insert}; SET IDENTITY_INSERT {table} OFF")
}

pub fn quote(engine: Engine, name: &str) -> String {
    match engine {
        Engine::Mysql => format!("`{}`", name.replace('`', "``")),
        Engine::SqlServer => format!("[{}]", name.replace(']', "]]")),
        Engine::ClickHouse => format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\"\"")),
        Engine::Postgres
        | Engine::Cockroach
        | Engine::Redshift
        | Engine::Oracle
        | Engine::Sqlite
        | Engine::DuckDb
        | Engine::Redis
        | Engine::DynamoDb => format!("\"{}\"", name.replace('"', "\"\"")),
        Engine::MongoDb => Node::String(name.into()).to_shell(),
    }
}

pub fn qualified(engine: Engine, schema: &str, table: &str) -> String {
    // Its schema is only the region. What stands there in a statement is a table and its index.
    if engine == Engine::DynamoDb {
        return quote(engine, table);
    }
    if engine == Engine::MongoDb {
        return collection_path(schema, table);
    }
    format!("{}.{}", quote(engine, schema), quote(engine, table))
}

/// What a statement of MongoDB starts with: `db.getSiblingDB("shop").orders`
pub(crate) fn collection_path(database: &str, name: &str) -> String {
    format!("db.getSiblingDB({}).{}", Node::String(database.into()).to_shell(), collection_name(name))
}

/// What comes behind the database: `orders`, or `getCollection("odd name")`
pub(crate) fn collection_name(name: &str) -> String {
    // In other shells, `db.stats` is a function and no collection.
    let is_plain = name.split('.').all(is_plain_name) && !DATABASE_METHODS.iter().any(|method| method.name == name);
    if is_plain { name.to_owned() } else { format!("getCollection({})", Node::String(name.into()).to_shell()) }
}

/// Writes a value as an SQL literal.
pub fn literal(engine: Engine, value: &Value) -> String {
    match value {
        _ if engine == Engine::DynamoDb => Node::from(value).to_partiql(),
        _ if engine == Engine::MongoDb => Node::from(value).to_shell(),
        Value::Null => "NULL".into(),
        // There, `-0` is a whole number, and those have no such zero.
        Value::Number(text) if text == "-0" && engine.is_postgres_like() => text_literal(engine, value),
        // It reads any other number as a `Float64`, which would change the digits of a longer one. As a text, the
        // number becomes what the column has.
        Value::Number(text) if engine == Engine::ClickHouse && !is_short_whole(text) => text_literal(engine, value),
        Value::Number(text) if engine == Engine::Oracle && oracle::is_beyond_numbers(text) => format!("{text}d"),
        Value::Number(text) if crate::value::is_plain_number(text) => text.clone(),
        Value::Number(text) if engine == Engine::Oracle => oracle::odd_number(text),
        // SQLite has no name for infinity, but reads a number that is too large as one.
        Value::Number(text) if engine == Engine::Sqlite && text == "inf" => "9e999".into(),
        Value::Number(text) if engine == Engine::Sqlite && text == "-inf" => "-9e999".into(),
        // For it, a statement ends at such a character.
        Value::Text(text) if engine == Engine::Sqlite && text.contains('\0') => {
            format!("CAST(X'{}' AS TEXT)", hex(text.as_bytes()))
        }
        Value::Bytes(bytes) if engine == Engine::SqlServer => format!("0x{}", hex(bytes)),
        Value::Bytes(bytes) if engine == Engine::Oracle => format!("HEXTORAW('{}')", hex(bytes)),
        Value::Bytes(bytes) if engine == Engine::Redshift => format!("TO_VARBYTE('{}', 'hex')", hex(bytes)),
        Value::Document(_) if engine == Engine::Redshift => format!("JSON_PARSE({})", text_literal(engine, value)),
        // What is no map goes to the server as it is, which then says so.
        Value::Document(map) if engine == Engine::ClickHouse => {
            map_literal(map).unwrap_or_else(|| text_literal(engine, value))
        }
        Value::Bytes(bytes) if !engine.is_postgres_like() => format!("X'{}'", hex(bytes)),
        _ => text_literal(engine, value),
    }
}

fn is_short_whole(number: &str) -> bool {
    let digits = number.strip_prefix('-').unwrap_or(number);
    (1..=18).contains(&digits.len()) && digits.bytes().all(|digit| digit.is_ascii_digit())
}

/// A column of SQL Server in which each value has its own type.
pub(crate) const VARIANT: &str = "sql_variant";

/// A literal for a column of this type. In a statement with many rows, SQL Server looks for one type that fits all
/// values of a column.
pub(crate) fn literal_of(engine: Engine, type_name: &str, value: &Value) -> String {
    if let Value::Number(text) = value
        && let Some(text) = written_out(engine, type_name, text)
    {
        return text;
    }
    if engine == Engine::Oracle
        && let Some(sql) = oracle::typed_literal(type_name, value)
    {
        return sql;
    }
    let literal = literal(engine, value);
    match (engine, type_name) {
        (Engine::SqlServer, VARIANT) => format!("CAST({literal} AS sql_variant)"),
        // Without the `T`, the language of the login can swap day and month. With it, there have to be seconds.
        (Engine::SqlServer, "datetime" | "smalldatetime") if has_seconds(value) => literal.replacen(' ', "T", 1),
        _ => literal,
    }
}

/// Whether this is a time such as `2024-02-03 10:00:00`.
fn has_seconds(value: &Value) -> bool {
    let is_at = |text: &str, place, sign| text.as_bytes().get(place) == Some(&sign);
    matches!(value, Value::Text(text) if is_at(text, 4, b'-') && is_at(text, 10, b' ') && is_at(text, 16, b':'))
}

fn text_literal(engine: Engine, value: &Value) -> String {
    if let (Engine::Oracle, Value::Number(text) | Value::Text(text) | Value::Document(text)) = (engine, value) {
        return oracle::text_literal(text);
    }
    let text = match value {
        Value::Null => return "NULL".into(),
        Value::Number(text) | Value::Text(text) | Value::Document(text) => text.replace('\'', "''"),
        Value::Bytes(bytes) => format!("\\x{}", hex(bytes)),
    };
    // MySQL reads `\` as an escape, and `Session::step` sees to it where a server is told not to. Redshift has
    // kept this from the old PostgreSQL.
    match engine {
        Engine::Mysql | Engine::Redshift | Engine::ClickHouse => format!("'{}'", text.replace('\\', "\\\\")),
        // Without the E, `standard_conforming_strings` would decide what a `\` means.
        Engine::Postgres if text.contains('\\') => format!("E'{}'", text.replace('\\', "\\\\")),
        // Without the N, letters that the code page of the server does not have get lost. A `\` at the end of a
        // line joins it with the next one, and only one before another line break stays.
        Engine::SqlServer => {
            format!("N'{}'", text.replace("\\\r\n", "\\\\\r\n\r\n").replace("\\\n", "\\\\\n\n"))
        }
        _ => format!("'{text}'"),
    }
}

/// Compares a column with a value as its cell shows it, and not as `=` alone would: some types cannot be
/// compared, and a `real` is not the number that is written for it. `type_name` can be the one of a result.
pub(crate) fn compare(engine: Engine, name: &str, type_name: &str, operator: &str, value: &Value) -> String {
    let (left, right) = sides(engine, &quote(engine, name), type_name, operator, value);
    format!("{left} {operator} {right}")
}

/// What stands on both sides of the operator in [`compare`]. `name` is already the one for SQL.
pub(crate) fn sides(engine: Engine, name: &str, type_name: &str, operator: &str, value: &Value) -> (String, String) {
    let (name, text) = (name.to_owned(), || text_literal(engine, value));
    let cast = |to: &str| format!("CAST({name} AS {to})");
    let base = type_name.split('(').next().unwrap_or_default().trim_end();
    let is_equality = matches!(operator, "=" | "<>");
    match (engine, base) {
        (Engine::Postgres | Engine::Cockroach, "real" | "float4") => (name, text()),
        (Engine::Postgres | Engine::Cockroach, base) if has_no_equality(base) => (format!("{name}::text"), text()),
        // A row as a value, as in `(1,"a,b")`. Without its type, the server does not know what that is.
        (Engine::Postgres | Engine::Cockroach, _) if is_composite(type_name, value) => {
            (name, format!("{}::{type_name}", text()))
        }
        (Engine::Mysql, base) if base.starts_with("float") && is_equality => (cast("CHAR"), text()),
        (Engine::Mysql, "json") => (name, format!("CAST({} AS JSON)", text())),
        (Engine::Redshift, "super") => (format!("JSON_SERIALIZE({name})"), literal(engine, value)),
        (Engine::Redshift, "geometry") => (format!("ST_AsHexEWKB({name})"), literal(engine, value)),
        (Engine::Oracle, _) => oracle::sides(&name, type_name, value),
        (Engine::SqlServer, "real") => (name, format!("CAST({} AS real)", literal(engine, value))),
        // For a text with an N, the server cannot use the index of such a column. It would read the whole table, and
        // wait for rows that others have locked.
        (Engine::SqlServer, "char" | "varchar") => {
            let text = literal(engine, value);
            match text.strip_prefix("N'").filter(|text| text.is_ascii()) {
                Some(text) => (name, format!("'{text}")),
                None => (name, text),
            }
        }
        (Engine::DuckDb, "FLOAT") => (name, format!("CAST({} AS FLOAT)", literal(engine, value))),
        // Its driver finds the type and names the time zone in it.
        (Engine::ClickHouse, _) if is_equality && holds_times(type_name) => {
            (format!("toString({})", cast(type_name)), text())
        }
        // No number is equal to `nan`, not even itself. And not every server compares the others with a text.
        (Engine::ClickHouse, base) if is_equality && (is_nested(base) || is_nan(value)) => {
            (format!("toString({name})"), text())
        }
        (Engine::SqlServer, "datetime" | "smalldatetime") => (name, literal_of(engine, base, value)),
        (Engine::SqlServer, "xml" | "text" | "ntext") => (cast("nvarchar(max)"), literal(engine, value)),
        (Engine::SqlServer, "image" | "geography" | "geometry") => (cast("varbinary(max)"), literal(engine, value)),
        _ => (name, literal(engine, value)),
    }
}

/// The same for `=` with a value from the other end of a foreign key, whose column can have another type.
pub(crate) fn sides_of_key(engine: Engine, name: &str, type_name: &str, value: &Value) -> (String, String) {
    let is_text = ["char", "text", "string"].iter().any(|part| type_name.contains(part));
    let text = match value {
        // Only a virtual key leads from a number to a text. Some servers do not compare these, and for others a `07`
        // is a 7, too. As a text, 7.00 would not be the 7 that it is for them.
        Value::Number(number) if is_text && !number.contains('.') => Some(Value::Text(number.clone())),
        _ => None,
    };
    sides(engine, name, type_name, "=", text.as_ref().unwrap_or(value))
}

/// Types of ClickHouse that hold other values.
fn is_nested(base: &str) -> bool {
    matches!(base, "Array" | "Map" | "Tuple" | "Nested" | "JSON" | "Object" | "Variant" | "Dynamic")
}

/// Whether there are times in a list or a map of ClickHouse that do not know their time zone.
fn holds_times(type_name: &str) -> bool {
    let base = type_name.split('(').next().unwrap_or_default();
    matches!(base, "Array" | "Map" | "Tuple") && type_name.contains("DateTime")
}

fn is_nan(value: &Value) -> bool {
    matches!(value, Value::Number(text) if text.trim_start_matches('-').eq_ignore_ascii_case("nan"))
}

/// Types of PostgreSQL without `=`, or where it asks for something else, such as the area of a `box`.
fn has_no_equality(type_name: &str) -> bool {
    let shapes = ["point", "line", "lseg", "box", "path", "polygon", "circle"];
    let others = ["xml", "json", "jsonpath", "pg_snapshot", "txid_snapshot"];
    shapes.contains(&type_name) || others.contains(&type_name) || type_name.starts_with("reg")
}

fn is_composite(type_name: &str, value: &Value) -> bool {
    let is_text = |name: &str| ["text", "char", "name", "json", "string"].iter().any(|part| name.contains(part));
    matches!(value, Value::Text(text) if text.starts_with('('))
        && Family::of(Engine::Postgres, type_name) == Family::Text
        && !type_name.ends_with(']')
        && !is_text(type_name)
}

/// `char(5)` of PostgreSQL, which fills its values with spaces.
fn is_padded(type_name: &str) -> bool {
    !type_name.ends_with(']') && (type_name == "bpchar" || type_name.starts_with("character("))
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
    let relation = ripgrip_sql::single_table(sql, engine.dialect())?;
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
    table_query_with(engine, schema, table, &[], filter, order)
}

/// The same, with columns that the database does not have.
pub fn table_query_with(
    engine: Engine,
    schema: &str,
    table: &str,
    columns: &[VirtualColumn],
    filter: &str,
    order: &str,
) -> String {
    if engine == Engine::MongoDb {
        let order = shell::document(order);
        let order = if order.is_empty() { order } else { format!(".sort({order})") };
        return format!("{}.find({}){order}", collection_path(schema, table), shell::document(filter));
    }
    let items: String = columns.iter().map(|column| column.item(engine)).collect();
    let mut sql = format!("SELECT *{items} FROM {}", qualified(engine, schema, table));
    push_clauses(&mut sql, &VirtualColumn::expand(columns, engine, filter), order);
    sql
}

/// What to type into the field for the order to sort by these columns, the most important one
/// first. `true` is ascending.
pub fn order_by(engine: Engine, columns: &[(String, bool)]) -> String {
    if engine == Engine::MongoDb && !columns.is_empty() {
        let direction = |ascending| Node::Number(if ascending { "1" } else { "-1" }.into());
        let fields = columns.iter().map(|(name, ascending)| (name.clone(), direction(*ascending)));
        return Node::Map(fields.collect()).to_shell();
    }
    let parts = columns.iter().map(|(name, ascending)| {
        let direction = if *ascending { "" } else { " DESC" };
        format!("{}{direction}", quote(engine, name))
    });
    parts.collect::<Vec<_>>().join(", ")
}

pub fn count_query(engine: Engine, schema: &str, table: &str, filter: &str) -> String {
    if engine == Engine::MongoDb {
        // Without a filter, the server knows the number and does not have to count.
        let method = if filter.trim().is_empty() { "estimatedDocumentCount" } else { "countDocuments" };
        return format!("{}.{method}({})", collection_path(schema, table), shell::document(filter));
    }
    let mut sql = format!("SELECT {} FROM {}", count_all(engine), qualified(engine, schema, table));
    push_clauses(&mut sql, filter, "");
    sql
}

pub(crate) fn count_all(engine: Engine) -> &'static str {
    // The other one of SQL Server ends at two billion rows.
    if engine == Engine::SqlServer { "COUNT_BIG(*)" } else { "COUNT(*)" }
}

pub(crate) fn push_clauses(sql: &mut String, filter: &str, order: &str) {
    for (keyword, clause) in [("WHERE", filter.trim()), ("ORDER BY", order.trim())] {
        if !clause.is_empty() {
            sql.push_str(&format!("\n{keyword} {clause}"));
        }
    }
}
