//! What is special about the SQL of SQL Server, which is called Transact-SQL.
//!
//! Its scripts are made of batches with `GO` between them. Many people write no semicolons, and a
//! variable only lives as long as its batch. So this looks for the end of a statement in more
//! ways than in other databases: running a `SELECT` must not also run the `DELETE` below it.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

use crate::{Dialect, Token, TokenKind, lexer, split::Cut, tokenize, unquote, words};

/// Sorted, upper case. Those that others do not have.
pub const KEYWORDS: &[&str] = &[
    "APPLY",
    "BREAK",
    "CATCH",
    "CHECKPOINT",
    "CLOSE",
    "CLUSTERED",
    "COLUMNSTORE",
    "CONTINUE",
    "CURSOR",
    "DBCC",
    "DEALLOCATE",
    "DENY",
    "EXEC",
    "GO",
    "GOTO",
    "HOLDLOCK",
    "IDENTITY",
    "IDENTITY_INSERT",
    "INCLUDE",
    "KILL",
    "MATCHED",
    "NOCHECK",
    "NOCOUNT",
    "NOLOCK",
    "NONCLUSTERED",
    "OPEN",
    "OPTION",
    "OUTPUT",
    "PERCENT",
    "PIVOT",
    "PRINT",
    "PROC",
    "RAISERROR",
    "READPAST",
    "RECONFIGURE",
    "ROWCOUNT",
    "SAVE",
    "SHUTDOWN",
    "THROW",
    "TIES",
    "TOP",
    "TRAN",
    "TRY",
    "TRY_CAST",
    "TRY_CONVERT",
    "UNPIVOT",
    "UPDLOCK",
    "WAITFOR",
    "XACT_ABORT",
];

/// Words of other databases. Here they are good names for columns.
const NAMES: &[&str] = &[
    "ABORT",
    "ANALYZE",
    "ATTACH",
    "AUTOINCREMENT",
    "AUTO_INCREMENT",
    "CALL",
    "COMMENT",
    "CONCURRENTLY",
    "CONFLICT",
    "DEFERRABLE",
    "DELIMITER",
    "DESCRIBE",
    "DETACH",
    "DO",
    "DUPLICATE",
    "ELSEIF",
    "EVENT",
    "EXPLAIN",
    "EXTENSION",
    "FALSE",
    "FILTER",
    "GENERATED",
    "ILIKE",
    "INTERVAL",
    "ISNULL",
    "LATERAL",
    "LIMIT",
    "LOCK",
    "LOOP",
    "MATERIALIZED",
    "NATURAL",
    "NOTHING",
    "NOTNULL",
    "PRAGMA",
    "RECURSIVE",
    "REFRESH",
    "REPEAT",
    "REPLACE",
    "RETURNING",
    "SEQUENCE",
    "SHOW",
    "TEMP",
    "TEMPORARY",
    "TRUE",
    "VACUUM",
];

pub(crate) fn is_keyword(word: &str) -> bool {
    let is_in = |list: &[&str]| list.iter().any(|other| other.eq_ignore_ascii_case(word));
    words::is_keyword(word) && !is_in(NAMES) || is_in(KEYWORDS)
}

/// Names that only work in brackets, besides the keywords.
const RESERVED: &[&str] = &[
    "AUTHORIZATION",
    "BACKUP",
    "BROWSE",
    "BULK",
    "COALESCE",
    "COMPUTE",
    "CONTAINS",
    "CONTAINSTABLE",
    "CONVERT",
    "CURRENT",
    "CURRENT_USER",
    "DISK",
    "DISTRIBUTED",
    "DOUBLE",
    "DUMP",
    "ERRLVL",
    "EXIT",
    "EXTERNAL",
    "FILE",
    "FILLFACTOR",
    "FREETEXT",
    "FREETEXTTABLE",
    "IDENTITYCOL",
    "LINENO",
    "LOAD",
    "MERGE",
    "NATIONAL",
    "NULLIF",
    "OF",
    "OFF",
    "OFFSETS",
    "OPENDATASOURCE",
    "OPENQUERY",
    "OPENROWSET",
    "OPENXML",
    "PLAN",
    "PRECISION",
    "PUBLIC",
    "READ",
    "READTEXT",
    "REPLICATION",
    "RESTORE",
    "RESTRICT",
    "REVERT",
    "ROWGUIDCOL",
    "RULE",
    "SCHEMA",
    "SECURITYAUDIT",
    "SESSION_USER",
    "SETUSER",
    "SOME",
    "STATISTICS",
    "SYSTEM_USER",
    "TABLESAMPLE",
    "TEXTSIZE",
    "TSEQUAL",
    "UPDATETEXT",
    "USER",
    "VARYING",
    "WITHIN",
    "WRITETEXT",
];

