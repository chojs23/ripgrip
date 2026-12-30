//! Reads keys and their values in small steps, as Redis serves nobody else during a command.

use std::{
    collections::{HashSet, VecDeque},
    time::{Duration, Instant},
};

use super::{
    Connection,
    cluster::Cluster,
    protocol::Reply,
    rows::{self, column},
};
use crate::{
    Column, DbError, Result, Sink, Value, ValueKind, Window,
    document::Node,
    key_folders::Folder,
    keys::{Browse, KeyFacts, KeyKind, is_pattern},
    ways::Place,
};

/// How many keys or parts of a value the server looks at in one step.
const STEP: usize = 1000;
/// A page ends after this time, also if it is not full. In a large database, a pattern can
/// match next to nothing.
const PAGE_TIME: Duration = Duration::from_secs(5);
/// As many are quick to read. The user can go on from there.
const MAX_GROUPED: u64 = 100_000;
/// More of a single value would only slow down the app.
const MAX_SHOWN: usize = 1024 * 1024;

/// Goes through keys or a value. It stays where a page has ended, so that the next one does
/// not have to start over.
pub struct Reader {
    browse: Browse,
    /// How many rows came before those that are left.
    position: usize,
    left: VecDeque<Vec<Value>>,
    /// Where the server has to go on. `None` at the end.
    next: Option<Next>,
    /// There is only the start of a long text.
    is_cut: bool,
}

pub(super) enum Next {
    Start,
    /// What the server calls the place.
    Cursor(Vec<u8>),
    /// How many come before it.
    Index(usize),
}

impl Reader {
    fn new(browse: Browse, offset: usize) -> Self {
        // These can be read from anywhere. Everything else is only found by going through it.
        let is_indexed = matches!(&browse, Browse::Value { kind: KeyKind::List | KeyKind::SortedSet, .. });
        let (position, next) = if is_indexed { (offset, Next::Index(offset)) } else { (0, Next::Start) };
        Self { browse, position, left: VecDeque::new(), next: Some(next), is_cut: false }
    }

    fn is_done(&self) -> bool {
        self.left.is_empty() && self.next.is_none()
    }
}

fn columns(browse: &Browse) -> Vec<Column> {
    use ValueKind::{Json, Number, Text};
    match browse {
        Browse::Keys { .. } => vec![column("key", Text), column("type", Text), column("ttl", Number)],
        Browse::Value { kind, .. } => match kind {
            KeyKind::String => vec![column("value", Text)],
            KeyKind::Json => vec![column("value", Json)],
            KeyKind::Hash => vec![column("field", Text), column("value", Text)],
            KeyKind::List => vec![column("index", Number), column("value", Text)],
            KeyKind::Set => vec![column("member", Text)],
            KeyKind::SortedSet => vec![column("member", Text), column("score", Number)],
            KeyKind::Stream => vec![column("id", Text), column("fields", Json)],
        },
    }
}

impl Connection {
    /// Passes the rows of `window` to the sink. Returns whether there can be more after them.
    pub async fn browse(&mut self, browse: &Browse, window: Window, sink: &mut dyn Sink) -> Result<bool> {
        // One that is done would hide what is new since then.
        let left_here =
            |reader: &Reader| reader.browse == *browse && reader.position == window.offset && !reader.is_done();
        let mut reader = match self.reader.take().filter(left_here) {
            Some(reader) => reader,
            None => Reader::new(browse.clone(), window.offset),
        };
        sink.begin(columns(browse))?;
        let (started, mut count) = (Instant::now(), 0);
        while !reader.is_done() {
            if window.limit.is_some_and(|limit| count >= limit) && !reader.left.is_empty() {
                break;
            }
            if let Some(row) = reader.left.pop_front() {
                if reader.position >= window.offset {
                    sink.row(row)?;
                    count += 1;
                }
                reader.position += 1;
                continue;
            }
            if window.limit.is_some() && started.elapsed() > PAGE_TIME {
                if count == 0 {
                    let seconds = PAGE_TIME.as_secs();
                    self.notices.push(format!("Nothing found in {seconds} seconds. The next page goes on searching."));
                }
                break;
            }
            let wanted = window.limit.map_or(STEP, |limit| (limit - count.min(limit) + 1).min(STEP));
            self.step(&mut reader, wanted, window.limit.is_none()).await?;
        }
        let has_more = !reader.is_done() || reader.is_cut;
        self.reader = Some(reader);
        Ok(has_more)
    }

