//! Which words of a definition are keywords, such as those of `ALTER TABLE` and `GRANT`.
//!
//! Many of them are no keywords for the lexer, because they are common names of columns. And of
//! those that it knows, some are names on another server. The case of a name matters on some, so a word keeps its
//! letters where it could be one.

use crate::{Dialect, TokenKind};

use super::{Letters, definitions::Head, pieces::Piece};

/// Keywords for the lexer that some server takes as the name of a column.
const SOFT: &[&str] = &[
    "ABORT",
    "AFTER",
    "ANY",
    "APPLY",
    "ATTACH",
    "AUTOINCREMENT",
    "BEGIN",
    "BREAK",
    "CATCH",
    "COLUMNSTORE",
    "COMMENT",
    "COMMIT",
    "CONCURRENTLY",
    "CONFLICT",
    "CONTINUE",
    "DEFERRABLE",
    "DELIMITER",
    "DETACH",
    "DO",
    "DUPLICATE",
    "EACH",
    "END",
    "ESCAPE",
    "EVENT",
    "EXECUTE",
    "EXTENSION",
    "FILTER",
    "FULL",
    "GO",
    "ILIKE",
    "INCLUDE",
    "INSTEAD",
    "INTERVAL",
    "ISNULL",
    "LATERAL",
    "LOCK",
    "MATCHED",
    "MATERIALIZED",
    "MERGE",
    "NOCOUNT",
    "NOLOCK",
    "NOTHING",
    "NOTNULL",
    "NULLS",
    "OFFSET",
    "OUTPUT",
    "OVER",
    "PARTITION",
    "PRAGMA",
    "READPAST",
    "RECURSIVE",
    "REFRESH",
    "RENAME",
    "REPEAT",
    "REPLACE",
    "RETURNS",
    "ROLLBACK",
    "ROW",
    "ROWS",
    "SAVE",
    "SAVEPOINT",
    "SCHEMA",
    "SEQUENCE",
    "SHOW",
    "TEMP",
    "TEMPORARY",
    "THROW",
    "TIES",
    "TRANSACTION",
    "TRIGGER",
    "TRUNCATE",
    "TRY",
    "USE",
    "VACUUM",
    "VIEW",
    "WINDOW",
    "WITHOUT",
    "XACT_ABORT",
];

/// No name can be one of these without quotes, on no server.
pub(super) fn is_reserved(piece: &Piece) -> bool {
    piece.kind == TokenKind::Keyword && !piece.is_any(SOFT)
}

/// A name follows them.
const BEFORE_NAMES: &[&str] = &[
    "ADD",
    "AFTER",
    "ALTER",
    "CHANGE",
    "COLLATE",
    "COLUMN",
    "CONSTRAINT",
    "DROP",
    "EXISTS",
    "FROM",
    "FUNCTION",
    "IN",
    "INDEX",
    "INOUT",
    "KEY",
    "LANGUAGE",
    "MODIFY",
    "ON",
    "OUT",
    "PROCEDURE",
    "REFERENCES",
    "RENAME",
    "SCHEMA",
    "SEQUENCE",
    "TABLE",
    "TABLESPACE",
    "TO",
    "TRIGGER",
    "TYPE",
    "USING",
    "VIEW",
];

/// Words that are keywords when they stand next to each other. Alone, some of them are too common as names.
const PHRASES: &[(&str, &[&str])] = &[
    ("ALL", &["PRIVILEGES", "TABLES", "SEQUENCES", "FUNCTIONS", "PROCEDURES", "ROUTINES"]),
    ("AS", &["ENUM", "RANGE", "IDENTITY", "PERMISSIVE", "RESTRICTIVE"]),
    ("ATTACH", &["PARTITION"]),
    ("CALLED", &["ON"]),
    ("CHARACTER", &["SET"]),
    ("CONTAINS", &["SQL"]),
    ("DEFAULT", &["PRIVILEGES", "CHARACTER", "CHARSET"]),
    ("DETACH", &["PARTITION"]),
    ("DISABLE", &["TRIGGER", "ROW", "KEYS"]),
    ("DROP", &["EXPRESSION", "IDENTITY"]),
    ("EACH", &["ROW", "STATEMENT"]),
    ("ENABLE", &["TRIGGER", "ROW", "KEYS"]),
    ("EXECUTE", &["FUNCTION", "PROCEDURE"]),
    ("FOR", &["EACH", "ROLE", "SCHEMA"]),
    ("FORCE", &["ROW"]),
    ("GENERATED", &["ALWAYS"]),
    ("GRANT", &["OPTION"]),
    ("IDENTIFIED", &["BY"]),
    ("IN", &["SCHEMA"]),
    ("INCREMENT", &["BY"]),
    ("INITIALLY", &["DEFERRED", "IMMEDIATE"]),
    ("INSTEAD", &["OF"]),
    ("LEVEL", &["SECURITY"]),
    ("MODIFIES", &["SQL"]),
    ("NO", &["ACTION", "CYCLE", "INHERIT", "MAXVALUE", "MINVALUE", "SQL"]),
    ("NOT", &["DETERMINISTIC", "VALID"]),
    ("NULL", &["INPUT"]),
    ("NULLS", &["FIRST", "LAST", "NOT"]),
    ("OWNED", &["BY"]),
    ("OWNER", &["TO"]),
    ("PARALLEL", &["SAFE", "UNSAFE", "RESTRICTED"]),
    ("PRIVILEGES", &["ON"]),
    ("READS", &["SQL"]),
    ("RENAME", &["TO", "COLUMN", "CONSTRAINT", "INDEX", "KEY"]),
    ("RESTART", &["WITH", "IDENTITY"]),
    ("RETURNS", &["SETOF", "TABLE", "TRIGGER", "VOID", "NULL"]),
    ("ROW", &["LEVEL", "FOLLOWS", "PRECEDES"]),
    ("SECURITY", &["DEFINER", "INVOKER"]),
    ("SEQUENCES", &["IN"]),
    ("SET", &["DATA", "LOGGED", "SCHEMA", "STATISTICS", "STORAGE", "TABLESPACE", "UNLOGGED"]),
    ("SQL", &["DATA", "SECURITY"]),
    ("START", &["WITH"]),
    ("TABLES", &["IN"]),
    ("UPDATE", &["OF"]),
    ("VALIDATE", &["CONSTRAINT"]),
];

