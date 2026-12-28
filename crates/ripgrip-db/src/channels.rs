//! Messages that programs send each other through the channels of Redis. The server keeps none of
//! them, so only those who listen at that moment get them.

use ripgrip_sql::{redis_arguments, redis_quote};

use crate::{Value, keys::is_pattern};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// When it has arrived, in the time zone of this computer.
    pub time: String,
    pub channel: Value,
    pub text: Value,
}

/// What comes in while listening.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heard {
    /// The server has agreed, and messages can come from now on.
    Subscribed,
    Message(Message),
}

/// Reads names of channels, or patterns for them, as they stand in a command: with spaces between
/// them, and in quotes if a name has a space of its own.
pub fn read_names(text: &str) -> Result<Vec<Vec<u8>>, String> {
    redis_arguments(text).map_err(|bad| bad.message.to_owned())
}

/// How to type the name of this one channel. Without the backslashes, `user[1]` is a pattern that does not match itself.
pub fn typed_name(name: &[u8]) -> String {
    if !is_pattern(&String::from_utf8_lossy(name)) {
        return redis_quote(name);
    }
    let escaped = |&byte: &u8| match byte {
        b'*' | b'?' | b'[' | b']' | b'\\' => vec![b'\\', byte],
        _ => vec![byte],
    };
    redis_quote(&name.iter().flat_map(escaped).collect::<Vec<_>>())
}
