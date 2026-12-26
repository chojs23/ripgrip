//! Reads the groups of a stream.

use std::collections::HashMap;

use super::{
    Connection,
    browse::entry,
    protocol::Reply,
    rows::{self, column},
};
use crate::{Column, Result, ResultSet, Value, ValueKind, stream_groups::StreamGroups};

/// How many pending entries to show. Those after them are only in the number of the group.
const MAX_PENDING: usize = 500;

impl Connection {
    /// `wanted` is the group to look into. If there is none of this name, that is the first one.
    pub async fn stream_groups(&mut self, key: &[u8], wanted: Option<&[u8]>) -> Result<StreamGroups> {
        let groups = self.call(&[b"XINFO".as_slice(), b"GROUPS", key]).await?.into_list();
        let groups: Vec<_> = groups.into_iter().map(parts).collect();
        let names: Vec<Vec<u8>> = groups.iter().map(|group| bytes(group, "name")).collect();
        let group = names.iter().find(|name| Some(name.as_slice()) == wanted).or(names.first()).cloned();
        let columns = [
            ("name", "group", ValueKind::Text),
            ("consumers", "consumers", ValueKind::Number),
            ("pending", "pending", ValueKind::Number),
            ("last-delivered-id", "last id", ValueKind::Text),
            // Only Redis 7 and later count these.
            ("entries-read", "read", ValueKind::Number),
            ("lag", "waiting", ValueKind::Number),
        ];
        let groups = table(&columns, groups);
        let Some(name) = group else { return Ok(StreamGroups { groups, ..StreamGroups::default() }) };

        let consumers = self.call(&[b"XINFO".as_slice(), b"CONSUMERS", key, &name]).await?.into_list();
        let consumers = consumers.into_iter().map(|consumer| {
            let mut consumer = parts(consumer);
            if let Some(idle) = consumer.get_mut("idle") {
                *idle = seconds(idle.clone());
            }
            consumer
        });
        let columns = [
            ("name", "consumer", ValueKind::Text),
            ("pending", "pending", ValueKind::Number),
            ("idle", "idle seconds", ValueKind::Number),
        ];
        let consumers = table(&columns, consumers.collect());
        let pending = self.pending(key, &name).await?;
        Ok(StreamGroups { groups, group: Some(name), consumers, pending })
    }

    async fn pending(&mut self, key: &[u8], group: &[u8]) -> Result<ResultSet> {
        let most = (MAX_PENDING + 1).to_string();
        let mut found =
            self.call(&[b"XPENDING".as_slice(), key, group, b"-", b"+", most.as_bytes()]).await?.into_list();
        let has_more = found.len() > MAX_PENDING;
        found.truncate(MAX_PENDING);
        let mut rows: Vec<Vec<Value>> = Vec::with_capacity(found.len());
        for reply in found {
            let mut parts = reply.into_list().into_iter();
            let mut next = || parts.next().unwrap_or(Reply::Nil);
            rows.push(vec![rows::cell(next()), rows::cell(next()), rows::cell(seconds(next())), rows::cell(next())]);
        }
        let read = |row: &Vec<Value>| {
            let id = row[0].display().unwrap_or_default().into_bytes();
            vec![b"XRANGE".to_vec(), key.to_vec(), id.clone(), id]
        };
        let entries = self.send(&rows.iter().map(read).collect::<Vec<_>>()).await?;
        for (row, reply) in rows.iter_mut().zip(entries) {
            // An entry can be deleted while it is pending.
            row.push(reply.accepted()?.into_list().into_iter().next().map_or(Value::Null, |found| entry(found).1));
        }
        let columns = vec![
            column("id", ValueKind::Text),
            column("consumer", ValueKind::Text),
            column("idle seconds", ValueKind::Number),
            column("deliveries", ValueKind::Number),
            column("fields", ValueKind::Json),
        ];
        Ok(ResultSet { columns, rows, has_more, ..ResultSet::default() })
    }
}

type Parts = HashMap<String, Reply>;

/// Old servers send names and values in one list, and new ones as pairs.
fn parts(reply: Reply) -> Parts {
    let mut flat = reply.into_list().into_iter();
    std::iter::from_fn(|| Some((flat.next()?.into_text(), flat.next()?))).collect()
}

fn bytes(parts: &Parts, name: &str) -> Vec<u8> {
    parts.get(name).cloned().map(Reply::into_bytes).unwrap_or_default()
}

fn seconds(millis: Reply) -> Reply {
    Reply::Number((millis.into_text().parse::<u64>().unwrap_or_default() / 1000).to_string())
}

fn table(columns: &[(&str, &str, ValueKind)], rows: Vec<Parts>) -> ResultSet {
    let names: Vec<Column> = columns.iter().map(|(_, name, kind)| column(name, *kind)).collect();
    let row = |mut parts: Parts| {
        columns.iter().map(|(name, ..)| parts.remove(*name).map_or(Value::Null, rows::cell)).collect()
    };
    ResultSet { columns: names, rows: rows.into_iter().map(row).collect(), ..ResultSet::default() }
}
