//! A Redis Cluster: servers that share the keys. The name of a key says in which of 16384 slots it is, and each slot
//! belongs to one of the servers. That can change at any time, and then a server names the right one.

use std::collections::{BTreeMap, HashMap};

use futures_util::future::join_all;
use ripgrip_sql::{REDIS_COMMANDS, redis_command};

use super::{Connection, Stream, protocol::Reply};
use crate::{ErrorKind, Result, key_edit::Arguments, ways::Place};

const SLOTS: u16 = 16384;
/// How often a command follows its key. While a slot moves, that can take more than one step.
const MAX_HOPS: usize = 5;
/// Some keys of a command have moved already, and others not yet.
const MOVING_TIME: std::time::Duration = std::time::Duration::from_millis(100);

#[derive(Default)]
pub(super) struct Cluster {
    ranges: Vec<Range>,
    /// Slots that have another server since the ranges were read.
    moved: HashMap<u16, Place>,
    transaction: Transaction,
}

struct Range {
    first: u16,
    last: u16,
    primary: Node,
    replicas: Vec<Node>,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Node {
    pub place: Place,
    /// Stays the same if the address changes.
    pub id: String,
}

/// All keys of a transaction are on the same server, but `MULTI` does not say on which one.
#[derive(Default)]
enum Transaction {
    #[default]
    None,
    /// After `WATCH`. The transaction has to be on this server.
    Watching(Place),
    /// After `MULTI`. The first command says where it has to be.
    Waiting,
    Open(Place),
}

/// What makes one reply of those for the parts of a command.
enum Join {
    /// The first error, or else the first reply.
    First,
    Sum,
    /// All parts of all lists.
    Lists,
    /// Each reply is a part of the list.
    List,
}

struct Part {
    command: Arguments,
    place: Place,
    /// A slot moves key by key. The new server only has to answer for it if it is asked like this.
    is_asking: bool,
    follows: bool,
    reply: Option<Reply>,
}

/// Where a server sends somebody who has asked the wrong one.
enum Detour {
    Moved(u16, Place),
    Ask(Place),
    Again,
}

impl Cluster {
    /// The servers that take changes, in the order of their slots.
    pub fn primaries(&self) -> Vec<&Node> {
        let mut found: Vec<&Node> = Vec::new();
        for range in &self.ranges {
            if !found.contains(&&range.primary) {
                found.push(&range.primary);
            }
        }
        found
    }

    /// Each server with its slots, and whether it takes changes.
    pub fn nodes(&self) -> Vec<(&Node, bool, String)> {
        let mut found: Vec<(&Node, bool, String)> = Vec::new();
        for range in &self.ranges {
            let slots = format!("{}-{}", range.first, range.last);
            for (node, is_primary) in
                std::iter::once((&range.primary, true)).chain(range.replicas.iter().map(|node| (node, false)))
            {
                match found.iter_mut().find(|(other, ..)| *other == node) {
                    Some((.., all)) => *all = format!("{all}, {slots}"),
                    None => found.push((node, is_primary, slots.clone())),
                }
            }
        }
        found.sort_by_key(|(_, is_primary, _)| !is_primary);
        found
    }

    fn id_of(&self, place: &Place) -> Option<&str> {
        let mut nodes = self.ranges.iter().flat_map(|range| std::iter::once(&range.primary).chain(&range.replicas));
        nodes.find(|node| node.place == *place).map(|node| node.id.as_str())
    }

    fn place_of(&self, key: &[u8]) -> Option<Place> {
        let slot = slot(key);
        let range = || self.ranges.iter().find(|range| (range.first..=range.last).contains(&slot));
        self.moved.get(&slot).cloned().or_else(|| Some(range()?.primary.place.clone()))
    }

