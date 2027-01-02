//! Offers other ways to write the SQL at the caret, with the same result.

mod conditions;
mod inserts;
mod lists;
mod names;
mod queries;
mod results;
mod values;

use std::ops::Range;

use ripgrip_sql::{
    Edit, TokenKind, needs_quotes,
    outline::{Clause, ClauseKind, Outline, Span},
    statement_at,
};

pub(crate) use self::names::{alias, aliases};
use super::{Change, Names, checks::changed_tables, unit_at};
use crate::{Catalog, Engine, complete::identifier};

/// Other ways to write the same at a selection. What is wrong there is up to [`super::check`].
pub fn changes(catalog: Option<&Catalog>, engine: Engine, text: &str, selection: Range<usize>) -> Vec<Change> {
    let dialect = engine.dialect();
    let Some(statement) = statement_at(text, selection.start, dialect) else { return Vec::new() };
    let statement = statement.range;
    let changed = changed_tables(text, engine);
    let mut found = Vec::new();
    // The parts of a `MERGE` follow rules of their own.
    if let Some(unit) = unit_at(text, selection.start, engine).filter(|unit| !unit.outline.merges()) {
        let outline = &unit.outline;
        let names = unit.names(engine, catalog).without(&changed);
        let before = outline.tokens.iter().rposition(|token| token.end <= selection.start);
        if let Some(index) = outline.token_at(selection.start).or(before) {
            let caret = selection.is_empty().then_some(selection.start);
            let writer = Writer { names: &names, outline, engine, index, caret };
            found.extend(writer.all());
            if unit.routine.is_none() {
                found.extend(inserts::merge_inserts(engine, &writer, statement.clone()));
            }
        }
        let start = statement.start;
        // Nobody would see its rows in a routine.
        let rows = if unit.routine.is_none() { affected_rows(engine, outline) } else { None };
        found.extend(rows.map(|sql| Change {
            stops: std::iter::once(start..start).collect(),
            ..Change::new("Write a SELECT for its rows", vec![Edit { range: start..start, text: format!("{sql};\n") }])
        }));
    }
    let mut titles = std::collections::HashSet::new();
    found.retain(|change| titles.insert(change.title.clone()));
    found
}

/// A query for the rows that an `UPDATE` or `DELETE` writes to.
fn affected_rows(engine: Engine, outline: &Outline) -> Option<String> {
    let query = outline.queries.iter().position(|query| query.parent.is_none() && query.target.is_some())?;
    let own = &outline.queries[query];
    // One in a `WITH` is only a part of the statement.
    let is_whole = own.span.end == outline.tokens.len();
    if !is_whole || !outline.is_any(own.span.start, &["UPDATE", "DELETE"]) {
        return None;
    }
    let target = own.clauses.iter().find(|clause| clause.kind == ClauseKind::Target)?;
    let label = outline.label(&own.sources[own.target?])?;
    // What comes in front, such as `WITH`, stays.
    let with = outline.slice(&(0..own.span.start));
    let with = if with.is_empty() { String::new() } else { format!("{with} ") };
    let has = |word: &str| target.head.clone().find(|index| outline.is(*index, word));
    let top = has("TOP").map(|top| format!("{} ", outline.slice(&(top..outline.top_end(top)))));
    let only = if has("ONLY").is_some() { "ONLY " } else { "" };
    let mut sql = format!("{with}SELECT {}{}.* FROM ", top.unwrap_or_default(), identifier(engine, &label));
    // `UPDATE a SET … FROM orders a` names a table from there.
    let place = own.sources[own.target?].span.start;
    let is_from = |clause: &&Clause| clause.kind == ClauseKind::From && clause.body.contains(&place);
    match own.clauses.iter().find(is_from) {
        Some(from) => sql.push_str(outline.slice(&from.body)),
        None => sql.push_str(&format!("{only}{}", outline.slice(&target.body))),
    }
    for clause in &own.clauses {
        let body = outline.slice(&clause.body);
        match clause.kind {
            // The other tables of `UPDATE … FROM` and `DELETE … USING`.
            ClauseKind::From if !is_from(&clause) => sql.push_str(&format!(", {body}")),
            ClauseKind::Where | ClauseKind::Order | ClauseKind::Limit => {
                sql.push_str(&format!(" {} {body}", outline.slice(&clause.head)));
            }
            _ => {}
        }
    }
    Some(sql)
}

struct Writer<'a, 'b> {
    names: &'b Names<'a>,
    outline: &'b Outline<'a>,
    engine: Engine,
    /// The token at the caret.
    index: usize,
    /// Its place in the text, if nothing is selected.
    caret: Option<usize>,
}

impl Writer<'_, '_> {
    fn all(&self) -> Vec<Change> {
        let mut found = Vec::new();
        found.extend(self.expand_star());
        found.extend(self.qualify());
        found.extend(self.unqualify());
        found.extend(self.create_table());
        found.extend(self.add_alias());
        found.extend(self.remove_alias());
        found.extend(self.to_cte());
        found.extend(self.inline_cte());
        found.extend(self.in_to_or());
        found.extend(self.or_to_in());
        found.extend(self.split_between());
        found.extend(self.make_between());
        found.extend(self.on_to_using());
        found.extend(self.using_to_on());
        found.extend(self.natural_to_using());
        found.extend(self.flip());
        found.extend(self.name_to_number());
        found.extend(self.distinct_to_group());
        found.extend(self.group_to_distinct());
        found.extend(self.show_group());
        found.extend(self.case_to_call());
        found.extend(self.call_to_case());
        found.extend(self.cast());
        found.extend(self.texts());
        found.extend(self.swap());
        found.extend(self.lines());
        found.extend(self.remove_column());
        found.extend(self.split_insert());
        found.extend(self.wrap());
        found.extend(self.quotes());
        found
    }

