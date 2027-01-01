//! The start of the SQL that creates a view, a routine, a trigger or the like.

use std::ops::Range;

use crate::{Dialect, Token, name_of, tokenize};

const KINDS: [&str; 10] =
    ["VIEW", "FUNCTION", "PROCEDURE", "PROC", "TRIGGER", "EVENT", "RULE", "POLICY", "PACKAGE", "TYPE"];

pub struct Definition {
    /// In capitals. `PROC` is a `PROCEDURE`.
    pub kind: &'static str,
    /// All parts of the name.
    pub name: Range<usize>,
    /// Without its quotes.
    pub schema: Option<String>,
    /// Without its quotes.
    pub own_name: String,
    create: Range<usize>,
    /// `OR REPLACE`
    replaces: bool,
    /// `IF NOT EXISTS`
    guard: Option<Range<usize>>,
}

/// `None` if this creates something else.
pub fn definition(sql: &str, dialect: Dialect) -> Option<Definition> {
    let tokens: Vec<Token> = tokenize(sql, dialect).into_iter().filter(|token| !token.is_trivia()).collect();
    let word = |index: usize| tokens.get(index).map(|token| &sql[token.range()]).unwrap_or_default();
    let is = |index: usize, expected: &str| word(index).eq_ignore_ascii_case(expected);
    if !is(0, "CREATE") && !(dialect == Dialect::TSql && is(0, "ALTER")) {
        return None;
    }
    let kind_at = (1..tokens.len()).find(|index| KINDS.iter().any(|kind| is(*index, kind)))?;
    let kind = KINDS.into_iter().find(|kind| is(kind_at, kind))?;
    let is_body = matches!(kind, "PACKAGE" | "TYPE") && is(kind_at + 1, "BODY") && !is(kind_at + 2, "AS");
    let mut first = kind_at + 1 + usize::from(is_body);
    let has_guard = is(first, "IF") && is(first + 1, "NOT") && is(first + 2, "EXISTS");
    let guard = has_guard.then(|| tokens[first].start..tokens[first + 2].end);
    if has_guard {
        first += 3;
    }
    let mut last = first;
    while is(last + 1, ".") {
        last += 2;
    }
    let part = |index: usize| name_of(word(index), dialect);
    Some(Definition {
        kind: match kind {
            "PROC" => "PROCEDURE",
            _ if is_body => "PACKAGE BODY",
            _ => kind,
        },
        name: tokens.get(first)?.start..tokens.get(last)?.end,
        schema: (last > first).then(|| part(last - 2)),
        own_name: part(last),
        create: tokens[0].range(),
        replaces: is(1, "OR"),
        guard,
    })
}

impl Definition {
    /// The same SQL with another word in place of `CREATE`, or with another name. It never has an `IF NOT EXISTS`, with
    /// which a server would keep the old one and say nothing.
    pub fn rewrite(&self, sql: &str, verb: Option<&str>, name: Option<&str>) -> String {
        let mut sql = sql.to_owned();
        // From the end, so that the other places stay right.
        if let Some(name) = name {
            sql.replace_range(self.name.clone(), name);
        }
        if let Some(guard) = &self.guard {
            sql.replace_range(guard.clone(), "");
        }
        if let Some(verb) = verb.filter(|_| !self.replaces) {
            sql.replace_range(self.create.clone(), verb);
        }
        sql
    }
}

/// What a trigger of MySQL waits for, such as `BEFORE INSERT`, and the place behind `FOR EACH ROW` if no order follows.
pub fn trigger_order(sql: &str, name: &Range<usize>) -> Option<(String, usize)> {
    let tokens: Vec<Token> =
        tokenize(&sql[name.end..], Dialect::Mysql).into_iter().filter(|t| !t.is_trivia()).collect();
    let words: Vec<String> = tokens.iter().map(|token| sql[name.end..][token.range()].to_ascii_uppercase()).collect();
    let on = words.iter().position(|word| word == "ON")?;
    let row = words.windows(3).position(|words| words == ["FOR", "EACH", "ROW"])? + 2;
    let has_order = matches!(words.get(row + 1).map(String::as_str), Some("FOLLOWS" | "PRECEDES"));
    (!has_order).then(|| (words[..on].join(" "), name.end + tokens[row].end))
}
