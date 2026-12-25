//! Looks around in a Redis database: which keys there are, and what is in one of them. It also makes
//! the commands for whole keys. Those that change what is in a key are in [`crate::key_edit`].

use std::num::NonZeroU64;

use rdg_sql::redis_quote;

/// What a key holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyKind {
    String,
    Hash,
    List,
    Set,
    SortedSet,
    Stream,
    /// From the JSON module.
    Json,
}

impl KeyKind {
    pub const ALL: [KeyKind; 7] = [
        KeyKind::String,
        KeyKind::Hash,
        KeyKind::List,
        KeyKind::Set,
        KeyKind::SortedSet,
        KeyKind::Stream,
        KeyKind::Json,
    ];

    pub fn label(self) -> &'static str {
        match self {
            KeyKind::String => "String",
            KeyKind::Hash => "Hash",
            KeyKind::List => "List",
            KeyKind::Set => "Set",
            KeyKind::SortedSet => "Sorted Set",
            KeyKind::Stream => "Stream",
            KeyKind::Json => "JSON",
        }
    }

    /// As the server calls it.
    pub fn type_name(self) -> &'static str {
        match self {
            KeyKind::String => "string",
            KeyKind::Hash => "hash",
            KeyKind::List => "list",
            KeyKind::Set => "set",
            KeyKind::SortedSet => "zset",
            KeyKind::Stream => "stream",
            KeyKind::Json => "ReJSON-RL",
        }
    }

    /// `None` for those of a module that the app does not know.
    pub fn from_type_name(name: &str) -> Option<Self> {
        KeyKind::ALL.into_iter().find(|kind| kind.type_name() == name)
    }

    /// Whether the key holds one value, and not many.
    pub fn is_single(self) -> bool {
        matches!(self, KeyKind::String | KeyKind::Json)
    }
}

/// What to read. All of it comes page by page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Browse {
    /// The keys that match.
    Keys {
        /// Such as `user:*`. An empty one stands for all keys.
        pattern: String,
        kind: Option<KeyKind>,
    },
    /// What is in one key.
    Value { key: Vec<u8>, kind: KeyKind },
}

/// Whether this can match several keys. If not, it is the name of a single one, which the server
/// finds at once.
pub fn is_pattern(text: &str) -> bool {
    text.is_empty() || text.contains(['*', '?', '[', '\\'])
}

/// The commands that delete keys. The server frees the memory later, so that a large key does not
/// keep others waiting.
///
/// Each key gets its own command. In a cluster, one command cannot name keys of different slots.
pub fn delete(keys: &[Vec<u8>]) -> Vec<String> {
    keys.iter().map(|key| format!("UNLINK {}", redis_quote(key))).collect()
}

/// The commands that let keys expire after so many seconds, or never. Zero is not possible, as Redis
/// would delete the keys at once.
pub fn expire(keys: &[Vec<u8>], seconds: Option<NonZeroU64>) -> Vec<String> {
    let command = |key: String| match seconds {
        Some(seconds) => format!("EXPIRE {key} {seconds}"),
        None => format!("PERSIST {key}"),
    };
    keys.iter().map(|key| command(redis_quote(key))).collect()
}

const UNITS: [(char, u64); 5] = [('w', 7 * 86400), ('d', 86400), ('h', 3600), ('m', 60), ('s', 1)];

/// Reads a time such as `1h 30m`. A number alone stands for seconds, as in the commands of Redis.
pub fn parse_span(text: &str) -> Option<NonZeroU64> {
    let mut rest = text.trim();
    if let Ok(seconds) = rest.parse() {
        return Some(seconds);
    }
    let mut total: u64 = 0;
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit())?;
        let count: u64 = rest[..digits].parse().ok()?;
        let after = rest[digits..].trim_start();
        let name = after.chars().next()?.to_ascii_lowercase();
        let (_, seconds) = UNITS.into_iter().find(|(unit, _)| *unit == name)?;
        total = total.checked_add(count.checked_mul(seconds)?)?;
        rest = after[1..].trim_start();
    }
    NonZeroU64::new(total)
}

/// Writes seconds so that [`parse_span`] reads them again.
pub fn span_text(seconds: u64) -> String {
    let mut rest = seconds;
    // Weeks are only for typing. "10d" is easier to read than "1w 3d".
    let parts = UNITS[1..].iter().filter_map(|(unit, length)| {
        let count = rest / length;
        rest %= length;
        (count > 0).then(|| format!("{count}{unit}"))
    });
    parts.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_times() {
        for (text, seconds, written) in [
            ("90", 90, "1m 30s"),
            (" 15m ", 900, "15m"),
            ("1h30m", 5400, "1h 30m"),
            ("1D 12 h", 129_600, "1d 12h"),
            ("2w", 1_209_600, "14d"),
        ] {
            assert_eq!(parse_span(text).map(NonZeroU64::get), Some(seconds), "{text}");
            assert_eq!(span_text(seconds), written);
        }
        // Redis would delete a key that expires after 0 seconds.
        for text in ["", "0", "0m", "5x", "h", "1h 30"] {
            assert_eq!(parse_span(text), None, "{text}");
        }
    }
}
