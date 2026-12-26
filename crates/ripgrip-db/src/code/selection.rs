//! Moves and selects by the parts of the SQL instead of by its characters.

use std::ops::Range;

use ripgrip_sql::{outline::Outline, split, statement_at, tokenize};

use super::{routine_at, unit_at};
use crate::Engine;

/// The next larger part around a selection: the word, the expression, the clause, the query,
/// the statement, and at last everything.
pub fn extend(engine: Engine, text: &str, selection: Range<usize>) -> Range<usize> {
    let dialect = engine.dialect();
    let tokens = tokenize(text, dialect);
    let mut parts: Vec<_> = tokens.iter().filter(|token| !token.is_trivia()).map(|token| token.range()).collect();
    parts.push(0..text.len());
    if let Some(statement) = statement_at(text, selection.start, dialect) {
        parts.push(statement.range);
        if let Some(routine) = routine_at(text, selection.start, engine) {
            // PostgreSQL has the body in one string.
            let words = tokenize(&text[routine.body.clone()], dialect).into_iter().filter(|token| !token.is_trivia());
            let start = routine.body.start;
            parts.extend(words.map(|token| start + token.start..start + token.end));
            parts.extend(routine.all_steps().into_iter().map(|step| step.range.clone()));
            parts.push(routine.body.clone());
        }
        if let Some(unit) = unit_at(text, selection.start, engine) {
            parts.extend(unit.range());
            parts.extend(spans(&unit.outline).into_iter().map(|span| unit.outline.range(&span)));
        }
    }
    let is_larger = |part: &Range<usize>| {
        part.start <= selection.start && selection.end <= part.end && part.len() > selection.len()
    };
    parts.into_iter().filter(is_larger).min_by_key(Range::len).unwrap_or(selection)
}

/// Every part of a statement that is worth a stop on the way.
fn spans(outline: &Outline) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    for index in 0..outline.tokens.len() {
        if outline.is(index, "(") {
            let close = outline.close(index).min(outline.tokens.len());
            spans.push(index + 1..close);
            spans.extend(outline.list(index + 1..close));
            // The call of a function belongs together with its name.
            let is_call = index > 0 && outline.is_name(index - 1);
            spans.push(index - usize::from(is_call)..(close + 1).min(outline.tokens.len()));
        }
        // `schema.table.column`
        if outline.is(index, ".") && index > 0 {
            let start =
                (0..index).rev().step_by(2).take_while(|i| outline.is(i + 1, ".") && outline.is_name(*i)).last();
            let end = (index..outline.tokens.len()).step_by(2).take_while(|i| outline.is(*i, ".")).last();
            if let (Some(start), Some(end)) = (start, end) {
                spans.push(start..(end + 2).min(outline.tokens.len()));
            }
        }
    }
    for query in &outline.queries {
        spans.push(query.span.clone());
        for clause in &query.clauses {
            spans.push(clause.body.clone());
            spans.push(clause.head.start..clause.body.end);
            spans.extend(outline.list(clause.body.clone()));
            spans.extend(conditions(outline, clause.body.clone()));
        }
        for source in &query.sources {
            let end = source.alias.map_or(source.span.end, |alias| alias + 1);
            spans.push(source.span.start..end);
            if let Some(on) = source.join.as_ref().and_then(|join| join.on.clone()) {
                spans.extend(conditions(outline, on.clone()));
                spans.push(source.span.start..on.end);
                spans.push(on);
            }
        }
    }
    spans.extend(outline.ctes.iter().map(|cte| cte.span.clone()));
    spans.retain(|span| !span.is_empty());
    spans
}

/// The parts between `AND` and `OR`.
fn conditions(outline: &Outline, span: Range<usize>) -> Vec<Range<usize>> {
    let mut parts = Vec::new();
    let mut start = span.start;
    for index in outline.top_level(span.clone()) {
        if outline.is_any(index, &["AND", "OR"]) {
            parts.push(start..index);
            start = index + 1;
        }
    }
    parts.push(start..span.end);
    parts
}

/// The start of the statement before or after the caret.
pub fn neighbour(engine: Engine, text: &str, offset: usize, forward: bool) -> Option<usize> {
    let mut starts = split(text, engine.dialect()).into_iter().map(|statement| statement.range.start);
    if forward { starts.find(|start| *start > offset) } else { starts.rfind(|start| *start < offset) }
}