    /// Reads the next rows. `wanted` is how many are of use, as far as that matters.
    async fn step(&mut self, reader: &mut Reader, wanted: usize, whole: bool) -> Result<()> {
        let Some(next) = reader.next.take() else { return Ok(()) };
        let (rows, next) = match &reader.browse {
            Browse::Keys { pattern, kind } => self.keys(pattern, *kind, next).await?,
            Browse::Value { key, kind } => match kind {
                KeyKind::String => {
                    let (value, is_cut) = self.string(key, whole).await?;
                    reader.is_cut = is_cut;
                    (vec![vec![value]], None)
                }
                KeyKind::Json => (vec![vec![rows::cell(self.call(&[b"JSON.GET", key.as_slice()]).await?)]], None),
                KeyKind::Hash => {
                    self.scan(&[b"HSCAN", key], next, &[]).await.map(|(parts, next)| (pairs(parts), next))?
                }
                KeyKind::Set => {
                    let (members, next) = self.scan(&[b"SSCAN", key], next, &[]).await?;
                    (members.into_iter().map(|member| vec![rows::cell(member)]).collect(), next)
                }
                KeyKind::List | KeyKind::SortedSet => self.range(key, *kind, next, wanted).await?,
                KeyKind::Stream => self.entries(key, next, wanted).await?,
            },
        };
        reader.left.extend(rows);
        reader.next = next;
        Ok(())
    }

    /// One step of `SCAN`, `HSCAN` or `SSCAN`.
    pub(super) async fn scan(
        &mut self,
        command: &[&[u8]],
        next: Next,
        options: &[&[u8]],
    ) -> Result<(Vec<Reply>, Option<Next>)> {
        let cursor = if let Next::Cursor(cursor) = next { cursor } else { b"0".into() };
        // The servers of a cluster each have a part of the keys, and one comes after the other. Which one it is
        // stands behind the cursor.
        let primaries = self.cluster.iter().filter(|_| command == [b"SCAN"]).flat_map(Cluster::primaries);
        let places: Vec<Place> = primaries.map(|node| node.place.clone()).collect();
        let (cursor, at) = match cursor.iter().position(|byte| *byte == b'@') {
            Some(end) => (cursor[..end].to_vec(), String::from_utf8_lossy(&cursor[end + 1..]).parse().unwrap_or(0)),
            None => (cursor, 0),
        };
        let step = STEP.to_string();
        let mut arguments = command.to_vec();
        arguments.extend([cursor.as_slice(), b"COUNT", step.as_bytes()]);
        arguments.extend(options);
        let arguments = [arguments.into_iter().map(<[u8]>::to_vec).collect()];
        let reply = self.send_to(places.get(at), &arguments).await?.pop().unwrap_or(Reply::Nil);
        let mut parts = reply.accepted()?.into_list().into_iter();
        let cursor = parts.next().map(Reply::into_bytes).unwrap_or_default();
        let found = parts.next().map(Reply::into_list).unwrap_or_default();
        let is_end = cursor.is_empty() || cursor == b"0";
        let next = match is_end {
            false if places.is_empty() => Some(cursor),
            false => Some([&cursor, format!("@{at}").as_bytes()].concat()),
            true => (at + 1 < places.len()).then(|| format!("0@{}", at + 1).into_bytes()),
        };
        Ok((found, next.map(Next::Cursor)))
    }

