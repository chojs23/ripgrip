//! Finds SQL that stands in a string, as in `EXECUTE 'DELETE FROM orders'`.

use std::ops::Range;

use crate::{Dialect, Token, TokenKind, routine::Routine, statement_at, tokenize};

/// SQL out of a string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fragment {
    /// It is as the server reads it, so a quote in it is there only once.
    pub text: String,
    /// Where it starts in the text around it.
    start: usize,
    /// The places in `text` of the letters that have a sign in front of them in the string.
    marked: Vec<usize>,
    /// The letters that need such a sign.
    special: &'static [char],
}

impl Fragment {
    /// Reads a string. `None` if it can be no SQL, such as `x'00ff'`.
    fn new(text: &str, token: Token, dialect: Dialect) -> Option<Self> {
        let literal = &text[token.range()];
        if let Some(rest) = literal.strip_prefix('$') {
            let tag = &literal[..rest.find('$')? + 2];
            let body = &literal[tag.len()..];
            let body = body.strip_suffix(tag).unwrap_or(body);
            return Some(Self { text: body.into(), start: token.start + tag.len(), marked: Vec::new(), special: &[] });
        }
        let open = literal.find(['\'', '"'])?;
        let quote = literal[open..].chars().next()?;
        let has_escapes = match &literal[..open] {
            "" | "n" | "N" => matches!(dialect, Dialect::Mysql | Dialect::Redshift | Dialect::ClickHouse),
            "e" | "E" => true,
            _ => return None,
        };
        let special: &[char] = match (quote, has_escapes) {
            ('"', _) => &['"', '\\'],
            (_, true) => &['\'', '\\'],
            (_, false) => &['\''],
        };
        let (mut content, mut marked) = (String::new(), Vec::new());
        let mut letters = literal[open + 1..].chars().peekable();
        while let Some(letter) = letters.next() {
            let letter = match letter {
                '\\' if has_escapes => match letters.next() {
                    Some('n') => '\n',
                    Some('t') => '\t',
                    Some('r') => '\r',
                    Some(other) => other,
                    None => break,
                },
                letter if letter == quote => match letters.next_if_eq(&quote) {
                    Some(quote) => quote,
                    None => break,
                },
                letter => {
                    content.push(letter);
                    continue;
                }
            };
            marked.push(content.len());
            content.push(letter);
        }
        Some(Self { text: content, start: token.start + open + 1, marked, special })
    }

    /// Where a place of the fragment is in the text around it.
    pub fn outside(&self, at: usize) -> usize {
        self.start + at + self.marked.partition_point(|&marked| marked < at)
    }

    pub fn range_outside(&self, range: &Range<usize>) -> Range<usize> {
        self.outside(range.start)..self.outside(range.end)
    }

    /// Where a place of the text around it is in the fragment, if it is there.
    pub fn inside(&self, offset: usize) -> Option<usize> {
        let at = offset.checked_sub(self.start)?;
        let signs = self.marked.iter().enumerate().take_while(|(index, marked)| *marked + index < at).count();
        Some(at - signs).filter(|at| *at <= self.text.len())
    }

    /// Writes something as it has to be in the string, together with places in it.
    pub fn written(&self, text: &str, places: &[Range<usize>]) -> (String, Vec<Range<usize>>) {
        let mut written = String::with_capacity(text.len());
        for letter in text.chars() {
            // Writing it twice works in all strings.
            if self.special.contains(&letter) {
                written.push(letter);
            }
            written.push(letter);
        }
        let moved = |at: usize| at + text[..at].matches(self.special).count();
        (written, places.iter().map(|place| moved(place.start)..moved(place.end)).collect())
    }
}

/// The SQL in the strings of a statement, with the positions of their tokens.
fn fragments(text: &str, tokens: &[Token], dialect: Dialect) -> Vec<(usize, Fragment)> {
    if !dialect.is_sql() || !tokens.iter().any(|token| token.kind == TokenKind::String) {
        return Vec::new();
    }
    let words: Vec<_> = (0..tokens.len()).filter(|&index| !tokens[index].is_trivia()).collect();
    let is = |at: usize, wanted: &str| {
        words.get(at).is_some_and(|&index| text[tokens[index].range()].eq_ignore_ascii_case(wanted))
    };
    let is_string = |at: usize| words.get(at).is_some_and(|&index| tokens[index].kind == TokenKind::String);
    let mut strings = Vec::new();
    for at in 0..words.len() {
        // As in the other tools of JetBrains, a comment can say it for any string.
        if is_string(at) && says_sql(text, &tokens[..words[at]]) {
            strings.push(at);
        }
        let first = at + 1;
        match dialect {
            Dialect::Postgres | Dialect::Redshift if is(at, "EXECUTE") => match is(first, "format") {
                true if is_string(first + 2) => strings.push(first + 2),
                true => {}
                false => strings.extend(joined(first, words.len(), is, is_string)),
            },
            Dialect::Oracle if is(at, "EXECUTE") && is(first, "IMMEDIATE") => {
                strings.extend(joined(first + 1, words.len(), is, is_string));
            }
            Dialect::TSql if is(at, "sp_executesql") => {
                let named = if is(first + 1, "=") { first + 2 } else { first };
                strings.extend(is_string(named).then_some(named));
            }
            // Without brackets, these are the arguments of a procedure.
            Dialect::TSql if (is(at, "EXEC") || is(at, "EXECUTE")) && is(first, "(") => {
                strings.extend(joined(first, words.len(), is, is_string));
            }
            Dialect::Mysql if is(at, "PREPARE") && is(at + 2, "FROM") && is_string(at + 3) => strings.push(at + 3),
            _ => {}
        }
    }
    strings.sort_unstable();
    strings.dedup();
    let fragment = |at: usize| Some((words[at], Fragment::new(text, tokens[words[at]], dialect)?));
    strings.into_iter().filter_map(fragment).collect()
}

