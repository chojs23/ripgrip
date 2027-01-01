//! Things in a text that an operator can be about, whatever part of them the caret is in.

use std::ops::Range;

use super::text::{first_used, is_blank, line_end, line_start, paragraph, run_end, run_start};
use crate::{Dialect, TokenKind, statement_at, tokenize};

/// What belongs together at a place.
pub struct Object {
    pub range: Range<usize>,
    /// It is about whole lines.
    pub lines: bool,
}

impl Object {
    fn part(range: Range<usize>) -> Self {
        Self { range, lines: false }
    }
}

/// `around` also takes what surrounds it, such as the brackets or the blanks behind a word.
pub fn object(text: &str, at: usize, name: char, around: bool, count: usize, dialect: Dialect) -> Option<Object> {
    match name {
        'w' | 'W' => word(text, at, name == 'W', around, count).map(Object::part),
        '"' | '\'' | '`' => quoted(text, at, name, around, count, dialect).map(Object::part),
        '(' | ')' | 'b' => bracketed(text, at, "()", around, count, dialect).map(Object::part),
        '[' | ']' => bracketed(text, at, "[]", around, count, dialect).map(Object::part),
        '{' | '}' | 'B' => bracketed(text, at, "{}", around, count, dialect).map(Object::part),
        'p' => paragraphs(text, at, around, count).map(|range| Object { range, lines: true }),
        's' => statement(text, at, around, dialect),
        _ => None,
    }
}

fn word(text: &str, at: usize, big: bool, around: bool, count: usize) -> Option<Range<usize>> {
    let limit = line_end(text, at);
    if at == limit {
        return Some(at..at);
    }
    let start = run_start(text, at, big).max(line_start(text, at));
    let is_blank_at = |at: usize| text[at..limit].starts_with(is_blank);
    let run = |at: usize| if at < limit { run_end(text, at, big).min(limit) } else { at };
    let mut end = start;
    for _ in 0..count {
        let was_blank = is_blank_at(end);
        end = run(end);
        if around && (was_blank || is_blank_at(end)) {
            end = run(end);
        }
    }
    // Behind the last word there are no blanks, so those before it go. The indentation stays.
    if around && !is_blank_at(start) && !text[..end].ends_with(is_blank) {
        let left = text[..start].trim_end_matches(is_blank).len();
        return Some(if left > line_start(text, start) { left..end } else { start..end });
    }
    Some(start..end)
}

/// A text between two quotes in one line. Before the first one, the next text is meant.
fn quoted(text: &str, at: usize, quote: char, around: bool, count: usize, dialect: Dialect) -> Option<Range<usize>> {
    let (start, end) = (line_start(text, at), line_end(text, at));
    let mut letters = text[start..end].char_indices().map(|(offset, letter)| (start + offset, letter)).peekable();
    while let Some((open, letter)) = letters.next() {
        if letter != quote {
            continue;
        }
        let close = loop {
            match letters.next()? {
                (_, '\\') if matches!(dialect, Dialect::Mysql | Dialect::ClickHouse | Dialect::Mongo) => {
                    _ = letters.next()
                }
                // Two of them stand for one that is a part of the text.
                (_, letter) if letter == quote && letters.next_if(|(_, next)| *next == quote).is_some() => {}
                (close, letter) if letter == quote => break close,
                _ => {}
            }
        };
        if at <= close {
            match count {
                _ if around => {}
                1 => return Some(open + 1..close),
                // The quotes, but no blanks.
                _ => return Some(open..close + 1),
            }
            let behind = text[close + 1..end].len() - text[close + 1..end].trim_start_matches(is_blank).len();
            let before = text[start..open].trim_end_matches(is_blank).len();
            return Some(if behind > 0 { open..close + 1 + behind } else { start + before..close + 1 });
        }
    }
    None
}

/// All brackets that are signs of the language. In a string or a comment, those in there come first.
fn brackets(text: &str, at: usize, dialect: Dialect) -> Vec<Vec<(usize, char)>> {
    let tokens = tokenize(text, dialect);
    let is_text = |kind| matches!(kind, TokenKind::String | TokenKind::Comment | TokenKind::QuotedIdent);
    let of_token = |range: Range<usize>| {
        let letters = text[range.clone()].char_indices();
        let brackets = letters.filter(|(_, letter)| "()[]{}".contains(*letter));
        brackets.map(move |(offset, letter)| (range.start + offset, letter))
    };
    let inside = tokens.iter().find(|token| is_text(token.kind) && token.range().contains(&at));
    let inside = inside.map(|token| of_token(token.range()).collect());
    let outside =
        tokens.iter().filter(|token| !is_text(token.kind)).flat_map(|token| of_token(token.range())).collect();
    inside.into_iter().chain([outside]).collect()
}