/// The same in PostgreSQL, where another server takes the second word as the name of a new column.
const PHRASES_OF_POSTGRES: &[(&str, &[&str])] =
    &[("ADD", &["ATTRIBUTE", "VALUE"]), ("DATA", &["TYPE"]), ("RENAME", &["ATTRIBUTE", "VALUE"])];

/// These are options outside of parentheses. PostgreSQL does not care about the case of a name, so
/// it does no harm if one of them is a name after all.
const OPTIONS_OF_POSTGRES: &[&str] = &[
    "CACHE",
    "COST",
    "CREATEDB",
    "CREATEROLE",
    "CYCLE",
    "IMMUTABLE",
    "INCLUDE",
    "INCREMENT",
    "LANGUAGE",
    "LEAKPROOF",
    "LOGIN",
    "MAXVALUE",
    "MINVALUE",
    "NOLOGIN",
    "PASSWORD",
    "REFERENCING",
    "RESTART",
    "RESTRICT",
    "SETOF",
    "STABLE",
    "START",
    "STRICT",
    "SUPERUSER",
    "TABLESPACE",
    "TYPE",
    "VOLATILE",
];

/// What a change of a table can start with in MySQL, besides the keywords.
const CHANGES_OF_MYSQL: &[&str] = &[
    "ALGORITHM",
    "AUTO_INCREMENT",
    "CHANGE",
    "CHARSET",
    "COMMENT",
    "CONVERT",
    "DISABLE",
    "DISCARD",
    "ENABLE",
    "ENGINE",
    "FORCE",
    "IMPORT",
    "LOCK",
    "MODIFY",
    "ROW_FORMAT",
];

/// The words of its events.
const EVENT_WORDS: &[&str] = &[
    "AT",
    "COMPLETION",
    "DAY",
    "DISABLE",
    "ENABLE",
    "ENDS",
    "EVERY",
    "HOUR",
    "MINUTE",
    "MONTH",
    "PRESERVE",
    "QUARTER",
    "SCHEDULE",
    "SECOND",
    "STARTS",
    "WEEK",
    "YEAR",
];

/// Gives the keywords of a definition their letters.
pub(super) fn set_definition_case(pieces: &mut [Piece], dialect: Dialect, letters: Letters) {
    let places: Vec<usize> = (0..pieces.len()).filter(|index| !pieces[*index].is_comment()).collect();
    let words: Vec<&Piece> = places.iter().map(|place| &pieces[*place]).collect();
    let Some(head) = Head::new(|index| words.get(index).copied()) else { return };
    let mut depth = 0;
    let depths = words.iter().map(|piece| {
        depth += i32::from(piece.is("(")) - i32::from(piece.is(")"));
        depth
    });
    let depths = depths.collect();
    let words = Words { words, depths, head, dialect };
    let are_keywords: Vec<bool> = (0..places.len()).map(|index| words.is_keyword(index)).collect();
    for (place, is_keyword) in places.into_iter().zip(are_keywords) {
        let piece = &mut pieces[place];
        if is_keyword {
            piece.kind = TokenKind::Keyword;
            piece.write(letters);
        } else if piece.kind == TokenKind::Keyword {
            piece.kind = TokenKind::Ident;
        }
    }
}

/// The statement without its comments.
struct Words<'a> {
    words: Vec<&'a Piece>,
    /// In how many parentheses each word is.
    depths: Vec<i32>,
    head: Head,
    dialect: Dialect,
}

