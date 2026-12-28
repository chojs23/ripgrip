//! Groups the keys of Redis by the parts of their names, as in `user:1:name`.
//!
//! Redis itself knows no groups. But nearly everybody writes names like this.

use std::collections::BTreeMap;

use crate::keys::{literal, typeable};

const SEPARATOR: char = ':';

/// A name can be a whole document with thousands of colons. That many folders in each other would overflow the stack.
pub(crate) const MAX_LEVELS: usize = 100;

/// The keys whose names start in the same way.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folder {
    /// How many there are, also in the folders below.
    pub keys: u64,
    pub folders: BTreeMap<String, Folder>,
}

impl Folder {
    pub fn add(&mut self, key: &[u8]) {
        self.keys += 1;
        let mut folder = self;
        for part in parts(key) {
            folder = folder.folders.entry(part.to_owned()).or_default();
            folder.keys += 1;
        }
    }

    pub fn remove(&mut self, key: &[u8]) {
        self.remove_below(&parts(key).collect::<Vec<_>>());
    }

    fn remove_below(&mut self, parts: &[&str]) {
        self.keys = self.keys.saturating_sub(1);
        if let Some((first, rest)) = parts.split_first()
            && let Some(folder) = self.folders.get_mut(*first)
        {
            folder.remove_below(rest);
            if folder.keys == 0 {
                self.folders.remove(*first);
            }
        }
    }

    pub fn merge(&mut self, other: Folder) {
        self.keys += other.keys;
        for (name, folder) in other.folders {
            self.folders.entry(name).or_default().merge(folder);
        }
    }
}

/// The folders that a key is in. A name that is no text is in none.
fn parts(key: &[u8]) -> impl Iterator<Item = &str> {
    let folders = std::str::from_utf8(key).ok().and_then(|name| name.rsplit_once(SEPARATOR));
    folders.into_iter().flat_map(|(folders, _)| folders.split(SEPARATOR)).take(MAX_LEVELS)
}

/// The pattern that finds the keys in a folder, such as `user:1:*`. `parent` is the pattern of the
/// folder above, or empty.
pub fn pattern(parent: &str, name: &str) -> String {
    let start = parent.strip_suffix('*').unwrap_or(parent);
    typeable(&format!("{start}{}:*", literal(name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_keys_by_their_names() {
        let mut all = Folder::default();
        for key in ["user:1:name", "user:1:age", "user:2", "queue"] {
            all.add(key.as_bytes());
        }
        let mut more = Folder::default();
        more.add(b"user:3:name");
        all.merge(more);
        all.remove(b"user:1:age");
        let user = &all.folders["user"];
        assert_eq!((all.keys, all.folders.len(), user.keys), (4, 1, 3));
        assert_eq!(user.folders.keys().collect::<Vec<_>>(), ["1", "3"]);
        assert_eq!(pattern(&pattern("", "user"), "a*"), r"user:a\*:*");
        // Keys whose names are documents.
        let mut deep = Folder::default();
        deep.add(":".repeat(100_000).as_bytes());
        assert_eq!(deep.folders[""].keys, 1);
        // A field for a pattern would drop both of these.
        assert_eq!(pattern("", " a\nb"), r"\ a[^ -~]b:*");
    }
}
