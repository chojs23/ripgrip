//! Reads what simple `CHECK` rules say about a single column.

use ripgrip_sql::{Dialect, TokenKind, tokenize, unquote};

/// A number that a column must reach or stay below. The number itself can be excluded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Bound {
    pub number: String,
    pub is_excluded: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Rule {
    pub column: usize,
    /// All values that are allowed. Empty if the rule does not name them.
    pub values: Vec<String>,
    pub from: Option<Bound>,
    pub to: Option<Bound>,
}

/// A part of a rule, without parentheses and types.
#[derive(Debug, PartialEq)]
enum Part {
    Column,
    Value(String),
    /// Such as `>=`, or a word such as `BETWEEN`.
    Sign(String),
}

/// Finds the rules in the statement that makes a table. Rules that compare several columns or use functions are left
/// out: only the server knows whether they hold.
pub(super) fn rules(ddl: &str, dialect: Dialect, columns: &[&str]) -> Vec<Rule> {
    // CockroachDB has two ways to name a type.
    let ddl = ddl.replace(":::", "::");
    let tokens: Vec<_> = tokenize(&ddl, dialect).into_iter().filter(|token| !token.is_trivia()).collect();
    let text = |index: usize| tokens.get(index).map_or("", |token| &ddl[token.range()]);
    let mut rules = Vec::new();
    for start in 0..tokens.len() {
        if !text(start).eq_ignore_ascii_case("check") || text(start + 1) != "(" {
            continue;
        }
        let mut depth = 0;
        let end = (start + 1..tokens.len()).find(|&index| {
            match text(index) {
                "(" => depth += 1,
                ")" => depth -= 1,
                _ => {}
            }
            depth == 0
        });
        let Some(end) = end else { continue };
        let inside = tokens[start + 2..end].iter().map(|token| (token.kind, &ddl[token.range()]));
        rules.extend(rule(&inside.collect::<Vec<_>>(), columns));
    }
    rules
}

