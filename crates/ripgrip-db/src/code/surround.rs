//! Puts something around a part of the SQL.

use std::ops::Range;

use ripgrip_sql::{Edit, TokenKind, split, tokenize};

use super::{Change, extend};
use crate::{
    Engine, Value,
    complete::{Case, Template},
    edit::literal,
};

/// The place in a template that takes the selected SQL.
const SELECTED: &str = "${selected}";

/// What fits around a query or another statement. MySQL reserves `rows`.
const QUERY: &[&str] = &[
    FROM_QUERY,
    "WITH ${found} AS (\n${selected}\n)\nSELECT * FROM ${found}",
    "CREATE VIEW ${name} AS\n${selected}",
    NEW_TABLE,
    "EXISTS (${selected})",
];

/// What fits around a value or a condition.
const VALUE: &[&str] = &[
    "count(${selected})",
    "coalesce(${selected}, ${0})",
    CAST,
    "CASE WHEN ${selected} THEN ${1} ELSE 0 END",
    "NOT (${selected})",
];

const FROM_QUERY: &str = "SELECT * FROM (${selected}) AS ${found}";
const NEW_TABLE: &str = "CREATE TABLE ${name} AS\n${selected}";
const CAST: &str = "CAST(${selected} AS ${text})";
const TRANSACTION: &str = "BEGIN;\n${selected};\nCOMMIT;";
const TEXT: &str = "'${selected}'";

/// All that can go around the selection, or around the word at the caret. The templates of the
/// user are among them if they have a place for it.
pub fn surround(engine: Engine, text: &str, selection: Range<usize>, templates: &[Template]) -> Vec<Change> {
    if !engine.dialect().is_sql() {
        return Vec::new();
    }
    let selection = if selection.is_empty() { extend(engine, text, selection) } else { selection };
    let inside = &text[selection.clone()];
    let start = selection.end - inside.trim_start().len();
    let mut range = start..start + inside.trim().len();
    if range.is_empty() {
        return Vec::new();
    }
    let dialect = engine.dialect();
    let is_single = split(&text[range.clone()], dialect).len() < 2;
    let tokens = tokenize(&text[range.clone()], dialect);
    let ends_with_comment = tokens
        .last()
        .is_some_and(|last| last.kind == TokenKind::Comment && !text[range.start + last.start..].starts_with("/*"));
    let first = tokens.into_iter().find(|token| !token.is_trivia());
    let first = first.map_or("", |token| &text[range.start + token.start..range.start + token.end]);
    let is_query = ["SELECT", "WITH", "VALUES", "TABLE"].iter().any(|word| word.eq_ignore_ascii_case(first));
    let is_whole = split(text, dialect).iter().any(|statement| {
        let whole = statement.range.clone();
        range.start <= whole.start && whole.end <= range.end
    });
    let case = Case::of(text, &(range.start..range.start), engine);
    let own = templates.iter().filter(|template| template.text.contains(SELECTED));
    let own = own.map(|template| (template.name.clone(), template.text.clone()));

    let mut all: Vec<(String, String)> = Vec::new();
    let mut add = |shape: &str| {
        let shape = match (engine, shape) {
            (Engine::SqlServer, TRANSACTION) => "BEGIN TRANSACTION;\n${selected};\nCOMMIT;",
            (Engine::SqlServer, NEW_TABLE) => "SELECT * INTO ${name} FROM (\n${selected}\n) AS ${found}",
            (Engine::SqlServer, CAST) => "CAST(${selected} AS ${nvarchar(max)})",
            (Engine::Mysql, CAST) => "CAST(${selected} AS ${char})",
            (Engine::Oracle, CAST) => "CAST(${selected} AS ${varchar2(255)})",
            (Engine::Oracle, TRANSACTION) => "SET TRANSACTION READ WRITE;\n${selected};\nCOMMIT;",
            (Engine::Oracle, FROM_QUERY) => "SELECT * FROM (${selected}) ${found}",
            _ => shape,
        };
        let shape = case.around(shape);
        all.push((title(&shape), shape));
    };
    if is_whole && engine != Engine::DynamoDb {
        add(TRANSACTION);
    }
    if is_single && (is_query || !is_whole) {
        add("(${selected})");
        if engine != Engine::DynamoDb {
            (if is_query { QUERY } else { VALUE }).iter().for_each(|shape| add(shape));
        }
        if !is_whole {
            add(TEXT);
        }
    }
    all.extend(own);

    // A sign at the end belongs to the text around a statement, and not into it.
    let has_sign = text[range.clone()].ends_with(';');
    range.end -= usize::from(has_sign);
    let change = |(title, shape): (String, String)| {
        let mut range = range.clone();
        let shape = match shape.strip_suffix(';') {
            // This brings its own.
            Some(_) if has_sign || text[range.end..].starts_with(';') => {
                range.end += 1;
                shape
            }
            _ => shape,
        };
        let selected = text[range.clone()].trim_end_matches(';');
        let (sql, mut stops) = match shape == TEXT {
            true => fill(SELECTED, &literal(engine, &Value::Text(selected.to_owned()))),
            // What comes behind it would be a part of the comment.
            false if ends_with_comment => fill(&shape, &format!("{selected}\n")),
            false => fill(&shape, selected),
        };
        stops.iter_mut().for_each(|stop| *stop = range.start + stop.start..range.start + stop.end);
        Change { stops, ..Change::new(title, vec![Edit { range, text: sql }]) }
    };
    all.into_iter().map(change).collect()
}

/// The shape on one line, with a sign for the selected SQL.
fn title(shape: &str) -> String {
    let shown = Template::places(shape).into_iter().rev().fold(shape.to_owned(), |mut shown, place| {
        let inside = &shape[place.start + 2..place.end - 1];
        let inside = if &shape[place.clone()] == SELECTED { "…" } else { inside };
        shown.replace_range(place, inside);
        shown
    });
    shown.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Puts the SQL into the shape. The other places are left for the user, and then the end.
fn fill(shape: &str, selected: &str) -> (String, Vec<Range<usize>>) {
    let (mut sql, mut stops, mut at) = (String::new(), Vec::new(), 0);
    for place in Template::places(shape) {
        sql.push_str(&shape[at..place.start]);
        if &shape[place.clone()] == SELECTED {
            sql.push_str(selected);
        } else {
            let inside = &shape[place.start + 2..place.end - 1];
            stops.push(sql.len()..sql.len() + inside.len());
            sql.push_str(inside);
        }
        at = place.end;
    }
    sql.push_str(&shape[at..]);
    stops.push(sql.len()..sql.len());
    (sql, stops)
}
