//! Short words that stand for whole statements.

use std::ops::Range;

use ripgrip_sql::{CompletionContext, Expected, statement_at, tokenize};
use serde::{Deserialize, Serialize};

use super::{Candidate, CandidateKind, Case, Qualify, identifier, relation_name};
use crate::{
    Catalog, ColumnInfo, Engine,
    code::{
        changes::alias,
        joins::{Side, conditions, related},
    },
};

/// A short word that stands for a longer text, such as `today` for a whole query. The places in
/// the text that the user fills in are written as `${}`, or `${orders}` if they already contain
/// something.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Template {
    pub name: String,
    pub text: String,
}

impl Template {
    /// Those that are there from the start.
    pub fn built_in() -> impl Iterator<Item = Template> {
        STATEMENTS.iter().map(|(name, text)| Template { name: (*name).into(), text: (*text).into() })
    }

    /// Whether the editor sees this as one word while it is typed.
    pub fn is_name(name: &str) -> bool {
        name.chars().all(|c| c.is_alphanumeric() || c == '_') && !name.starts_with(|c: char| c.is_numeric())
    }

    /// The places in a text, with the signs around them.
    pub fn places(text: &str) -> Vec<Range<usize>> {
        let place = |(start, _): (usize, &str)| {
            let inside = &text[start + 2..];
            let inside = &inside[..inside.find('}')?];
            // A sign that is never closed is no place.
            let is_closed = !inside.contains('\n') && !inside.contains("${");
            is_closed.then(|| start..start + 2 + inside.len() + 1)
        };
        text.match_indices("${").filter_map(place).collect()
    }
}

/// These follow the case of the statement around them.
const STATEMENTS: &[(&str, &str)] = &[
    ("sel", "SELECT * FROM ${}"),
    ("selw", "SELECT * FROM ${} WHERE ${}"),
    ("selc", "SELECT count(*) FROM ${}"),
    ("selg", "SELECT ${}, count(*) FROM ${} GROUP BY 1 ORDER BY 2 DESC"),
    ("ins", "INSERT INTO ${} (${}) VALUES (${})"),
    ("upd", "UPDATE ${} SET ${} = ${} WHERE ${}"),
    ("del", "DELETE FROM ${} WHERE ${}"),
    ("cte", "WITH ${found} AS (\n    SELECT ${*} FROM ${}\n)\nSELECT * FROM ${found}"),
    ("tab", "CREATE TABLE ${} (\n    id ${integer} PRIMARY KEY,\n    ${}\n)"),
    ("col", "ALTER TABLE ${} ADD COLUMN ${} ${text}"),
    ("ind", "CREATE INDEX ${} ON ${} (${})"),
    ("view", "CREATE VIEW ${} AS\nSELECT ${}"),
];

/// The templates for the start of a statement, without those that the user has replaced.
pub(super) fn for_statement(own: &[Template], engine: Engine, case: Case) -> impl Iterator<Item = Candidate> {
    let is_replaced = |name: &str| own.iter().any(|own| own.name.eq_ignore_ascii_case(name));
    STATEMENTS.iter().filter(move |(name, _)| !is_replaced(name)).map(move |(name, text)| {
        let text = match (engine, *name) {
            // It takes the number of a column for a value that is the same in each row.
            (Engine::SqlServer, "selg") => "SELECT ${}, count(*) FROM ${} GROUP BY ${} ORDER BY 2 DESC",
            (Engine::Oracle, "selg") => "SELECT ${}, count(*) FROM ${} GROUP BY ${} ORDER BY 2 DESC",
            (Engine::Oracle, "col") => "ALTER TABLE ${} ADD ${} ${varchar2(255)}",
            (Engine::SqlServer, "col") => "ALTER TABLE ${} ADD ${} ${nvarchar(255)}",
            _ => text,
        };
        candidate(
            name,
            &match case {
                Case::Upper => text.to_owned(),
                Case::Lower => text.to_lowercase(),
            },
            CandidateKind::Template,
        )
    })
}

/// The templates of the user, exactly as they were written.
pub(super) fn own(templates: &[Template]) -> impl Iterator<Item = Candidate> {
    templates.iter().map(|template| candidate(&template.name, &template.text, CandidateKind::OwnTemplate))
}

/// A text with places, for a word that starts it.
pub(super) fn shape(name: &str, text: &str) -> Candidate {
    candidate(name, text, CandidateKind::Template)
}

fn candidate(name: &str, text: &str, kind: CandidateKind) -> Candidate {
    let (mut insert, mut shown, mut stops, mut at) = (String::new(), String::new(), Vec::new(), 0);
    for place in Template::places(text) {
        let (before, inside) = (&text[at..place.start], &text[place.start + 2..place.end - 1]);
        insert.push_str(before);
        stops.push(insert.len()..insert.len() + inside.len());
        insert.push_str(inside);
        shown.extend([before, if inside.is_empty() { "…" } else { inside }]);
        at = place.end;
    }
    insert.push_str(&text[at..]);
    shown.push_str(&text[at..]);
    // Behind the last place the user goes on after the text.
    if stops.last().is_some_and(|last| last.end < insert.len()) {
        stops.push(insert.len()..insert.len());
    }
    let shown = shown.split_whitespace().collect::<Vec<_>>().join(" ");
    Candidate { stops, ..Candidate::new(name, insert, kind).detail(shown) }
}