/// The strings that are put together to one, without the arguments of functions between them.
fn joined(first: usize, end: usize, is: impl Fn(usize, &str) -> bool, is_string: impl Fn(usize) -> bool) -> Vec<usize> {
    let (mut depth, mut strings) = (0_usize, Vec::new());
    let start = first + usize::from(is(first, "("));
    for at in start..end {
        if is(at, "(") {
            depth += 1;
        } else if is(at, ")") {
            if depth == 0 {
                break;
            }
            depth -= 1;
        } else if is(at, ";") || depth == 0 && (is(at, "USING") || is(at, "INTO") || is(at, "LOOP")) {
            break;
        } else if depth == 0 && is_string(at) {
            strings.push(at);
        }
    }
    strings
}

/// Whether a comment such as `/* language=SQL */` stands right before a place.
fn says_sql(text: &str, before: &[Token]) -> bool {
    let last = before.iter().rev().find(|token| token.kind != TokenKind::Whitespace);
    last.filter(|token| token.kind == TokenKind::Comment).is_some_and(|token| {
        let comment = text[token.range()].to_ascii_lowercase();
        comment.split_once("language=").is_some_and(|(_, name)| name.contains("sql"))
    })
}

/// The tokens with those of the SQL in the place of the strings that have it.
pub(crate) fn opened(text: &str, tokens: Vec<Token>, dialect: Dialect) -> Vec<Token> {
    let mut found = fragments(text, &tokens, dialect).into_iter().peekable();
    if found.peek().is_none() {
        return tokens;
    }
    let mut all = Vec::with_capacity(tokens.len());
    for (index, token) in tokens.into_iter().enumerate() {
        let Some((_, fragment)) = found.next_if(|(at, _)| *at == index) else {
            all.push(token);
            continue;
        };
        all.push(Token { end: fragment.start, ..token });
        let own = opened(&fragment.text, tokenize(&fragment.text, dialect), dialect);
        all.extend(own.into_iter().map(|own| {
            let Range { start, end } = fragment.range_outside(&own.range());
            Token { start, end, ..own }
        }));
        let end = fragment.outside(fragment.text.len());
        if end < token.end {
            all.push(Token { start: end, ..token });
        }
    }
    all
}

/// The SQL in the string at a place, and where the place is in it.
pub fn fragment_at(text: &str, offset: usize, dialect: Dialect) -> Option<(Fragment, usize)> {
    if !dialect.is_sql() {
        return None;
    }
    let statement = statement_at(text, offset, dialect)?.range;
    let mut tokens = tokenize(&text[statement.clone()], dialect);
    for token in &mut tokens {
        *token = Token { start: token.start + statement.start, end: token.end + statement.start, ..*token };
    }
    if let Some(routine) = Routine::new(text, statement, dialect) {
        tokens = routine.opened(text, tokens, dialect);
    }
    let found = fragments(text, &tokens, dialect).into_iter();
    found.map(|(_, fragment)| fragment).find_map(|fragment| {
        let at = fragment.inside(offset)?;
        Some((fragment, at))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The SQL in the string at the caret, with the caret.
    fn at_caret(text: &str, dialect: Dialect) -> Option<String> {
        let offset = text.find('^').unwrap();
        let text = text.replacen('^', "", 1);
        let (fragment, at) = fragment_at(&text, offset, dialect)?;
        assert_eq!(fragment.outside(at), offset);
        let mut sql = fragment.text;
        sql.insert(at, '^');
        Some(sql)
    }

    #[test]
    fn finds_sql_in_strings() {
        let body = "CREATE FUNCTION f() RETURNS void AS $$ BEGIN EXECUTE format('DROP TABLE ^%I', t); END $$ \
                    LANGUAGE plpgsql";
        let cases = [
            (Dialect::Postgres, "EXECUTE 'SELECT ''a'' FROM ^t' USING 1", Some("SELECT 'a' FROM ^t")),
            (Dialect::Postgres, "EXECUTE 'SELECT ' || quote_ident('^a')", None),
            (Dialect::Postgres, "EXECUTE 'SELECT ' || a || ' FROM ^t'", Some(" FROM ^t")),
            (Dialect::Postgres, body, Some("DROP TABLE ^%I")),
            (Dialect::Postgres, "SELECT /* language=SQL */ $q$SELECT ^1$q$", Some("SELECT ^1")),
            (Dialect::Mysql, r"PREPARE s FROM 'SELECT \'a\' ^FROM t'", Some("SELECT 'a' ^FROM t")),
            (Dialect::TSql, "EXEC sp_executesql @stmt = N'SELECT ^1', N'@a int'", Some("SELECT ^1")),
            (Dialect::TSql, "EXEC ('SELECT ^1')", Some("SELECT ^1")),
            (Dialect::TSql, "EXEC rename_it 'a^'", None),
        ];
        for (dialect, text, sql) in cases {
            assert_eq!(at_caret(text, dialect).as_deref(), sql, "{text}");
        }
    }
}
