//! What the SQL of Oracle has besides the common words, and where its statements end.
//!
//! PL/SQL has semicolons inside. SQL*Plus knows its end from a line with a `/`, which not everybody writes, so the
//! blocks are counted as well.

use crate::{
    Dialect, Token, TokenKind,
    functions::{Function, f},
    lexer,
    split::Cut,
};

/// Words that never are names there.
pub const KEYWORDS: &[&str] = &[
    "BULK",
    "CONNECT",
    "ELSIF",
    "EXCEPTION",
    "MINUS",
    "NOCYCLE",
    "NOWAIT",
    "PIVOT",
    "PRAGMA",
    "PRIOR",
    "RAISE",
    "START",
    "UNPIVOT",
];

/// Names that only work in quotes, besides the keywords. They are those of `V$RESERVED_WORDS`.
const RESERVED: &[&str] = &[
    "ACCESS",
    "ADD",
    "AUDIT",
    "CHAR",
    "CLUSTER",
    "COLUMN",
    "COLUMN_VALUE",
    "COMMENT",
    "COMPRESS",
    "CURRENT",
    "DATE",
    "DECIMAL",
    "EXCLUSIVE",
    "FILE",
    "FLOAT",
    "IDENTIFIED",
    "IMMEDIATE",
    "INCREMENT",
    "INITIAL",
    "INTEGER",
    "LEVEL",
    "LOCK",
    "LONG",
    "MAXEXTENTS",
    "MLSLABEL",
    "MODE",
    "MODIFY",
    "NESTED_TABLE_ID",
    "NOAUDIT",
    "NOCOMPRESS",
    "NUMBER",
    "OFFLINE",
    "ONLINE",
    "OPTION",
    "PCTFREE",
    "PUBLIC",
    "RAW",
    "RENAME",
    "RESOURCE",
    "ROW",
    "ROWID",
    "ROWNUM",
    "ROWS",
    "SESSION",
    "SHARE",
    "SIZE",
    "SMALLINT",
    "SUCCESSFUL",
    "SYNONYM",
    "SYSDATE",
    "UID",
    "USER",
    "VALIDATE",
    "VARCHAR",
    "VARCHAR2",
    "WHENEVER",
];

pub(crate) fn is_keyword(word: &str) -> bool {
    crate::words::is_keyword(word) || KEYWORDS.iter().any(|keyword| keyword.eq_ignore_ascii_case(word))
}

/// Whether a name only works in quotes. Without them, all letters become capitals.
pub fn needs_quotes(name: &str) -> bool {
    let is_plain = name.starts_with(|first: char| first.is_ascii_uppercase())
        && name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || matches!(c, '_' | '$' | '#'));
    !is_plain || is_keyword(name) || RESERVED.contains(&name)
}

/// Columns that each query has without a table that names them.
pub const PSEUDO_COLUMNS: &[&str] = &[
    "COLUMN_VALUE",
    "CONNECT_BY_ISCYCLE",
    "CONNECT_BY_ISLEAF",
    "CURRENT_DATE",
    "CURRENT_TIMESTAMP",
    "CURRVAL",
    "DBTIMEZONE",
    "LEVEL",
    "LOCALTIMESTAMP",
    "NEXTVAL",
    "OBJECT_VALUE",
    "ORA_ROWSCN",
    "ROWID",
    "ROWNUM",
    "SESSIONTIMEZONE",
    "SYSDATE",
    "SYSTIMESTAMP",
    "UID",
    "USER",
];

/// Whether the statement is PL/SQL. It needs its last semicolon, and a colon in it can be no parameter.
pub fn is_block(sql: &str) -> bool {
    Kind::of(sql, 0) != Kind::Sql
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Sql,
    /// `BEGIN` or `DECLARE`.
    Block,
    /// `CREATE PROCEDURE`, `FUNCTION` or `TRIGGER`.
    Routine,
    /// `CREATE PACKAGE` or `TYPE BODY`, whose parts are routines.
    Package,
    /// `CREATE TYPE`, which has parentheses and no blocks.
    Type,
    /// `WITH FUNCTION … SELECT`.
    With,
}

impl Kind {
    fn of(text: &str, start: usize) -> Self {
        let mut words = Words { text, place: start };
        match words.next().as_deref() {
            Some("BEGIN" | "DECLARE" | "<") => return Kind::Block,
            Some("WITH") if matches!(words.next().as_deref(), Some("FUNCTION" | "PROCEDURE")) => return Kind::With,
            Some("CREATE") => {}
            _ => return Kind::Sql,
        }
        loop {
            return match words.next().as_deref() {
                Some("OR" | "REPLACE" | "EDITIONABLE" | "NONEDITIONABLE") => continue,
                Some("IF" | "NOT" | "EXISTS") => continue,
                Some("PROCEDURE" | "FUNCTION" | "TRIGGER") => Kind::Routine,
                Some("PACKAGE") => Kind::Package,
                Some("TYPE") if words.next().as_deref() == Some("BODY") => Kind::Package,
                Some("TYPE") => Kind::Type,
                _ => Kind::Sql,
            };
        }
    }
}

