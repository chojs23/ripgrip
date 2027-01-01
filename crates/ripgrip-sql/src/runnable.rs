//! Tells whether somebody who is typing has come as far as a statement that can run.

use std::ops::Range;

use crate::{Dialect, TokenKind, context::is_name, context::significant, mongo, redis_command};

/// The words that a statement can start with, besides the keywords.
const STARTS: &[&str] = &[
    "BACKUP",
    "BINLOG",
    "BULK",
    "CACHE",
    "CANCEL",
    "CHANGE",
    "CHECKPOINT",
    "CHECKSUM",
    "CLONE",
    "CLOSE",
    "CLUSTER",
    "CONFIGURE",
    "COPY",
    "DBCC",
    "DEALLOCATE",
    "DENY",
    "DISCARD",
    "EXCHANGE",
    "EXEC",
    "EXISTS",
    "EXPORT",
    "FLUSH",
    "GET",
    "HANDLER",
    "HELP",
    "IMPORT",
    "INSPECT",
    "INSTALL",
    "KILL",
    "LISTEN",
    "LOAD",
    "MOVE",
    "NOTIFY",
    "OPEN",
    "OPTIMIZE",
    "PAUSE",
    "PREPARE",
    "PRINT",
    "PURGE",
    "RAISERROR",
    "REASSIGN",
    "REINDEX",
    "RELEASE",
    "RELOCATE",
    "REPAIR",
    "RESET",
    "RESIGNAL",
    "RESTART",
    "RESTORE",
    "RESUME",
    "SCRUB",
    "SECURITY",
    "SHUTDOWN",
    "SIGNAL",
    "SPLIT",
    "START",
    "STOP",
    "SYSTEM",
    "THROW",
    "UNDROP",
    "UNINSTALL",
    "UNLISTEN",
    "UNLOAD",
    "UNLOCK",
    "UNSPLIT",
    "UPSERT",
    "WAITFOR",
    "XA",
];

/// Those that can be a whole statement.
const SINGLE: &[&str] = &[
    "ABORT",
    "ANALYZE",
    "BEGIN",
    "CHECKPOINT",
    "CLUSTER",
    "COMMIT",
    "END",
    "REINDEX",
    "RESIGNAL",
    "RESTART",
    "ROLLBACK",
    "SHUTDOWN",
    "THROW",
    "VACUUM",
];

/// Whether this can be a whole statement, and not only its first word. What comes later is not looked at, as the
/// answer would change with every other word that is typed.
pub fn is_runnable(statement: &str, dialect: Dialect) -> bool {
    let statement = statement.trim_end_matches(|letter: char| letter == ';' || letter.is_whitespace());
    let mut words = statement.split_whitespace();
    match dialect {
        Dialect::Redis => {
            let words: Vec<&str> = words.collect();
            // A module of the server can have commands that are not known here.
            let Some(command) = redis_command(words.iter().copied()) else { return words.len() > 1 };
            let needs_more = !command.arguments.is_empty() && !command.arguments.starts_with('[');
            !needs_more || words.len() > command.name.split(' ').count()
        }
        Dialect::Mongo => match words.next() {
            Some("show") => words.next().is_some_and(|word| {
                // The last two are other names of the first ones.
                mongo::SHOWN.contains(&word) || matches!(word, "databases" | "tables")
            }),
            Some("use") => words.next().is_some(),
            _ => !mongo::calls(statement).is_empty(),
        },
        _ => {
            let tokens = significant(statement, dialect);
            let Some((first, rest)) = tokens.split_first() else { return false };
            let word = &statement[first.range()];
            let is = |words: &[&str]| words.iter().any(|known| known.eq_ignore_ascii_case(word));
            // SQL Server runs a procedure by its name alone.
            let is_procedure = dialect == Dialect::TSql
                && (word.to_ascii_lowercase().starts_with("sp_")
                    || rest.first().is_some_and(|next| &statement[next.range()] == "."));
            let starts = first.kind == TokenKind::Keyword || word == "(" || is(STARTS);
            is_procedure || is(SINGLE) || starts && !rest.is_empty()
        }
    }
}

/// The first word of a statement, if none can start with it. `None` where a server has commands of its own, such as
/// those of a module of Redis, or the procedures that SQL Server runs by their name.
pub fn unknown_start(statement: &str, dialect: Dialect) -> Option<Range<usize>> {
    if matches!(dialect, Dialect::Redis | Dialect::TSql) {
        return None;
    }
    let first = significant(statement, dialect).into_iter().next().filter(is_name)?;
    let word = &statement[first.range()];
    let is_known = match dialect {
        Dialect::Mongo => matches!(word, "db" | "rs" | "show" | "use"),
        _ => STARTS.iter().any(|known| known.eq_ignore_ascii_case(word)),
    };
    (!is_known).then(|| first.range())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_word_alone_is_no_statement() {
        let runnable = |dialect, texts: &[&'static str]| -> Vec<&'static str> {
            texts.iter().copied().filter(|text| is_runnable(text, dialect)).collect()
        };
        assert_eq!(
            runnable(
                Dialect::Postgres,
                &["sel", "select", "select -- all", "selec *", "select *", "commit;", "listen a"]
            ),
            ["select *", "commit;", "listen a"]
        );
        assert_eq!(
            runnable(Dialect::TSql, &["ex", "exec", "exec dbo.fill", "sp_who2", "dbo.fill 3"]),
            ["exec dbo.fill", "sp_who2", "dbo.fill 3"]
        );
        assert_eq!(
            runnable(Dialect::Mongo, &["sho", "show", "show c", "show dbs", "use", "use shop", "db.a", "db.a.find()"]),
            ["show dbs", "use shop", "db.a.find()"]
        );
        assert_eq!(
            runnable(Dialect::Redis, &["ge", "get", "get a", "config", "config get", "config get *", "ping", "info"]),
            ["get a", "config get *", "ping", "info"]
        );
    }
}