pub fn needs_brackets(name: &str) -> bool {
    is_keyword(name) || RESERVED.iter().any(|word| word.eq_ignore_ascii_case(name))
}

/// Whether this makes a view, a routine or a trigger. Nothing else may be in the batch of one.
pub fn is_module(sql: &str) -> bool {
    let tokens = tokenize(sql, Dialect::TSql).into_iter().filter(|token| !token.is_trivia());
    let words: Vec<String> = tokens.take(4).map(|token| sql[token.range()].to_ascii_uppercase()).collect();
    let mut words = words.iter().map(String::as_str).skip_while(|word| matches!(*word, "OR" | "ALTER" | "CREATE"));
    matches!(words.next(), Some("VIEW" | "PROC" | "PROCEDURE" | "FUNCTION" | "TRIGGER"))
}

/// Whether this makes an index.
pub fn is_index(sql: &str) -> bool {
    let tokens = tokenize(sql, Dialect::TSql).into_iter().filter(|token| !token.is_trivia());
    let words: Vec<String> = tokens.take(4).map(|token| sql[token.range()].to_ascii_uppercase()).collect();
    let mut words = words.iter().map(String::as_str);
    words.next() == Some("CREATE")
        && words.find(|word| !matches!(*word, "UNIQUE" | "CLUSTERED" | "NONCLUSTERED")) == Some("INDEX")
}

/// What a view, a routine or a trigger is called in its own text.
struct Head {
    /// `CREATE`, `ALTER` or `CREATE OR ALTER`
    verb: Range<usize>,
    name: Range<usize>,
    /// What the trigger is on.
    table: Option<Range<usize>>,
}

fn head(sql: &str) -> Option<Head> {
    let tokens: Vec<Token> = tokenize(sql, Dialect::TSql).into_iter().filter(|token| !token.is_trivia()).collect();
    let is =
        |index: usize, word: &str| tokens.get(index).is_some_and(|token| sql[token.range()].eq_ignore_ascii_case(word));
    // A name can have several parts, and ends where no dot follows.
    let name = |first: usize| {
        let mut last = first;
        while is(last + 1, ".") {
            last += 2;
        }
        Some((tokens.get(first)?.start..tokens.get(last)?.end, last + 1))
    };
    let kind = tokens.iter().position(|token| {
        let word = sql[token.range()].to_ascii_uppercase();
        matches!(word.as_str(), "VIEW" | "PROC" | "PROCEDURE" | "FUNCTION" | "TRIGGER")
    })?;
    let verb = tokens.first()?.start..tokens.get(kind.checked_sub(1)?)?.end;
    let (called, next) = name(kind + 1)?;
    let table = if is(kind, "TRIGGER") && is(next, "ON") { Some(name(next + 1)?.0) } else { None };
    Some(Head { verb, name: called, table })
}

/// The same view, routine or trigger with another name. `table` is for triggers.
pub fn with_name(sql: &str, name: &str, table: Option<&str>) -> String {
    let Some(head) = head(sql) else { return sql.to_owned() };
    let mut sql = sql.to_owned();
    if let Some((place, table)) = head.table.zip(table) {
        sql.replace_range(place, table);
    }
    sql.replace_range(head.name, name);
    sql
}

/// Changes what is there already, so that its rights stay.
pub fn as_alter(sql: &str) -> String {
    let Some(head) = head(sql) else { return sql.to_owned() };
    let mut sql = sql.to_owned();
    sql.replace_range(head.verb, "ALTER");
    sql
}

