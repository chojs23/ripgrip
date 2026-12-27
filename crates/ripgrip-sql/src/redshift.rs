//! What the SQL of Amazon Redshift has besides that of PostgreSQL.

/// Words that never are names there, so that `FROM sales QUALIFY …` has no table with the alias `QUALIFY`.
pub const KEYWORDS: &[&str] = &["DISTKEY", "DISTSTYLE", "MINUS", "QUALIFY", "SORTKEY", "TOP", "UNLOAD"];

/// Names that only work in quotes, besides the keywords.
const RESERVED: &[&str] = &[
    "ARRAY",
    "BACKUP",
    "BINARY",
    "BOTH",
    "CREDENTIALS",
    "DEFRAG",
    "DELTA",
    "DISABLE",
    "ENABLE",
    "ENCODE",
    "ENCRYPT",
    "ENCRYPTION",
    "EXPLICIT",
    "FREEZE",
    "LEADING",
    "LOCALTIME",
    "LOCALTIMESTAMP",
    "NEW",
    "OFF",
    "OFFLINE",
    "OID",
    "OLD",
    "OPEN",
    "OVERLAPS",
    "PARALLEL",
    "PERCENT",
    "PERMISSIONS",
    "PIVOT",
    "PLACING",
    "RAW",
    "RECOVER",
    "RESORT",
    "RESPECT",
    "RESTORE",
    "SESSION_USER",
    "SIMILAR",
    "SNAPSHOT",
    "SOME",
    "SYSDATE",
    "SYSTEM",
    "TAG",
    "TIMESTAMP",
    "TRAILING",
    "UNNEST",
    "UNPIVOT",
    "USER",
    "VERBOSE",
    "WALLET",
    "WITHOUT",
];

pub(crate) fn is_keyword(word: &str) -> bool {
    crate::words::is_keyword(word) || KEYWORDS.iter().any(|keyword| keyword.eq_ignore_ascii_case(word))
}

pub fn needs_quotes(name: &str) -> bool {
    is_keyword(name) || RESERVED.iter().any(|word| word.eq_ignore_ascii_case(name))
}
