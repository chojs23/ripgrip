//! The statements that were run in the consoles of a data source.

use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    io::{self, Write as _},
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use ripgrip_sql::{Dialect, TokenKind, tokenize};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Result, Store,
    store::{read_optional, write_private},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// Seconds since 1970.
    pub at: u64,
    pub sql: String,
}

/// The history keeps this many different statements.
const KEPT: usize = 1000;
/// Longer statements are data more than they are SQL.
const MAX_LENGTH: usize = 64 * 1024;

impl Store {
    /// Adds statements to the history, one JSON object per line.
    pub fn add_history(&self, source: Uuid, statements: &[String], dialect: Dialect) -> Result<()> {
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
        let mut lines = String::new();
        for sql in statements.iter().filter(|sql| may_be_kept(sql, dialect)) {
            // The line break comes first, so it also ends half a line that a crash has left.
            lines.push('\n');
            lines += &serde_json::to_string(&HistoryEntry { at, sql: sql.clone() })?;
        }
        let path = self.history_path(source);
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        // Values in old statements are nobody else's business.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        Ok(options.open(path)?.write_all(lines.as_bytes())?)
    }

    /// The newest comes first. A statement that ran several times is there once.
    pub fn history(&self, source: Uuid) -> Result<Vec<HistoryEntry>> {
        let path = self.history_path(source);
        let text = read_optional(&path)?.unwrap_or_default();
        // A crash can leave half a line at the end. The rest is still good.
        let entries = text.lines().rev().filter_map(|line| serde_json::from_str::<HistoryEntry>(line).ok());
        let mut seen = HashSet::new();
        let entries: Vec<_> = entries.filter(|entry| seen.insert(entry.sql.clone())).take(KEPT).collect();
        // Adding only ever appends, so this is the time to drop what is too old.
        if text.lines().count() > 2 * KEPT {
            let lines = entries.iter().rev().map(serde_json::to_string).collect::<serde_json::Result<Vec<_>>>()?;
            write_private(&path, &(lines.join("\n") + "\n"))?;
        }
        Ok(entries)
    }

    /// Forgets a statement, as often as it was run.
    pub fn remove_from_history(&self, source: Uuid, sql: &str) -> Result<()> {
        let path = self.history_path(source);
        let text = read_optional(&path)?.unwrap_or_default();
        let is_kept = |line: &&str| serde_json::from_str::<HistoryEntry>(line).is_ok_and(|entry| entry.sql != sql);
        let lines = text.lines().filter(is_kept).map(|line| format!("{line}\n"));
        write_private(&path, &lines.collect::<String>())
    }

    pub fn forget_history(&self, source: Uuid) -> Result<()> {
        match fs::remove_file(self.history_path(source)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    fn history_path(&self, source: Uuid) -> PathBuf {
        self.root.join("history").join(format!("{source}.jsonl"))
    }
}

pub(crate) fn may_be_kept(sql: &str, dialect: Dialect) -> bool {
    sql.len() <= MAX_LENGTH && !names_a_password(sql, dialect)
}

/// `ALTER USER … PASSWORD '…'` and `IDENTIFIED BY '…'` would put a password on disk. The
/// `mysql` client leaves them out of its history too, and `redis-cli` those with `AUTH`.
pub(crate) fn names_a_password(sql: &str, dialect: Dialect) -> bool {
    if dialect == Dialect::Redis {
        // `ACL SETUSER ada on >secret` has no word that would tell.
        let telling = ["auth", "auth2", "auth-pass", "setuser", "requirepass", "masterauth"];
        return sql.split_ascii_whitespace().any(|word| {
            let word = word.trim_matches(['"', '\'']).to_ascii_lowercase();
            telling.contains(&word.as_str()) || word.ends_with("key-file-pass")
        });
    }
    if dialect == Dialect::Mongo {
        let about_users = ["pwd", "createUser", "updateUser", "changeUserPassword", "auth"];
        return tokenize(sql, dialect).into_iter().any(|token| {
            // The name of a field can also be in quotes.
            about_users.contains(&sql[token.range()].trim_matches(['"', '\'']))
        });
    }
    tokenize(sql, dialect).into_iter().any(|token| {
        let word = sql[token.range()].to_ascii_lowercase();
        match token.kind {
            // `SOURCE_PASSWORD` and `@rmtpassword` too, but not a table such as `password_resets`.
            TokenKind::Ident | TokenKind::Param => {
                word.ends_with("password") || ["identified", "secret", "secret_access_key"].contains(&word.as_str())
            }
            TokenKind::String => connects_with_a_password(&word),
            _ => false,
        }
    })
}

/// Such as `host=db password=…`, which PostgreSQL takes for a subscription, or `postgres://ada:…@db`.
fn connects_with_a_password(text: &str) -> bool {
    let is_set = |name: &str| {
        text.match_indices(name).any(|(start, _)| text[start + name.len()..].trim_start().starts_with('='))
    };
    let has_login = |rest: &str| {
        let server = rest.split('/').next().unwrap_or_default();
        server.rsplit_once('@').is_some_and(|(login, _)| login.contains(':'))
    };
    ["password", "pwd", "secret_access_key"].into_iter().any(is_set) || text.split("://").skip(1).any(has_login)
}
