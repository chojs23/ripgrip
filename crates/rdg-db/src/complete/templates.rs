//! Short words that stand for whole statements.

use std::ops::Range;

use rdg_sql::{CompletionContext, Expected, statement_at, tokenize};
use serde::{Deserialize, Serialize};

use super::{Candidate, CandidateKind, Case, identifier, relation_name};
use crate::{Catalog, Engine, code::changes::alias};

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
    ("cte", "WITH ${rows} AS (\n    SELECT ${*} FROM ${}\n)\nSELECT * FROM ${rows}"),
    ("tab", "CREATE TABLE ${} (\n    id ${integer} PRIMARY KEY,\n    ${}\n)"),
    ("col", "ALTER TABLE ${} ADD COLUMN ${} ${text}"),
    ("ind", "CREATE INDEX ${} ON ${} (${})"),
    ("view", "CREATE VIEW ${} AS\nSELECT ${}"),
];

/// The templates for the start of a statement, without those that the user has replaced.
pub(super) fn for_statement(own: &[Template], case: Case) -> impl Iterator<Item = Candidate> {
    let is_replaced = |name: &str| own.iter().any(|own| own.name.eq_ignore_ascii_case(name));
    STATEMENTS.iter().filter(move |(name, _)| !is_replaced(name)).map(move |(name, text)| {
        candidate(
            name,
            &match case {
                Case::Upper => (*text).to_owned(),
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

/// `customers.from` becomes a query of the table.
pub(super) fn for_table(
    catalog: &Catalog,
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
        3 => text[start..before].split('.').next().map(rdg_sql::unquote),
        _ => return Vec::new(),
    };
    let Some((schema, table)) = catalog.table(schema.as_deref(), name).filter(|_| engine != Engine::DynamoDb) else {
        return Vec::new();
    };
    let relation = relation_name(catalog, engine, schema, table);
    let columns: Vec<String> = table.columns.iter().map(|column| identifier(engine, &column.name)).collect();
    let short = alias(engine, &table.name, &[]);
    let (select, from, count) = (case.write("SELECT"), case.write("FROM"), "count(*)");
    let with_alias: Vec<String> = columns.iter().map(|column| format!("{short}.{column}")).collect();
    let all = [
        ("from", format!("{select} * {from} {relation}")),
        ("cfrom", format!("{select} {} {from} {relation}", columns.join(", "))),
        ("afrom", format!("{select} {} {from} {relation} {short}", with_alias.join(", "))),
        ("count", format!("{select} {count} {from} {relation}")),
    ];
    let candidate = |(name, insert): (&str, String)| Candidate {
        start: Some(start),
        ..Candidate::new(name, insert.clone(), CandidateKind::Template).detail(insert)
    };
    all.into_iter().map(candidate).collect()
}
