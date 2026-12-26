use std::ops::Range;

use crate::{Dialect, Token, TokenKind, redis, tokenize};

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
/// `BEGIN`/`CASE` and `END` are counted there. In Redis a line is a statement.
pub fn split(text: &str, dialect: Dialect) -> Vec<Statement> {
    Splitter::new(dialect).split(text, true).0
}

/// Splits a script that comes in pieces, as a large file does.
pub struct Splitter {
    dialect: Dialect,
    /// What ends a statement. A script can change it.
    delimiter: String,
}

impl Splitter {
    pub fn new(dialect: Dialect) -> Self {
        Self { dialect, delimiter: ";".to_owned() }
    }

    /// Returns the statements, and where the rest starts that needs more text. With
    /// `is_end` no more text comes, so there is no rest.
    pub fn split(&mut self, text: &str, is_end: bool) -> (Vec<Statement>, usize) {
        if self.dialect == Dialect::Redis {
            let mut commands = redis::split(text);
            // The last line may go on in the next piece.
            let rest = if is_end { None } else { commands.pop().map(|command| command.range.start) };
            return (commands, rest.unwrap_or(text.len()));
        }
        let mut statements = Vec::new();
        let mut builder = Builder::default();
        let tokens = tokenize(text, self.dialect);
        let (mut skip_until, mut rest) = (0, 0);

        for (index, token) in tokens.iter().enumerate() {
            let word = &text[token.range()];
            if token.start < skip_until || token.is_trivia() && !self.is_run(word) {
                continue;
            }

            // These lines are for the client, the server never sees them.
            let is_delimiter = self.dialect == Dialect::Mysql && word.eq_ignore_ascii_case("delimiter");
            let is_command = self.dialect == Dialect::Postgres && word == "\\";
            if builder.is_empty() && (is_delimiter || is_command) {
                let end = text[token.end..].find('\n').map(|n| token.end + n);
                if end.is_none() && !is_end {
                    return (statements, token.start);
                }
                let end = end.unwrap_or(text.len());
                let line = text[token.end..end].trim();
                if is_delimiter && !line.is_empty() {
                    self.delimiter = line.to_owned();
                }
                // `pg_dump` writes `\restrict` and `\unrestrict` around each file, as a
                // protection that only matters to `psql`. Others must not be skipped.
                if is_command && !line.starts_with("restrict") && !line.starts_with("unrestrict") {
                    statements.push(Statement { range: token.start..token.end + line.len() });
                }
                (skip_until, rest) = (end, end);
                continue;
            }

            let at_delimiter = matches!(token.kind, TokenKind::Punct | TokenKind::Operator | TokenKind::Param)
                && text[token.start..].starts_with(&self.delimiter);
            if at_delimiter && (self.delimiter != ";" || builder.depth == 0) {
                builder.finish(&mut statements);
                skip_until = token.start + self.delimiter.len();
                rest = skip_until;
                continue;
            }

            let next = tokens[index + 1..].iter().find(|t| !t.is_trivia());
            builder.push(text, token, next);
        }
        if is_end {
            builder.finish(&mut statements);
            rest = text.len();
        }
        (statements, rest)
    }

    /// MySQL runs what is in `/*!40101 … */`. Its dumps are full of these.
    fn is_run(&self, comment: &str) -> bool {
        self.dialect == Dialect::Mysql && (comment.starts_with("/*!") || comment.starts_with("/*M!"))
    }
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

/// The queries in parentheses around `offset`, the innermost one first. The statement itself is
/// not one of them.
pub fn queries_at(text: &str, offset: usize, dialect: Dialect) -> Vec<Range<usize>> {
    if dialect == Dialect::Redis {
        return Vec::new();
    }
    let Some(statement) = statement_at(text, offset, dialect) else { return Vec::new() };
    let base = statement.range.start;
    let sql = &text[statement.range];
    let tokens: Vec<Token> = tokenize(sql, dialect).into_iter().filter(|token| !token.is_trivia()).collect();
    let is_query = |index: usize| {
        let word = tokens.get(index).map(|token| &sql[token.range()]);
        word.is_some_and(|word| ["SELECT", "WITH"].iter().any(|start| start.eq_ignore_ascii_case(word)))
    };
    let (mut open, mut found) = (Vec::new(), Vec::new());
    for (index, token) in tokens.iter().enumerate() {
        match &sql[token.range()] {
            "(" => open.push(index),
            ")" => {
                let Some(start) = open.pop() else { continue };
                // The caret can also be next to one of the parentheses.
                let around = base + tokens[start].start..=base + token.end;
                if around.contains(&offset) && is_query(start + 1) {
                    found.push(base + tokens[start + 1].start..base + tokens[index - 1].end);
                }
            }
            _ => {}
        }
    }
    found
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