/// The words of a statement in capitals, without blanks and comments.
struct Words<'a> {
    text: &'a str,
    place: usize,
}

impl Iterator for Words<'_> {
    type Item = String;

    fn next(&mut self) -> Option<String> {
        while self.place < self.text.len() {
            let token = lexer::token(self.text, self.place, Dialect::Oracle);
            self.place = token.end;
            if !token.is_trivia() {
                return Some(self.text[token.range()].to_ascii_uppercase());
            }
        }
        None
    }
}

/// What an `END` closes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    Case,
    Begin,
    /// Declarations. Their `BEGIN` is still to come and needs no `END` of its own.
    Declares,
    /// The parts of a package. Its `BEGIN` is optional.
    Parts,
}

/// Follows the blocks of a statement.
struct Blocks {
    kind: Kind,
    open: Vec<Open>,
    parentheses: usize,
    /// A routine has begun, and its `IS` is still to come.
    has_head: bool,
    before: String,
    /// The query of `WITH FUNCTION` has started.
    has_query: bool,
}

impl Blocks {
    fn new(kind: Kind) -> Self {
        Self { kind, open: Vec::new(), parentheses: 0, has_head: false, before: String::new(), has_query: false }
    }

    /// Whether a semicolon ends the statement here.
    fn are_closed(&self) -> bool {
        self.open.is_empty() && self.parentheses == 0 && (self.kind != Kind::With || self.has_query)
    }

    fn push(&mut self, token: &Token, word: String) {
        let before = std::mem::replace(&mut self.before, word.clone());
        if matches!(token.kind, TokenKind::String | TokenKind::QuotedIdent) {
            return;
        }
        match word.as_str() {
            "(" => self.parentheses += 1,
            ")" => self.parentheses = self.parentheses.saturating_sub(1),
            _ => {}
        }
        if self.kind == Kind::Sql || self.kind == Kind::Type {
            return;
        }
        match word.as_str() {
            ";" => self.has_head = false,
            "PROCEDURE" | "FUNCTION" | "PACKAGE" | "TYPE" if self.parentheses == 0 && before != "END" => {
                // `TYPE list IS TABLE OF …` has no end.
                self.has_head = word != "TYPE" || before == "CREATE" || before == "REPLACE" || self.open.is_empty();
            }
            "TRIGGER" if before == "COMPOUND" => self.open.push(Open::Parts),
            "IS" | "AS" if self.has_head && self.parentheses == 0 => {
                self.has_head = false;
                let is_whole = self.kind == Kind::Package && self.open.is_empty();
                self.open.push(if is_whole { Open::Parts } else { Open::Declares });
            }
            // `BEFORE STATEMENT IS` in a compound trigger.
            "IS" if matches!(before.as_str(), "STATEMENT" | "ROW") && self.open.last() == Some(&Open::Parts) => {
                self.open.push(Open::Declares);
            }
            // The body is written in something else.
            "LANGUAGE" | "MLE" | "EXTERNAL" if matches!(before.as_str(), "IS" | "AS") => {
                self.open.pop();
            }
            "DECLARE" => self.open.push(Open::Declares),
            "BEGIN" => match self.open.last_mut() {
                Some(open @ (Open::Declares | Open::Parts)) => *open = Open::Begin,
                _ => self.open.push(Open::Begin),
            },
            "CASE" if before != "END" => self.open.push(Open::Case),
            "SELECT" if self.open.is_empty() => self.has_query = true,
            "END" => {
                self.open.pop();
            }
            // `END IF` and `END LOOP` close what was never counted.
            "IF" | "LOOP" if before == "END" => self.open.push(Open::Begin),
            _ => {}
        }
    }
}

/// Lines that only SQL*Plus and the like understand. The scripts of other tools are full of them.
const OF_THE_CLIENT: &[&str] = &["REM", "REMARK", "PROMPT", "SPOOL", "SHOW", "WHENEVER", "SET", "DEFINE", "UNDEFINE"];

pub(crate) fn cut(text: &str, start: usize) -> Cut {
    let mut place = start;
    let (mut range, mut blocks): (Option<std::ops::Range<usize>>, _) = (None, Blocks::new(Kind::Sql));
    while place < text.len() {
        let token = lexer::token(text, place, Dialect::Oracle);
        place = token.end;
        if token.is_trivia() {
            continue;
        }
        let word = text[token.range()].to_ascii_uppercase();
        let (line, line_end) = line_at(text, token.start);
        let starts_line = text[line.start..token.start].trim().is_empty();
        if word == "/" && starts_line && text[line.clone()].trim() == "/" {
            return Cut::new(range, line_end, line_end == text.len() && !text.ends_with('\n'));
        }
        let Some(range) = &mut range else {
            if word == ";" {
                return Cut::new(None, token.end, false);
            }
            if starts_line && is_of_the_client(&word, &text[token.end..line.end]) {
                return Cut::new(None, line_end, line_end == text.len() && !text.ends_with('\n'));
            }
            blocks = Blocks::new(Kind::of(text, token.start));
            range = Some(token.range());
            blocks.push(&token, word);
            continue;
        };
        if word == ";" && blocks.are_closed() {
            // For PL/SQL the semicolon is a part of the last `END;`.
            let end = if matches!(blocks.kind, Kind::Sql | Kind::With) { range.end } else { token.end };
            return Cut::new(Some(range.start..end), token.end, false);
        }
        range.end = token.end;
        blocks.push(&token, word);
    }
    Cut::new(range, text.len(), true)
}