/// Where the query itself starts, behind its `WITH`.
fn main_query(sql: &str) -> usize {
    let mut depth = 0;
    for token in tokenize(sql, Dialect::TSql) {
        match &sql[token.range()] {
            "(" => depth += 1,
            ")" => depth -= 1,
            word if depth == 0 && word.eq_ignore_ascii_case("SELECT") => return token.start,
            _ => {}
        }
    }
    0
}

/// `head` is an `INSERT` without its rows. Here it stands between the `WITH` of a query and the rest.
pub fn insert_rows_of(head: &str, query: &str) -> String {
    let (with, main) = query.split_at(main_query(query));
    format!("{with}{head} {main}")
}

/// Counts the rows of a query. `count` is what does it, such as `count_big(*)`.
pub fn count_of(query: &str, count: &str) -> String {
    let (with, main) = query.split_at(main_query(query));
    format!("{with}SELECT {count} FROM (\n{main}\n{}) AS ripgrip_rows", limit_of_inner(main))
}

/// Reads only some columns of a query. `all` are new names for each of its columns.
pub fn select_from(query: &str, all: &[String], used: &[&str]) -> String {
    let (with, main) = query.split_at(main_query(query));
    let (used, all, limit) = (used.join(", "), all.join(", "), limit_of_inner(main));
    // The query can end with a comment.
    format!("{with}SELECT {used} FROM (\n{main}\n{limit}) AS copied ({all})")
}

/// What has to follow a query inside of another one. It may only have an order together with a limit.
fn limit_of_inner(main: &str) -> &'static str {
    let (mut depth, mut has_order, mut has_limit) = (0, false, false);
    for token in tokenize(main, Dialect::TSql) {
        match main[token.range()].to_ascii_uppercase().as_str() {
            "(" => depth += 1,
            ")" => depth -= 1,
            "ORDER" if depth == 0 => has_order = true,
            "TOP" | "OFFSET" if depth == 0 => has_limit = true,
            _ => {}
        }
    }
    if has_order && !has_limit { " OFFSET 0 ROWS" } else { "" }
}

/// All keywords of this language.
pub fn keywords() -> impl Iterator<Item = &'static str> {
    words::KEYWORDS.iter().filter(|word| !NAMES.contains(word)).chain(KEYWORDS).copied()
}

/// These start a statement if they are the first word of a line.
const STARTS: &[&str] = &[
    "ALTER",
    "BACKUP",
    "BEGIN",
    "BREAK",
    "BULK",
    "CHECKPOINT",
    "CLOSE",
    "COMMIT",
    "CONTINUE",
    "CREATE",
    "DBCC",
    "DEALLOCATE",
    "DECLARE",
    "DELETE",
    "DENY",
    "DROP",
    "EXEC",
    "EXECUTE",
    "GOTO",
    "GRANT",
    "IF",
    "INSERT",
    "KILL",
    "MERGE",
    "OPEN",
    "PRINT",
    "RAISERROR",
    "RECONFIGURE",
    "RESTORE",
    "RETURN",
    "REVOKE",
    "ROLLBACK",
    "SAVE",
    "SELECT",
    "SET",
    "SHUTDOWN",
    "THROW",
    "TRUNCATE",
    "UPDATE",
    "USE",
    "WAITFOR",
    "WHILE",
];

/// After these, a statement goes on in any case.
pub(crate) const GOES_ON: &[&str] = &[
    "ALL",
    "AND",
    "AFTER",
    "AS",
    "BEGIN",
    "BY",
    "CATCH",
    "DELETE",
    "DENY",
    "ELSE",
    "EXCEPT",
    "EXEC",
    "EXECUTE",
    "FOR",
    "GRANT",
    "INSERT",
    "INTERSECT",
    "INTO",
    "NOT",
    "OF",
    "ON",
    "OR",
    "REVOKE",
    "THEN",
    "TRY",
    "UNION",
    "UPDATE",
];

