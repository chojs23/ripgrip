//! SQL that stands in the place of a value.

use crate::{Dialect, Token, TokenKind, tokenize};

/// Why this SQL cannot stand between parentheses, as a part of a statement. Whether it makes sense there is up to
/// the server.
pub fn expression_problem(sql: &str, dialect: Dialect) -> Option<&'static str> {
    let text = format!("({sql})");
    let tokens = tokenize(&text, dialect);
    // Whatever is still open takes the last parenthesis in.
    match tokens.last().map(|token| token.kind) {
        Some(TokenKind::Punct) => {}
        Some(TokenKind::Comment) => return Some("it ends with a comment"),
        _ => return Some("a quote is not closed"),
    }
    let inner = &tokens[1..tokens.len() - 1];
    if inner.iter().all(Token::is_trivia) {
        return Some("it is empty");
    }
    let mut depth = 0;
    for token in inner {
        match &text[token.range()] {
            ";" => return Some("it has a semicolon"),
            "(" => depth += 1,
            ")" if depth == 0 => return Some("the parentheses do not match"),
            ")" => depth -= 1,
            _ => {}
        }
    }
    (depth > 0).then_some("the parentheses do not match")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_expression_cannot_leave_its_parentheses() {
        let problem = |sql| expression_problem(sql, Dialect::Mysql);
        for sql in ["now()", "price * 1.1", "SELECT max(id) FROM t", "concat(')', \"(\", `;`) /* ( */", "1 -- one\n"] {
            assert_eq!(problem(sql), None, "{sql}");
        }
        for (sql, expected) in [
            (" /* nothing */ ", "it is empty"),
            ("1; DELETE FROM t", "it has a semicolon"),
            ("1), (2", "the parentheses do not match"),
            ("round(price", "the parentheses do not match"),
            ("'it\\'s", "a quote is not closed"),
            ("`price", "a quote is not closed"),
            ("price # old", "it ends with a comment"),
            ("price /* old", "it ends with a comment"),
        ] {
            assert_eq!(problem(sql), Some(expected), "{sql}");
        }
    }
}
