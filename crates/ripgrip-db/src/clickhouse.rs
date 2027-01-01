//! What the system tables of ClickHouse tell about its databases and tables.
//!
//! What the others call a schema is a database there.

use ripgrip_sql::tokenize;

use crate::{
    ColumnInfo, DbObject, Engine, ErrorKind, Result, Session, Value,
    catalog::{CatalogQueries, Scope, text},
    complete::identifier,
    edit::{literal, qualified},
};

const ENGINE: Engine = Engine::ClickHouse;

/// For a question that has no answer there.
const NOTHING: &str = "SELECT 1 WHERE 0";

/// The rows of a materialized view are in a table of their own, which nobody should touch.
const SHOWN: &str = "NOT t.is_temporary AND NOT startsWith(t.name, '.inner')";

pub(crate) fn catalog(scope: &Scope<'_>) -> CatalogQueries {
    let in_schema = scope.is_loaded("t.database");
    let visible = scope.of_tables(&in_schema, "t.name");
    let of_column = scope.of_tables(&scope.is_loaded("c.database"), "c.table");
    CatalogQueries {
        schemas: scope.schemas(&scope.own("d.name"), "d.name", "system.databases d"),
        default_schema: "SELECT currentDatabase()".into(),
        tables: format!(
            "SELECT t.database, t.name,
                    multiIf(t.engine = 'View', 'view', t.engine = 'MaterializedView', 'matview', 'table'), t.comment
             FROM system.tables t WHERE {SHOWN} AND {visible} ORDER BY t.database, t.name"
        ),
        // Its keys only sort the rows, and many of them can have the same one. So no column counts as a key here.
        // An `EPHEMERAL` column is left out, as it only takes part in an `INSERT` and nobody can read it.
        columns: format!(
            "SELECT c.database, c.table, c.name, c.type,
                    if(match(c.type, '^(LowCardinality\\\\()?Nullable\\\\('), 0, 1), 0,
                    if(c.default_kind IN ('MATERIALIZED', 'ALIAS'), 1, 0),
                    if(c.default_kind = 'DEFAULT', c.default_expression, NULL), c.comment, 0, NULL, NULL, 0
             FROM system.columns c
             WHERE NOT startsWith(c.table, '.inner') AND c.default_kind <> 'EPHEMERAL' AND {of_column}
             ORDER BY c.database, c.table, c.position"
        ),
        indexes: NOTHING.into(),
        foreign_keys: NOTHING.into(),
        // Those of the user belong to the whole server.
        routines: None,
        databases: None,
    }
}

/// A column as in `CREATE TABLE`. Whether it can be without a value is a part of its type.
pub(crate) fn definition(info: &ColumnInfo) -> String {
    let default = info.default.as_ref().map(|sql| format!(" DEFAULT {sql}")).unwrap_or_default();
    let comment = info.comment.as_ref().filter(|comment| !comment.is_empty());
    let comment = comment.map(|comment| format!(" COMMENT {}", text_of(comment))).unwrap_or_default();
    format!("{} {}{default}{comment}", identifier(ENGINE, &info.name), type_of(info))
}

/// What differs, as parts of an `ALTER TABLE`. What is not in there stays as it is.
pub(crate) fn changes(before: &ColumnInfo, info: &ColumnInfo) -> Vec<String> {
    let name = identifier(ENGINE, &info.name);
    let mut change = String::new();
    if type_of(before) != type_of(info) {
        change += &format!(" {}", type_of(info));
    }
    let new_default = Some(&info.default).filter(|default| **default != before.default);
    if let Some(Some(default)) = new_default {
        change += &format!(" DEFAULT {default}");
    }
    let mut clauses = Vec::new();
    if !change.is_empty() {
        clauses.push(format!("MODIFY COLUMN {name}{change}"));
    }
    if let Some(None) = new_default {
        clauses.push(format!("MODIFY COLUMN {name} REMOVE DEFAULT"));
    }
    let [old, new] = [before, info].map(|info| info.comment.as_deref().unwrap_or_default());
    if old != new {
        clauses.push(format!("COMMENT COLUMN {name} {}", text_of(new)));
    }
    clauses
}

