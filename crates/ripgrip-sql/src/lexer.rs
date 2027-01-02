use std::ops::Range;

use crate::{Dialect, clickhouse, duckdb, mongo, oracle, partiql, redis, redshift, tsql, words};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Whitespace,
    Comment,
    Keyword,
    Ident,
    QuotedIdent,
    String,
    Number,
    /// A bind parameter: `$1`, `:name`, `?`, `@var`.
    Param,
    /// `(`, `)`, `,`, `;`, `.`
    Punct,
    Operator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub start: usize,
    pub end: usize,
}

impl Token {
    pub fn range(&self) -> Range<usize> {
        self.start..self.end
    }

    pub fn is_trivia(&self) -> bool {
        matches!(self.kind, TokenKind::Whitespace | TokenKind::Comment)
    }
}

/// Splits `text` into tokens that cover every byte, in order.
///
/// Unterminated strings and comments run to the end of the text. That is what
/// the user sees while typing, and it keeps the tokens gap-free for highlighting.
pub fn tokenize(text: &str, dialect: Dialect) -> Vec<Token> {
    if dialect == Dialect::Redis {
        return redis::tokenize(text);
    }
    let mut tokens = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let token = token(text, start, dialect);
        start = token.end;
        tokens.push(token);
    }
    tokens
}

/// The token that starts here, but not in Redis. What comes before it makes no difference.
pub(crate) fn token(text: &str, start: usize, dialect: Dialect) -> Token {
    if dialect == Dialect::Mongo {
        return mongo::token(text, start);
    }
    let (kind, end) = Lexer { text, bytes: text.as_bytes(), dialect }.next(start);
    Token { kind, start, end }
}

struct Lexer<'a> {
    text: &'a str,
    bytes: &'a [u8],
    dialect: Dialect,
}