fn rule(tokens: &[(TokenKind, &str)], columns: &[&str]) -> Option<Rule> {
    let (mut parts, mut column) = (Vec::new(), None);
    let mut is_type = false;
    for (index, (kind, text)) in tokens.iter().enumerate() {
        let is_and = text.eq_ignore_ascii_case("and") || text.eq_ignore_ascii_case("or");
        let is_word = matches!(kind, TokenKind::Ident | TokenKind::Keyword) && !is_and;
        // PostgreSQL writes `'new'::character varying` and `(ARRAY[…])::text[]`.
        if *text == "::" {
            is_type = true;
            continue;
        }
        if is_type && (is_word || matches!(*text, "[" | "]" | "[]")) {
            continue;
        }
        is_type = false;
        let found = columns.iter().position(|column| unquote(text).eq_ignore_ascii_case(column));
        let part = match kind {
            TokenKind::Punct => continue,
            _ if matches!(*text, "[" | "]") => continue,
            // MySQL names the character set in front of a text.
            _ if text.starts_with('_') && tokens.get(index + 1).is_some_and(|next| next.0 == TokenKind::String) => {
                continue;
            }
            TokenKind::String => {
                let inside = text.trim_start_matches(['N', 'n', 'E', 'e']);
                Part::Value(inside.strip_prefix('\'')?.strip_suffix('\'')?.replace("''", "'"))
            }
            TokenKind::Number => match parts.pop() {
                Some(Part::Sign(sign)) if sign == "-" => Part::Value(format!("-{text}")),
                before => {
                    parts.extend(before);
                    Part::Value((*text).to_owned())
                }
            },
            TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::Keyword if found.is_some() => {
                if column.is_some_and(|column| Some(column) != found) {
                    return None;
                }
                column = found;
                Part::Column
            }
            // `>=` comes as two signs.
            TokenKind::Operator
                if *text == "=" && matches!(parts.last(), Some(Part::Sign(sign)) if sign == ">" || sign == "<") =>
            {
                if let Some(Part::Sign(sign)) = parts.last_mut() {
                    sign.push('=');
                }
                continue;
            }
            _ => Part::Sign(text.to_ascii_uppercase()),
        };
        parts.push(part);
    }
    let mut rule = Rule { column: column?, ..Rule::default() };
    let is_one_of = |part: &Part| match part {
        Part::Sign(sign) => matches!(sign.as_str(), "=" | "==" | "IN" | "ANY" | "ARRAY" | "OR"),
        _ => true,
    };
    if parts.iter().all(is_one_of) {
        let values =
            parts.into_iter().filter_map(|part| if let Part::Value(value) = part { Some(value) } else { None });
        rule.values = values.collect();
        return Some(rule).filter(|rule| !rule.values.is_empty());
    }
    let mut rest = parts.as_slice();
    loop {
        rest = match rest {
            [Part::Column, Part::Sign(sign), Part::Value(number), rest @ ..] if sign != "BETWEEN" => {
                let bound = |is_excluded| Some(Bound { number: number.clone(), is_excluded });
                match sign.as_str() {
                    ">" | ">=" => rule.from = bound(sign == ">"),
                    "<" | "<=" => rule.to = bound(sign == "<"),
                    _ => return None,
                }
                rest
            }
            [Part::Column, Part::Sign(between), Part::Value(from), Part::Sign(and), Part::Value(to), rest @ ..]
                if between == "BETWEEN" && and == "AND" =>
            {
                let bound = |number: &String| Some(Bound { number: number.clone(), is_excluded: false });
                (rule.from, rule.to) = (bound(from), bound(to));
                rest
            }
            _ => return None,
        };
        rest = match rest {
            [] => return Some(rule),
            [Part::Sign(and), rest @ ..] if and == "AND" => rest,
            _ => return None,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_read_as_each_database_writes_them() {
        let allowed = ["new".to_owned(), "it's paid".to_owned()];
        let bound = |number: &str, is_excluded| Some(Bound { number: number.into(), is_excluded });
        for (dialect, ddl) in [
            (
                Dialect::Postgres,
                "CREATE TABLE t (CONSTRAINT a CHECK (status::text = ANY (ARRAY['new'::character varying, \
                 'it''s paid'::character varying]::text[])), CHECK (stars >= 1 AND stars <= 5), \
                 CHECK (price > 0::numeric), CHECK (low < price), CHECK (length(name) > 3))",
            ),
            (
                Dialect::Postgres,
                "CREATE TABLE t (CONSTRAINT a CHECK (status IN ('new':::STRING, 'it''s paid':::STRING)), \
                 CONSTRAINT b CHECK (stars BETWEEN 1:::INT8 AND 5:::INT8), CONSTRAINT c CHECK (price > 0:::DECIMAL))",
            ),
            (
                Dialect::Mysql,
                "CREATE TABLE t (CONSTRAINT a CHECK ((`status` in (_utf8mb4'new',_utf8mb4'it''s paid'))), \
                 CHECK ((`stars` between 1 and 5)), CHECK ((`price` > 0)), CHECK ((`low` < `price`)))",
            ),
            (
                Dialect::TSql,
                "ALTER TABLE t ADD CHECK ([status]='new' OR [status]='it''s paid'); \
                 ALTER TABLE t ADD CHECK ([stars]>=(1) AND [stars]<=(5)); ALTER TABLE t ADD CHECK ([price]>(0))",
            ),
            (
                Dialect::Sqlite,
                "CREATE TABLE t (status TEXT CHECK (status IN ('new', 'it''s paid')), \
                 stars INT CHECK (stars BETWEEN 1 AND 5), price REAL CHECK (price > 0))",
            ),
        ] {
            let found = rules(ddl, dialect, &["status", "stars", "price", "low", "name"]);
            let expected = [
                Rule { values: allowed.to_vec(), ..Rule::default() },
                Rule { column: 1, from: bound("1", false), to: bound("5", false), ..Rule::default() },
                Rule { column: 2, from: bound("0", true), ..Rule::default() },
            ];
            assert_eq!(found, expected, "{ddl}");
        }
    }
}