    async fn keys(&mut self, pattern: &str, kind: Option<KeyKind>, next: Next) -> Result<Rows> {
        let (mut keys, next) = if is_pattern(pattern) {
            let mut options: Vec<&[u8]> = Vec::new();
            if !pattern.is_empty() {
                options.extend([b"MATCH", pattern.as_bytes()]);
            }
            // Before Redis 6 the types are only compared below.
            if let Some(kind) = kind.filter(|_| self.is_modern) {
                options.extend([b"TYPE", kind.type_name().as_bytes()]);
            }
            let (found, next) = self.scan(&[b"SCAN"], next, &options).await?;
            (found.into_iter().map(Reply::into_bytes).collect(), next)
        } else {
            (vec![pattern.as_bytes().to_vec()], None)
        };
        // While the server makes room for more keys, it can name one twice.
        let mut seen = HashSet::new();
        keys.retain(|key| seen.insert(key.clone()));

        let facts = keys.iter().flat_map(|key| {
            let about = |command: &[u8]| vec![command.to_vec(), key.clone()];
            [about(b"TYPE"), about(b"PTTL")]
        });
        let mut facts = self.send(&facts.collect::<Vec<_>>()).await?.into_iter();
        let mut rows = Vec::with_capacity(keys.len());
        for key in keys {
            let (Some(name), Some(rest)) = (facts.next(), facts.next()) else { break };
            let (name, rest) = (name.accepted()?.into_text(), rest.accepted()?.into_text());
            // The key may be gone by now.
            if name == "none" || kind.is_some_and(|kind| kind.type_name() != name) {
                continue;
            }
            let seconds = rest.parse::<i64>().ok().filter(|rest| *rest >= 0).map(|rest| (rest + 999) / 1000);
            let seconds = seconds.map_or(Value::Null, |seconds| Value::Number(seconds.to_string()));
            rows.push(vec![rows::text(key), Value::Text(name), seconds]);
        }
        Ok((rows, next))
    }

    /// Groups keys by their names, from where the last call has ended. Returns where to go on, if
    /// there are more. That the server can name a key twice does not matter here.
    pub async fn folders(&mut self, from: Option<Vec<u8>>) -> Result<(Folder, Option<Vec<u8>>)> {
        let started = Instant::now();
        let mut found = Folder::default();
        let mut next = from.map_or(Next::Start, Next::Cursor);
        loop {
            let (keys, rest) = self.scan(&[b"SCAN"], next, &[]).await?;
            keys.into_iter().for_each(|key| found.add(&key.into_bytes()));
            next = match rest {
                Some(Next::Cursor(cursor)) if found.keys >= MAX_GROUPED || started.elapsed() > PAGE_TIME => {
                    return Ok((found, Some(cursor)));
                }
                Some(next) => next,
                None => return Ok((found, None)),
            };
        }
    }

    pub async fn facts(&mut self, key: &[u8], kind: KeyKind) -> Result<KeyFacts> {
        // The server only looks at a few parts to estimate the memory, so this is quick.
        let about = [Some("PTTL"), Some("MEMORY USAGE"), kind.length_command()].into_iter().flatten();
        let command = |name: &str| name.split(' ').map(|word| word.as_bytes().to_vec()).chain([key.to_vec()]).collect();
        let mut replies = self.send(&about.map(command).collect::<Vec<_>>()).await?.into_iter();
        let rest = replies.next().unwrap_or(Reply::Nil).accepted()?.into_text().parse::<i64>().unwrap_or_default();
        if rest == -2 {
            return Err(gone());
        }
        let mut number = || replies.next()?.accepted().ok()?.into_text().parse().ok();
        let (memory, length) = (number(), number());
        Ok(KeyFacts { length, memory, expiry: u64::try_from(rest).ok().map(|rest| rest.div_ceil(1000).max(1)) })
    }

    /// Also returns whether this is only the start.
    async fn string(&mut self, key: &[u8], whole: bool) -> Result<(Value, bool)> {
        let length = self.call(&[b"STRLEN", key]).await?.into_text().parse::<usize>().unwrap_or_default();
        if whole || length <= MAX_SHOWN {
            let value = self.call(&[b"GET", key]).await?;
            return if value == Reply::Nil { Err(gone()) } else { Ok((rows::cell(value), false)) };
        }
        let end = (MAX_SHOWN - 1).to_string();
        let mut start = self.call(&[b"GETRANGE", key, b"0", end.as_bytes()]).await?.into_bytes();
        // The end can be in the middle of a character.
        if let Err(error) = std::str::from_utf8(&start)
            && error.error_len().is_none()
        {
            start.truncate(error.valid_up_to());
        }
        self.notices.push(format!("This is only the start of the value, which has {length} bytes. An export has all."));
        Ok((rows::text(start), true))
    }

