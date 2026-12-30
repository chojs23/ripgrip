//! Listens to channels, and sends messages through them.
//!
//! In a cluster, some channels belong to a part of the servers (`SSUBSCRIBE`). These are left out,
//! as a connection leads to a single server.

use std::{
    convert::Infallible,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use jiff::{Timestamp, tz::TimeZone};
use tokio::{
    io::{AsyncBufRead, AsyncWriteExt as _, BufReader},
    time::interval,
};

use super::{
    Connection, connection_error,
    protocol::{self, Reply},
    rows::{self, column},
    write_down,
};
use crate::{
    DbError, Result, ResultSet, Value, ValueKind,
    channels::{Heard, Message},
    keys::is_pattern,
};

/// A channel can be silent for hours. This keeps the way to the server open, and finds out if it is
/// gone.
const PING_EVERY: Duration = Duration::from_secs(30);

const MAX_CHANNELS: usize = 1000;

impl Connection {
    /// Listens until the connection ends, and returns the reason.
    pub async fn listen(&mut self, names: &[Vec<u8>], on_heard: impl FnMut(Heard) + Send) -> DbError {
        match self.try_listen(names, on_heard).await {
            Ok(never) => match never {},
            Err(error) => error,
        }
    }

    async fn try_listen(&mut self, names: &[Vec<u8>], on_heard: impl FnMut(Heard) + Send) -> Result<Infallible> {
        // A connection that listens does nothing else, so it does not come back.
        let mut wire = self.take(&self.home.clone()).await?.wire;
        let (patterns, channels): (Vec<_>, Vec<_>) =
            names.iter().cloned().partition(|name| is_pattern(&String::from_utf8_lossy(name)));
        let command = |(name, names): (&str, Vec<Vec<u8>>)| {
            (!names.is_empty()).then(|| [vec![name.as_bytes().to_vec()], names].concat())
        };
        let commands: Vec<_> =
            [("SUBSCRIBE", channels), ("PSUBSCRIBE", patterns)].into_iter().filter_map(command).collect();
        let mut packet = Vec::new();
        commands.iter().for_each(|command| protocol::write(&mut packet, command));
        wire.write_all(&packet).await.map_err(connection_error)?;
        wire.flush().await.map_err(connection_error)?;
        if let Some(log) = &self.log {
            write_down(log, &commands, &Ok(Vec::new()), Instant::now());
        }

        // Reading must go on where it was after each ping, or half a message would be lost.
        let (reader, mut writer) = tokio::io::split(wire);
        let mut reader = BufReader::new(reader);
        let is_alive = AtomicBool::new(true);
        let mut reading = std::pin::pin!(hear(&mut reader, &is_alive, on_heard));
        let mut pings = interval(PING_EVERY);
        // The first one is due at once.
        pings.tick().await;
        let mut ping = Vec::new();
        protocol::write(&mut ping, &["PING"]);
        loop {
            tokio::select! {
                ended = &mut reading => return ended,
                _ = pings.tick() => {
                    if !is_alive.swap(false, Ordering::Relaxed) {
                        return Err(connection_error("The server does not answer any more"));
                    }
                    writer.write_all(&ping).await.map_err(connection_error)?;
                    writer.flush().await.map_err(connection_error)?;
                }
            }
        }
    }

    /// The channels that somebody listens to, with how many do. Those who listen to a pattern are
    /// not counted, as the server does not tell which channels they mean.
    pub async fn channels(&mut self) -> Result<ResultSet> {
        // A server of a cluster only knows its own listeners, but passes on the messages for all.
        let found = self.ask_all(&["PUBSUB", "CHANNELS"]).await?.into_iter();
        let mut names: Vec<Vec<u8>> = found.flat_map(|(_, names)| names.into_list()).map(Reply::into_bytes).collect();
        names.sort_unstable();
        names.dedup();
        let has_more = names.len() > MAX_CHANNELS;
        names.truncate(MAX_CHANNELS);
        let mut rows = Vec::with_capacity(names.len());
        if !names.is_empty() {
            let command = [vec![b"PUBSUB".to_vec(), b"NUMSUB".to_vec()], names.clone()].concat();
            let mut totals = vec![0; names.len()];
            for (_, counts) in self.ask_all(&command).await? {
                let counts = counts.into_list().into_iter().skip(1).step_by(2);
                for (total, count) in totals.iter_mut().zip(counts) {
                    *total += count.into_text().parse::<u64>().unwrap_or_default();
                }
            }
            let row = |(name, total): (_, u64)| vec![rows::text(name), Value::Number(total.to_string())];
            rows.extend(names.into_iter().zip(totals).map(row));
        }
        let columns = vec![column("channel", ValueKind::Text), column("listeners", ValueKind::Number)];
        Ok(ResultSet { columns, rows, has_more, ..ResultSet::default() })
    }

    /// Returns how many have got the message.
    pub async fn publish(&mut self, channel: &[u8], text: &str) -> Result<u64> {
        let command = [b"PUBLISH".to_vec(), channel.to_vec(), text.as_bytes().to_vec()];
        self.check(&command).await?;
        Ok(self.call(&command).await?.into_text().parse().unwrap_or_default())
    }
}

async fn hear(
    reader: &mut (impl AsyncBufRead + Unpin + Send),
    is_alive: &AtomicBool,
    mut on_heard: impl FnMut(Heard) + Send,
) -> Result<Infallible> {
    loop {
        let reply = protocol::read_push(reader).await?.accepted()?;
        is_alive.store(true, Ordering::Relaxed);
        let mut parts = reply.into_list();
        let kind = if parts.is_empty() { String::new() } else { parts.remove(0).into_text() };
        // Before the channel, a message can have the pattern that it was found with. All else is the
        // answer to a ping.
        match (kind.as_str(), parts.pop(), parts.pop()) {
            ("message" | "pmessage", Some(text), Some(channel)) => {
                let time = Timestamp::now().to_zoned_datetime(TimeZone::system()).strftime("%H:%M:%S%.3f").to_string();
                on_heard(Heard::Message(Message { time, channel: rows::cell(channel), text: rows::cell(text) }));
            }
            ("subscribe" | "psubscribe", ..) => on_heard(Heard::Subscribed),
            _ => {}
        }
    }
}