    /// Reads the answer to `CLUSTER SLOTS`. A server without a name is where `asked` leads to as well.
    fn read(reply: Reply, asked: &str) -> Vec<Range> {
        let node = |reply: Reply| {
            let mut parts = reply.into_list().into_iter().map(Reply::into_text);
            let (host, port, id) = (parts.next()?, parts.next()?, parts.next().unwrap_or_default());
            Some(Node { place: (named(&host, asked), port.parse().ok()?), id })
        };
        let range = |reply: Reply| {
            let mut parts = reply.into_list().into_iter();
            let mut number = || parts.next()?.into_text().parse().ok();
            let (first, last) = (number()?, number()?);
            Some(Range { first, last, primary: node(parts.next()?)?, replicas: parts.filter_map(node).collect() })
        };
        let mut ranges: Vec<Range> = reply.into_list().into_iter().filter_map(range).collect();
        ranges.sort_by_key(|range| range.first);
        ranges
    }

    /// Takes a command apart if one server cannot do all of it.
    fn split(&self, command: &Arguments, home: &Place) -> (Join, Vec<Part>) {
        let part =
            |command: Arguments, place: Place, follows| Part { command, place, is_asking: false, follows, reply: None };
        let name = |at: usize| command.get(at).map(|word| String::from_utf8_lossy(word).to_ascii_uppercase());
        let (name, second) = (name(0).unwrap_or_default(), name(1).unwrap_or_default());
        let everywhere = match (name.as_str(), second.as_str()) {
            ("DBSIZE", _) => Some(Join::Sum),
            ("KEYS", _) => Some(Join::Lists),
            ("FLUSHDB" | "FLUSHALL", _) => Some(Join::First),
            ("SCRIPT", "LOAD" | "FLUSH") | ("FUNCTION", "LOAD" | "DELETE" | "FLUSH" | "RESTORE") => Some(Join::First),
            _ => None,
        };
        let primaries = self.primaries();
        if let Some(join) = everywhere.filter(|_| !primaries.is_empty()) {
            let parts = primaries.iter().map(|node| part(command.clone(), node.place.clone(), false));
            return (join, parts.collect());
        }
        let place = |key: Option<&[u8]>| key.and_then(|key| self.place_of(key)).unwrap_or_else(|| home.clone());
        let by_key = match name.as_str() {
            "DEL" | "UNLINK" | "EXISTS" | "TOUCH" => Some((Join::Sum, 1)),
            "MGET" => Some((Join::List, 1)),
            "MSET" => Some((Join::First, 2)),
            _ => None,
        };
        if let Some((join, step)) = by_key
            && command.len() > 1 + step
            && (command.len() - 1).is_multiple_of(step)
            && command[1..].chunks(step).any(|keys| slot(&keys[0]) != slot(&command[1]))
        {
            let parts = command[1..].chunks(step).map(|words| {
                let command = std::iter::once(&command[0]).chain(words).cloned().collect();
                part(command, place(Some(&words[0])), true)
            });
            return (join, parts.collect());
        }
        (Join::First, vec![part(command.clone(), place(key_of(command)), true)])
    }
}

impl Join {
    fn join(self, replies: Vec<Reply>) -> Reply {
        if let Some(at) = replies.iter().position(|reply| matches!(reply, Reply::Error(_)))
            && !matches!(self, Join::List)
        {
            return replies.into_iter().nth(at).unwrap_or(Reply::Nil);
        }
        match self {
            Join::First => replies.into_iter().next().unwrap_or(Reply::Nil),
            Join::Sum => {
                let numbers = replies.into_iter().filter_map(|reply| reply.into_text().parse::<u64>().ok());
                Reply::Number(numbers.sum::<u64>().to_string())
            }
            Join::Lists => Reply::List(replies.into_iter().flat_map(Reply::into_list).collect()),
            // `MGET` has nothing for a key that is no text, and does not fail.
            Join::List => {
                let parts = replies.into_iter().map(|reply| match reply {
                    Reply::Error(_) => Reply::Nil,
                    reply => reply.into_list().into_iter().next().unwrap_or(Reply::Nil),
                });
                Reply::List(parts.collect())
            }
        }
    }
}

impl Connection {
    /// Sends commands to the servers that have their keys.
    pub(super) async fn deliver(&mut self, commands: &[Arguments]) -> Result<Vec<Reply>> {
        let Some(cluster) = &self.cluster else {
            let home = self.home.clone();
            return self.exchange(&home, commands).await;
        };
        if matches!(cluster.transaction, Transaction::None) && !cluster.moved.is_empty() {
            // Where the old list is wrong, a server says so.
            let _ = self.read_slots().await;
        }
        let cluster = self.cluster.get_or_insert_default();
        if let Transaction::Watching(place) | Transaction::Open(place) = &cluster.transaction
            && !self.streams.contains_key(place)
        {
            // Without its connection, the server has forgotten it.
            cluster.transaction = Transaction::None;
        }
        let is_open = matches!(cluster.transaction, Transaction::Waiting | Transaction::Open(_));
        let steers =
            |command: &Arguments| ["MULTI", "WATCH", "EXEC", "DISCARD", "UNWATCH"].iter().any(|name| is(command, name));
        let replies = match commands {
            [command] if is_open || steers(command) => vec![self.go_on(command).await?],
            [first, ..] if is_open || is(first, "MULTI") => self.together(commands).await?,
            _ => self.spread(commands).await?,
        };
        Ok(replies.into_iter().map(explained).collect())
    }

