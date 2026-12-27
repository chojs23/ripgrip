//! SQL text analysis that needs no database connection.
//!
//! Everything here works on tokens, not on a parse tree. A console almost always
//! holds SQL that is half typed, so the analysis has to give a useful answer for
//! text a strict parser would reject.
//!
//! The consoles of Redis and MongoDB ask the same questions about their commands, so they are here too.

mod before;
mod comment;
mod context;
mod folds;
mod format;
mod functions;
mod inspect;
mod lexer;
mod lines;
mod live;
mod meaning;
pub mod mongo;
pub mod outline;
mod parameters;
pub mod partiql;
mod redis;
mod redis_commands;
pub mod redshift;
pub mod routine;
mod split;
pub mod tsql;
mod words;

pub use before::RowsBefore;
pub use comment::{title_before, toggle_block_comment, toggle_comment};
pub use context::{CompletionContext, Expected, Relation, completion_context, single_table};
pub use folds::{Fold, folds};
pub use format::{Letters, Lines, Style, format, same_place};
pub use functions::{Function, functions};
pub use inspect::{Warning, inspect};
pub use lexer::{Token, TokenKind, tokenize};
pub use lines::{
    Change as LineChange, delete_lines, duplicate, join_lines, move_lines, reverse_lines, sort_lines, toggle_case,
};
pub use live::{Around, LiveScript};
pub use meaning::{Meaning, meaning_at};
pub use parameters::{Bound, Hidden, Parameter, ParameterStyles, Place, parameters};
pub use redis::{BadArgument, Effect, RedisCommand, redis_arguments, redis_command, redis_quote};
pub use redis_commands::COMMANDS as REDIS_COMMANDS;
pub use split::{Splitter, Statement, queries_at, split, statement_at};
pub use words::{KEYWORDS, TYPES, is_keyword};

/// The languages that differ in quoting, comments and compound statements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dialect {
    Postgres,
    /// An older PostgreSQL with words of its own, see [`redshift`].
    Redshift,
    Mysql,
    Sqlite,
    /// One command per line, and no SQL.
    Redis,
    /// The SQL of DynamoDB, see [`partiql`].
    PartiQl,
    /// The SQL of SQL Server, see [`tsql`].
    TSql,
    /// The shell of MongoDB, see [`mongo`]. This is no SQL either.
    Mongo,
}

impl Dialect {
    /// Whether statements have clauses, keywords and names as in SQL.
    pub fn is_sql(self) -> bool {
        !matches!(self, Dialect::Redis | Dialect::Mongo)
    }

    pub fn is_postgres_like(self) -> bool {
        matches!(self, Dialect::Postgres | Dialect::Redshift)
    }
}

/// A change to a text: what `range` holds becomes `text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub range: std::ops::Range<usize>,
    pub text: String,
}

/// What a statement does, judged by its leading keyword.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatementKind {
    /// Reads rows and changes nothing, so it can run through a cursor.
    Query,
    /// Changes rows and reports how many.
    Write,
    /// DDL, session settings, transaction control and anything else.
    Other,
}

pub fn statement_kind(sql: &str, dialect: Dialect) -> StatementKind {
    if dialect == Dialect::Redis {
        return match redis_command(sql.split_ascii_whitespace()).map(|command| command.effect) {
            Some(Effect::Reads) => StatementKind::Query,
            Some(Effect::Writes) => StatementKind::Write,
            Some(Effect::Connection) | None => StatementKind::Other,
        };
    }
    if dialect == Dialect::Mongo {
        return mongo::kind(sql);
    }
    let mut words = tokenize(sql, dialect)
        .into_iter()
        .filter(|t| t.kind == TokenKind::Keyword)
        .map(|t| sql[t.range()].to_ascii_uppercase());
    match words.next().as_deref() {
        Some("SELECT" | "VALUES" | "TABLE") => StatementKind::Query,
        // A CTE can wrap a write: `WITH x AS (DELETE ... RETURNING *) SELECT ...`.
        Some("WITH") => {
            if words.any(|w| matches!(w.as_str(), "INSERT" | "UPDATE" | "DELETE" | "MERGE")) {
                StatementKind::Write
            } else {
                StatementKind::Query
            }
        }
        Some("INSERT" | "UPDATE" | "DELETE" | "MERGE" | "REPLACE") => StatementKind::Write,
        _ => StatementKind::Other,
    }
}

/// Removes the quotes from an identifier: `"a""b"` becomes `a"b`.
pub fn unquote(ident: &str) -> String {
    let mut chars = ident.chars();
    let (first, last) = (chars.next(), chars.next_back());
    match (first, last) {
        (Some(q @ ('"' | '`')), Some(end)) if q == end => chars.as_str().replace(&format!("{q}{q}"), &q.to_string()),
        // Only SQL Server has names with a bracket in them.
        (Some('['), Some(']')) => chars.as_str().replace("]]", "]"),
        _ => ident.to_owned(),
    }
}
