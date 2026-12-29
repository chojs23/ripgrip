use std::ops::Range;

use crate::Token;

/// The bracket next to a place in the text, and the one that belongs to it. Those in strings and comments are none,
/// as they are a part of a longer token.
pub fn brackets_at(text: &str, tokens: impl IntoIterator<Item = Token>, offset: usize) -> Option<[Range<usize>; 2]> {
    let (mut open, mut found) = (Vec::new(), Vec::new());
    for token in tokens {
        let closed_by = match &text[token.range()] {
            "(" => Some(")"),
            "[" => Some("]"),
            "{" => Some("}"),
            _ => None,
        };
        if let Some(end) = closed_by {
            open.push((end, token.range()));
        } else if let Some(at) = open.iter().rposition(|(end, _)| *end == &text[token.range()]) {
            // What was opened after it has no end.
            let (_, start) = open.drain(at..).next()?;
            let end = token.range();
            // Between two brackets, the one that the caret is outside of comes first.
            let places = [start.start, end.end, start.end, end.start];
            if let Some(rank) = places.iter().position(|place| *place == offset) {
                found.push((rank, [start, end]));
            }
        }
    }
    found.into_iter().min_by_key(|(rank, _)| *rank).map(|(_, pair)| pair)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Dialect, tokenize};

    #[test]
    fn a_bracket_next_to_the_caret_is_found_with_its_other_half() {
        let pair = |marked: &str| {
            let (text, offset) = (marked.replace('|', ""), marked.find('|').unwrap());
            brackets_at(&text, tokenize(&text, Dialect::Postgres), offset)
                .map(|[open, close]| (open.start, close.start))
        };
        assert_eq!(pair("f(a, ')', (b)|)"), Some((10, 12)));
        assert_eq!(pair("f|(a, ')', (b))"), Some((1, 13)));
        assert_eq!(pair("f(|a[1])"), Some((1, 6)));
        assert_eq!(pair("f(a|, b)"), None);
        assert_eq!(pair("f(a|"), None);
    }
}
