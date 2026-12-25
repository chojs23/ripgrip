//! Short words that stand for whole statements.

use std::ops::Range;

use rdg_sql::{CompletionContext, Expected, statement_at, tokenize};

use super::{Candidate, CandidateKind, Case, identifier, relation_name};
use crate::{Catalog, Engine, code::changes::alias};

/// What `⟨…⟩` contains is filled in by the user.
const STATEMENTS: &[(&str, &str)] = &[
    ("sel", "SELECT * FROM ⟨⟩"),
    ("selw", "SELECT * FROM ⟨⟩ WHERE ⟨⟩"),
    ("selc", "SELECT count(*) FROM ⟨⟩"),
    ("selg", "SELECT ⟨⟩, count(*) FROM ⟨⟩ GROUP BY 1 ORDER BY 2 DESC"),
    ("ins", "INSERT INTO ⟨⟩ (⟨⟩) VALUES (⟨⟩)"),
    ("upd", "UPDATE ⟨⟩ SET ⟨⟩ = ⟨⟩ WHERE ⟨⟩"),
    ("del", "DELETE FROM ⟨⟩ WHERE ⟨⟩"),
    ("cte", "WITH ⟨rows⟩ AS (\n    SELECT ⟨*⟩ FROM ⟨⟩\n)\nSELECT * FROM ⟨rows⟩"),
    ("tab", "CREATE TABLE ⟨⟩ (\n    id ⟨integer⟩ PRIMARY KEY,\n    ⟨⟩\n)"),
    ("col", "ALTER TABLE ⟨⟩ ADD COLUMN ⟨⟩ ⟨text⟩"),
    ("ind", "CREATE INDEX ⟨⟩ ON ⟨⟩ (⟨⟩)"),
    ("view", "CREATE VIEW ⟨⟩ AS\nSELECT ⟨⟩"),
];

pub(super) fn for_statement(case: Case) -> impl Iterator<Item = Candidate> {
    STATEMENTS.iter().map(move |(name, text)| template(name, text, case))
}

fn template(name: &str, text: &str, case: Case) -> Candidate {
    let (insert, stops) = parse(text, case);
    let shown = case.write(&text.replace("⟨⟩", "…").replace(['⟨', '⟩'], ""));
    let shown: Vec<&str> = shown.split_whitespace().collect();
    Candidate { stops, ..Candidate::new(name, insert, CandidateKind::Template).detail(shown.join(" ")) }
}

/// Takes the marks out of a template. Behind its last place the user goes on after it.
fn parse(text: &str, case: Case) -> (String, Vec<Range<usize>>) {
    let (mut insert, mut stops, mut start) = (String::new(), Vec::new(), 0);
    for letter in text.chars() {
        match letter {
            '⟨' => start = insert.len(),
            '⟩' => stops.push(start..insert.len()),
            _ if case == Case::Lower => insert.extend(letter.to_lowercase()),
            _ => insert.push(letter),
        }
    }
    if stops.last().is_some_and(|last| last.end < insert.len()) {
        stops.push(insert.len()..insert.len());
    }
    (insert, stops)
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
