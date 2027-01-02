//! What the system tables of ClickHouse tell about its databases and tables.
//!
//! What the others call a schema is a database there.

use jiff::Timestamp;
use ripgrip_sql::tokenize;

use crate::{
    ColumnInfo, DbObject, Engine, ErrorKind, Result, Session, Value,
    catalog::{CatalogQueries, Scope, text},
    complete::identifier,
    edit::{literal, no_room, qualified},
    session::clickhouse::inner_type,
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
                    multiIf(t.engine = 'View', 'view', t.engine = 'MaterializedView', 'matview', 'table'), t.comment,
                    nullIf(t.sorting_key, '')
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

/// Why a column cannot hold this value. The server would not say so, and store another one in its place, such as 44 for
/// 300 in a `UInt8`.
pub(crate) fn misfit(name: &str, type_name: &str, value: &Value) -> Option<String> {
    let (Value::Number(text) | Value::Text(text)) = value else { return None };
    let base = inner_type(type_name).split('(').next().unwrap_or_default();
    let is_within = |first: &str, last: &str| {
        let day = text.get(..10).filter(|day| {
            day.bytes()
                .enumerate()
                .all(|(place, byte)| if matches!(place, 4 | 7) { byte == b'-' } else { byte.is_ascii_digit() })
        });
        day.is_none_or(|day| (first..=last).contains(&day))
    };
    let fits = match base {
        "Float32" => text.parse().is_ok_and(f32::is_finite) || !is_finite(text),
        "Float64" => is_finite(text) || !text.contains(|letter: char| letter.is_ascii_digit()),
        "Date" => is_within("1970-01-01", "2149-06-06"),
        // In some time zones, the first moment is still in the year before.
        "DateTime" => is_within("1969-12-31", "2106-02-07"),
        // MySQL has such a day for a missing one.
        "Date32" | "DateTime64" => !text.starts_with("0000-"),
        _ => match base.split_once("Int") {
            Some((sign @ ("" | "U"), bits)) => bits.parse().is_ok_and(|bits| is_in_range(text, sign.is_empty(), bits)),
            _ => true,
        },
    };
    (!fits).then(|| no_room(name, type_name, text))
}

/// A time in seconds since 1970, which is the same in every time zone. A column reads any other text in its own one.
/// `None` for the first years, which would be too short to be read like this.
pub(crate) fn moment(type_name: &str, time: Timestamp) -> Option<String> {
    let seconds = time.as_second();
    let has_fraction = inner_type(type_name).starts_with("DateTime64");
    (seconds >= 100_000_000).then(|| match has_fraction {
        true => format!("{seconds}.{:06}", time.subsec_microsecond()),
        false => seconds.to_string(),
    })
}

fn is_finite(number: &str) -> bool {
    number.parse().is_ok_and(f64::is_finite)
}

/// Whether a whole number is in the range of an `Int16` or `UInt256`. What is no whole number is for the server to refuse.
fn is_in_range(number: &str, is_signed: bool, bits: u32) -> bool {
    const LARGEST: &str = "115792089237316195423570985008687907853269984665640564039457584007913129639935";
    const LARGEST_SIGNED: &str = "57896044618658097711785492504343953926634992332820282019728792003956564819967";
    let (is_negative, digits) = match number.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, number.strip_prefix('+').unwrap_or(number)),
    };
    if digits.is_empty() || !digits.bytes().all(|digit| digit.is_ascii_digit()) {
        return true;
    }
    let digits = digits.trim_start_matches('0');
    if is_negative && !is_signed {
        return digits.is_empty();
    }
    let largest = match (bits, is_signed) {
        (256, false) => LARGEST.to_owned(),
        (256, true) => LARGEST_SIGNED.to_owned(),
        (_, false) => (u128::MAX >> (128 - bits)).to_string(),
        (_, true) => (i128::MAX >> (128 - bits)).to_string(),
    };
    // There is one more number below zero than above it. No such limit ends with a 9, so the next one only has another
    // last digit.
    let largest =
        if is_negative { format!("{}{}", &largest[..largest.len() - 1], next_digit(&largest)) } else { largest };
    (digits.len(), digits) <= (largest.len(), &largest)
}

fn next_digit(number: &str) -> char {
    number.bytes().last().map_or('0', |digit| char::from(digit + 1))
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
