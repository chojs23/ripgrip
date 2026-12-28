//! Which keys of Redis take the memory: the largest ones, and all of them by name, type and expiry.

use std::collections::{BTreeMap, HashSet};

use crate::{Column, ResultSet, Value, ValueKind, key_folders::MAX_LEVELS, keys::literal};

/// Nobody has asked to go through a huge database from start to end, so that takes another question. The server
/// names keys in no order, so the first ones are a good sample.
pub const MOST_KEYS: u64 = 100_000;

const MOST_LARGEST: usize = 500;
const MOST_NAMES: usize = 1000;

/// With more different parts at the same place in the names, most of them have to be the names of users or alike.
const MOST_SIBLINGS: usize = 100;

const ANY: &str = "*";

const HOUR: u64 = 60 * 60;
const DAY: u64 = 24 * HOUR;

/// The type of a column with bytes, which are easier to read as MB.
pub const SIZE_TYPE: &str = "size";

/// How much some keys take.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub keys: u64,
    pub bytes: u64,
    /// How many of the keys never expire.
    pub lasting: u64,
}

impl Usage {
    fn add(&mut self, other: Usage) {
        self.keys += other.keys;
        self.bytes += other.bytes;
        self.lasting += other.lasting;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeasuredKey {
    pub name: Vec<u8>,
    /// As the server calls it.
    pub type_name: String,
    pub bytes: u64,
    /// How many parts it has. `None` if it is a single value, or if nobody has asked yet.
    pub length: Option<u64>,
    /// The seconds until it is gone. `None` if it stays.
    pub expiry: Option<u64>,
}

/// What is known so far. A session goes on with it step by step.
#[derive(Debug, Clone, Default)]
pub struct KeyMemory {
    pub all: Usage,
    /// How many keys there are in the database, also those that nobody has looked at.
    pub total: u64,
    /// Where the server has to go on. `None` at the start and at the end.
    pub(crate) next: Option<Vec<u8>>,
    pub is_complete: bool,
    /// The largest come first, once [`KeyMemory::tidy`] was called.
    pub(crate) largest: Vec<MeasuredKey>,
    names: Group,
    types: BTreeMap<String, Usage>,
    expiries: BTreeMap<Expiry, Usage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Expiry {
    Hour,
    Day,
    Week,
    Month,
    Later,
    Never,
}

impl Expiry {
    fn of(seconds: Option<u64>) -> Self {
        match seconds {
            None => Self::Never,
            Some(..=HOUR) => Self::Hour,
            Some(..=DAY) => Self::Day,
            Some(seconds) if seconds <= 7 * DAY => Self::Week,
            Some(seconds) if seconds <= 30 * DAY => Self::Month,
            Some(_) => Self::Later,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Hour => "Within an hour",
            Self::Day => "Within a day",
            Self::Week => "Within a week",
            Self::Month => "Within 30 days",
            Self::Later => "Later",
            Self::Never => "Never",
        }
    }
}

impl KeyMemory {
    pub(crate) fn add(&mut self, key: MeasuredKey) {
        let usage = Usage { keys: 1, bytes: key.bytes, lasting: u64::from(key.expiry.is_none()) };
        self.all.add(usage);
        self.names.add(&general_parts(&key.name), usage);
        self.types.entry(key.type_name.clone()).or_default().add(usage);
        self.expiries.entry(Expiry::of(key.expiry)).or_default().add(usage);
        self.largest.push(key);
        // Sorting for each key would take long.
        if self.largest.len() > 4 * MOST_LARGEST {
            self.tidy();
        }
    }

    /// Only keeps the largest keys.
    pub(crate) fn tidy(&mut self) {
        self.largest.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
        // While the server makes room for more keys, it can name one twice.
        let mut seen = HashSet::new();
        self.largest.retain(|key| seen.insert(key.name.clone()));
        self.largest.truncate(MOST_LARGEST);
    }
}

// ----------------------------------------------------------------------------
// Names
// ----------------------------------------------------------------------------

/// Keys whose names start in the same way.
#[derive(Debug, Clone, Default)]
struct Group {
    all: Usage,
    /// The keys whose names end here.
    own: Usage,
    below: BTreeMap<String, Group>,
    /// Every new part counts as [`ANY`].
    is_folded: bool,
}

impl Group {
    fn add(&mut self, parts: &[String], usage: Usage) {
        self.all.add(usage);
        match parts.split_first() {
            Some((first, rest)) => self.child(first).add(rest, usage),
            None => self.own.add(usage),
        }
    }

    fn child(&mut self, part: &str) -> &mut Group {
        if !self.is_folded && self.below.len() >= MOST_SIBLINGS && !self.below.contains_key(part) {
            self.fold();
        }
        let part = if self.is_folded && !self.below.contains_key(part) { ANY } else { part };
        self.below.entry(part.to_owned()).or_default()
    }

    /// Puts the small groups together. Those that are much larger than the others mean something.
    fn fold(&mut self) {
        self.is_folded = true;
        let average = self.all.keys / self.below.len().max(1) as u64;
        let (large, small): (BTreeMap<_, _>, BTreeMap<_, _>) =
            std::mem::take(&mut self.below).into_iter().partition(|(_, group)| group.all.keys > 5 * average);
        self.below = large;
        small.into_values().for_each(|group| self.child(ANY).merge(group));
    }

    fn merge(&mut self, other: Group) {
        self.all.add(other.all);
        self.own.add(other.own);
        for (part, group) in other.below {
            self.child(&part).merge(group);
        }
    }

    /// `name` is `None` for the group of all, and can be empty for those below it, as in `:queue`.
    fn list(&self, name: Option<&str>, found: &mut Vec<(String, Usage)>) {
        if self.own.keys > 0 {
            found.push((name.unwrap_or_default().to_owned(), self.own));
        }
        for (part, group) in &self.below {
            let name = name.map_or_else(|| part.clone(), |name| format!("{name}:{part}"));
            group.list(Some(&name), found);
        }
    }
}

/// The parts of a name as a pattern that also finds the others of its kind: `user:17:cart` is a `user:*:cart`.
fn general_parts(key: &[u8]) -> Vec<String> {
    match std::str::from_utf8(key) {
        Ok(name) => {
            let mut parts = name.split(':');
            let mut general: Vec<_> = parts.by_ref().take(MAX_LEVELS).map(general).collect();
            general.extend(parts.next().map(|_| ANY.to_owned()));
            general
        }
        Err(_) => vec![ANY.to_owned()],
    }
}

/// Puts a `*` in place of numbers, dates and ids.
fn general(part: &str) -> String {
    let mut result = String::new();
    // Where the last `*` ends. What follows as `2025-12-27` is still the same id.
    let mut last_any = None;
    let mut rest = part;
    while let Some(first) = rest.chars().next() {
        let word = match rest.get(..36).filter(|start| is_uuid(start)) {
            Some(id) => id,
            None => &rest[..rest.find(|letter: char| !letter.is_alphanumeric()).unwrap_or(rest.len())],
        };
        if word.is_empty() {
            let (sign, after) = rest.split_at(first.len_utf8());
            result += &literal(sign);
            rest = after;
            continue;
        }
        if is_id(word) {
            match last_any.filter(|end| result.len() == end + 1) {
                Some(end) => result.truncate(end),
                None => result += ANY,
            }
            last_any = Some(result.len());
        } else {
            result += word;
        }
        rest = &rest[word.len()..];
    }
    result
}

fn is_uuid(text: &str) -> bool {
    let is_dash = |at: usize| matches!(at, 8 | 13 | 18 | 23);
    text.bytes().enumerate().all(|(at, byte)| if is_dash(at) { byte == b'-' } else { byte.is_ascii_hexdigit() })
}

fn is_id(word: &str) -> bool {
    let digits = word.bytes().filter(u8::is_ascii_digit).count();
    let is_hex = word.bytes().all(|byte| byte.is_ascii_hexdigit());
    let shortest = if is_hex { 8 } else { 16 };
    digits == word.len() || (digits > 0 && word.len() >= shortest) || (word.len() == 36 && is_uuid(word))
}

// ----------------------------------------------------------------------------
// Lists
// ----------------------------------------------------------------------------

/// The ways to look at the memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryList {
    Largest,
    Names,
    Types,
    Expiry,
}

impl MemoryList {
    pub const ALL: [MemoryList; 4] = [Self::Largest, Self::Names, Self::Types, Self::Expiry];

    pub fn name(self) -> &'static str {
        match self {
            Self::Largest => "Largest Keys",
            Self::Names => "Name Patterns",
            Self::Types => "Types",
            Self::Expiry => "Expiry",
        }
    }

    pub fn table(self, memory: &KeyMemory) -> ResultSet {
        let (columns, rows) = match self {
            Self::Largest => {
                let row = |key: &MeasuredKey| {
                    vec![
                        String::from_utf8(key.name.clone())
                            .map_or_else(|error| Value::Bytes(error.into_bytes()), Value::Text),
                        Value::Text(key.type_name.clone()),
                        number(key.bytes),
                        key.length.map_or(Value::Null, number),
                        key.expiry.map_or(Value::Null, number),
                    ]
                };
                let columns = vec![text("key"), text("type"), size("size"), amount("elements"), amount("ttl")];
                (columns, memory.largest.iter().map(row).collect())
            }
            Self::Names => {
                let mut names = Vec::new();
                memory.names.list(None, &mut names);
                let (columns, mut rows) = usages("name", names, memory.all.bytes);
                rows.truncate(MOST_NAMES);
                (columns, rows)
            }
            Self::Types => {
                let types = memory.types.iter().map(|(name, usage)| (name.clone(), *usage)).collect();
                usages("type", types, memory.all.bytes)
            }
            Self::Expiry => {
                // They have an order of their own.
                let rows = memory.expiries.iter().map(|(expiry, usage)| {
                    let share = share(usage.bytes, memory.all.bytes);
                    vec![Value::Text(expiry.name().into()), number(usage.keys), number(usage.bytes), share]
                });
                (vec![text("expires"), amount("keys"), size("size"), amount("share %")], rows.collect())
            }
        };
        ResultSet { columns, rows, ..ResultSet::default() }
    }
}

type Table = (Vec<Column>, Vec<Vec<Value>>);

/// The groups that take the most come first.
fn usages(name: &str, mut groups: Vec<(String, Usage)>, all: u64) -> Table {
    groups.sort_by_key(|(_, usage)| std::cmp::Reverse(usage.bytes));
    let row = |(name, usage): (String, Usage)| {
        vec![
            Value::Text(name),
            number(usage.keys),
            number(usage.bytes),
            share(usage.bytes, all),
            number(usage.bytes / usage.keys.max(1)),
            number(usage.lasting),
        ]
    };
    let columns = [amount("keys"), size("size"), amount("share %"), size("average size"), amount("without expiry")];
    (std::iter::once(text(name)).chain(columns).collect(), groups.into_iter().map(row).collect())
}

fn number(number: u64) -> Value {
    Value::Number(number.to_string())
}

fn share(bytes: u64, all: u64) -> Value {
    Value::Number(format!("{:.1}", bytes as f64 * 100. / all.max(1) as f64))
}

fn column(name: &str, type_name: &str, kind: ValueKind) -> Column {
    Column { name: name.into(), type_name: type_name.into(), kind, origin: None }
}

fn text(name: &str) -> Column {
    column(name, "string", ValueKind::Text)
}

fn amount(name: &str) -> Column {
    column(name, "number", ValueKind::Number)
}

fn size(name: &str) -> Column {
    column(name, SIZE_TYPE, ValueKind::Number)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str, bytes: u64) -> MeasuredKey {
        MeasuredKey { name: name.into(), type_name: "string".into(), bytes, length: None, expiry: None }
    }

