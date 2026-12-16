use std::ops::Range;

use crate::{Dialect, Token, TokenKind, tokenize};

/// One statement in a script, without its delimiter or surrounding blank space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    pub range: Range<usize>,
}

/// Splits a script into statements.
///
/// A semicolon does not always end a statement: routine and trigger bodies hold
/// statements of their own. Postgres hides those inside dollar quotes, which the
/// lexer already treats as one string. MySQL and SQLite spell the body out, so
/// `BEGIN`/`CASE` and `END` are counted there.
pub fn split(text: &str, dialect: Dialect) -> Vec<Statement> {
    let mut statements = Vec::new();
    let mut builder = Builder::default();
    let mut delimiter = ";".to_owned();
    let tokens = tokenize(text, dialect);
    let mut skip_until = 0;

    for (index, token) in tokens.iter().enumerate() {
        if token.start < skip_until {
            continue;
        }
        if token.is_trivia() {
            continue;
        }
        let word = &text[token.range()];

        // `DELIMITER //` is an instruction to the client, the server never sees it.
        if dialect == Dialect::Mysql && builder.is_empty() && word.eq_ignore_ascii_case("delimiter") {
            let line_end = text[token.end..].find('\n').map_or(text.len(), |n| token.end + n);
            let value = text[token.end..line_end].trim();
            if !value.is_empty() {
                delimiter = value.to_owned();
            }
            skip_until = line_end;
            continue;
        }

        let at_delimiter = matches!(token.kind, TokenKind::Punct | TokenKind::Operator | TokenKind::Param)
            && text[token.start..].starts_with(&delimiter);
        if at_delimiter && (delimiter != ";" || builder.depth == 0) {
            builder.finish(&mut statements);
            skip_until = token.start + delimiter.len();
            continue;
        }

        let next = tokens[index + 1..].iter().find(|t| !t.is_trivia());
        builder.push(text, token, next);
    }
    builder.finish(&mut statements);
    statements
}

/// The statement to run when the caret is at `offset`.
///
/// Like DataGrip, a caret just after the semicolon or in the blank space that
/// follows still belongs to the statement before it.
pub fn statement_at(text: &str, offset: usize, dialect: Dialect) -> Option<Statement> {
    let statements = split(text, dialect);
    let next = statements.partition_point(|s| s.range.start <= offset);
    statements.get(next.saturating_sub(1)).cloned()
}

#[derive(Default)]
struct Builder {
    range: Option<Range<usize>>,
    /// The statement is `CREATE ... TRIGGER/PROCEDURE/FUNCTION/EVENT`.
    creates: bool,
    routine: bool,
    depth: usize,
    after_end: bool,
}

impl Builder {
    fn is_empty(&self) -> bool {
        self.range.is_none()
    }

    fn push(&mut self, text: &str, token: &Token, next: Option<&Token>) {
        let first = self.range.is_none();
        self.range.get_or_insert(token.range()).end = token.end;
        let after_end = std::mem::take(&mut self.after_end);
        if token.kind != TokenKind::Keyword {
            return;
        }
        match text[token.range()].to_ascii_uppercase().as_str() {
            "CREATE" if first => self.creates = true,
            "TRIGGER" | "PROCEDURE" | "FUNCTION" | "EVENT" if self.creates => self.routine = true,
            "BEGIN" if self.routine => self.depth += 1,
            // In `END CASE` the keyword closes the block that `END` already closed.
            "CASE" if self.depth > 0 && !after_end => self.depth += 1,
            "END" if self.depth > 0 => {
                // `END IF`, `END LOOP`... close blocks that were never counted.
                let closes_uncounted = next.is_some_and(|t| {
                    matches!(text[t.range()].to_ascii_uppercase().as_str(), "IF" | "LOOP" | "WHILE" | "REPEAT")
                });
                if !closes_uncounted {
                    self.depth -= 1;
                }
                self.after_end = true;
            }
            _ => {}
        }
    }

    fn finish(&mut self, statements: &mut Vec<Statement>) {
        if let Some(range) = std::mem::take(self).range {
            statements.push(Statement { range });
        }
    }
}
