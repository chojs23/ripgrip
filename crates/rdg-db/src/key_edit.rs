//! Turns edits of a Redis value into commands.

use std::collections::HashSet;

use rdg_sql::redis_quote;

use crate::{Value, keys::KeyKind};

/// Takes the place of deleted parts of a list, until all of them go at once. Redis can only
/// delete by value, and deleting one by one would move those that follow.
const DELETED: &str = "ripgrip:deleted:0c1f7a52-6a0e-4f7e-9d0b-2f1c8b7f4e63";

/// Changes to what is in one key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyEdit {
    pub key: Vec<u8>,
    pub kind: KeyKind,
    pub changes: Vec<KeyChange>,
}

/// A row of the value, with the cells that [`crate::keys::Browse::Value`] shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyChange {
    /// As it was loaded. `None` for a new row.
    pub old: Option<Vec<Value>>,
    /// `None` for a deleted row.
    pub new: Option<Vec<Value>>,
}

/// A command and its arguments.
pub(crate) type Arguments = Vec<Vec<u8>>;

impl KeyKind {
    /// The entries of a stream never change.
    pub fn is_editable(self) -> bool {
        self != KeyKind::Stream
    }

    /// Whether the first cell of a row is a name that the key has only once.
    pub fn has_names(self) -> bool {
        matches!(self, KeyKind::Hash | KeyKind::Set | KeyKind::SortedSet)
    }
}

impl KeyEdit {
    /// The commands as the user would type them. Fails if something is missing.
    pub fn to_text(&self) -> Result<Vec<String>, String> {
        let quoted = |command: Arguments| command.iter().map(|part| redis_quote(part)).collect::<Vec<_>>().join(" ");
        Ok(self.commands()?.into_iter().map(quoted).collect())
    }

    /// Everything new comes first. A key that is empty for a moment is gone, and with it the time
    /// when it expires.
    pub(crate) fn commands(&self) -> Result<Vec<Arguments>, String> {
        let mut new = Vec::new();
        for change in &self.changes {
            new.push(change.new.as_deref().map(|row| self.cells(row)).transpose()?);
        }
        if self.kind.has_names() {
            let mut names = HashSet::new();
            if let Some(row) = new.iter().flatten().find(|row| !names.insert(&row[0])) {
                return Err(format!("{} is there twice", String::from_utf8_lossy(&row[0])));
            }
        }

        let command = |name: &str, arguments: &[&[u8]]| -> Arguments {
            [name.as_bytes(), &self.key].into_iter().chain(arguments.iter().copied()).map(<[u8]>::to_vec).collect()
        };
        let mut commands = Vec::new();
        let mut has_deleted = false;
        for (change, new) in self.changes.iter().zip(&new) {
            let old = change.old.as_deref().map(|row| row.iter().map(bytes).collect::<Vec<_>>());
            let index = || old.as_ref().map(|old| old[0].as_slice());
            commands.extend(match (self.kind, new.as_deref()) {
                (KeyKind::String, Some([value])) => Some(command("SET", &[value, b"KEEPTTL"])),
                (KeyKind::Json, Some([value])) => Some(command("JSON.SET", &[b"$", value])),
                (KeyKind::Hash, Some([field, value])) => Some(command("HSET", &[field, value])),
                (KeyKind::Set, Some([member])) => Some(command("SADD", &[member])),
                (KeyKind::SortedSet, Some([member, score])) => Some(command("ZADD", &[score, member])),
                (KeyKind::List, Some([_, value])) => Some(match index() {
                    Some(index) => command("LSET", &[index, value]),
                    None => command("RPUSH", &[value]),
                }),
                (KeyKind::List, None) => index().map(|index| {
                    has_deleted = true;
                    command("LSET", &[index, DELETED.as_bytes()])
                }),
                _ => None,
            });
        }
        if has_deleted {
            commands.push(command("LREM", &[b"0", DELETED.as_bytes()]));
        }
        let kept: HashSet<&Vec<u8>> = new.iter().flatten().map(|row| &row[0]).collect();
        let remove = match self.kind {
            KeyKind::Hash => "HDEL",
            KeyKind::Set => "SREM",
            KeyKind::SortedSet => "ZREM",
            _ => return Ok(commands),
        };
        let old = self.changes.iter().filter_map(|change| change.old.as_ref()).map(|row| bytes(&row[0]));
        commands.extend(old.filter(|name| !kept.contains(name)).map(|name| command(remove, &[&name])));
        Ok(commands)
    }

    fn cells(&self, row: &[Value]) -> Result<Vec<Vec<u8>>, String> {
        let names: &[&str] = match self.kind {
            KeyKind::Hash => &["field", "value"],
            KeyKind::SortedSet => &["member", "score"],
            KeyKind::Set => &["member"],
            // Redis numbers the parts of a list by itself.
            KeyKind::List => &["", "value"],
            KeyKind::String | KeyKind::Json | KeyKind::Stream => &["value"],
        };
        let missing = names.iter().zip(row).find(|(name, value)| !name.is_empty() && **value == Value::Null);
        match missing {
            Some((name, _)) => Err(format!("A row has no {name} yet")),
            None => Ok(row.iter().map(bytes).collect()),
        }
    }
}

/// As Redis stores it.
pub(crate) fn bytes(value: &Value) -> Vec<u8> {
    match value {
        Value::Null => Vec::new(),
        Value::Number(text) | Value::Text(text) | Value::Document(text) => text.clone().into_bytes(),
        Value::Bytes(bytes) => bytes.clone(),
    }
}
