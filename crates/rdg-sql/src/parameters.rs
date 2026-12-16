//! Parameters in the text of a statement, and the values that take their place.

use std::ops::Range;

use crate::{Dialect, Token, TokenKind, tokenize};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    /// As it is written: `:name`, `$1` or `?`.
    pub name: String,
    pub range: Range<usize>,
}

impl Parameter {
    /// Every `?` takes a value of its own, while the others share one by name.
    pub fn is_anonymous(&self) -> bool {
        self.name == "?"
    }
}

/// The parameters of one statement, in order.
pub fn parameters(sql: &str, dialect: Dialect) -> Vec<Parameter> {
    let tokens = tokenize(sql, dialect);
    let first = tokens.iter().find(|token| !token.is_trivia()).map(|token| &sql[token.range()]);
    // The parameters in these get their value later, from whoever calls them.
    let defines = ["CREATE", "PREPARE"].iter().any(|word| first.is_some_and(|first| first.eq_ignore_ascii_case(word)));
    if defines {
        return Vec::new();
    }
    let is_parameter = |index: usize, token: &Token| {
        let name = &sql[token.range()];
        let before = index.checked_sub(1).map(|i| tokens[i]);
        token.kind == TokenKind::Param
            && match name.as_bytes()[0] {
                // A variable of the session in MySQL, and an operator in Postgres.
                b'@' => dialect == Dialect::Sqlite,
                // Postgres has ranges such as `list[1:2]` and `list[a:b]`.
                b':' if dialect == Dialect::Postgres => {
                    !name.as_bytes()[1].is_ascii_digit()
                        && before.is_none_or(|t| !matches!(t.kind, TokenKind::Ident | TokenKind::Number))
                }
                _ => name != "$",
            }
    };
    let found = tokens.iter().enumerate().filter(|(index, token)| is_parameter(*index, token));
    found.map(|(_, token)| Parameter { name: sql[token.range()].to_owned(), range: token.range() }).collect()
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
            let joins = |a: char, b: char| a.is_alphanumeric() && b.is_alphanumeric() || a == '-' && b == '-';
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
