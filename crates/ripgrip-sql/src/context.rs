use std::ops::Range;

use crate::{Dialect, Token, TokenKind, name_of, named::read_names, statement_at, tokenize, unquote};

/// A table, view or CTE named in the statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relation {
    pub schema: Option<String>,
    pub name: String,
    pub alias: Option<String>,
}

impl Relation {
    /// The name other parts of the statement use for this relation.
    pub fn label(&self) -> &str {
        self.alias.as_deref().unwrap_or(&self.name)
    }
}

/// What can come next at the caret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expected {
    /// A table or schema name, after `FROM`, `JOIN`, `INTO`...
    Relation,
    /// Whatever belongs to this qualifier: columns of a table or alias, or the
    /// tables of a schema.
    Member(String),
    /// What a session can go into, after `USE`.
    Database,
    /// The type of a column or of a value, after `::` or `CAST(a AS`.
    Type,
    /// Columns, functions and keywords.
    Expression,
    /// The start of a statement.
    Statement,
    /// Inside a string, comment or number: nothing to complete.
    Nothing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionContext {
    /// The partly typed word. Accepting a suggestion replaces this range.
    pub prefix: Range<usize>,
    pub expected: Expected,
    pub relations: Vec<Relation>,
    /// Names defined by `WITH` in the same statement.
    pub ctes: Vec<String>,
}

pub fn completion_context(text: &str, offset: usize, dialect: Dialect) -> CompletionContext {
    // Relations come from the whole statement, because in `SELECT | FROM users`
    // the table is named after the caret.
    let statement = statement_at(text, offset, dialect).map_or(offset..offset, |s| s.range);
    let body = &text[statement.clone()];
    let statement_tokens = significant(body, dialect);

    let before = &text[..offset];
    let all = tokenize(before, dialect);
    let last = all.last().copied();
    let in_literal = last.is_some_and(|t| match t.kind {
        TokenKind::Number => true,
        TokenKind::Comment => !text[t.start..].starts_with("/*") || !text[t.range()].ends_with("*/"),
        TokenKind::String => !is_closed(&before[t.range()]),
        _ => false,
    });

    let prefix = match last {
        Some(t) if t.kind == TokenKind::QuotedIdent => t.start..end_of_quotes(text, t.start, offset),
        Some(t) if matches!(t.kind, TokenKind::Ident | TokenKind::Keyword) => t.range(),
        _ => offset..offset,
    };
    let preceding: Vec<Token> = all.iter().filter(|t| !t.is_trivia() && t.end <= prefix.start).copied().collect();

    // `FROM t USE INDEX (…)` has the same word, but not at its start.
    let is_use = |last: &Token| last.start == statement.start && before[last.range()].eq_ignore_ascii_case("USE");
    let expected = match preceding.last() {
        _ if in_literal => Expected::Nothing,
        Some(last) if is_use(last) => Expected::Database,
        _ => {
            let own = preceding.partition_point(|token| token.start < statement.start);
            let own = &preceding[own..];
            match () {
                () if names_type(before, own, dialect) => Expected::Type,
                () if own.len().checked_sub(1).is_some_and(|last| on_of_table(before, own) == Some(last)) => {
                    Expected::Relation
                }
                () => expected(before, &preceding),
            }
        }
    };
    CompletionContext {
        prefix,
        expected,
        relations: relations(body, &statement_tokens, dialect),
        ctes: ctes(body, &statement_tokens, dialect),
    }
}

/// Where a name in quotes ends that starts at `start` and goes up to the caret. The editor writes both
/// quotes at once, so the second one is mostly there already.
pub fn end_of_quotes(text: &str, start: usize, caret: usize) -> usize {
    let mut typed = text[start..caret].chars();
    let quote = typed.next().map(|first| if first == '[' { ']' } else { first });
    // Two of them stand for one in the name.
    let is_open = typed.filter(|c| Some(*c) == quote).count() % 2 == 0;
    let is_closed_next = quote.is_some_and(|quote| text[caret..].starts_with(quote));
    caret + usize::from(is_open && is_closed_next)
}