/// What stands between two ends.
#[derive(Clone)]
pub(crate) struct Piece {
    range: Option<Range<usize>>,
    end: usize,
    /// There was no end.
    is_open: bool,
    ends_batch: bool,
    /// The variables that it makes, and all in it, in small letters.
    declared: Vec<String>,
    used: Vec<String>,
}

/// One statement, or several if the first one makes variables for the others.
///
/// Each `DECLARE` looks at all that follows in its batch. `pieces` keeps what was read for that, by the places where
/// it starts.
pub(crate) fn cut(text: &str, start: usize, pieces: &mut HashMap<usize, Piece>) -> Cut {
    let mut piece = pieces.remove(&start).unwrap_or_else(|| read(text, start));
    let declares = !piece.declared.is_empty();
    if declares {
        let mut names: HashSet<String> = piece.declared.iter().cloned().collect();
        let (mut ends_batch, mut place, mut is_open) = (piece.ends_batch, piece.end, piece.is_open);
        while !ends_batch && place < text.len() {
            let next = pieces.entry(place).or_insert_with(|| read(text, place));
            (ends_batch, place, is_open) = (next.ends_batch, next.end, next.is_open);
            if next.used.iter().any(|used| names.contains(used)) {
                names.extend(next.declared.iter().cloned());
                let first = piece.range.map_or(start, |range| range.start);
                piece = Piece { range: next.range.clone().map(|range| first..range.end), ..next.clone() };
            }
        }
        // A use of them can still come.
        piece.is_open |= is_open;
    }
    Cut { statement: piece.range, end: piece.end, is_open: piece.is_open, ends_batch: piece.ends_batch, declares }
}

/// What a statement still waits for, so that a word at the start of a line can belong to it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Awaits {
    Nothing,
    /// Where the rows of an `INSERT` come from.
    Rows,
    /// What is done with the queries of `WITH`.
    Main,
    /// The `SET` of an `UPDATE`.
    Set,
    /// What an `IF` or a `WHILE` runs.
    Body,
    /// What an `ALTER` does. It comes right behind the name of the object.
    Action {
        is_named: bool,
    },
}

impl Awaits {
    fn after(word: &str) -> Self {
        match word {
            "INSERT" => Awaits::Rows,
            "WITH" => Awaits::Main,
            "UPDATE" => Awaits::Set,
            "IF" | "WHILE" => Awaits::Body,
            "ALTER" => Awaits::Action { is_named: false },
            _ => Awaits::Nothing,
        }
    }

    fn is_it(self, word: &str) -> bool {
        match self {
            Awaits::Nothing => false,
            Awaits::Rows => matches!(word, "SELECT" | "EXEC" | "EXECUTE"),
            Awaits::Main => matches!(word, "SELECT" | "INSERT" | "UPDATE" | "DELETE" | "MERGE"),
            Awaits::Set => word == "SET",
            Awaits::Body => true,
            Awaits::Action { .. } => matches!(word, "ALTER" | "DROP" | "SET"),
        }
    }

    /// What is left to wait for after the next word of an `ALTER`.
    fn after_part(self, word: &str, before: &str) -> Self {
        /// Those that stand before the name.
        const KINDS: &[&str] = &[
            "ALTER",
            "APPLICATION",
            "ASSEMBLY",
            "AUDIT",
            "CATALOG",
            "COLLECTION",
            "CONFIGURATION",
            "CREDENTIAL",
            "DATABASE",
            "ENDPOINT",
            "FULLTEXT",
            "FUNCTION",
            "GROUP",
            "INDEX",
            "LOGIN",
            "ON",
            "PARTITION",
            "POLICY",
            "QUEUE",
            "RESOURCE",
            "ROLE",
            "SCHEMA",
            "SCHEME",
            "SCOPED",
            "SECURITY",
            "SEQUENCE",
            "SERVER",
            "SERVICE",
            "SPECIFICATION",
            "STOPLIST",
            "TABLE",
            "USER",
            "WORKLOAD",
            "XML",
        ];
        match self {
            Awaits::Action { .. } if KINDS.contains(&word) => Awaits::Action { is_named: false },
            Awaits::Action { is_named: false } => Awaits::Action { is_named: true },
            Awaits::Action { is_named: true } if word != "." && before != "." => Awaits::Nothing,
            other => other,
        }
    }
}

