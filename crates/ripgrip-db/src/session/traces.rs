//! What statements leave behind in their session, and a new session would not have.

use ripgrip_sql::{StatementKind, TokenKind, statement_kind, tokenize};

use super::{controls_transaction, oracle};
use crate::Engine;

/// Statements that start with one of these leave the session as it is, besides those that read or
/// change rows. The others are not known, or can do anything, such as `CALL`.
const HARMLESS: &[&str] = &[
    "ABORT",
    "ALTER",
    "ANALYZE",
    "BEGIN",
    "COMMENT",
    "COMMIT",
    "CREATE",
    "DESC",
    "DESCRIBE",
    "DROP",
    "END",
    "EXPLAIN",
    "GRANT",
    "RELEASE",
    "REVOKE",
    "ROLLBACK",
    "SAVEPOINT",
    "SHOW",
    "START",
    "TRUNCATE",
    "VACUUM",
];

/// More of them in ClickHouse, which has no procedures.
const HARMLESS_IN_CLICKHOUSE: &[&str] =
    &["ATTACH", "CHECK", "DETACH", "EXCHANGE", "EXISTS", "KILL", "OPTIMIZE", "RENAME", "SYSTEM"];

/// Whether the session may be a different one after this statement: with a temporary table, another
/// database, a setting or a lock.
///
/// In doubt it is, as the next statement could otherwise run in the wrong database.
pub fn leaves_traces(sql: &str, engine: Engine) -> bool {
    let dialect = engine.dialect();
    let kind = statement_kind(sql, dialect);
    if !engine.is_relational() {
        // Such as `SELECT 3` of Redis, and `use shop` of MongoDB.
        return kind == StatementKind::Other;
    }
    let tokens = tokenize(sql, dialect).into_iter().filter(|token| !token.is_trivia());
    let words: Vec<_> = tokens.map(|token| (token.kind, sql[token.range()].to_ascii_uppercase())).collect();
    let is_trace = |(kind, word): &(TokenKind, String)| match kind {
        TokenKind::Keyword | TokenKind::Ident => {
            matches!(&**word, "TEMP" | "TEMPORARY" | "SET_CONFIG" | "GET_LOCK") || word.contains("ADVISORY_")
        }
        // Variables of MySQL last as long as the session. Those of SQL Server do not.
        TokenKind::Param => engine == Engine::Mysql && word.starts_with('@'),
        _ => false,
    };
    // Temporary tables of SQL Server, such as `#found`.
    let has_hash = engine == Engine::SqlServer && sql.contains('#');
    let first = words.first().map(|(_, word)| &**word).unwrap_or_default();
    let is_harmless = match kind {
        StatementKind::Other if engine == Engine::Oracle && (first == "BEGIN" || oracle::is_about_session(sql)) => {
            false
        }
        StatementKind::Query | StatementKind::Write => true,
        // There it can also be the start of a block with anything in it.
        StatementKind::Other if engine == Engine::SqlServer && first == "BEGIN" => controls_transaction(sql),
        StatementKind::Other => {
            HARMLESS.contains(&first) || engine == Engine::ClickHouse && HARMLESS_IN_CLICKHOUSE.contains(&first)
        }
    };
    !is_harmless || has_hash || words.iter().any(is_trace)
}

/// Whether names without a schema may mean others after this statement.
pub fn may_change_schema(sql: &str, engine: Engine) -> bool {
    if !engine.enters_schemas() {
        return false;
    }
    let tokens = tokenize(sql, engine.dialect()).into_iter().filter(|token| !token.is_trivia());
    let words: Vec<_> = tokens.take(2).map(|token| sql[token.range()].to_ascii_uppercase()).collect();
    // The end of a transaction can take back a change, and nothing stays in a schema that is dropped.
    let ends = match words.first().map(String::as_str) {
        Some("COMMIT" | "END" | "ROLLBACK" | "ABORT") => true,
        Some("DROP") => words.get(1).is_some_and(|word| matches!(&**word, "SCHEMA" | "DATABASE")),
        _ => false,
    };
    leaves_traces(sql, engine) || ends && engine.is_relational()
}