impl Words<'_> {
    fn is(&self, index: usize, list: &[&str]) -> bool {
        self.words.get(index).is_some_and(|piece| piece.is_any(list))
    }

    fn follows(&self, index: usize, list: &[&str]) -> bool {
        index > 0 && self.is(index - 1, list)
    }

    fn has_kind(&self, index: usize, kind: TokenKind) -> bool {
        self.words.get(index).is_some_and(|piece| piece.kind == kind)
    }

    fn is_keyword(&self, index: usize) -> bool {
        let piece = self.words[index];
        let head = &self.head;
        if !piece.is_word() || self.follows(index, &["."]) || self.is(index + 1, &["."]) {
            return false;
        }
        if index < head.name_end {
            return index < head.name && (is_reserved(piece) || !head.definer.contains(&index));
        }
        if is_reserved(piece) {
            return true;
        }
        let is_phrase = self.is_phrase(index) || index > 0 && self.is_phrase(index - 1);
        is_phrase
            || self.is_right(index)
            || self.is_mode(index)
            || match self.dialect {
                Dialect::Mysql => self.is_option_of_mysql(index),
                Dialect::Postgres | Dialect::Redshift => self.is_option_of_postgres(index),
                _ => false,
            }
            || piece.kind == TokenKind::Keyword && !self.is_name(index)
    }

    /// Whether a name can stand here.
    fn is_name(&self, index: usize) -> bool {
        self.follows(index, BEFORE_NAMES)
            || self.follows(index, &["(", ","])
            || self.has_kind(index + 1, TokenKind::Operator) && !self.is(index + 1, &["-"])
            || index > 0 && self.has_kind(index - 1, TokenKind::Operator)
            // `CHANGE old new int`
            || index > 1 && self.is(index - 2, &["CHANGE"])
    }

    /// Whether this word and the next one belong together.
    fn is_phrase(&self, index: usize) -> bool {
        let more = if self.dialect.is_postgres_like() { PHRASES_OF_POSTGRES } else { &[] };
        let mut phrases = PHRASES.iter().chain(more).filter(|(first, _)| self.is(index, &[first]));
        phrases.any(|(_, next)| self.is(index + 1, next)) && !self.is(index + 2, &["."])
    }

    /// Whether this says what somebody may do, or with what kind of thing.
    fn is_right(&self, index: usize) -> bool {
        // `ALTER DEFAULT PRIVILEGES GRANT SELECT ON TABLES TO bob`
        const ALL: &[&str] = &["TABLES", "SEQUENCES", "FUNCTIONS", "ROUTINES", "TYPES", "SCHEMAS"];
        const ONE: &[&str] = &["TABLE", "SEQUENCE", "FUNCTION", "PROCEDURE", "ROUTINE", "SCHEMA", "DATABASE", "TYPE"];
        if self.is(1, &["DEFAULT"]) {
            return self.follows(index, &["ON"]) && self.is(index, ALL);
        }
        if !self.is(0, &["GRANT", "REVOKE", "DENY"]) {
            return false;
        }
        // `GRANT reader TO bob` is about a role, and has no `ON`.
        let on = (1..self.words.len()).find(|index| self.depths[*index] == 0 && self.is(*index, &["ON"]));
        // `ON FUNCTION f(int) TO bob`, but not `ON event TO bob`
        let is_kind = || self.is(index, ONE) && !self.is(index + 1, &["TO", "FROM", ",", "("]);
        on.is_some_and(|on| index < on && self.depths[index] == 0 || index == on + 1 && is_kind())
    }

    /// `f(OUT total int)`
    fn is_mode(&self, index: usize) -> bool {
        self.dialect != Dialect::TSql
            && self.follows(index, &["(", ","])
            && self.is(index, &["OUT", "INOUT", "VARIADIC"])
            && self.words.get(index + 1).is_some_and(|next| next.is_word())
    }

    fn is_option_of_postgres(&self, index: usize) -> bool {
        self.depths[index] == 0 && !self.is_name(index) && self.is(index, OPTIONS_OF_POSTGRES)
    }

    fn is_option_of_mysql(&self, index: usize) -> bool {
        // `COMMENT 'text'` and `COMMENT = 'text'`
        let has_text = |index: usize| self.has_kind(index, TokenKind::String);
        if self.is(index, &["COMMENT"]) && (has_text(index + 1) || self.is(index + 1, &["="]) && has_text(index + 2)) {
            return true;
        }
        if self.depths[index] > 0 {
            return false;
        }
        let alters_table = self.is(0, &["ALTER"]) && self.is(self.head.object, &["TABLE"]);
        let starts_change = index == self.head.name_end || self.follows(index, &[","]);
        let ends_change = self.is(index + 1, &[","]) || index + 1 == self.words.len();
        alters_table && starts_change && self.is(index, CHANGES_OF_MYSQL)
            || self.is(self.head.object, &["EVENT"]) && self.is(index, EVENT_WORDS)
            || !self.is_name(index)
                // `ADD total int FIRST`
                && (self.is(index, &["CHARSET", "DETERMINISTIC"]) || ends_change && self.is(index, &["FIRST"]))
    }
}