    /// Runs commands on one server.
    pub(super) async fn exchange(&mut self, place: &Place, commands: &[Arguments]) -> Result<Vec<Reply>> {
        let mut stream = self.take(place).await?;
        let replies = stream.exchange(commands).await?;
        self.streams.insert(place.clone(), stream);
        Ok(replies)
    }

    pub(super) async fn take(&mut self, place: &Place) -> Result<Stream> {
        if let Some(stream) = self.streams.remove(place) {
            return Ok(stream);
        }
        let id = self.cluster.as_ref().and_then(|cluster| cluster.id_of(place));
        self.server.connect_to(place, id).await
    }

    /// Asks the servers which slots they have. One of them is enough, as they all know it.
    pub(super) async fn read_slots(&mut self) -> Result<()> {
        let mut places: Vec<Place> = self.streams.keys().cloned().collect();
        places.push(self.home.clone());
        places.extend(self.cluster.iter().flat_map(Cluster::nodes).map(|(node, ..)| node.place.clone()));
        let mut problem = None;
        for place in places {
            let read = async {
                let mut stream = self.take(&place).await?;
                let question =
                    [vec![b"CLUSTER".to_vec(), b"SLOTS".to_vec()], vec![b"CLUSTER".to_vec(), b"MYID".to_vec()]];
                let mut replies = stream.exchange(&question).await?.into_iter();
                let ranges = Cluster::read(replies.next().unwrap_or(Reply::Nil).accepted()?, &stream.place.0);
                Ok((stream, ranges, replies.next().and_then(|id| id.accepted().ok()).map(Reply::into_text)))
            };
            let (stream, ranges, own) = match read.await {
                Ok(read) => read,
                Err(error) => {
                    problem.get_or_insert(error);
                    continue;
                }
            };
            let cluster = Cluster { ranges, ..Cluster::default() };
            // The user can have another name for this server than the others.
            let nodes = cluster.nodes();
            let own =
                nodes.iter().find(|(node, ..)| Some(&node.id) == own.as_ref()).map(|(node, ..)| node.place.clone());
            self.streams.insert(own.unwrap_or(place), stream);
            let primaries = cluster.primaries();
            let is_known = primaries.iter().any(|node| node.place == self.home);
            let with_stream = || primaries.iter().find(|node| self.streams.contains_key(&node.place));
            if let Some(node) = with_stream().or(primaries.first()).filter(|_| !is_known) {
                self.home = node.place.clone();
            }
            self.cluster = Some(cluster);
            return Ok(());
        }
        problem.map_or(Ok(()), Err)
    }

