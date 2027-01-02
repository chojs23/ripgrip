//! Finds statements that a database accepts, but that is rarely what somebody wants.

use std::ops::Range;

use crate::{
    Dialect, Edit, Statement, Token, TokenKind,
    context::{relation, significant},
    mongo, redis,
    routine::Routine,
    split,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    pub range: Range<usize>,
    pub message: String,
    /// Running the statement can lose data or stop others from working, so it is worth a
    /// question first.
    pub is_risky: bool,
    /// How to say what was probably meant.
    pub fix: Option<Edit>,
}

/// Checks every statement of a script. The warnings are in the order of the text.
pub fn inspect(text: &str, dialect: Dialect) -> Vec<Warning> {
    if dialect == Dialect::Redis {
        return redis::inspect(text);
    }
    if dialect == Dialect::Mongo {
        return mongo::inspect(text);
    }
    // DynamoDB only ever writes to one item, and there NULL is a value like others.
    if dialect == Dialect::PartiQl {
        return Vec::new();
    }
    let mut warnings = Vec::new();
    for Statement { range } in split(text, dialect) {
        if let Some(routine) = Routine::new(text, range.clone(), dialect) {
            // It is only stored here, and runs later. So nothing in it is risky now.
            for piece in &routine.pieces {
                let sql = &text[piece.range.clone()];
                let found = comparisons_with_null(sql, &significant(sql, dialect), piece.is_expression);
                warnings.extend(found.into_iter().map(|warning| moved(warning, piece.range.start)));
            }
            continue;
        }
        let sql = &text[range.clone()];
        let tokens = significant(sql, dialect);
        let found =
            writes_to_every_row(sql, &tokens, dialect).into_iter().chain(comparisons_with_null(sql, &tokens, false));
        warnings.extend(found.map(|warning| moved(warning, range.start)));
    }
    warnings.sort_by_key(|warning| warning.range.start);
    warnings
}

fn moved(warning: Warning, by: usize) -> Warning {
    let moved = |range: Range<usize>| range.start + by..range.end + by;
    let fix = warning.fix.map(|fix| Edit { range: moved(fix.range), ..fix });
    Warning { range: moved(warning.range), fix, ..warning }
}

fn upper(sql: &str, token: &Token) -> String {
    sql[token.range()].to_ascii_uppercase()
}

/// `UPDATE` and `DELETE` without anything that picks rows.
fn writes_to_every_row(sql: &str, tokens: &[Token], dialect: Dialect) -> Vec<Warning> {
    let word = |index: usize| tokens.get(index).map(|token| upper(sql, token)).unwrap_or_default();
    // The body of a routine or trigger is only stored here, and runs later.
    if word(0) == "CREATE" {
        return Vec::new();
    }
    let mut warnings = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        // Other places of these words are no statements: `ON DELETE CASCADE`,
        // `FOR UPDATE`. A parenthesis comes before a write in or after a CTE.
        if token.kind != TokenKind::Keyword || index > 0 && !matches!(word(index - 1).as_str(), "(" | ")" | "ANALYZE") {
            continue;
        }
        let verb = match word(index).as_str() {
            "UPDATE" => "Changes",
            "DELETE" => "Deletes",
            _ => continue,
        };
        let mut name = index + 1;
        // SQL Server can stop after some rows, as in `DELETE TOP (10) FROM t`.
        if word(name) == "TOP" && tokens[name].kind == TokenKind::Keyword {
            continue;
        }
        // Behind `FROM` or `UPDATE`, `quick` is a table in MySQL too.
        let is_modifier = |index: usize| match word(index).as_str() {
            "QUICK" => dialect == Dialect::Mysql && verb == "Deletes" && word(index - 1) != "FROM",
            // `UPDATE OR IGNORE t`
            _ if dialect == Dialect::Sqlite => word(index - 1) == "OR",
            other => dialect.before_tables().contains(&other),
        };
        // SQL Server needs no `FROM`, and `DELETE a FROM a JOIN b` names the table before it.
        while tokens.get(name).is_some_and(|token| token.kind == TokenKind::Keyword || is_modifier(name)) {
            name += 1;
        }
        // `UPDATE ONLY (t) SET …`
        name += usize::from(word(name) == "(" && word(name - 1) == "ONLY");
        let Some((table, next)) = relation(sql, tokens, name, dialect) else { continue };

        let (mut depth, mut picks_rows) = (0_usize, false);
        // A half typed UPDATE does nothing yet.
        let mut is_complete = verb == "Deletes";
        for token in &tokens[next + usize::from(word(next) == ")" && word(name - 1) == "(")..] {
            match upper(sql, token).as_str() {
                "(" => depth += 1,
                ")" if depth == 0 => break,
                ")" => depth -= 1,
                "SET" if depth == 0 => is_complete = true,
                "WHERE" | "JOIN" | "STRAIGHT_JOIN" | "LIMIT" if depth == 0 => picks_rows = true,
                _ => {}
            }
        }
        if is_complete && !picks_rows {
            warnings.push(Warning {
                range: token.start..tokens[next - 1].end,
                message: format!("{verb} every row of {}, as there is no WHERE.", table.name),
                is_risky: true,
                fix: None,
            });
        }
    }
    warnings
}

/// `x = NULL` in a condition. The result is never true, not even if `x` is null.
fn comparisons_with_null(sql: &str, tokens: &[Token], is_expression: bool) -> Vec<Warning> {
    let mut warnings = Vec::new();
    // In `SET x = NULL` the same characters are an assignment. After a parenthesis the
    // text goes on with what it was before.
    let (mut in_condition, mut outer) = (is_expression, Vec::new());
    for (index, token) in tokens.iter().enumerate() {
        match upper(sql, token).as_str() {
            "(" => outer.push(in_condition),
            ")" => in_condition = outer.pop().unwrap_or_default(),
            "WHERE" | "ON" | "HAVING" | "WHEN" => in_condition = true,
            "SELECT" | "SET" | "UPDATE" | "THEN" | "VALUES" | "GROUP" | "ORDER" | "RETURNING" => in_condition = false,
            // A procedure of SQL Server is one statement with all of its steps.
            ";" | "DECLARE" | "EXEC" | "EXECUTE" | "BEGIN" => in_condition = false,
            "NULL" if in_condition => {
                let operator = operator_before(tokens, index);
                let instead = match &sql[operator.clone()] {
                    "=" | "==" => "IS NULL",
                    "<>" | "!=" => "IS NOT NULL",
                    _ => continue,
                };
                let range = operator.start..token.end;
                let space = if sql[..range.start].ends_with(char::is_whitespace) { "" } else { " " };
                warnings.push(Warning {
                    range: range.clone(),
                    message: format!("This is never true, as nothing compares with NULL. Use {instead}."),
                    is_risky: false,
                    fix: Some(Edit { range, text: format!("{space}{instead}") }),
                });
            }
            _ => {}
        }
    }
    warnings
}

/// The whole operator in front of a token. The lexer takes it apart, but `<=>` and `=>`
/// mean something else than `=`.
fn operator_before(tokens: &[Token], index: usize) -> Range<usize> {
    let mut operator = tokens[index].start..tokens[index].start;
    for token in tokens[..index].iter().rev().take_while(|token| token.kind == TokenKind::Operator) {
        if !operator.is_empty() && token.end != operator.start {
            break;
        }
        operator = if operator.is_empty() { token.range() } else { token.start..operator.end };
    }
    operator
}
