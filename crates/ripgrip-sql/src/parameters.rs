//! Parameters in the text of a statement, and the values that take their place.

use std::{borrow::Cow, ops::Range};

use crate::{Dialect, Token, TokenKind, format::same_place, tokenize};

/// Other ways to write a parameter than those of the databases, such as `${name}` or `{{name}}`.
/// Programs and templates have them, and people copy their SQL from there.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParameterStyles(Vec<(String, String)>);

impl ParameterStyles {
    /// Each example is a parameter with the name `name`. There are blanks in between.
    pub fn new(examples: &str) -> Self {
        let parts = examples.split_whitespace().filter_map(|example| example.split_once("name"));
        let parts = parts.filter(|(before, _)| !before.is_empty());
        Self(parts.map(|(before, after)| (before.to_owned(), after.to_owned())).collect())
    }

    /// The name of the parameter that starts here, and its length.
    fn read<'a>(&self, text: &'a str) -> Option<(String, usize)> {
        self.0.iter().find_map(|(before, after)| {
            let rest = text.strip_prefix(before.as_str())?;
            let is_part = |c: char| c.is_alphanumeric() || c == '_' || !after.is_empty() && matches!(c, '.' | '-');
            // Some write `{{ name }}`.
            let start = if after.is_empty() { rest } else { rest.trim_start_matches(' ') };
            let end = start.find(|c| !is_part(c)).unwrap_or(start.len());
            let (name, rest): (&'a str, _) = start.split_at(end);
            let rest = if after.is_empty() { rest } else { rest.trim_start_matches(' ') };
            let is_name = name.starts_with(|c: char| c.is_alphabetic() || c == '_');
            let rest = rest.strip_prefix(after.as_str()).filter(|_| is_name)?;
            Some((format!("{before}{name}{after}"), text.len() - rest.len()))
        })
    }

    /// Puts something else in the place of these parameters that every part of this crate can read:
    /// a usual parameter of the same length. All other places stay the same.
    pub fn hide<'a>(&self, text: &'a str, dialect: Dialect) -> Hidden<'a> {
        let mut hidden = Hidden { text: Cow::Borrowed(text), original: text, places: Vec::new() };
        // In Redis a word can have any signs.
        if self.0.is_empty() || dialect == Dialect::Redis {
            return hidden;
        }
        let mut starts = [false; 256];
        for (before, _) in &self.0 {
            starts[usize::from(before.as_bytes()[0])] = true;
        }
        let mut position = 0;
        // Most of a long text has none, so this has to be fast.
        while let Some(next) = text.as_bytes()[position..].iter().position(|byte| starts[usize::from(*byte)]) {
            position += next;
            match self.read(&text[position..]) {
                Some((name, length)) => {
                    let range = position..position + length;
                    let joins = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.');
                    let after = &text[range.end..];
                    let is_name = text[..position].ends_with(joins)
                        || after.starts_with(joins)
                        || self.read(after).is_some()
                        || hidden.places.last().is_some_and(|place| place.range.end == position);
                    // In these, a colon stands between two values.
                    let has_colons =
                        matches!(dialect, Dialect::PartiQl | Dialect::DuckDb | Dialect::ClickHouse | Dialect::Mongo);
                    let sign = if is_name || has_colons { "_" } else { ":" };
                    let word = format!("{sign}{}", "_".repeat(length - 1));
                    hidden.text.to_mut().replace_range(range.clone(), &word);
                    hidden.places.push(HiddenPlace { name, range, is_name });
                    position += length;
                }
                None => position = text.ceil_char_boundary(position + 1),
            }
        }
        hidden
    }
}

/// A text whose parameters all have a usual form.
pub struct Hidden<'a> {
    pub text: Cow<'a, str>,
    original: &'a str,
    places: Vec<HiddenPlace>,
}

struct HiddenPlace {
    name: String,
    range: Range<usize>,
    /// It is a part of a name, as in `logs_${year}` or `${schema}.orders`.
    is_name: bool,
}

impl Hidden<'_> {
    /// Whether one of the hidden parameters is in this range.
    pub fn has_any_in(&self, range: &Range<usize>) -> bool {
        self.places.iter().any(|place| place.range.start < range.end && range.start < place.range.end)
    }

    /// Brings the parameters back into a part whose blank space has changed since.
    pub fn restore(&self, part: Range<usize>, formatted: &str) -> String {
        let (old, mut restored) = (&self.text[part.clone()], formatted.to_owned());
        let ranges = self.places.iter().map(|place| &place.range);
        let inside = ranges.filter(|range| part.start <= range.start && range.end <= part.end);
        // From the last one, as those with blanks inside get longer.
        for range in inside.rev() {
            let end = same_place(old, range.end - part.start, formatted);
            restored.replace_range(end - range.len()..end, &self.original[range.clone()]);
        }
        restored
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    /// As it is written: `:name`, `$1` or `?`.
    pub name: String,
    pub range: Range<usize>,
    pub place: Place,
}

/// What the value of a parameter is a part of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Nothing. It stands alone.
    Alone,
    /// A text or a quoted name that ends with this sign.
    Quoted(char),
    /// A name, as in `logs_${year}`.
    Name,
}