    /// Runs each command where its key is, and follows the keys that have moved.
    async fn spread(&mut self, commands: &[Arguments]) -> Result<Vec<Reply>> {
        let (mut joins, mut parts) = (Vec::with_capacity(commands.len()), Vec::with_capacity(commands.len()));
        let cluster = self.cluster.get_or_insert_default();
        for command in commands {
            let (join, pieces) = cluster.split(command, &self.home);
            joins.push((join, pieces.len()));
            parts.extend(pieces);
        }
        let mut has_looked = false;
        for hop in 0..=MAX_HOPS {
            let mut groups: BTreeMap<Place, Vec<usize>> = BTreeMap::new();
            for (at, part) in parts.iter().enumerate().filter(|(_, part)| part.reply.is_none()) {
                groups.entry(part.place.clone()).or_default().push(at);
            }
            if groups.is_empty() {
                break;
            }
            let mut work = Vec::with_capacity(groups.len());
            for (place, group) in groups {
                match self.take(&place).await {
                    Ok(stream) => work.push((place, stream, group)),
                    // Another server can have taken over from one that is gone. What all of them have to do would
                    // miss a part of the keys then.
                    Err(error)
                        if error.kind == ErrorKind::Connection
                            && !has_looked
                            && group.iter().all(|at| parts[*at].follows) =>
                    {
                        self.read_slots().await.map_err(|_| error)?;
                        has_looked = true;
                        let cluster = self.cluster.get_or_insert_default();
                        for at in group {
                            let place = key_of(&parts[at].command).and_then(|key| cluster.place_of(key));
                            parts[at].place = place.unwrap_or_else(|| self.home.clone());
                        }
                    }
                    Err(error) => return Err(error),
                }
            }
            let work = work.into_iter().map(|(place, mut stream, group)| {
                let asking = || vec![b"ASKING".to_vec()];
                let packet = group.iter().flat_map(|at| {
                    let part = &parts[*at];
                    part.is_asking.then(asking).into_iter().chain([part.command.clone()])
                });
                let packet: Vec<Arguments> = packet.collect();
                async move { (place, stream.exchange(&packet).await, stream, group) }
            });
            let (mut problem, mut is_moving) = (None, false);
            for (place, replies, stream, group) in join_all(work).await {
                let mut replies = match replies {
                    Ok(replies) => replies.into_iter(),
                    Err(error) => {
                        problem.get_or_insert(error);
                        continue;
                    }
                };
                for at in group {
                    let part = &mut parts[at];
                    if part.is_asking {
                        replies.next();
                    }
                    let reply = replies.next().unwrap_or(Reply::Nil);
                    let detour = Detour::read(&reply, &stream.place.0).filter(|_| part.follows);
                    part.is_asking = matches!(detour, Some(Detour::Ask(_)));
                    match detour {
                        Some(_) if hop == MAX_HOPS => part.reply = Some(still_moving()),
                        Some(Detour::Moved(slot, place)) => {
                            self.cluster.get_or_insert_default().moved.insert(slot, place.clone());
                            part.place = place;
                        }
                        Some(Detour::Ask(place)) => part.place = place,
                        Some(Detour::Again) => is_moving = true,
                        None => part.reply = Some(reply),
                    }
                }
                self.streams.insert(place, stream);
            }
            if let Some(problem) = problem {
                return Err(problem);
            }
            if is_moving {
                tokio::time::sleep(MOVING_TIME).await;
            }
        }
        let mut replies = parts.into_iter().map(|part| part.reply.unwrap_or(Reply::Nil));
        Ok(joins.into_iter().map(|(join, count)| join.join(replies.by_ref().take(count).collect())).collect())
    }