    /// A keyword in the case that the statement uses.
    fn word(&self, word: &str) -> String {
        self.names.word(word)
    }

    fn start(&self, index: usize) -> usize {
        self.outline.range(&(index..index + 1)).start
    }

    fn end(&self, index: usize) -> usize {
        self.outline.range(&(index..index + 1)).end
    }

    fn replace(&self, span: Span, text: impl Into<String>) -> Edit {
        let (range, mut text) = (self.outline.range(&span), text.into());
        // `SELECT*FROM t` needs no blanks, but words in the place of the star do.
        let is_word = |letter: Option<char>| letter.is_some_and(|letter| letter.is_alphanumeric() || letter == '_');
        if is_word(text.chars().next()) && is_word(self.outline.text[..range.start].chars().next_back()) {
            text.insert(0, ' ');
        }
        if is_word(text.chars().next_back()) && is_word(self.outline.text[range.end..].chars().next()) {
            text.push(' ');
        }
        Edit { range, text }
    }

    /// Whether two parts say the same. Their letter case counts in texts, and for the names of PostgreSQL in quotes.
    fn is_same(&self, a: &Span, b: &Span) -> bool {
        let outline = self.outline;
        let is_same = |(a, b): (usize, usize)| match [a, b].map(|index| outline.tokens[index].kind) {
            [TokenKind::String, _] | [_, TokenKind::String] => outline.str(a) == outline.str(b),
            [
                a_kind @ (TokenKind::Ident | TokenKind::QuotedIdent),
                b_kind @ (TokenKind::Ident | TokenKind::QuotedIdent),
            ] => {
                let [a, b] = [a, b].map(|index| outline.name(index));
                // Without quotes, `user` is not the column `"user"`.
                (a_kind == b_kind || !needs_quotes(&a, self.engine.dialect()))
                    && (a == b || !self.engine.is_postgres_like() && a.eq_ignore_ascii_case(&b))
            }
            _ => outline.str(a).eq_ignore_ascii_case(outline.str(b)),
        };
        a.len() == b.len() && a.clone().zip(b.clone()).all(is_same)
    }

    /// Whether two parts can say the same, but need not. In PostgreSQL, `user` is never the column `"user"`, but `key`
    /// is the column `"key"`.
    fn is_unclear(&self, a: &Span, b: &Span) -> bool {
        let is_quoted = |index: usize| self.outline.tokens[index].kind == TokenKind::QuotedIdent;
        let is_unclear = |(a, b): (usize, usize)| {
            let [first, second] = [a, b].map(|index| self.outline.name(index));
            is_quoted(a) != is_quoted(b)
                && first.eq_ignore_ascii_case(&second)
                && needs_quotes(&first, self.engine.dialect())
        };
        a.len() == b.len() && a.clone().zip(b.clone()).any(is_unclear)
    }

    fn insert(&self, at: usize, text: impl Into<String>) -> Edit {
        Edit { range: at..at, text: text.into() }
    }

    /// The source around the caret, from its join to its condition.
    fn source(&self) -> Option<(usize, usize)> {
        let query = self.outline.query_at(self.index)?;
        let contains = |source: &ripgrip_sql::outline::Source| {
            let start = source.join.as_ref().map_or(source.span.start, |join| join.head.start);
            let on = source.join.as_ref().and_then(|join| join.on.as_ref()).map(|on| on.end);
            let using = source.join.as_ref().and_then(|join| join.using.as_ref()?.last().map(|column| column + 2));
            let end = on.or(using).unwrap_or(source.alias.map_or(source.span.end, |alias| alias + 1));
            (start..end).contains(&self.index)
        };
        Some((query, self.outline.queries[query].sources.iter().position(contains)?))
    }
}

/// All edits of a change as one, and where the offsets are after it.
pub fn merge(text: &str, mut edits: Vec<Edit>, offsets: &[usize]) -> Option<(Edit, Vec<usize>)> {
    edits.sort_by_key(|edit| (edit.range.start, edit.range.end));
    let range = edits.first()?.range.start..edits.iter().map(|edit| edit.range.end).max()?;
    let (mut merged, mut at) = (String::new(), range.start);
    let mut moved = offsets.to_vec();
    for edit in &edits {
        // Two parts that overlap cannot both be done.
        if edit.range.start < at {
            continue;
        }
        merged.push_str(&text[at..edit.range.start]);
        let start = range.start + merged.len();
        merged.push_str(&edit.text);
        at = edit.range.end;
        for (moved, offset) in moved.iter_mut().zip(offsets) {
            if edit.range.start <= *offset {
                *moved = start + edit.text.len() + offset.saturating_sub(edit.range.end);
            }
        }
    }
    merged.push_str(&text[at..range.end]);
    Some((Edit { range, text: merged }, moved))
}