/// The table that a query reads row by row, as in `SELECT … FROM table WHERE …`.
///
/// `None` if the cells of one result row can come from several rows: joins, set
/// operations, grouping, and subqueries among the columns or in place of the table.
pub fn single_table(sql: &str, dialect: Dialect) -> Option<Relation> {
    let tokens = significant(sql, dialect);
    let word = |t: &Token| sql[t.range()].to_ascii_uppercase();
    if word(tokens.first()?) != "SELECT" {
        return None;
    }
    let mut depth = 0_usize;
    let mut from = None;
    for (index, token) in tokens.iter().enumerate().skip(1) {
        match word(token).as_str() {
            "(" => depth += 1,
            ")" => depth = depth.saturating_sub(1),
            "SELECT" if from.is_none() => return None,
            // The second one can belong to `IS DISTINCT FROM`. Then it is not clear
            // which of them names the table.
            "FROM" if depth == 0 && from.replace(index).is_some() => return None,
            "JOIN" | "STRAIGHT_JOIN" | "UNION" | "INTERSECT" | "EXCEPT" | "MINUS" | "GROUP" if depth == 0 => {
                return None;
            }
            _ => {}
        }
    }
    let (relation, next) = relation(sql, &tokens, from? + 1, dialect)?;
    // A comma goes on to a second table. A parenthesis makes it a function call.
    let alone = tokens.get(next).is_none_or(|t| !matches!(&sql[t.range()], "," | "("));
    alone.then_some(relation)
}

fn is_closed(literal: &str) -> bool {
    literal.len() > 1 && matches!(literal.as_bytes().last(), Some(b'\'' | b'"' | b'$'))
}

/// The tokens of a statement without blanks and comments. A keyword that it uses as a name is one.
pub(crate) fn significant(text: &str, dialect: Dialect) -> Vec<Token> {
    let mut tokens: Vec<Token> = tokenize(text, dialect).into_iter().filter(|t| !t.is_trivia()).collect();
    read_names(text, &mut tokens);
    tokens
}

pub(crate) fn is_name(token: &Token) -> bool {
    matches!(token.kind, TokenKind::Ident | TokenKind::QuotedIdent)
}

/// Keywords that name a relation right after them.
fn introduces_relation(word: &str) -> bool {
    matches!(word, "FROM" | "JOIN" | "INTO" | "UPDATE" | "TABLE" | "TRUNCATE" | "REFERENCES" | "DESCRIBE" | "VIEW")
}

/// The `ON` of `CREATE INDEX … ON orders` and `GRANT SELECT ON orders`, which names a table. In a query it starts
/// the condition of a join.
fn on_of_table(text: &str, tokens: &[Token]) -> Option<usize> {
    let is_any = |index: usize, words: &[&str]| {
        let word = tokens.get(index).map(|token| &text[token.range()]);
        word.is_some_and(|word| words.iter().any(|own| own.eq_ignore_ascii_case(word)))
    };
    let has_kind = || (1..5).any(|index| is_any(index, &["INDEX", "TRIGGER", "POLICY", "STATISTICS"]));
    let names_table =
        is_any(0, &["GRANT", "REVOKE", "DENY"]) || is_any(0, &["CREATE", "ALTER", "DROP", "COMMENT"]) && has_kind();
    // A trigger or a policy can have queries behind it.
    (1..tokens.len()).find(|index| is_any(*index, &["ON"])).filter(|_| names_table)
}

/// Whether the word behind these tokens of a statement is a type: in `total::int`, in `CAST(total AS int)`, and
/// behind the name of a new column.
fn names_type(text: &str, tokens: &[Token], dialect: Dialect) -> bool {
    let is = |index: usize, word: &str| {
        tokens.get(index).is_some_and(|token| text[token.range()].eq_ignore_ascii_case(word))
    };
    let is_any = |index: usize, words: &[&str]| words.iter().any(|word| is(index, word));
    let is_name = |index: usize| tokens.get(index).is_some_and(is_name);
    let Some(last) = tokens.len().checked_sub(1).filter(|_| dialect.is_sql()) else { return false };
    if is_any(last, &["::", ":::"]) {
        return true;
    }
    let mut depth = 0_usize;
    let open = (0..tokens.len()).rev().find(|index| {
        depth += usize::from(is(*index, ")"));
        let is_open = is(*index, "(") && depth == 0;
        depth -= usize::from(is(*index, "(") && depth > 0);
        is_open
    });
    if is(last, "AS") {
        let call = open.and_then(|open| open.checked_sub(1));
        return call.is_some_and(|call| is_any(call, &["CAST", "TRY_CAST", "SAFE_CAST"]));
    }
    // `CREATE TEMPORARY TABLE IF NOT EXISTS`
    let Some(table) = (1..tokens.len().min(5)).find(|index| is(*index, "TABLE")) else { return false };
    let before = last.wrapping_sub(1);
    if is(0, "CREATE") {
        let is_list = |open: usize| (table..open).all(|index| !is_any(index, &["(", "AS"]));
        return open.is_some_and(is_list) && is_name(last) && is_any(before, &["(", ","]);
    }
    let changes_column = || (table..last).any(|index| is_any(index, &["ALTER", "MODIFY"]));
    is(0, "ALTER")
        && open.is_none()
        && match () {
            () if is(last, "TYPE") => changes_column(),
            () if !is_name(last) => false,
            () if is_any(before, &["ADD", "MODIFY"]) => true,
            // SQL Server needs no word between the column and its type.
            () if is(before, "COLUMN") => is_any(last.wrapping_sub(2), &["ADD", "MODIFY"]) || dialect == Dialect::TSql,
            () => is(before, "EXISTS") && is(last.wrapping_sub(2), "NOT"),
        }
}

