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

    /// Tells how many parts a key has, or bytes if it is a string. Nobody counts those of JSON.
    pub(crate) fn length_command(self) -> Option<&'static str> {
        match self {
            KeyKind::String => Some("STRLEN"),
            KeyKind::Hash => Some("HLEN"),
            KeyKind::List => Some("LLEN"),
            KeyKind::Set => Some("SCARD"),
            KeyKind::SortedSet => Some("ZCARD"),
            KeyKind::Stream => Some("XLEN"),
            KeyKind::Json => None,
        }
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

/// What the server tells about a key, apart from what is in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyFacts {
    /// How many parts it has, or bytes if it is a string. Nobody counts those of JSON.
    pub length: Option<u64>,
    /// The bytes that it takes on the server. Not every user may ask for this.
    pub memory: Option<u64>,
    /// The seconds until it is gone. `None` if it stays.
    pub expiry: Option<u64>,
}

/// Whether this can match several keys. If not, it is the name of a single one, which the server
/// finds at once.
pub fn is_pattern(text: &str) -> bool {
    text.is_empty() || text.contains(['*', '?', '[', '\\'])
}

/// The pattern that only stands for this name, or this part of one.
pub fn literal(name: &str) -> String {
    let mut pattern = String::with_capacity(name.len());
    for letter in name.chars() {
        match letter {
            '*' | '?' | '[' | ']' | '\\' => pattern.extend(['\\', letter]),
            // The user sees the pattern in a field of one line, which cannot have a line break. This stands for every
            // sign that is not visible.
            _ if letter.is_ascii_control() => pattern += "[^ -~]",
            _ => pattern.push(letter),
        }
    }
    pattern
}

/// The same pattern as somebody has to type it, as spaces around it do not count there.
pub fn typeable(pattern: &str) -> String {
    let inner = pattern.trim();
    let escaped = |spaces: &str| spaces.chars().flat_map(|space| ['\\', space]).collect::<String>();
    let start = pattern.len() - pattern.trim_start().len();
    let end = pattern.get(start + inner.len()..).unwrap_or_default();
    escaped(&pattern[..start]) + inner + &escaped(end)
}