/// How far a new procedure, function, trigger or view goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Routine {
    No,
    /// `CREATE` or `ALTER`, and what comes next decides.
    Maybe,
    /// All of the batch belongs to it, unless `BEGIN` and `END` are around it.
    WholeBatch,
    /// These end like other statements.
    Usual,
}

/// What an `END` closes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Block {
    Case,
    Begin,
    /// All that a routine does.
    Body,
}

fn read(text: &str, start: usize) -> Piece {
    let (declared, used) = (Vec::new(), Vec::new());
    let mut piece = Piece { range: None, end: text.len(), is_open: true, ends_batch: false, declared, used };
    let (mut parentheses, mut blocks) = (0_usize, Vec::new());
    let (mut awaits, mut routine) = (Awaits::Nothing, Routine::No);
    let (mut before, mut starts_line) = (String::new(), true);
    let (mut has_body_ended, mut declares, mut has_condition) = (false, false, false);
    let mut place = start;
    while place < text.len() {
        let token = lexer::token(text, place, Dialect::TSql);
        place = token.end;
        if token.is_trivia() {
            starts_line |= text[token.range()].contains('\n');
            continue;
        }
        let word = text[token.range()].to_ascii_uppercase();
        let is_word = matches!(token.kind, TokenKind::Keyword | TokenKind::Ident);
        let is_first = std::mem::replace(&mut starts_line, false);
        if is_first && let Some((end, is_open)) = batch_end(text, &token, &word) {
            let line = token.start..token.start + text[token.start..end].trim_end().len();
            if !is_repeat(&text[line.clone()]) {
                return Piece { end, is_open, ends_batch: true, ..piece };
            }
            // Only the client could repeat the batch. As a statement of its own, this can be refused.
            return match piece.range {
                Some(_) => Piece { end: token.start, is_open: false, ..piece },
                None => Piece { range: Some(line), end, is_open, ends_batch: true, ..piece },
            };
        }

        let is_top = parentheses == 0 && blocks.is_empty();
        if word == ";" && is_top && (has_body_ended || routine != Routine::WholeBatch) {
            // `IF … SELECT 1; ELSE SELECT 2`
            let next = next_word(text, place);
            if next.eq_ignore_ascii_case("ELSE") {
                continue;
            }
            return Piece { end: token.end, is_open: next.is_empty() && has_condition, ..piece };
        }
        let is_with = is_first && word == "WITH" && routine == Routine::No && begins_query(text, place);
        let is_start = is_word && is_top && (is_with || STARTS.contains(&word.as_str()));
        // `SET NOCOUNT ON` ends with it. Where it does not end, none of the words of `STARTS` can follow.
        let goes_on = before != "ON" && GOES_ON.contains(&before.as_str())
            || before.ends_with([',', '(', '=', '<', '>', '+', '-', '*', '/', '%', '.'])
            || awaits.is_it(&word)
            || routine == Routine::WholeBatch;
        if piece.range.is_some() && (has_body_ended || is_first && is_start && !goes_on) {
            return Piece { end: token.start, is_open: false, ..piece };
        }

        piece.range.get_or_insert(token.range()).end = token.end;
        if is_start && awaits.is_it(&word) || before.is_empty() || matches!(&*before, "ELSE" | "BEGIN") {
            awaits = match awaits {
                Awaits::Action { .. } if !before.is_empty() => Awaits::Nothing,
                _ => Awaits::after(&word),
            };
        } else if is_top {
            awaits = awaits.after_part(&word, &before);
        }
        match word.as_str() {
            "(" => parentheses += 1,
            ")" => parentheses = parentheses.saturating_sub(1),
            "CREATE" | "ALTER" if before.is_empty() => routine = Routine::Maybe,
            "PROC" | "PROCEDURE" | "TRIGGER" if routine == Routine::Maybe => routine = Routine::WholeBatch,
            "FUNCTION" | "VIEW" if routine == Routine::Maybe => routine = Routine::Usual,
            // `CREATE OR ALTER`
            "OR" | "ALTER" if routine == Routine::Maybe => {}
            _ if routine == Routine::Maybe => routine = Routine::No,
            // These begin something else, or have a second part after their `END`.
            "TRAN" | "TRANSACTION" | "DISTRIBUTED" | "DIALOG" | "CONVERSATION" if before == "BEGIN" => {
                blocks.pop();
            }
            "TRY" | "CATCH" if before == "BEGIN" => {
                blocks.pop();
                blocks.push(Block::Begin);
            }
            "CASE" if is_word => blocks.push(Block::Case),
            "BEGIN" if is_word => {
                let is_body = is_top && (routine == Routine::Usual || routine != Routine::No && before == "AS");
                blocks.push(if is_body { Block::Body } else { Block::Begin });
            }
            "END" if is_word => {
                let closed = blocks.pop();
                has_body_ended = closed == Some(Block::Body);
                if closed == Some(Block::Begin) && blocks.is_empty() {
                    awaits = Awaits::Nothing;
                }
            }
            // Now it has what it needs.
            "VALUES" if awaits == Awaits::Rows && is_top => awaits = Awaits::Nothing,
            "DECLARE" => declares = true,
            "IF" => has_condition = true,
            // The parameters of a routine are its own business.
            _ if token.kind == TokenKind::Param && is_variable(&word) && routine == Routine::No => {
                let name = text[token.range()].to_lowercase();
                if declares && (before == "DECLARE" || before == "," && parentheses == 0) {
                    piece.declared.push(name.clone());
                }
                piece.used.push(name);
            }
            _ => {}
        }
        if is_start && word != "DECLARE" {
            declares = false;
        }
        before = word;
    }
    piece
}