    async fn range(&mut self, key: &[u8], kind: KeyKind, next: Next, wanted: usize) -> Result<Rows> {
        let start = if let Next::Index(index) = next { index } else { 0 };
        let (first, last) = (start.to_string(), (start + wanted - 1).to_string());
        let (first, last) = (first.as_bytes(), last.as_bytes());
        let rows: Vec<Vec<Value>> = if kind == KeyKind::List {
            let values = self.call(&[b"LRANGE", key, first, last]).await?.into_list();
            let index = |at: usize| Value::Number((start + at).to_string());
            values.into_iter().enumerate().map(|(at, value)| vec![index(at), rows::cell(value)]).collect()
        } else {
            let members = self.call(&[b"ZRANGE", key, first, last, b"WITHSCORES"]).await?.into_list();
            // Old servers send the scores as text, and all in one list.
            let is_nested = matches!(members.first(), Some(Reply::List(_)));
            let flat = if is_nested { members.into_iter().flat_map(Reply::into_list).collect() } else { members };
            let mut rows = pairs(flat);
            for score in rows.iter_mut().filter_map(|row| row.get_mut(1)) {
                *score = Value::Number(score.display().unwrap_or_default());
            }
            rows
        };
        let next = (rows.len() == wanted).then_some(Next::Index(start + wanted));
        Ok((rows, next))
    }

    /// The entries of a stream. The newest come first, as they are of most interest.
    async fn entries(&mut self, key: &[u8], next: Next, wanted: usize) -> Result<Rows> {
        let end = if let Next::Cursor(id) = next { id } else { b"+".into() };
        let count = wanted.to_string();
        let found =
            self.call(&[b"XREVRANGE", key, end.as_slice(), b"-", b"COUNT", count.as_bytes()]).await?.into_list();
        let is_full = found.len() == wanted;
        let mut rows = Vec::with_capacity(found.len());
        let mut last = None;
        for found in found {
            let (id, fields) = entry(found);
            last = before(&id);
            rows.push(vec![Value::Text(id), fields]);
        }
        Ok((rows, last.filter(|_| is_full).map(Next::Cursor)))
    }
}

type Rows = (Vec<Vec<Value>>, Option<Next>);

fn pairs(flat: Vec<Reply>) -> Vec<Vec<Value>> {
    let mut cells = flat.into_iter().map(rows::cell);
    std::iter::from_fn(|| Some(vec![cells.next()?, cells.next()?])).collect()
}

/// The id of an entry of a stream, and its fields as JSON. The same field can be there twice.
pub fn entry(reply: Reply) -> (String, Value) {
    let mut parts = reply.into_list().into_iter();
    let id = parts.next().map(Reply::into_text).unwrap_or_default();
    let texts = parts.next().map(Reply::into_list).unwrap_or_default().into_iter();
    let mut texts = texts.map(|text| rows::cell(text).display().unwrap_or_default());
    let fields = std::iter::from_fn(|| Some((texts.next()?, Node::String(texts.next()?))));
    (id, Value::Text(Node::Map(fields.collect()).to_json()))
}

/// The largest id below this one. Redis 6.2 has a sign for that, but older servers do not.
fn before(id: &str) -> Option<Vec<u8>> {
    let (time, number) = id.split_once('-')?;
    let (time, number) = (time.parse::<u64>().ok()?, number.parse::<u64>().ok()?);
    let (time, number) = match number.checked_sub(1) {
        Some(number) => (time, number),
        None => (time.checked_sub(1)?, u64::MAX),
    };
    Some(format!("{time}-{number}").into_bytes())
}

pub fn gone() -> DbError {
    DbError::query("The key does not exist any more")
}
