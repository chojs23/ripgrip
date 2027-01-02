//! Finds the words of SQL that a statement uses as names, such as `temp` in `FROM orders temp`.
//! The lexer only sees the word, but what is around it tells more.

use crate::{Token, TokenKind};

/// They belong to statements such as `SHOW`. In a query they are names.
const OTHER_STATEMENTS: [&str; 20] = [
    "ATTACH",
    "COMMENT",
    "DATABASE",
    "DELIMITER",
    "DETACH",
    "EVENT",
    "EXTENSION",
    "FUNCTION",
    "PRAGMA",
    "PROCEDURE",
    "REFRESH",
    "RENAME",
    "RETURNS",
    "SAVEPOINT",
    "SCHEMA",
    "SEQUENCE",
    "SHOW",
    "TRANSACTION",
    "TRIGGER",
    "TRUNCATE",
];

/// How a statement that writes or reads rows uses a word.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Use {
    Keyword,
    Name,
    /// The same word is also a name elsewhere in the statement.
    CertainName,
}

/// The words of such a statement, without comments.
pub(crate) struct Words<'a>(pub Vec<(TokenKind, &'a str)>);

impl Words<'_> {
    fn is_any(&self, index: usize, words: &[&str]) -> bool {
        self.0.get(index).is_some_and(|(kind, own)| {
            *kind != TokenKind::QuotedIdent && words.iter().any(|word| own.eq_ignore_ascii_case(word))
        })
    }

    /// The parenthesis that belongs to the one at `open`.
    fn close(&self, open: usize) -> usize {
        let mut depth = 0;
        let is_close = |index: &usize| {
            depth += i32::from(self.is_any(*index, &["("])) - i32::from(self.is_any(*index, &[")"]));
            depth == 0
        };
        (open..self.0.len()).find(is_close).unwrap_or(self.0.len())
    }

    /// Whether the statement is one that this knows about.
    fn is_query(&self) -> bool {
        const STARTS: &[&str] =
            &["SELECT", "WITH", "VALUES", "INSERT", "REPLACE", "UPDATE", "DELETE", "MERGE", "EXPLAIN", "("];
        self.is_any(0, STARTS) || self.creates().is_some()
    }

    /// Where a new table or view gets its name.
    fn creates(&self) -> Option<usize> {
        const MODIFIERS: &[&str] = &["OR", "REPLACE", "TEMP", "TEMPORARY", "UNLOGGED", "MATERIALIZED", "RECURSIVE"];
        let object = (1..self.0.len()).find(|index| !self.is_any(*index, MODIFIERS))?;
        (self.is_any(0, &["CREATE"]) && self.is_any(object, &["TABLE", "VIEW"])).then_some(object + 1)
    }

    /// Whether a table has to stand there, besides the places where the word in front says so.
    fn is_other_table(&self, index: usize) -> bool {
        let Some(before) = index.checked_sub(1) else { return false };
        let is_at = |index: usize, words: &[&str]| self.is_any(index, words);
        if is_at(before, &["UPDATE"]) {
            // Not in `FOR UPDATE SKIP LOCKED`, `ON UPDATE CASCADE` or `DO UPDATE SET`. The name can have an alias.
            let starts = before == 0 || is_at(before - 1, &["(", ")", "ANALYZE"]);
            let goes_on = is_at(index + 1, &["SET", "AS", ",", "JOIN"]) || is_at(index + 2, &["SET"]);
            return starts && goes_on && !is_at(index, &["SET", "ONLY", "OR"]);
        }
        if is_at(before, &["REFERENCES"]) {
            return true;
        }
        if is_at(before, &["LIKE"]) {
            return self.creates() == before.checked_sub(1);
        }
        if !is_at(before, &[","]) || is_at(index, &["ONLY", "TABLE"]) {
            return false;
        }
        // `FROM a, filter`, but not `SELECT a, filter`
        let mut depth = 0;
        for index in (0..before).rev() {
            match self.0[index].1 {
                ")" => depth += 1,
                "(" if depth == 0 => return false,
                "(" => depth -= 1,
                _ if depth > 0 || self.0[index].0 != TokenKind::Keyword => {}
                _ if is_at(index, &["FROM"]) => return true,
                _ if is_at(index, &["AS"]) => {}
                _ => return false,
            }
        }
        false
    }

    pub fn uses(&self, index: usize) -> Use {
        if self.0[index].0 != TokenKind::Keyword {
            return Use::Keyword;
        }
        let is = |words: &[&str]| self.is_any(index, words);
        let follows = |words: &[&str]| index > 0 && self.is_any(index - 1, words);
        let after = |distance: usize, words: &[&str]| self.is_any(index + distance, words);
        let is_cte = follows(&["WITH", "RECURSIVE", ","]) && {
            // `WITH a (b, c) AS (…)`
            let columns = if after(1, &["("]) { self.close(index + 1) - index } else { 0 };
            after(columns + 1, &["AS"]) && after(columns + 2, &["(", "NOT", "MATERIALIZED"])
        };
        let after_as = ["SELECT", "WITH", "VALUES", "TABLE", "EXECUTE", "NOT", "MATERIALIZED", "INTERVAL"];
        let is_alias = follows(&["AS"]) && !is(&after_as);
        if follows(&["."]) || after(1, &["."]) || is_cte || is_alias {
            return Use::CertainName;
        }
        let values =
            ["SELECT", "LATERAL", "IF", "NOT", "NULL", "TRUE", "FALSE", "CASE", "CAST", "INTERVAL", "CURRENT_USER"];
        let times = ["CURRENT_DATE", "CURRENT_TIME", "CURRENT_TIMESTAMP"];
        // `EXTRACT(year FROM CURRENT_DATE)`
        let is_table = (follows(&["FROM", "JOIN", "INTO", "TABLE"]) || self.is_other_table(index))
            && !is(&values)
            && !is(&times)
            && !(follows(&["FROM", ","]) && after(1, &["("]));
        let is_key = is(&["KEY"]) && !follows(&["PRIMARY", "FOREIGN", "UNIQUE", "DUPLICATE", "NO", "FOR"]);
        let creates = ["CREATE", "ALTER", "REPLACE", "TEMP", "TEMPORARY", "MATERIALIZED", "RECURSIVE", "INTO"];
        let is_object = is(&["TEMP", "TEMPORARY", "VIEW"]) && !follows(&creates);
        // No clause starts there, as in `SELECT offset` or `offset > 1`.
        let starts_value = ["SELECT", "DISTINCT", "BY", "WHERE", "HAVING", "AND", "OR", "NOT", "SET", ",", "("];
        let is_operator = index > 0 && self.0[index - 1].0 == TokenKind::Operator && !follows(&["]"]);
        // The others are keywords in ClickHouse.
        let is_offset =
            is(&["OFFSET", "FINAL", "FORMAT", "SAMPLE", "SETTINGS"]) && (follows(&starts_value) || is_operator);
        // `INSERT INTO FUNCTION file('orders.csv')` in ClickHouse
        if is(&["FUNCTION"]) && follows(&["INTO", "TABLE"]) && after(2, &["("]) {
            return Use::Keyword;
        }
        match is_table || is_key || is_object || is_offset || is(&OTHER_STATEMENTS) {
            true => Use::Name,
            false => Use::Keyword,
        }
    }
}

