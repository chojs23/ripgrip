//! How a server is doing at this moment.

use crate::{Result, ResultSet};

#[derive(Debug)]
pub struct ServerStatus {
    pub facts: Vec<Fact>,
    pub lists: Vec<StatusList>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Fact {
    pub name: &'static str,
    pub measure: Measure,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Measure {
    Text(String),
    Count(u64),
    Bytes(u64),
    Seconds(u64),
    Percent(f64),
    /// Such as the connections, of those that are allowed.
    CountOf(u64, u64),
    BytesOf(u64, u64),
    /// Counts up since the server has started. Two of these tell how many there are in a second.
    Total(u64),
}

/// Such as what is running now.
#[derive(Debug)]
pub struct StatusList {
    pub name: &'static str,
    /// Not every user may see everything, so each list can fail by itself.
    pub rows: Result<ResultSet>,
}

pub(crate) fn fact(name: &'static str, measure: Measure) -> Fact {
    Fact { name, measure }
}

/// `None` if nothing was counted yet.
pub(crate) fn share(part: u64, rest: u64) -> Option<Measure> {
    let all = part + rest;
    (all > 0).then(|| Measure::Percent(part as f64 * 100. / all as f64))
}
