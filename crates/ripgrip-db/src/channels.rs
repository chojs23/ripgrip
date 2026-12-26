//! Messages that programs send each other through the channels of Redis. The server keeps none of
//! them, so only those who listen at that moment get them.

use ripgrip_sql::redis_arguments;

use crate::Value;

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