/// And not one of the server, such as `@@ROWCOUNT`.
fn is_variable(word: &str) -> bool {
    word.starts_with('@') && !word.starts_with("@@")
}

fn next_word(text: &str, mut place: usize) -> &str {
    while place < text.len() {
        let token = lexer::token(text, place, Dialect::TSql);
        if !token.is_trivia() {
            return &text[token.range()];
        }
        place = token.end;
    }
    ""
}

/// Whether the `WITH` before this names a query, as in `WITH a (b) AS (`. It has other uses inside of
/// statements, such as `WITH (NOLOCK)`.
fn begins_query(text: &str, place: usize) -> bool {
    let (mut place, mut depth, mut tokens) = (place, 0, Vec::new());
    while place < text.len() && tokens.len() < 3 {
        let token = lexer::token(text, place, Dialect::TSql);
        place = token.end;
        match &text[token.range()] {
            _ if token.is_trivia() => {}
            // The names of its columns.
            "(" if tokens.len() == 1 => depth = 1,
            ")" if depth == 1 => depth = 0,
            _ if depth == 1 => {}
            word => tokens.push(word),
        }
    }
    matches!(tokens[..], [_, by, "("] if by.eq_ignore_ascii_case("AS"))
}

/// Where a batch ends if this is the `GO` after it. It has a line of its own, with a number at
/// most, which says how often to run the batch.
fn batch_end(text: &str, token: &Token, word: &str) -> Option<(usize, bool)> {
    if word != "GO" {
        return None;
    }
    let rest = &text[token.end..];
    let line = rest.find('\n');
    let after = rest[..line.unwrap_or(rest.len())].trim().trim_end_matches(';');
    let is_alone = after.is_empty() || after.starts_with("--") || after.bytes().all(|byte| byte.is_ascii_digit());
    is_alone.then(|| (token.end + line.map_or(rest.len(), |line| line + 1), line.is_none()))
}