/// Makes names of the keywords that a query uses as such.
pub(crate) fn read_names(text: &str, tokens: &mut [Token]) {
    let words = Words(tokens.iter().map(|token| (token.kind, &text[token.range()])).collect());
    if !words.is_query() {
        return;
    }
    // The head of a `CREATE` has other rules.
    let start = words.creates().unwrap_or(0);
    let is_dot = |index: usize| words.is_any(index, &["."]);
    let is_name = |index: &usize| {
        // The name is still missing in `SELECT o. FROM orders o`.
        let is_typed = *index > 0 && is_dot(index - 1) && tokens[index - 1].end < tokens[*index].start;
        !is_typed && words.uses(*index) != Use::Keyword
    };
    let mut names: Vec<usize> = (start..tokens.len()).filter(is_name).collect();
    // With `full.id` elsewhere, `orders full` names a table.
    let known: Vec<&str> = names.iter().filter(|index| is_dot(*index + 1)).map(|index| words.0[*index].1).collect();
    let is_label = |index: &usize| {
        let (kind, before) = words.0[index - 1];
        words.0[*index].0 == TokenKind::Keyword
            && words.is_any(*index, &known)
            && (matches!(kind, TokenKind::Ident | TokenKind::QuotedIdent)
                || before == ")"
                || names.contains(&(index - 1)))
            && !words.is_any(index + 1, &["JOIN", "OUTER", "BY"])
    };
    let labels: Vec<usize> = match known.is_empty() {
        true => Vec::new(),
        false => (start + 1..tokens.len()).filter(is_label).collect(),
    };
    names.extend(labels);
    for index in names {
        tokens[index].kind = TokenKind::Ident;
    }
}