    /// Runs several commands of a transaction on the server that has its keys.
    async fn together(&mut self, commands: &[Arguments]) -> Result<Vec<Reply>> {
        let cluster = self.cluster.get_or_insert_default();
        let transaction = std::mem::take(&mut cluster.transaction);
        let mut packet = commands.to_vec();
        if matches!(transaction, Transaction::Waiting) {
            packet.insert(0, vec![b"MULTI".to_vec()]);
        }
        let added = packet.len() - commands.len();
        let (mut place, can_move) = match transaction {
            Transaction::Open(place) | Transaction::Watching(place) => (place, false),
            _ => {
                let place = commands.iter().find_map(|command| cluster.place_of(key_of(command)?));
                (place.unwrap_or_else(|| self.home.clone()), true)
            }
        };
        let ends = commands.iter().any(|command| is(command, "EXEC") || is(command, "DISCARD"));
        let mut replies = self.exchange(&place, &packet).await?;
        let asked = place.0.clone();
        let moved = replies.iter().find_map(|reply| match Detour::read(reply, &asked)? {
            Detour::Moved(_, right) => Some(right),
            _ => None,
        });
        // The server has done nothing of it then.
        if let Some(right) = moved.filter(|_| can_move && ends) {
            place = right;
            replies = self.exchange(&place, &packet).await?;
        }
        if !ends {
            self.cluster.get_or_insert_default().transaction = Transaction::Open(place);
        }
        Ok(replies.split_off(added))
    }