/// What a value becomes with one of these behind it, as in `total.cast`.
const VALUES: &[(&str, &str)] = &[
    ("cast", "CAST(${value} AS ${})"),
    ("coalesce", "COALESCE(${value}, ${})"),
    ("isnull", "${value} IS NULL"),
    ("notnull", "${value} IS NOT NULL"),
    ("in", "${value} IN (${})"),
    ("between", "${value} BETWEEN ${} AND ${}"),
    ("count", "COUNT(${value})"),
];

/// The templates for a value that starts at `start`. Of a name that could also stand for a table,
/// only those that no column is called like.
pub(super) fn for_value(value: &str, start: usize, is_column: bool, case: Case) -> impl Iterator<Item = Candidate> {
    let fitting = VALUES.iter().filter(move |(name, _)| is_column || *name == "cast");
    fitting.map(move |(name, shape)| {
        let text = case.around(shape).replace("${value}", value);
        Candidate { start: Some(start), ..candidate(name, &text, CandidateKind::Template) }
    })
}

/// Whether a new row brings the value of a column, and not the server.
pub(super) fn is_given(engine: Engine, column: &ColumnInfo) -> bool {
    // SQLite also numbers the rows with such a column.
    let is_row_id = engine == Engine::Sqlite && column.primary_key && column.type_name.eq_ignore_ascii_case("integer");
    !column.generated && !column.identity && !is_row_id
}

/// `customers.from` becomes a query of the table.
pub(super) fn for_table(
    catalog: &Catalog,
    qualify: Qualify,
    engine: Engine,
    text: &str,
    context: &CompletionContext,
    case: Case,
) -> Vec<Candidate> {
    let Expected::Member(name) = &context.expected else { return Vec::new() };
    let before = context.prefix.start - 1;
    let start = statement_at(text, before, engine.dialect()).map_or(0, |statement| statement.range.start);
    let words = tokenize(&text[start..before], engine.dialect()).into_iter().filter(|t| !t.is_trivia());
    let schema = match words.count() {
        1 => None,
        // `public.orders`
        3 => text[start..before].split('.').next().map(ripgrip_sql::unquote),
        _ => return Vec::new(),
    };
    // Whoever has written the schema needs it.
    let qualify = if schema.is_some() && qualify == Qualify::Never { Qualify::WhereNeeded } else { qualify };
    let Some((schema, table)) = catalog.table(schema.as_deref(), name).filter(|_| engine != Engine::DynamoDb) else {
        return Vec::new();
    };
    let relation = relation_name(catalog, qualify, engine, schema, table);
    let columns: Vec<String> = table.columns.iter().map(|column| identifier(engine, &column.name)).collect();
    let short = alias(engine, &table.name, &[]);
    let [select, from, filter, join, on] = ["SELECT", "FROM", "WHERE", "JOIN", "ON"].map(|word| case.write(word));
    let with_alias: Vec<String> = columns.iter().map(|column| format!("{short}.{column}")).collect();
    let mut all = vec![
        ("from".to_owned(), format!("{select} * {from} {relation}")),
        ("cfrom".into(), format!("{select} {} {from} {relation}", columns.join(", "))),
        ("afrom".into(), format!("{select} {} {from} {relation} {short}", with_alias.join(", "))),
        ("count".into(), format!("{select} count(*) {from} {relation}")),
        ("where".into(), format!("{select} * {from} {relation} {filter} ${{}}")),
    ];

    // Below their own names, as somebody who types `join` can mean any of them.
    let own = Side { schema, table, label: table.name.clone() };
    let others = related(catalog, &own).into_iter().filter(|(_, other)| other.name != table.name);
    all.extend(others.take(JOINS).filter_map(|(schema, other)| {
        let relation_of_other = relation_name(catalog, qualify, engine, schema, other);
        let condition = conditions(engine, &Side { schema, table: other, label: other.name.clone() }, &own);
        let condition = condition.into_iter().next()?;
        let joined = format!("{select} * {from} {relation} {join} {relation_of_other} {on} {condition}");
        Some((format!("join {}", other.name), joined))
    }));

    if !table.kind.is_view() {
        let given = table.columns.iter().filter(|column| is_given(engine, column));
        let given: Vec<String> = given.map(|column| identifier(engine, &column.name)).collect();
        let places: Vec<String> = given.iter().map(|name| format!("${{{name}}}")).collect();
        if !given.is_empty() {
            let (insert, values) = (case.write("INSERT INTO"), case.write("VALUES"));
            let row = format!("{insert} {relation} ({}) {values} ({})", given.join(", "), places.join(", "));
            all.push(("insert".into(), row));
        }
        let keys = table.columns.iter().filter(|column| column.primary_key);
        let keys: Vec<String> = keys.map(|key| format!("{} = ${{}}", identifier(engine, &key.name))).collect();
        let row = if keys.is_empty() { "${}".to_owned() } else { keys.join(&format!(" {} ", case.write("AND"))) };
        let (update, set, delete) = (case.write("UPDATE"), case.write("SET"), case.write("DELETE FROM"));
        all.push(("update".into(), format!("{update} {relation} {set} ${{}} = ${{}} {filter} {row}")));
        all.push(("delete".into(), format!("{delete} {relation} {filter} {row}")));
    }
    let candidate = |(name, text): (String, String)| Candidate {
        start: Some(start),
        ..candidate(&name, &text, CandidateKind::Template)
    };
    all.into_iter().map(candidate).collect()
}

/// How many tables `orders.join` offers. The most likely ones come first.
const JOINS: usize = 5;