    fn names(memory: &KeyMemory) -> Vec<String> {
        let row = |row: &Vec<Value>| [0, 1, 2].map(|at| row[at].display().unwrap()).join(" ");
        MemoryList::Names.table(memory).rows.iter().map(row).collect()
    }

    #[test]
    fn puts_names_with_ids_together() {
        let general = |name: &str| general_parts(name.as_bytes()).join(":");
        assert_eq!(general("user:17:cart"), "user:*:cart");
        assert_eq!(general("session-550e8400-e29b-41d4-a716-446655440000"), "session-*");
        assert_eq!(general("visits:2025-12-27:page"), "visits:*:page");
        assert_eq!(general("cache:v2:01hgw2bbg0000000000000000a"), "cache:v2:*");
        assert_eq!(general("odd[1]*:주문_7"), r"odd\[*\]\*:주문_*");
        // A name that is a whole document.
        assert!(general(&"a:".repeat(100_000)).ends_with(":a:a:*"));
    }

    #[test]
    fn puts_names_together_that_only_differ_in_words() {
        let mut memory = KeyMemory::default();
        for user in 0..500 {
            // Letters only, as in the names of people.
            let name: String = user.to_string().bytes().map(|digit| (digit - b'0' + b'a') as char).collect();
            memory.add(key(&format!("user:{name}:cart"), 10));
            memory.add(key(&format!("user:stats:{user}"), 1));
        }
        memory.add(key("::user", 7));
        assert_eq!(names(&memory), ["user:*:cart 500 5000", "user:stats:* 500 500", "::user 1 7"]);
    }
}