/// The pairs of one kind, the inner ones before those around them.
fn pairs(brackets: &[(usize, char)], kind: &str) -> Vec<Range<usize>> {
    let (mut open, mut pairs) = (Vec::new(), Vec::new());
    for (at, bracket) in brackets {
        if kind.starts_with(*bracket) {
            open.push(*at);
        } else if kind.ends_with(*bracket)
            && let Some(start) = open.pop()
        {
            pairs.push(start..*at);
        }
    }
    pairs
}

fn bracketed(text: &str, at: usize, kind: &str, around: bool, count: usize, dialect: Dialect) -> Option<Range<usize>> {
    let all = brackets(text, at, dialect);
    let found = all.iter().find_map(|brackets| {
        let pairs = pairs(brackets, kind);
        let around_caret = pairs.iter().filter(|pair| (pair.start..=pair.end).contains(&at)).nth(count - 1);
        // Outside of all brackets, the next ones in the line are meant.
        let next = pairs.iter().filter(|pair| (at..line_end(text, at)).contains(&pair.start));
        around_caret.or(next.min_by_key(|pair| pair.start)).cloned()
    });
    let Range { start, end } = found?;
    if around {
        return Some(start..end + 1);
    }
    // Brackets on lines of their own stay there, and what is between them are whole lines.
    let is_last = text[start + 1..end].trim_start_matches(is_blank).starts_with('\n');
    let start = if is_last { line_end(text, start) + 1 } else { start + 1 };
    let end = if first_used(text, end) == end { line_start(text, end).max(start) } else { end };
    Some(start..end)
}

/// The bracket that belongs to the next one in the line.
pub fn other_bracket(text: &str, at: usize, dialect: Dialect) -> Option<usize> {
    let line = at..line_end(text, at);
    brackets(text, at, dialect).iter().find_map(|brackets| {
        let next = brackets.iter().find(|(place, _)| line.contains(place))?.0;
        let mut pairs = ["()", "[]", "{}"].into_iter().flat_map(|kind| pairs(brackets, kind));
        pairs.find_map(|pair| match next {
            next if next == pair.start => Some(pair.end),
            next if next == pair.end => Some(pair.start),
            _ => None,
        })
    })
}

/// `around` counts a paragraph and the blank lines next to it as one. Those behind it can be missing.
fn paragraphs(text: &str, at: usize, around: bool, count: usize) -> Option<Range<usize>> {
    let mut range = paragraph(text, at);
    let is_blank_at = |at: usize| first_used(text, at) == line_end(text, at);
    let parts = count * if around { 2 } else { 1 };
    let needed = if around && !is_blank_at(at) { parts - 1 } else { parts };
    for part in 2..=parts {
        if range.end < text.len() {
            range.end = paragraph(text, range.end + 1).end;
        } else if part <= needed {
            return None;
        }
    }
    if around && !is_blank_at(at) && !is_blank_at(range.end) && range.start > 0 {
        range.start = paragraph(text, range.start - 1).start;
    }
    Some(range)
}

/// SQL has no sentences, so the letter of these stands for statements.
fn statement(text: &str, at: usize, around: bool, dialect: Dialect) -> Option<Object> {
    let Range { start, end } = statement_at(text, at, dialect)?.range;
    if !around {
        return Some(Object::part(start..end));
    }
    let delimiter = text[end..].trim_start_matches(char::is_whitespace);
    let end = if delimiter.starts_with(';') { text.len() - delimiter.len() + 1 } else { end };
    let is_alone = first_used(text, start) == start && text[end..line_end(text, end)].trim().is_empty();
    if !is_alone {
        let rest = &text[end..line_end(text, end)];
        return Some(Object::part(start..end + rest.len() - rest.trim_start().len()));
    }
    let mut last = line_end(text, end);
    if last < text.len() && first_used(text, last + 1) == line_end(text, last + 1) {
        last = paragraph(text, last + 1).end;
    }
    Some(Object { range: line_start(text, start)..last, lines: true })
}
