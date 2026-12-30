//! Finds SQL by its structure. `SELECT $columns$ FROM $table$` finds every query of this form, however it is laid out.

use std::{collections::HashMap, ops::Range};

use crate::{Dialect, Token, TokenKind, tokenize, unquote};

/// SQL with names such as `$table$` that stand for anything.
pub struct Pattern {
    parts: Vec<Part>,
    names: Vec<String>,
    dialect: Dialect,
    match_case: bool,
}

enum Part {
    Word {
        kind: TokenKind,
        text: String,
    },
    /// Stands for something. Next to an operator, and at the start, this is a single value. The name is a position in
    /// `names`.
    Any {
        name: usize,
        is_value: bool,
    },
}

/// SQL that fits a pattern.
pub struct Fit {
    pub range: Range<usize>,
    /// What the names of the pattern stand for.
    places: Vec<Range<usize>>,
}

/// A name that comes twice stands for the same text. Finding that takes longer, so it can have only so many words.
const LONGEST_TWICE: usize = 100;

impl Pattern {
    /// `None` if there is no word to look for.
    pub fn new(pattern: &str, dialect: Dialect, match_case: bool) -> Option<Self> {
        let (mut parts, mut names) = (Vec::new(), Vec::new());
        for (text, is_name) in pieces(pattern) {
            if is_name {
                let known = names.iter().position(|name| name == text);
                let name = known.unwrap_or(names.len());
                if known.is_none() {
                    names.push(text.to_owned());
                }
                let is_value = matches!(parts.last(), None | Some(Part::Word { kind: TokenKind::Operator, .. }));
                parts.push(Part::Any { name, is_value });
                continue;
            }
            let words = tokenize(text, dialect).into_iter().filter(|token| !token.is_trivia());
            parts.extend(words.map(|token| Part::Word { kind: token.kind, text: text[token.range()].to_owned() }));
        }
        for index in 1..parts.len() {
            if matches!(parts[index], Part::Word { kind: TokenKind::Operator, .. })
                && let Part::Any { is_value, .. } = &mut parts[index - 1]
            {
                *is_value = true;
            }
        }
        // It ends the pattern, and the last statement of a script may do without.
        while matches!(parts.last(), Some(Part::Word { text, .. }) if text == ";") {
            parts.pop();
        }
        let has_words = parts.iter().any(|part| matches!(part, Part::Word { .. }));
        (has_words && dialect.is_sql()).then_some(Self { parts, names, dialect, match_case })
    }

    /// All places that fit, from the first one to the last. They do not overlap.
    pub fn find(&self, text: &str) -> Vec<Fit> {
        let tokens: Vec<_> = tokenize(text, self.dialect).into_iter().filter(|token| !token.is_trivia()).collect();
        let any = |part: &Part| if let Part::Any { name, .. } = part { Some(*name) } else { None };
        let is_twice =
            (0..self.names.len()).any(|name| self.parts.iter().filter_map(any).filter(|n| *n == name).count() > 1);
        let mut search = Search {
            pattern: self,
            text,
            ends: ends_of_brackets(text, &tokens),
            failed: if is_twice { Vec::new() } else { vec![false; self.parts.len() * (tokens.len() + 1)] },
            tokens,
            places: vec![None; self.names.len()],
        };
        let (mut found, mut start) = (Vec::new(), 0);
        while start < search.tokens.len() {
            search.places.fill(None);
            let is_half = any(&self.parts[0]).is_some() && search.is_half(start);
            let Some(end) = (if is_half { None } else { search.fits(0, start) }) else {
                start += 1;
                continue;
            };
            let range = |words: Range<usize>| search.tokens[words.start].start..search.tokens[words.end - 1].end;
            let places = search.places.iter().map(|place| range(place.clone().expect("every name has one by now")));
            found.push(Fit { range: range(start..end), places: places.collect() });
            start = end;
        }
        found
    }

    /// Writes a text with what the names stand for.
    pub fn fill(&self, with: &str, text: &str, fit: &Fit) -> String {
        let places: HashMap<_, _> = self.names.iter().map(String::as_str).zip(&fit.places).collect();
        let write = |(piece, is_name): (&str, bool)| match places.get(piece).filter(|_| is_name) {
            Some(place) => text[(*place).clone()].to_owned(),
            None if is_name => format!("${piece}$"),
            None => piece.to_owned(),
        };
        pieces(with).into_iter().map(write).collect()
    }