impl Parameter {
    /// Every `?` takes a value of its own, while the others share one by name.
    pub fn is_anonymous(&self) -> bool {
        self.name == "?"
    }
}

/// The parameters of one statement, in order.
pub fn parameters(sql: &str, dialect: Dialect, styles: &ParameterStyles) -> Vec<Parameter> {
    let hidden = styles.hide(sql, dialect);
    let sql = hidden.text.as_ref();
    let tokens = tokenize(sql, dialect);
    let of_style = hidden.places.iter().filter_map(|HiddenPlace { name, range, is_name }| {
        let token = tokens.iter().find(|token| token.start <= range.start && range.end <= token.end)?;
        let place = match token.kind {
            TokenKind::Comment => return None,
            TokenKind::String | TokenKind::QuotedIdent => Place::Quoted(sql[token.range()].chars().next_back()?),
            _ if *is_name => Place::Name,
            _ => Place::Alone,
        };
        Some(Parameter { name: name.clone(), range: range.clone(), place })
    });
    let mut found: Vec<Parameter> = of_style.collect();
    let is_free = |token: &Token| !hidden.has_any_in(&token.range());
    let usual = usual_parameters(sql, dialect, &tokens).filter(is_free).map(|token| Parameter {
        name: sql[token.range()].to_owned(),
        range: token.range(),
        place: Place::Alone,
    });
    found.extend(usual);
    found.sort_by_key(|parameter| parameter.range.start);
    found
}

/// Those that the database itself knows.
fn usual_parameters(sql: &str, dialect: Dialect, tokens: &[Token]) -> impl Iterator<Item = Token> {
    let mut words = tokens.iter().filter(|token| !token.is_trivia()).map(|token| &sql[token.range()]);
    let is_any = |word: &str, all: &[&str]| all.iter().any(|other| other.eq_ignore_ascii_case(word));
    let first = words.next().unwrap_or_default();
    let modifiers = ["OR", "REPLACE", "GLOBAL", "LOCAL", "TEMP", "TEMPORARY", "UNLOGGED", "MATERIALIZED"];
    let object = words.find(|word| !is_any(word, &modifiers)).unwrap_or_default();
    // The parameters in these get their value later, from whoever calls them.
    let defines = is_any(first, &["PREPARE"]) || is_any(first, &["CREATE"]) && !is_any(object, &["TABLE", "VIEW"]);
    let is_parameter = move |(index, token): &(usize, &Token)| {
        let name = &sql[token.range()];
        let before = index.checked_sub(1).map(|i| tokens[i]);
        !defines
            && token.kind == TokenKind::Param
            && match name.as_bytes()[0] {
                // A variable of the session in MySQL, and an operator in Postgres.
                b'@' => dialect == Dialect::Sqlite,
                // Postgres has ranges such as `list[1:2]`, `list[a:b]` and `list[(a + 1):b]`.
                b':' if dialect.is_postgres_like() => {
                    !name.as_bytes()[1].is_ascii_digit()
                        && before.is_none_or(|t| {
                            !matches!(t.kind, TokenKind::Ident | TokenKind::Number)
                                && !matches!(&sql[t.range()], ")" | "]")
                        })
                }
                _ => name != "$",
            }
    };
    tokens.iter().enumerate().filter(is_parameter).map(|(_, token)| *token)
}

/// SQL with values in the place of its parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bound {
    pub sql: String,
    /// Where each value is, and where its parameter was.
    places: Vec<(Range<usize>, Range<usize>)>,
}

impl Bound {
    /// `values` has the SQL for each parameter.
    pub fn new(sql: &str, parameters: &[Parameter], values: &[String]) -> Self {
        let mut bound = Self { sql: String::new(), places: Vec::new() };
        let mut done = 0;
        for (parameter, value) in parameters.iter().zip(values) {
            bound.sql.push_str(&sql[done..parameter.range.start]);
            // `LIMIT:n` must not become `LIMIT10`, and `a-:n` must not start a comment.
            let is_alone = parameter.place == Place::Alone;
            let joins =
                |a: char, b: char| is_alone && (a.is_alphanumeric() && b.is_alphanumeric() || a == '-' && b == '-');
            if bound.sql.chars().last().zip(value.chars().next()).is_some_and(|(a, b)| joins(a, b)) {
                bound.sql.push(' ');
            }
            let start = bound.sql.len();
            bound.sql.push_str(value);
            bound.places.push((start..bound.sql.len(), parameter.range.clone()));
            done = parameter.range.end;
            if value.chars().last().zip(sql[done..].chars().next()).is_some_and(|(a, b)| joins(a, b)) {
                bound.sql.push(' ');
            }
        }
        bound.sql.push_str(&sql[done..]);
        bound
    }

    /// The place in the original SQL for one in the new SQL. Inside of a value this is
    /// the start of its parameter.
    pub fn original_offset(&self, offset: usize) -> usize {
        match self.places.iter().rev().find(|(value, _)| value.start <= offset) {
            Some((value, parameter)) if offset < value.end => parameter.start,
            Some((value, parameter)) => offset - value.end + parameter.end,
            None => offset,
        }
    }
}