/// The line without its break, and where the next one starts.
fn line_at(text: &str, at: usize) -> (std::ops::Range<usize>, usize) {
    let start = text[..at].rfind('\n').map_or(0, |n| n + 1);
    match text[at..].find('\n') {
        Some(n) => (start..at + n, at + n + 1),
        None => (start..text.len(), text.len()),
    }
}

fn is_of_the_client(word: &str, rest: &str) -> bool {
    let next = rest.split_whitespace().next().unwrap_or_default().trim_end_matches(';').to_ascii_uppercase();
    match word {
        // These are for the server.
        "SET" => !next.is_empty() && !matches!(next.as_str(), "TRANSACTION" | "ROLE" | "CONSTRAINT" | "CONSTRAINTS"),
        _ => OF_THE_CLIENT.contains(&word),
    }
}

pub(crate) const FUNCTIONS: &[Function] = &[
    f("add_months", "date, months"),
    f("bfilename", "directory, file"),
    f("chr", "code"),
    f("cume_dist", ""),
    f("decode", "value, search, result, …"),
    f("dump", "value[, format[, start[, length]]]"),
    f("empty_blob", ""),
    f("empty_clob", ""),
    f("from_tz", "timestamp, zone"),
    f("grouping", "column"),
    f("hextoraw", "text"),
    f("initcap", "text"),
    f("instr", "text, search[, start[, occurrence]]"),
    f("json_array", "value, …"),
    f("json_arrayagg", "value …"),
    f("json_exists", "json, path …"),
    f("json_object", "key VALUE value, …"),
    f("json_objectagg", "key VALUE value"),
    f("json_query", "json, path …"),
    f("json_serialize", "json …"),
    f("json_table", "json, path COLUMNS (…)"),
    f("json_value", "json, path …"),
    f("last_day", "date"),
    f("lengthb", "text"),
    f("listagg", "value[, separator]"),
    f("lnnvl", "condition"),
    f("lpad", "text, length[, fill]"),
    f("median", "value"),
    f("months_between", "date, date"),
    f("nchr", "code"),
    f("next_day", "date, weekday"),
    f("nls_upper", "text[, settings]"),
    f("numtodsinterval", "count, unit"),
    f("numtoyminterval", "count, unit"),
    f("nvl", "value, other"),
    f("nvl2", "value, if_set, if_null"),
    f("ora_hash", "value[, buckets[, seed]]"),
    f("percent_rank", ""),
    f("percentile_cont", "fraction"),
    f("power", "base, exponent"),
    f("ratio_to_report", "value"),
    f("rawtohex", "raw"),
    f("regexp_count", "text, pattern[, start[, options]]"),
    f("regexp_instr", "text, pattern[, start[, occurrence[, end[, options[, group]]]]]"),
    f("regexp_like", "text, pattern[, options]"),
    f("regexp_replace", "text, pattern[, replacement[, start[, occurrence[, options]]]]"),
    f("regexp_substr", "text, pattern[, start[, occurrence[, options[, group]]]]"),
    f("remainder", "a, b"),
    f("rpad", "text, length[, fill]"),
    f("sign", "value"),
    f("soundex", "text"),
    f("sqrt", "value"),
    f("standard_hash", "value[, method]"),
    f("stddev", "value"),
    f("substr", "text, start[, length]"),
    f("sys_context", "namespace, name[, length]"),
    f("sys_extract_utc", "timestamp"),
    f("sys_guid", ""),
    f("to_binary_double", "text …"),
    f("to_blob", "value …"),
    f("to_char", "value[, format[, settings]]"),
    f("to_clob", "text …"),
    f("to_date", "text[, format[, settings]]"),
    f("to_dsinterval", "text …"),
    f("to_number", "text[, format[, settings]]"),
    f("to_timestamp", "text[, format[, settings]]"),
    f("to_timestamp_tz", "text[, format[, settings]]"),
    f("to_yminterval", "text …"),
    f("translate", "text, from, to"),
    f("trunc", "value[, unit]"),
    f("tz_offset", "zone"),
    f("userenv", "name"),
    f("variance", "value"),
    f("width_bucket", "value, low, high, count"),
    f("xmlagg", "xml …"),
    f("xmlelement", "name, value, …"),
    f("xmlserialize", "CONTENT xml AS type"),
    f("xmltable", "path PASSING xml COLUMNS …"),
    f("xmltype", "text, …"),
];