impl Lexer<'_> {
    fn next(&self, pos: usize) -> (TokenKind, usize) {
        use TokenKind::*;
        let byte = self.bytes[pos];
        let peek = self.bytes.get(pos + 1).copied().unwrap_or(0);
        let mysql = self.dialect == Dialect::Mysql;
        let postgres = self.dialect.is_postgres_like();
        // PostgreSQL has given this up since the version that Redshift comes from.
        let is_clickhouse = self.dialect == Dialect::ClickHouse;
        let has_escapes = mysql || is_clickhouse || self.dialect == Dialect::Redshift;
        let tsql = self.dialect == Dialect::TSql;
        let is_duckdb = self.dialect == Dialect::DuckDb;
        let is_oracle = self.dialect == Dialect::Oracle;

        match byte {
            _ if tsql && self.is_blank_of_tsql(pos) => {
                let mut letters = self.text[pos..].char_indices().map(|(offset, _)| pos + offset);
                let end = letters.find(|&at| !self.is_blank_of_tsql(at));
                (Whitespace, end.unwrap_or(self.text.len()))
            }
            b if b.is_ascii_whitespace() => (Whitespace, self.scan(pos, |c| c.is_ascii_whitespace())),
            // MySQL only reads `--` as a comment when whitespace follows it.
            b'-' if peek == b'-' && (!mysql || self.bytes.get(pos + 2).is_none_or(u8::is_ascii_whitespace)) => {
                (Comment, self.line_end(pos))
            }
            b'#' if mysql || is_clickhouse && matches!(peek, b' ' | b'!') => (Comment, self.line_end(pos)),
            b'/' if peek == b'*' => (Comment, self.block_comment(pos)),

            b'\'' => (String, self.quoted(pos, b'\'', has_escapes)),
            b'"' if mysql => (String, self.quoted(pos, b'"', true)),
            b'"' => (QuotedIdent, self.quoted(pos, b'"', is_clickhouse)),
            b'`' if !postgres && !tsql && !is_oracle => (QuotedIdent, self.quoted(pos, b'`', is_clickhouse)),
            b'[' if tsql || self.dialect == Dialect::Sqlite => (QuotedIdent, self.quoted(pos, b']', false)),
            b'e' | b'E' if (postgres || is_duckdb) && peek == b'\'' => (String, self.quoted(pos + 1, b'\'', true)),
            // `U&'\0061'` in PostgreSQL
            b'u' | b'U' if postgres && peek == b'&' && self.bytes.get(pos + 2) == Some(&b'\'') => {
                (String, self.quoted(pos + 2, b'\'', false))
            }
            b'q' | b'Q' if is_oracle && self.own_quotes(pos).is_some() => {
                (String, self.own_quotes(pos).unwrap_or(pos + 1))
            }
            b'n' | b'N' if is_oracle && self.own_quotes(pos + 1).is_some() => {
                (String, self.own_quotes(pos + 1).unwrap_or(pos + 1))
            }
            // Without the N, letters that the code page does not have get lost.
            b'n' | b'N' if (tsql || is_oracle) && peek == b'\'' => (String, self.quoted(pos + 1, b'\'', false)),
            // `#name` is a table for this session, and `##name` one for all.
            b'#' if tsql => (Ident, self.scan(pos, |b| b == b'#' || is_word_byte(b))),
            // `@@rowcount` comes from the server.
            b'@' if tsql => (Param, self.scan(pos, |b| b == b'@' || is_word_byte(b))),
            // `$action` in a `MERGE`, and `$1.50` as an amount of money.
            b'$' if tsql && (peek.is_ascii_digit() || peek == b'.') => (Number, self.number(pos + 1)),
            b'$' if tsql => (Ident, self.scan(pos, is_word_byte)),
            b'x' | b'X' | b'b' | b'B' if peek == b'\'' && !tsql && !is_oracle => {
                (String, self.quoted(pos + 1, b'\'', false))
            }
            b'$' if is_clickhouse => match self.dollar_quoted(pos) {
                Some(end) => (String, end),
                None => (Ident, self.scan(pos, is_word_byte)),
            },
            b'{' if is_clickhouse && self.typed_parameter(pos).is_some() => {
                (Param, self.typed_parameter(pos).unwrap_or(pos + 1))
            }
            b'$' if postgres || is_duckdb => match self.dollar_quoted(pos) {
                Some(end) => (String, end),
                // DuckDB also has `$name`.
                None if is_duckdb => (Param, self.scan(pos + 1, is_word_byte)),
                None => (Param, self.scan(pos + 1, |c| c.is_ascii_digit())),
            },

            // MySQL has names such as `2fa_codes`.
            b'0'..=b'9' if mysql && self.number(pos) < self.scan(pos, is_word_byte) => {
                (Ident, self.scan(pos, is_word_byte))
            }
            b'0'..=b'9' => (Number, self.number(pos)),
            // In `codes.2fa` it stands before a name.
            b'.' if peek.is_ascii_digit() && !(mysql && self.is_glued(pos)) => (Number, self.number(pos)),
            b'(' | b')' | b',' | b';' | b'.' => (Punct, pos + 1),
            // SQLite also has `?1` and `$name`.
            b'?' if self.dialect == Dialect::Sqlite => (Param, self.scan(pos + 1, |c| c.is_ascii_digit())),
            b'$' if self.dialect == Dialect::Sqlite => (Param, self.scan(pos + 1, is_word_byte)),
            // In ClickHouse it is the operator of `a ? b : c`.
            b'?' if !postgres && !is_clickhouse => (Param, pos + 1),
            // CockroachDB writes the type of a value like this, as in `'sad':::mood`.
            b':' if postgres && self.text[pos..].starts_with(":::") => (Operator, pos + 3),
            // `::` is a Postgres cast. A single colon starts a named parameter.
            b':' if peek == b':' => (Operator, pos + 2),
            // Variables of MySQL, as in `@shop.total` and `` @`a b` ``. In `'a'@'b'` it is about a user.
            b'@' if mysql && matches!(peek, b'\'' | b'"' | b'`') && !self.is_glued(pos) => {
                (Param, self.quoted(pos + 1, peek, peek != b'`'))
            }
            // The dot of `@@global.sort_buffer_size` stands between two names.
            b'@' if mysql && is_word_byte(peek) && (pos == 0 || self.bytes[pos - 1] != b'@') => {
                (Param, self.scan(pos + 1, |b| b == b'.' || is_word_byte(b)))
            }
            // `sales@remote` is a table of another database.
            b'@' if is_oracle => (Operator, pos + 1),
            // These have it between the names and values of a map, as in `{'a':true}`.
            b':' | b'@' if is_word_byte(peek) && self.dialect != Dialect::PartiQl && !is_duckdb && !is_clickhouse => {
                (Param, self.scan(pos + 1, is_word_byte))
            }

            b if is_word_byte(b) => {
                // `SERIAL#` is a name there.
                let end = self.scan(pos, |b| is_word_byte(b) || is_oracle && b == b'#');
                let word = &self.text[pos..end];
                let keyword = match self.dialect {
                    Dialect::PartiQl => partiql::KEYWORDS.iter().any(|keyword| keyword.eq_ignore_ascii_case(word)),
                    Dialect::TSql => tsql::is_keyword(word),
                    Dialect::Redshift => redshift::is_keyword(word),
                    Dialect::DuckDb => duckdb::is_keyword(word),
                    Dialect::Oracle => oracle::is_keyword(word),
                    Dialect::ClickHouse => clickhouse::is_keyword(word, self.bytes.get(end) == Some(&b'(')),
                    _ => words::is_keyword(word),
                };
                (if keyword { Keyword } else { Ident }, end)
            }
            _ => (Operator, pos + 1),
        }
    }

    fn scan(&self, start: usize, accept: impl Fn(u8) -> bool) -> usize {
        let has_blanks = self.dialect == Dialect::TSql;
        let ends = |at: usize| {
            let byte = self.bytes[at];
            !accept(byte) || has_blanks && byte >= 0x80 && self.is_blank_of_tsql(at)
        };
        (start..self.bytes.len()).find(|&at| ends(at)).unwrap_or(self.text.len())
    }

    /// SQL Server takes more letters as a blank than the others, such as one that does not break a line. Texts from
    /// web pages have many of these, and a `DELETE` behind one must not look like a part of a name.
    fn is_blank_of_tsql(&self, pos: usize) -> bool {
        let letter = self.text.get(pos..).and_then(|rest| rest.chars().next());
        letter.is_some_and(|letter| {
            letter <= ' '
                || matches!(
                    letter,
                    '\u{85}' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200b}' | '\u{2028}' | '\u{2029}'
                )
                || matches!(letter, '\u{202f}' | '\u{205f}' | '\u{3000}')
        })
    }

    /// Whether something stands right before this place.
    fn is_glued(&self, pos: usize) -> bool {
        pos > 0 && (is_word_byte(self.bytes[pos - 1]) || matches!(self.bytes[pos - 1], b'\'' | b'"' | b'`'))
    }

    /// Where a comment ends. For these, a carriage return alone is enough.
    fn line_end(&self, start: usize) -> usize {
        let has_returns = self.dialect.is_postgres_like() || matches!(self.dialect, Dialect::TSql | Dialect::DuckDb);
        let end = self.bytes[start..].iter().position(|&b| b == b'\n' || has_returns && b == b'\r');
        end.map_or(self.text.len(), |length| start + length)
    }

    fn block_comment(&self, start: usize) -> usize {
        // Block comments nest in these, the others end at the first `*/`.
        let mut depth = 0;
        let mut pos = start;
        while pos < self.bytes.len() {
            match &self.bytes[pos..self.bytes.len().min(pos + 2)] {
                b"/*"
                    if depth == 0
                        || self.dialect.is_postgres_like()
                        || matches!(self.dialect, Dialect::TSql | Dialect::DuckDb | Dialect::ClickHouse) =>
                {
                    depth += 1;
                    pos += 2;
                }
                b"*/" => {
                    depth -= 1;
                    pos += 2;
                    if depth == 0 {
                        return pos;
                    }
                }
                _ => pos += 1,
            }
        }
        self.text.len()
    }

    /// Scans a quoted token whose opening quote is at `open`.
    fn quoted(&self, open: usize, close: u8, backslash: bool) -> usize {
        let mut pos = open + 1;
        while pos < self.bytes.len() {
            match self.bytes[pos] {
                b'\\' if backslash => pos += 2,
                b if b == close => {
                    if self.bytes.get(pos + 1) == Some(&close) && (close != b']' || self.dialect == Dialect::TSql) {
                        pos += 2;
                    } else {
                        return pos + 1;
                    }
                }
                _ => pos += 1,
            }
        }
        self.text.len()
    }

    /// The end of `q'[it's]'`, a string of Oracle that chooses its quotes.
    fn own_quotes(&self, start: usize) -> Option<usize> {
        if !matches!(self.bytes.get(start), Some(b'q' | b'Q')) || self.bytes.get(start + 1) != Some(&b'\'') {
            return None;
        }
        let open = self.text.get(start + 2..)?.chars().next().filter(|c| !c.is_whitespace())?;
        let close = match open {
            '[' => ']',
            '{' => '}',
            '(' => ')',
            '<' => '>',
            other => other,
        };
        let body = start + 2 + open.len_utf8();
        let end = self.text[body..].find(&format!("{close}'"));
        Some(end.map_or(self.text.len(), |n| body + n + close.len_utf8() + 1))
    }

    /// `$$ ... $$` and `$tag$ ... $tag$`. Returns `None` for `$1`.
    fn dollar_quoted(&self, start: usize) -> Option<usize> {
        let tag_end = self.scan(start + 1, |b| b != b'$' && is_word_byte(b));
        if self.bytes.get(tag_end) != Some(&b'$') || self.bytes.get(start + 1).is_some_and(u8::is_ascii_digit) {
            return None;
        }
        let tag = &self.text[start..=tag_end];
        let body = tag_end + 1;
        Some(self.text[body..].find(tag).map_or(self.text.len(), |n| body + n + tag.len()))
    }

    /// The end of `{id:UInt32}`, a parameter of ClickHouse. A map starts with a value: `{'a': 1}`.
    fn typed_parameter(&self, start: usize) -> Option<usize> {
        let blank = |at: usize| self.scan(at, |b| b == b' ');
        let name = blank(start + 1);
        let name_end = self.scan(name, is_word_byte);
        let colon = blank(name_end);
        let is_name = name_end > name && !self.bytes[name].is_ascii_digit();
        if !is_name || self.bytes.get(colon) != Some(&b':') {
            return None;
        }
        let end = self.scan(colon + 1, |b| b != b'}' && b != b'\n');
        (self.bytes.get(end) == Some(&b'}')).then_some(end + 1)
    }

    fn number(&self, start: usize) -> usize {
        if self.bytes[start] == b'0' && matches!(self.bytes.get(start + 1), Some(b'x' | b'X')) {
            return self.scan(start + 2, |b| b.is_ascii_hexdigit());
        }
        // `0b101`, and `0o17` in PostgreSQL
        let letters: &[u8] = match self.dialect {
            Dialect::Postgres => b"bBoO",
            Dialect::Mysql => b"b",
            Dialect::ClickHouse => b"bB",
            _ => b"",
        };
        let is_letter = |letter: &u8| letters.contains(letter);
        if self.bytes[start] == b'0' && self.bytes.get(start + 1).is_some_and(is_letter) {
            return self.scan(start + 2, |b| b.is_ascii_digit() || b == b'_');
        }
        // `1_000`
        let has_groups =
            matches!(self.dialect, Dialect::Postgres | Dialect::Sqlite | Dialect::DuckDb | Dialect::ClickHouse);
        let mut end = self.scan(start, |b| b.is_ascii_digit() || b == b'.' || b == b'_' && has_groups);
        if matches!(self.bytes.get(end), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(self.bytes.get(end + 1), Some(b'+' | b'-')));
            // For SQL Server, `1eDELETE` is a number and then a word.
            if self.bytes.get(end + 1 + sign).is_some_and(u8::is_ascii_digit) || self.dialect == Dialect::TSql {
                end = self.scan(end + 1 + sign, |b| b.is_ascii_digit());
            }
        }
        end
    }
}

/// Bytes above 0x7F belong to multi-byte characters, which are valid in
/// identifiers. Treating them as word bytes also keeps token edges on character
/// boundaries.
fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$' || b >= 0x80
}
