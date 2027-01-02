//! SQL text analysis that needs no database connection.
//!
//! Everything here works on tokens, not on a parse tree. A console almost always
//! holds SQL that is half typed, so the analysis has to give a useful answer for
//! text a strict parser would reject.
//!
//! The consoles of Redis and MongoDB ask the same questions about their commands, so they are here too.

mod before;
mod brackets;
pub mod clickhouse;
mod comment;
mod context;
mod definition;
pub mod duckdb;
mod expression;
mod folds;
mod format;
mod fragment;
mod functions;
mod inspect;
mod lexer;
mod lines;
mod live;
mod meaning;
pub mod mongo;
mod named;
pub mod oracle;
pub mod outline;
mod parameters;
pub mod partiql;
mod pattern;
mod redis;
mod redis_commands;
pub mod redshift;
pub mod routine;
mod runnable;
mod split;
pub mod tsql;
pub mod vim;
mod words;

pub use before::RowsBefore;
pub use brackets::brackets_at;
pub use comment::{title_before, toggle_block_comment, toggle_comment};
pub use context::{CompletionContext, Expected, Relation, completion_context, end_of_quotes, single_table};
pub use definition::{Definition, definition, trigger_order};
pub use expression::expression_problem;
pub use folds::{Fold, folds};
pub use format::{Letters, Lines, Style, format, same_place};
pub use fragment::{Fragment, fragment_at};
pub use functions::{Function, functions};
pub use inspect::{Warning, inspect};
pub use lexer::{Token, TokenKind, tokenize};
pub use lines::{
    Change as LineChange, change_parts, delete_lines, duplicate, join_lines, move_lines, reverse_lines, sort_lines,
    toggle_case,
};
pub use live::{Around, LiveScript};
pub use meaning::{Meaning, meaning_at};
pub use parameters::{Bound, Hidden, Parameter, ParameterStyles, Place, parameters};
pub use pattern::{Fit, Pattern};
pub use redis::{BadArgument, Effect, RedisCommand, redis_arguments, redis_command, redis_quote};
pub use redis_commands::COMMANDS as REDIS_COMMANDS;
pub use runnable::{is_runnable, unknown_start};
pub use split::{Splitter, Statement, queries_at, split, split_part, statement_at};
pub use words::{KEYWORDS, TYPES, is_keyword, needs_quotes};

/// The languages that differ in quoting, comments and compound statements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dialect {
    Postgres,
    /// An older PostgreSQL with words of its own, see [`redshift`].
    Redshift,
    Mysql,
    Sqlite,
    /// Close to PostgreSQL, with lists, records and shorter ways to write a query.
    DuckDb,
    /// The SQL of ClickHouse, see [`clickhouse`].
    ClickHouse,
    /// The SQL and PL/SQL of Oracle, see [`oracle`].
    Oracle,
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

    /// Words between `UPDATE` or `DELETE` and the table. An engine that does not know them can have
    /// tables with these names.
    pub(crate) fn before_tables(self) -> &'static [&'static str] {
        match self {
            Dialect::Postgres | Dialect::Redshift => &["ONLY"],
            Dialect::Mysql => &["LOW_PRIORITY", "IGNORE"],
            _ => &[],
        }
    }
}

/// A change to a text: what `range` holds becomes `text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub range: std::ops::Range<usize>,
    pub text: String,
}

impl Edit {
    /// The smallest change that makes one text out of the other. `None` if they are the same.
    pub fn between(old: &str, new: &str) -> Option<Self> {
        let same = |pairs: &mut dyn Iterator<Item = (&u8, &u8)>| pairs.take_while(|(old, new)| old == new).count();
        let mut start = same(&mut old.as_bytes().iter().zip(new.as_bytes()));
        if start == old.len() && start == new.len() {
            return None;
        }
        // Two letters can start with the same bytes, or end with them.
        while !old.is_char_boundary(start) {
            start -= 1;
        }
        let (old_rest, new_rest) = (&old[start..], &new[start..]);
        let mut end = same(&mut old_rest.as_bytes().iter().rev().zip(new_rest.as_bytes().iter().rev()));
        while !old_rest.is_char_boundary(old_rest.len() - end) {
            end -= 1;
        }
        let text = new_rest[..new_rest.len() - end].to_owned();
        Some(Self { range: start..old.len() - end, text })
    }

    /// Where a place is after the change. Inside of what was replaced there is only its end.
    pub fn moved(&self, at: usize) -> usize {
        match at {
            at if at <= self.range.start => at,
            at if at >= self.range.end => at - self.range.end + self.range.start + self.text.len(),
            _ => self.range.start + self.text.len(),
        }
    }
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
    let tokens: Vec<Token> = tokenize(sql, dialect).into_iter().filter(|token| !token.is_trivia()).collect();
    // Some commands start with a word that can be a name elsewhere, as in `REINDEX TABLE orders`.
    if tokens.first().is_some_and(|first| first.kind == TokenKind::Ident) && dialect != Dialect::TSql {
        return StatementKind::Other;
    }
    let mut words = tokens.iter().filter(|t| t.kind == TokenKind::Keyword).map(|t| sql[t.range()].to_ascii_uppercase());
    match words.next().as_deref() {
        Some("SELECT" | "VALUES" | "TABLE") => StatementKind::Query,
        // `FROM orders` is a whole query there, and these can stand in parentheses like one.
        Some("FROM" | "PIVOT" | "UNPIVOT" | "SUMMARIZE" | "DESCRIBE") if dialect == Dialect::DuckDb => {
            StatementKind::Query
        }
        Some("FROM" | "DESCRIBE" | "DESC" | "SHOW") if dialect == Dialect::ClickHouse => StatementKind::Query,
        // A CTE can wrap a write: `WITH x AS (DELETE ... RETURNING *) SELECT ...`.
        Some("WITH") => {
            let writes = words.any(|w| matches!(w.as_str(), "INSERT" | "UPDATE" | "DELETE" | "MERGE"));
            if writes || dialect == Dialect::DuckDb && duckdb::has_named_copy(sql) {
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

/// The name that a server finds behind this. PostgreSQL reads one without quotes in small letters, and Oracle in
/// capitals.
pub fn name_of(ident: &str, dialect: Dialect) -> String {
    let is_folded = !ident.starts_with('"');
    match dialect {
        _ if dialect.is_postgres_like() && is_folded => ident.to_ascii_lowercase(),
        Dialect::Oracle if is_folded => ident.to_uppercase(),
        _ => unquote(ident),
    }
}