/// What every table needs behind its columns. The rows are sorted by the key, and several can have the same one.
pub(crate) fn storage(key: &[&str]) -> String {
    let names = key.iter().map(|name| identifier(ENGINE, name)).collect::<Vec<_>>().join(", ");
    format!("\nENGINE = MergeTree\nORDER BY {}", if key.is_empty() { "tuple()".into() } else { format!("({names})") })
}

pub(crate) fn text_of(text: &str) -> String {
    literal(ENGINE, &Value::Text(text.to_owned()))
}

fn type_of(info: &ColumnInfo) -> String {
    // A table cannot be sorted by what may be missing.
    if info.not_null || info.primary_key { never_null(&info.type_name) } else { nullable(&info.type_name) }
}

pub(crate) fn never_null(type_name: &str) -> String {
    let inner = |outer: &str| type_name.strip_prefix(outer).and_then(|rest| rest.strip_suffix(')'));
    match (inner("Nullable("), inner("LowCardinality(")) {
        (Some(inner), _) => inner.to_owned(),
        (_, Some(inner)) => format!("LowCardinality({})", never_null(inner)),
        _ => type_name.to_owned(),
    }
}

/// The type of a column that may be without a value. A list or a map is empty instead.
pub(crate) fn nullable(type_name: &str) -> String {
    if let Some(inner) = type_name.strip_prefix("LowCardinality(").and_then(|rest| rest.strip_suffix(')')) {
        return format!("LowCardinality({})", nullable(inner));
    }
    let is_open = ["Nullable(", "Array(", "Map(", "Tuple(", "Nested(", "Variant(", "Dynamic", "AggregateFunction("];
    match is_open.iter().any(|start| type_name.starts_with(start)) {
        true => type_name.to_owned(),
        false => format!("Nullable({type_name})"),
    }
}

/// Without the columns of a view. The server adds them, and refuses a new query with other ones.
fn without_columns(sql: &str) -> String {
    let tokens: Vec<_> = tokenize(sql, ENGINE.dialect()).into_iter().filter(|token| !token.is_trivia()).collect();
    let is =
        |index: usize, word: &str| tokens.get(index).is_some_and(|token| sql[token.range()].eq_ignore_ascii_case(word));
    // `CREATE VIEW shop.names (`
    if !(is(0, "CREATE") && is(1, "VIEW") && is(3, ".") && is(5, "(")) {
        return sql.to_owned();
    }
    let mut depth = 0;
    let end = (5..tokens.len()).find(|index| {
        depth += i32::from(is(*index, "(")) - i32::from(is(*index, ")"));
        depth == 0
    });
    match end {
        Some(end) => format!("{}{}", sql[..tokens[5].start].trim_end(), &sql[tokens[end].end..]),
        None => sql.to_owned(),
    }
}

impl Session {
    /// Passwords of a dictionary are hidden by the server.
    pub(crate) async fn clickhouse_object(&mut self, object: &DbObject) -> Result<Vec<String>> {
        let sql = format!("SHOW CREATE TABLE {}", qualified(ENGINE, &object.schema, &object.name));
        match self.rows(&sql).await {
            Ok(rows) => Ok(rows.iter().map(|row| without_columns(&text(row, 0))).collect()),
            Err(error) if error.kind == ErrorKind::Query && self.is_gone(object).await => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    async fn is_gone(&mut self, object: &DbObject) -> bool {
        let [schema, name] = [&object.schema, &object.name].map(|name| text_of(name));
        let sql = format!("SELECT 1 FROM system.tables WHERE database = {schema} AND name = {name}");
        self.rows(&sql).await.is_ok_and(|rows| rows.is_empty())
    }
}