    fn is_same(&self, kind: TokenKind, word: &str, token: Token, text: &str) -> bool {
        let is_name = |kind: TokenKind| matches!(kind, TokenKind::Ident | TokenKind::QuotedIdent);
        let other = &text[token.range()];
        match kind {
            TokenKind::String => token.kind == kind && word == other,
            _ if is_name(kind) != is_name(token.kind) => false,
            _ if is_name(kind) && self.match_case => unquote(word) == unquote(other),
            _ if is_name(kind) => unquote(word).to_lowercase() == unquote(other).to_lowercase(),
            _ => word.eq_ignore_ascii_case(other),
        }
    }
}

/// The text between the names, and the names without their signs.
fn pieces(pattern: &str) -> Vec<(&str, bool)> {
    let (mut pieces, mut rest) = (Vec::new(), pattern);
    let mut from = 0;
    while let Some(start) = rest[from..].find('$').map(|at| from + at) {
        let length = rest[start + 1..].find(|letter: char| !letter.is_alphanumeric() && letter != '_');
        match length.map(|length| start + 1 + length) {
            // `$1` is a parameter, and `$$` starts a string.
            Some(end) if end > start + 1 && rest[end..].starts_with('$') => {
                pieces.push((&rest[..start], false));
                pieces.push((&rest[start + 1..end], true));
                rest = &rest[end + 1..];
                from = 0;
            }
            _ => from = start + 1,
        }
    }
    pieces.push((rest, false));
    pieces
}

/// For every opening bracket the position of its end.
fn ends_of_brackets(text: &str, tokens: &[Token]) -> HashMap<usize, usize> {
    let (mut open, mut ends) = (Vec::new(), HashMap::new());
    for (index, token) in tokens.iter().enumerate() {
        match &text[token.range()] {
            "(" => open.push(index),
            ")" => ends.extend(open.pop().map(|start| (start, index))),
            _ => {}
        }
    }
    ends
}

struct Search<'a> {
    pattern: &'a Pattern,
    text: &'a str,
    /// Without spaces and comments.
    tokens: Vec<Token>,
    ends: HashMap<usize, usize>,
    /// Whether the rest of the pattern from a part on is known to fit nowhere from a token on. It is empty where that
    /// also depends on what came before.
    failed: Vec<bool>,
    /// The tokens that each name stands for.
    places: Vec<Option<Range<usize>>>,
}

