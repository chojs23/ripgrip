//! Finds the parts of a script that can be folded away.

use std::cmp::Reverse;

use crate::{Dialect, TokenKind, routine::Routine, split, tokenize};

/// Hides the lines between two others, which are counted from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fold {
    pub start: usize,
    /// The next line that stays. It can be the one behind the text.
    pub end: usize,
}

/// The folds by their first line. If more than one starts there, it is the largest of them.
pub fn folds(text: &str, dialect: Dialect) -> Vec<Fold> {
    if dialect == Dialect::Redis {
        return Vec::new();
    }
    let breaks: Vec<usize> = text.match_indices('\n').map(|(offset, _)| offset).collect();
    let line = |offset: usize| breaks.partition_point(|end| *end < offset);
    let mut folds = Vec::new();
    let statements = split(text, dialect);
    // Of a statement only the first line stays, as it says which one it is.
    folds.extend(statements.iter().map(|s| Fold { start: line(s.range.start), end: line(s.range.end) + 1 }));

    for routine in statements.iter().filter_map(|s| Routine::new(text, s.range.clone(), dialect)) {
        let steps = routine.all_steps().into_iter().filter(|step| step.parts.iter().any(|part| !part.is_empty()));
        // The last line stays, as it says what ends there.
        folds.extend(steps.map(|step| Fold { start: line(step.range.start), end: line(step.range.end) }));
    }

    let tokens: Vec<_> = tokenize(text, dialect).into_iter().filter(|t| t.kind != TokenKind::Whitespace).collect();
    let mut last_line = None;
    // The first and the last of the comments that follow each other.
    let mut comments: Option<(usize, usize)> = None;
    let mut regions = Vec::new();
    for token in &tokens {
        let word = text[token.range()].trim_end();
        let (first, last) = (line(token.start), line(token.start + word.len()));
        let is_alone = last_line.replace(last) != Some(first);
        match token.kind {
            // Also the body of a function, which is a string in PostgreSQL.
            TokenKind::Comment | TokenKind::String if first < last => folds.push(Fold { start: first, end: last }),
            TokenKind::Comment if is_alone => {
                let title = word.trim_start_matches(['-', '#', '/', ' ']);
                let is = |mark: &str| title.get(..mark.len()).is_some_and(|start| start.eq_ignore_ascii_case(mark));
                if is("region") {
                    regions.push(first);
                } else if is("endregion") {
                    folds.extend(regions.pop().map(|start| Fold { start, end: first + 1 }));
                } else if let Some((_, end)) = comments.as_mut().filter(|(_, end)| *end + 1 == first) {
                    *end = first;
                } else {
                    folds.extend(comments.replace((first, first)).map(|(start, end)| Fold { start, end: end + 1 }));
                }
            }
            _ => {}
        }
    }
    folds.extend(comments.map(|(start, end)| Fold { start, end: end + 1 }));

    let tokens: Vec<_> = tokens.into_iter().filter(|token| token.kind != TokenKind::Comment).collect();
    let word = |index: usize| tokens.get(index).map_or("", |token| &text[token.range()]);
    let is = |index: usize, words: &[&str]| words.iter().any(|other| other.eq_ignore_ascii_case(word(index)));
    let mut starts = statements.iter().map(|statement| statement.range.start).peekable();
    // What closes each open part, and the line where it starts.
    let mut open: Vec<(&str, usize)> = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        // Nothing goes on in the next statement, even if it was not closed.
        if starts.next_if(|start| *start <= token.start).is_some() {
            open.clear();
        }
        let closes = match () {
            _ if is(index, &["("]) => {
                open.push((")", line(token.start)));
                continue;
            }
            // Without this, `END CASE` and `BEGIN;` would start something.
            _ if is(index, &["CASE"]) && !(index > 0 && is(index - 1, &["END"]))
                || is(index, &["BEGIN"]) && !is(index + 1, &["", ";", "TRANSACTION", "WORK", "ISOLATION", "READ"]) =>
            {
                open.push(("END", line(token.start)));
                continue;
            }
            _ if is(index, &[")"]) => ")",
            _ if is(index, &["END"]) && !is(index + 1, &["IF", "LOOP", "WHILE", "REPEAT", "FOR"]) => "END",
            _ => continue,
        };
        if let Some(position) = open.iter().rposition(|(end, _)| *end == closes) {
            folds.push(Fold { start: open[position].1, end: line(token.start) });
            open.truncate(position);
        }
    }

    folds.retain(|fold| fold.end > fold.start + 1);
    folds.sort_by_key(|fold| (fold.start, Reverse(fold.end)));
    folds.dedup_by_key(|fold| fold.start);
    folds
}
