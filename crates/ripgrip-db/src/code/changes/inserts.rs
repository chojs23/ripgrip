//! Rows and columns of `INSERT`.

use std::ops::Range;

use ripgrip_sql::{
    Edit, TokenKind,
    outline::{ClauseKind, Outline, Span},
    split, tokenize,
};

use super::{Change, Writer};
use crate::Engine;

impl Writer<'_, '_> {
    pub(super) fn remove_column(&self) -> Option<Change> {
        let outline = self.outline;
        let own = outline.queries.iter().find(|query| {
            let parts = query.columns.iter().chain(query.rows.iter().flatten());
            !query.columns.is_empty() && parts.into_iter().any(|part| part.contains(&self.index))
        })?;
        let mut lists: Vec<Vec<Span>> = vec![own.columns.clone()];
        lists.extend(own.rows.iter().cloned());
        if let Some(select) = own.select {
            let items = &outline.queries[select].items;
            let has_star = items.iter().any(|item| item.is_star) || outline.queries[select].set.is_some();
            if has_star {
                return None;
            }
            lists.push(
                items.iter().map(|item| item.value.start..item.alias.map_or(item.value.end, |a| a + 1)).collect(),
            );
        }
        let position = lists.iter().find_map(|list| list.iter().position(|part| part.contains(&self.index)))?;
        if own.columns.len() < 2 || lists.iter().any(|list| list.len() != own.columns.len()) {
            return None;
        }
        let remove = |list: &Vec<Span>| {
            let own = outline.range(&list[position]);
            // Its comma goes too: the one behind it, or in front of the last one.
            let range = match list.get(position + 1) {
                Some(next) => own.start..outline.range(next).start,
                None => outline.range(&list[position - 1]).end..own.end,
            };
            Edit { range, text: String::new() }
        };
        let name = outline.slice(&own.columns[position]);
        Some(Change::new(format!("Remove {name} and its values"), lists.iter().map(remove).collect()))
    }

    pub(super) fn split_insert(&self) -> Option<Change> {
        let outline = self.outline;
        let own = outline.queries.iter().find(|query| query.parent.is_none())?;
        let values = own.clauses.iter().find(|clause| clause.kind == ClauseKind::Values)?;
        let is_there = self.index <= values.head.start && outline.is(own.span.start, "INSERT");
        if !is_there || own.rows.len() < 2 || own.rows.iter().any(Vec::is_empty) {
            return None;
        }
        let head = outline.slice(&(own.span.start..values.head.end));
        let first = outline.range(&own.rows[0][0]).start;
        // `AS new` of MySQL belongs to each of them too.
        let last = own.rows.last()?.last()?.end + 1;
        let after = outline.slice(&(last..own.span.end));
        let after = if after.is_empty() { String::new() } else { format!(" {after}") };
        let row = |row: &Vec<Span>| outline.slice(&(row[0].start - 1..row[row.len() - 1].end + 1));
        let statements: Vec<String> = own.rows.iter().map(|own| format!("{head} {}{after}", row(own))).collect();
        debug_assert!(first > outline.range(&own.span).start);
        let edit = Edit { range: outline.range(&own.span), text: statements.join(";\n") };
        Some(Change::new(format!("Split into {} INSERTs", own.rows.len()), vec![edit]))
    }
}

/// Puts the rows of the next `INSERT`s into the same table together with this one.
pub(super) fn merge_inserts(engine: Engine, writer: &Writer, statement: Range<usize>) -> Option<Change> {
    let text = writer.outline.text;
    // The part up to `VALUES`, and the rows.
    let parts = |outline: &Outline| {
        let own = outline.queries.first()?;
        let values = own.clauses.last().filter(|clause| clause.kind == ClauseKind::Values)?;
        // On many servers, a name with other letters is another table.
        let head = (own.span.start..values.head.end).map(|index| match outline.tokens[index].kind {
            TokenKind::Keyword => outline.str(index).to_lowercase(),
            _ => outline.str(index).to_owned(),
        });
        outline.is(own.span.start, "INSERT").then(|| (head.collect::<Vec<_>>(), outline.range(&values.body)))
    };
    let has_comment = |range: Range<usize>| {
        let mut tokens = tokenize(&text[range], engine.dialect()).into_iter();
        tokens.any(|token| token.kind == TokenKind::Comment)
    };
    let (head, rows) = parts(writer.outline)?;
    let mut merged = text[rows.clone()].to_owned();
    let (mut end, mut end_of_rows) = (statement.end, rows.end);
    let mut count = 0;
    for next in split(text, engine.dialect()).into_iter().filter(|next| next.range.start >= statement.end) {
        let outline = Outline::new(text, next.range.clone(), engine.dialect());
        let Some((_, rows)) = outline.as_ref().and_then(parts).filter(|(other, _)| *other == head) else { break };
        if has_comment(end_of_rows..rows.start) {
            break;
        }
        end_of_rows = rows.end;
        merged.push_str(&format!(",\n{}", &text[rows]));
        end = next.range.end;
        count += 1;
    }
    let title = format!("Join with the next {}", if count == 1 { "INSERT".into() } else { format!("{count} INSERTs") });
    (count > 0).then(|| Change::new(title, vec![Edit { range: rows.start..end, text: merged }]))
}