    /// Runs one command that starts or ends a transaction, or is a part of it.
    async fn go_on(&mut self, command: &Arguments) -> Result<Reply> {
        let cluster = self.cluster.get_or_insert_default();
        let (is_multi, is_watch) = (is(command, "MULTI"), is(command, "WATCH"));
        let ends = is(command, "EXEC") || is(command, "DISCARD");
        let before = std::mem::take(&mut cluster.transaction);
        match before {
            Transaction::None if is_multi => {
                cluster.transaction = Transaction::Waiting;
                return Ok(Reply::Status("OK".into()));
            }
            Transaction::Waiting if is_multi => {
                cluster.transaction = Transaction::Waiting;
                return Ok(Reply::Error("ERR MULTI calls can not be nested".into()));
            }
            Transaction::Waiting if is(command, "EXEC") => return Ok(Reply::List(Vec::new())),
            Transaction::Waiting if ends => return Ok(Reply::Status("OK".into())),
            _ => {}
        }
        let starts = matches!(before, Transaction::Waiting);
        let mut place = match &before {
            Transaction::Watching(place) | Transaction::Open(place) => place.clone(),
            _ => key_of(command).and_then(|key| cluster.place_of(key)).unwrap_or_else(|| self.home.clone()),
        };
        let mut packet = vec![command.clone()];
        if starts {
            packet.insert(0, vec![b"MULTI".to_vec()]);
        }
        for _ in 0..=MAX_HOPS {
            let reply = self.exchange(&place, &packet).await?.pop().unwrap_or(Reply::Nil);
            if let Some(Detour::Moved(_, right)) = Detour::read(&reply, &place.0)
                && matches!(before, Transaction::None | Transaction::Waiting)
            {
                if starts {
                    self.exchange(&place, &[vec![b"DISCARD".to_vec()]]).await?;
                }
                place = right;
                continue;
            }
            let has_failed = matches!(reply, Reply::Error(_));
            self.cluster.get_or_insert_default().transaction = match before {
                Transaction::Open(_) if ends => Transaction::None,
                Transaction::Open(_) | Transaction::Waiting => Transaction::Open(place),
                Transaction::Watching(_) if is_multi => Transaction::Open(place),
                Transaction::Watching(_) if is(command, "UNWATCH") => Transaction::None,
                Transaction::None if !is_watch || has_failed => Transaction::None,
                _ => Transaction::Watching(place),
            };
            return Ok(reply);
        }
        Ok(still_moving())
    }
}

fn still_moving() -> Reply {
    Reply::Error("The key moves from one server to another. Try it again".into())
}

impl Detour {
    fn read(reply: &Reply, asked: &str) -> Option<Self> {
        let Reply::Error(message) = reply else { return None };
        let mut words = message.split(' ');
        let kind = words.next()?;
        if kind == "TRYAGAIN" {
            return Some(Detour::Again);
        }
        let (slot, address) = (words.next()?.parse().ok()?, words.next()?);
        let (host, port) = address.rsplit_once(':')?;
        let place = (named(host, asked), port.parse().ok()?);
        match kind {
            "MOVED" => Some(Detour::Moved(slot, place)),
            "ASK" => Some(Detour::Ask(place)),
            _ => None,
        }
    }
}

/// Servers that do not know how others reach them have no name, or this sign.
fn named(host: &str, asked: &str) -> String {
    if host.is_empty() || host == "?" { asked.to_owned() } else { host.to_owned() }
}

fn is(command: &Arguments, name: &str) -> bool {
    command.first().is_some_and(|word| word.eq_ignore_ascii_case(name.as_bytes()))
}

/// Whether the command starts like this one, whose name has two words.
fn is_group(name: &str, command: &Arguments) -> bool {
    name.split_once(' ').is_some_and(|(group, _)| is(command, group))
}

/// The first key of a command. A wrong guess costs one more question, as the server names the right one.
pub(super) fn key_of(command: &Arguments) -> Option<&[u8]> {
    let words: Vec<_> = command.iter().take(2).map(|word| String::from_utf8_lossy(word)).collect();
    let at = match redis_command(words.iter().map(AsRef::as_ref)) {
        // The console does not know all commands of a group like `CLUSTER`, and these are about the server.
        None if is(command, "DEBUG") || REDIS_COMMANDS.iter().any(|known| is_group(known.name, command)) => {
            return None;
        }
        // A module can have it, and then the key usually comes first.
        None => 1,
        Some(known) => {
            let start = known.name.split(' ').count();
            let mut arguments = known.arguments.split(' ');
            match (arguments.next()?, arguments.next()) {
                ("key" | "key1" | "destination" | "destkey" | "source" | "dst" | "shardchannel", _) => start,
                ("numkeys", _) => start + 1,
                // A script can do without keys.
                ("script" | "sha1" | "function", _) if command.get(start + 1).is_none_or(|count| count == b"0") => {
                    return None;
                }
                ("timeout" | "script" | "sha1" | "function", Some("numkeys")) => start + 2,
                _ if known.name == "BITOP" => start + 1,
                _ if known.name.starts_with("XREAD") => {
                    1 + command.iter().position(|word| word.eq_ignore_ascii_case(b"STREAMS"))?
                }
                _ => return None,
            }
        }
    };
    command.get(at).map(Vec::as_slice)
}

/// Only the part in curly brackets counts, if there is one. That is how keys get into the same slot.
fn slot(key: &[u8]) -> u16 {
    let tag = key.iter().position(|byte| *byte == b'{').and_then(|start| {
        let rest = &key[start + 1..];
        rest.iter().position(|byte| *byte == b'}').filter(|length| *length > 0).map(|length| &rest[..length])
    });
    let sum = tag.unwrap_or(key).iter().fold(0_u16, |sum, byte| {
        (0..8).fold(sum ^ u16::from(*byte) << 8, |sum, _| if sum & 0x8000 == 0 { sum << 1 } else { sum << 1 ^ 0x1021 })
    });
    sum % SLOTS
}

/// The words of the server for this only make sense to those who know how a cluster works.
fn explained(reply: Reply) -> Reply {
    match reply {
        Reply::Error(message) if message.starts_with("CROSSSLOT") || message.starts_with("MOVED") => Reply::Error(
            "These keys are in different slots of the cluster, so they cannot be used together. Keys with the same text \
             in curly brackets are always in the same slot."
                .into(),
        ),
        Reply::Error(message) if message.starts_with("ASK ") || message.starts_with("TRYAGAIN") => still_moving(),
        reply => reply,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_in_the_slot_that_the_servers_expect() {
        for (key, expected) in [("123456789", 12739), ("foo", 12182), ("a{foo}b", 12182), ("{}foo", 9500)] {
            assert_eq!(slot(key.as_bytes()), expected, "{key}");
        }
    }
}
