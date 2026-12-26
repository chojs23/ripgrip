//! Groups of consumers, which share the entries of a Redis stream. An entry that one of them has
//! got is pending until it says that it is done.

use ripgrip_sql::redis_quote;

use crate::ResultSet;

/// More entries in one command would keep the server from others for too long.
const AT_ONCE: usize = 500;

#[derive(Debug, Clone, Default)]
pub struct StreamGroups {
    pub groups: ResultSet,
    /// The one that the other lists are about. `None` if the stream has no groups.
    pub group: Option<Vec<u8>>,
    pub consumers: ResultSet,
    /// The oldest come first.
    pub pending: ResultSet,
}

/// Which entries a group gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    /// Only those that are added from now on.
    New,
    All,
    /// Those after the entry with this id.
    After(String),
}

impl Start {
    fn id(&self) -> String {
        match self {
            Start::New => "$".into(),
            Start::All => "0".into(),
            Start::After(id) => redis_quote(id.as_bytes()),
        }
    }
}

pub fn create(key: &[u8], group: &str, start: &Start) -> String {
    format!("XGROUP CREATE {} {} {}", redis_quote(key), redis_quote(group.as_bytes()), start.id())
}

/// The command that makes a group go on from another entry. What is pending stays that.
pub fn move_to(key: &[u8], group: &[u8], start: &Start) -> String {
    format!("XGROUP SETID {} {} {}", redis_quote(key), redis_quote(group), start.id())
}

pub fn delete(key: &[u8], group: &[u8]) -> String {
    format!("XGROUP DESTROY {} {}", redis_quote(key), redis_quote(group))
}

pub fn delete_consumers(key: &[u8], group: &[u8], consumers: &[Vec<u8>]) -> Vec<String> {
    let start = format!("XGROUP DELCONSUMER {} {}", redis_quote(key), redis_quote(group));
    consumers.iter().map(|consumer| format!("{start} {}", redis_quote(consumer))).collect()
}

/// The commands that say that these entries are done.
pub fn acknowledge(key: &[u8], group: &[u8], ids: &[String]) -> Vec<String> {
    let start = format!("XACK {} {}", redis_quote(key), redis_quote(group));
    ids.chunks(AT_ONCE).map(|ids| format!("{start} {}", ids.join(" "))).collect()
}

/// The commands that give pending entries to another consumer, for example if the first one is gone.
/// The new one is made if there is none of this name.
pub fn claim(key: &[u8], group: &[u8], consumer: &str, ids: &[String]) -> Vec<String> {
    let start = format!("XCLAIM {} {} {} 0", redis_quote(key), redis_quote(group), redis_quote(consumer.as_bytes()));
    // With the last word, this does not count as another delivery.
    ids.chunks(AT_ONCE).map(|ids| format!("{start} {} JUSTID", ids.join(" "))).collect()
}
