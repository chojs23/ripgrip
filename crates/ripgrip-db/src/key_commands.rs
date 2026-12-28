//! The commands that make, rename, copy and delete whole keys of Redis. Those that change what is in
//! a key are in [`crate::key_edit`].

use std::num::NonZeroU64;

use ripgrip_sql::redis_quote;

use crate::{
    Value,
    key_edit::{KeyChange, KeyEdit},
    keys::KeyKind,
};

/// A key that does not exist yet.
pub struct NewKey {
    pub name: String,
    pub kind: KeyKind,
    /// The first row in it, with the cells that [`crate::keys::Browse::Value`] shows. A key cannot
    /// be empty.
    pub row: Vec<Value>,
    pub expiry: Option<NonZeroU64>,
}

impl NewKey {
    /// Fails if something is missing. The commands are for [`crate::Session::make_key`], as they
    /// would also change a key that exists.
    pub fn commands(&self) -> Result<Vec<String>, String> {
        let key = self.name.as_bytes().to_vec();
        let changes = vec![KeyChange { old: None, new: Some(self.row.clone()) }];
        let mut commands = KeyEdit { key: key.clone(), kind: self.kind, changes }.to_text()?;
        if self.expiry.is_some() {
            commands.extend(expire(&[key], self.expiry));
        }
        Ok(commands)
    }
}

/// The command that gives a key another name. It keeps its expiry.
pub fn rename(key: &[u8], name: &str) -> String {
    format!("RENAMENX {} {}", redis_quote(key), redis_quote(name.as_bytes()))
}

/// The command that copies a key with its expiry. Servers before Redis 6.2 do not have it.
pub fn copy(key: &[u8], name: &str) -> String {
    format!("COPY {} {}", redis_quote(key), redis_quote(name.as_bytes()))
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

/// Redis counts milliseconds since 1970. It would refuse to let a new key expire later than it can count, but keep the
/// key, which then stays forever.
const LONGEST: u64 = i64::MAX.unsigned_abs() / 1000 - 10_000_000_000;

const UNITS: [(char, u64); 5] = [('w', 7 * 86400), ('d', 86400), ('h', 3600), ('m', 60), ('s', 1)];

/// Reads a time such as `1h 30m`. A number alone stands for seconds, as in the commands of Redis.
pub fn parse_span(text: &str) -> Option<NonZeroU64> {
    seconds_of(text).filter(|seconds| seconds.get() <= LONGEST)
}

fn seconds_of(text: &str) -> Option<NonZeroU64> {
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
        // Redis would delete a key that expires after 0 seconds, and does not know the last one.
        for text in ["", "0", "0m", "5x", "h", "1h 30", "9223372036854775"] {
            assert_eq!(parse_span(text), None, "{text}");
        }
    }
}