fn expected(text: &str, preceding: &[Token]) -> Expected {
    let word = |t: &Token| text[t.range()].to_ascii_uppercase();
    let Some(last) = preceding.last() else {
        return Expected::Statement;
    };
    match &text[last.range()] {
        ";" => return Expected::Statement,
        "." => {
            return match preceding.iter().rev().nth(1) {
                Some(t) if is_name(t) => Expected::Member(unquote(&text[t.range()])),
                _ => Expected::Nothing,
            };
        }
        // `FROM a, |` continues the table list, but `SELECT a, |` does not. The
        // closest clause keyword tells them apart.
        "," => {
            let clause = preceding.iter().rev().filter(|t| t.kind == TokenKind::Keyword).map(word).find(|w| {
                matches!(
                    w.as_str(),
                    "SELECT" | "FROM" | "WHERE" | "SET" | "BY" | "ON" | "VALUES" | "INTO" | "HAVING" | "RETURNING"
                )
            });
            return if clause.as_deref() == Some("FROM") { Expected::Relation } else { Expected::Expression };
        }
        _ => {}
    }
    if last.kind == TokenKind::Keyword && introduces_relation(&word(last)) {
        Expected::Relation
    } else {
        Expected::Expression
    }
}

fn relations(text: &str, tokens: &[Token], dialect: Dialect) -> Vec<Relation> {
    relation_places(text, tokens, dialect).into_iter().map(|(relation, _)| relation).collect()
}

/// The relations with the tokens that name them, from the schema to the alias.
pub(crate) fn relation_places(text: &str, tokens: &[Token], dialect: Dialect) -> Vec<(Relation, Range<usize>)> {
    let mut found = Vec::new();
    let mut index = 0;
    let on = on_of_table(text, tokens);
    while index < tokens.len() {
        let token = &tokens[index];
        index += 1;
        let word = text[token.range()].to_ascii_uppercase();
        if on != Some(index - 1) && (token.kind != TokenKind::Keyword || !introduces_relation(&word)) {
            continue;
        }
        // Only FROM takes a comma separated list. `INSERT INTO t (a, b)` does not.
        while let Some((relation, next)) = relation(text, tokens, index, dialect) {
            found.push((relation, index..next));
            index = next;
            let comma = tokens.get(index).is_some_and(|t| &text[t.range()] == ",");
            if word != "FROM" || !comma {
                break;
            }
            index += 1;
        }
    }
    found
}

/// Reads `[schema.]name [[AS] alias]` and returns the index after it.
pub(crate) fn relation(text: &str, tokens: &[Token], start: usize, dialect: Dialect) -> Option<(Relation, usize)> {
    let name_at = |i: usize| tokens.get(i).filter(|t| is_name(t)).map(|t| name_of(&text[t.range()], dialect));
    let is = |i: usize, s: &str| tokens.get(i).is_some_and(|t| text[t.range()].eq_ignore_ascii_case(s));

    let mut name = name_at(start)?;
    let mut schema = None;
    let mut index = start + 1;
    while is(index, ".") {
        let Some(part) = name_at(index + 1) else { break };
        schema = Some(std::mem::replace(&mut name, part));
        index += 2;
    }
    let alias_at = if is(index, "AS") { index + 1 } else { index };
    let alias = name_at(alias_at);
    if alias.is_some() {
        index = alias_at + 1;
    }
    Some((Relation { schema, name, alias }, index))
}

fn ctes(text: &str, tokens: &[Token], dialect: Dialect) -> Vec<String> {
    let starts_with = tokens.first().is_some_and(|t| text[t.range()].eq_ignore_ascii_case("WITH"));
    if !starts_with {
        return Vec::new();
    }
    tokens
        .windows(3)
        .filter(|w| is_name(&w[0]) && text[w[1].range()].eq_ignore_ascii_case("AS") && &text[w[2].range()] == "(")
        .map(|w| name_of(&text[w[0].range()], dialect))
        .collect()
}