impl Search<'_> {
    /// Where the rest of the pattern ends, if it fits from this token on.
    fn fits(&mut self, part: usize, at: usize) -> Option<usize> {
        let Some(wanted) = self.pattern.parts.get(part) else { return Some(at) };
        match wanted {
            Part::Word { kind, text } => {
                let token = *self.tokens.get(at)?;
                self.pattern.is_same(*kind, text, token, self.text).then_some(())?;
                self.fits(part + 1, at + 1)
            }
            Part::Any { name, is_value } => match self.places[*name].clone() {
                Some(place) => self.repeats(&place, at).then(|| self.fits(part + 1, at + place.len()))?,
                None if *is_value || part + 1 == self.pattern.parts.len() => {
                    let end = self.end_of_value(at)?;
                    self.places[*name] = Some(at..end);
                    self.fits(part + 1, end)
                }
                None => self.fits_any(part, *name, at),
            },
        }
    }

    /// Takes as few words as possible, but whole brackets, and nothing of the next statement.
    fn fits_any(&mut self, part: usize, name: usize, at: usize) -> Option<usize> {
        let mut end = self.end_of_name(at)?;
        let mut words = 1;
        loop {
            let key = part * (self.tokens.len() + 1) + end;
            if self.failed.get(key) == Some(&true) {
                return None;
            }
            self.places[name] = Some(at..end);
            if let Some(end) = self.fits(part + 1, end) {
                return Some(end);
            }
            self.places[name] = None;
            if let Some(failed) = self.failed.get_mut(key) {
                *failed = true;
            } else if words == LONGEST_TWICE {
                return None;
            }
            end = self.next(end)?;
            words += 1;
        }
    }

    /// The end of the word here, or of the brackets that start here.
    fn next(&self, at: usize) -> Option<usize> {
        match &self.text[self.tokens.get(at)?.range()] {
            ")" | ";" => None,
            "(" => self.ends.get(&at).map(|end| end + 1),
            _ => Some(at + 1),
        }
    }

    fn is(&self, at: usize, sign: &str) -> bool {
        self.tokens.get(at).is_some_and(|token| self.text[token.range()] == *sign)
    }

    /// Whether a value goes on here, as in the middle of `a.b` or of `a - b`.
    fn is_half(&self, at: usize) -> bool {
        let Some(before) = at.checked_sub(1).map(|before| self.tokens[before]) else { return false };
        let is_open = matches!(before.kind, TokenKind::Operator | TokenKind::Keyword);
        self.is(at - 1, ".") || self.tokens[at].kind == TokenKind::Operator && !is_open
    }

    /// A name goes on behind a dot.
    fn end_of_name(&self, at: usize) -> Option<usize> {
        let mut end = self.next(at)?;
        while self.is(end, ".") {
            end = self.next(end + 1)?;
        }
        Some(end)
    }

    /// The end of a name, a number, a call or something in brackets.
    fn end_of_value(&self, at: usize) -> Option<usize> {
        let token = self.tokens.get(at)?;
        let has_sign = self.is(at, "-") || self.is(at, "+");
        if has_sign && self.tokens.get(at + 1)?.kind != TokenKind::Operator {
            return self.end_of_value(at + 1);
        }
        if token.kind == TokenKind::Operator || token.kind == TokenKind::Punct && !self.is(at, "(") {
            return None;
        }
        let end = self.end_of_name(at)?;
        let is_glued = self.tokens.get(end).is_some_and(|token| token.start == self.tokens[end - 1].end);
        let is_call = is_glued && self.is(end, "(") && self.tokens[end - 1].kind != TokenKind::Punct;
        if is_call { self.next(end) } else { Some(end) }
    }

    /// Whether the same words stand here again.
    fn repeats(&self, place: &Range<usize>, at: usize) -> bool {
        at + place.len() <= self.tokens.len()
            && place.clone().zip(at..).all(|(first, second)| {
                let (first, second) = (self.tokens[first], self.tokens[second]);
                self.pattern.is_same(first.kind, &self.text[first.range()], second, self.text)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(pattern: &str, text: &str) -> Vec<String> {
        let pattern = Pattern::new(pattern, Dialect::Postgres, false).unwrap();
        pattern.find(text).into_iter().map(|fit| text[fit.range].to_owned()).collect()
    }

    #[test]
    fn finds_sql_of_a_form() {
        let text = "select id, (select max(id) from logs)\nfrom Shop.orders -- all\nwhere note = null; SELECT 1;";
        assert_eq!(
            found("SELECT $what$ FROM $table$", text),
            ["select id, (select max(id) from logs)\nfrom Shop.orders"]
        );
        assert_eq!(found("$column$ = NULL", text), ["note = null"]);
        assert_eq!(found("max($x$)", text), ["max(id)"]);
        assert_eq!(
            found("SELECT $what$ WHERE $a$;", "SELECT 1; SELECT 2 WHERE lower(a) = 'b'"),
            ["SELECT 2 WHERE lower(a)"]
        );
        // The same name stands for the same text.
        assert_eq!(found("$a$ = $a$", "SELECT * FROM t WHERE t.a = A AND t.b = T.B"), ["t.b = T.B"]);
        assert_eq!(found("$a$ > $b$", "x + 1 > -2 AND y > lower('b') || c"), ["1 > -2", "y > lower('b')"]);
    }

    #[test]
    fn writes_what_was_found_in_another_form() {
        let pattern = Pattern::new("nvl($a$, $b$)", Dialect::Postgres, false).unwrap();
        let text = "SELECT nvl(f(x, 1), 0)";
        let fit = pattern.find(text).remove(0);
        assert_eq!(pattern.fill("coalesce($a$, $b$)", text, &fit), "coalesce(f(x, 1), 0)");
    }
}
