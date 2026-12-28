//! The part of SQL that DynamoDB knows. It calls it PartiQL.

use crate::{Dialect, TokenKind, context::relation, tokenize, unquote};

/// Sorted, upper case. Everything that a statement can have besides functions.
pub const KEYWORDS: &[&str] = &[
    "ALL",
    "AND",
    "ASC",
    "BETWEEN",
    "BY",
    "DELETE",
    "DESC",
    "EXISTS",
    "FALSE",
    "FROM",
    "IN",
    "INSERT",
    "INTO",
    "IS",
    "MISSING",
    "MODIFIED",
    "NEW",
    "NOT",
    "NULL",
    "OLD",
    "OR",
    "ORDER",
    "REMOVE",
    "RETURNING",
    "SELECT",
    "SET",
    "TRUE",
    "UPDATE",
    "VALUE",
    "WHERE",
];

pub const FUNCTIONS: &[&str] = &["attribute_type", "begins_with", "contains", "size"];

/// What a `SELECT` reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub table: String,
    /// Of which it reads the items, if it does not take them from the table itself.
    pub index: Option<String>,
    /// Without one it reads all items.
    pub has_condition: bool,
    /// The names between `SELECT` and `FROM`, in their order.
    pub names: Vec<String>,
}

pub fn reading(sql: &str) -> Option<Reading> {
    let tokens: Vec<_> = tokenize(sql, Dialect::PartiQl).into_iter().filter(|token| !token.is_trivia()).collect();
    let is_word = |index: usize, word: &str| {
        let token = &tokens[index];
        token.kind == TokenKind::Keyword && sql[token.range()].eq_ignore_ascii_case(word)
    };
    if tokens.is_empty() || !is_word(0, "SELECT") {
        return None;
    }
    let from = (1..tokens.len()).find(|&index| is_word(index, "FROM"))?;
    let (relation, next) = relation(sql, &tokens, from + 1, Dialect::PartiQl)?;
    let names = tokens[1..from].iter().filter(|token| matches!(token.kind, TokenKind::Ident | TokenKind::QuotedIdent));
    // In `"table"."index"` the table is where others have the schema.
    let (table, index) = match relation.schema {
        Some(table) => (table, Some(relation.name)),
        None => (relation.name, None),
    };
    Some(Reading {
        table,
        index,
        has_condition: (next..tokens.len()).any(|index| is_word(index, "WHERE")),
        names: names.map(|token| unquote(&sql[token.range()])).collect(),
    })
}

/// The statement as DynamoDB accepts it, which knows no comments.
pub fn without_comments(sql: &str) -> String {
    let tokens = tokenize(sql, Dialect::PartiQl).into_iter();
    let parts = tokens.map(|token| if token.kind == TokenKind::Comment { " " } else { &sql[token.range()] });
    parts.collect::<String>().trim().trim_end_matches(';').trim_end().to_owned()
}
