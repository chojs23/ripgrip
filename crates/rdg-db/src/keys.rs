//! Looks around in a Redis database: which keys there are, and what is in one of them.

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