/// Whether this is a `GO` that asks to run the batch before it several times, as `GO 5` does.
pub fn is_repeat(sql: &str) -> bool {
    let count = sql.split_at_checked(2).filter(|(go, _)| go.eq_ignore_ascii_case("GO")).map(|(_, rest)| rest.trim());
    count.is_some_and(|count| {
        let count = count.trim_end_matches(';');
        !matches!(count, "" | "1") && count.bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// The word that would change something on the server, if there is one. The server itself has no
/// sessions that can only read.
pub fn change(sql: &str) -> Option<Range<usize>> {
    const CHANGES: &[&str] = &[
        "ALTER",
        "BACKUP",
        "BULK",
        "CHECKPOINT",
        "CREATE",
        "DBCC",
        "DELETE",
        "DENY",
        "DROP",
        "GRANT",
        "INSERT",
        "KILL",
        "MERGE",
        "OPENDATASOURCE",
        "OPENQUERY",
        "OPENROWSET",
        "RECONFIGURE",
        "RESTORE",
        "REVOKE",
        "SHUTDOWN",
        "TRUNCATE",
        "UPDATE",
        "UPDATETEXT",
        "WRITETEXT",
    ];
    // What else can be the first word of a statement.
    const STARTS: &[&str] = &[
        "BEGIN",
        "BREAK",
        "CLOSE",
        "COMMIT",
        "CONTINUE",
        "DEALLOCATE",
        "DECLARE",
        "ELSE",
        "END",
        "FETCH",
        "GO",
        "GOTO",
        "IF",
        "OPEN",
        "PRINT",
        "RAISERROR",
        "RETURN",
        "ROLLBACK",
        "SAVE",
        "SELECT",
        "SET",
        "THROW",
        "USE",
        "WAITFOR",
        "WHILE",
        "WITH",
    ];
    // Of all procedures, these are known to only read.
    const READING: &[&str] = &[
        "sp_columns",
        "sp_databases",
        "sp_depends",
        "sp_describe_first_result_set",
        "sp_fkeys",
        "sp_help",
        "sp_helpconstraint",
        "sp_helpdb",
        "sp_helpfile",
        "sp_helpindex",
        "sp_helprole",
        "sp_helprolemember",
        "sp_helptext",
        "sp_helptrigger",
        "sp_helpuser",
        "sp_lock",
        "sp_pkeys",
        "sp_server_info",
        "sp_spaceused",
        "sp_statistics",
        "sp_stored_procedures",
        "sp_tables",
        "sp_who",
        "sp_who2",
    ];
    let tokens: Vec<Token> = tokenize(sql, Dialect::TSql).into_iter().filter(|token| !token.is_trivia()).collect();
    let word = |index: usize| tokens.get(index).map(|token| &sql[token.range()]).unwrap_or_default();
    // Some keywords are good names for a procedure, such as `apply`.
    let is_name = |index: usize| match tokens[index].kind {
        TokenKind::Ident | TokenKind::QuotedIdent => true,
        TokenKind::Keyword => !STARTS.iter().any(|start| start.eq_ignore_ascii_case(word(index))),
        _ => false,
    };
    // Behind the first word, a name in quotes is one of a table or a column.
    let is_word = |index: usize| matches!(tokens[index].kind, TokenKind::Keyword | TokenKind::Ident) || index == 0;
    for index in (0..tokens.len()).filter(|index| is_word(*index)) {
        // `t.enable` is a column.
        if index > 0 && word(index - 1) == "." {
            continue;
        }
        let is = |list: &[&str]| list.iter().any(|other| other.eq_ignore_ascii_case(word(index)));
        // A batch can start with the name of a procedure alone.
        let is_call = is(&["EXEC", "EXECUTE"]);
        let name = match index {
            _ if is_call => Some(index + 1),
            0 if is_name(0) && word(1) != ":" => Some(0),
            _ => None,
        };
        let is_change = match name {
            Some(mut name) => {
                while word(name + 1) == "." {
                    name += 2;
                }
                let name = unquote(word(name));
                !READING.iter().any(|reading| reading.eq_ignore_ascii_case(&name))
            }
            // `SELECT … INTO` makes a table, but `FETCH … INTO` fills variables.
            None if is(&["ENABLE", "DISABLE"]) => word(index + 1).eq_ignore_ascii_case("TRIGGER"),
            None => is(CHANGES) || is(&["INTO"]) && !word(index + 1).starts_with('@'),
        };
        if is_change {
            return Some(tokens[index].range());
        }
    }
    None
}
