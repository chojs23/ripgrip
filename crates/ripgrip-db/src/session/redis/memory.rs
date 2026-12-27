//! Measures how much memory the keys take.

use std::time::{Duration, Instant};

use super::{Connection, browse::Next, protocol::Reply};
use crate::{
    Result,
    key_memory::{KeyMemory, MeasuredKey},
    keys::KeyKind,
};

/// The user sees how far it is after each of these.
const STEP_TIME: Duration = Duration::from_secs(1);

impl Connection {
    /// Goes on with what is known already, for a moment or until `most` keys are measured.
    pub async fn measure(&mut self, memory: KeyMemory, most: u64) -> Result<KeyMemory> {
        let log = self.log.clone();
        let measured = self.measure_step(memory, most).await;
        self.log = log;
        measured
    }

    async fn measure_step(&mut self, mut memory: KeyMemory, most: u64) -> Result<KeyMemory> {
        let started = Instant::now();
        memory.total = self.call(&["DBSIZE"]).await?.into_text().parse().unwrap_or_default();
        loop {
            let from = memory.next.take().map_or(Next::Start, Next::Cursor);
            let (keys, next) = self.scan(&[b"SCAN"], from, &[]).await?;
            self.measure_keys(keys.into_iter().map(Reply::into_bytes).collect(), &mut memory).await?;
            // The other commands are the same, only with other keys. Thousands of them would bury the log.
            self.log = None;
            let Some(Next::Cursor(cursor)) = next else {
                memory.is_complete = true;
                break;
            };
            memory.next = Some(cursor);
            if memory.all.keys >= most || started.elapsed() > STEP_TIME {
                break;
            }
        }
        memory.tidy();
        self.count_parts(&mut memory).await?;
        Ok(memory)
    }

    async fn measure_keys(&mut self, keys: Vec<Vec<u8>>, memory: &mut KeyMemory) -> Result<()> {
        let facts = keys.iter().flat_map(|key| {
            // The server only looks at a few parts of a large key to estimate its memory, so this is quick.
            let about = |command: &[&[u8]]| command.iter().map(|word| word.to_vec()).chain([key.clone()]).collect();
            [about(&[b"TYPE"]), about(&[b"PTTL"]), about(&[b"MEMORY", b"USAGE"])]
        });
        let mut facts = self.send(&facts.collect::<Vec<_>>()).await?.into_iter();
        for name in keys {
            let (Some(type_name), Some(rest), Some(bytes)) = (facts.next(), facts.next(), facts.next()) else { break };
            let (type_name, rest) = (type_name.accepted()?.into_text(), rest.accepted()?.into_text());
            // The key may be gone by now.
            let Ok(bytes) = bytes.accepted()?.into_text().parse() else { continue };
            let expiry = rest.parse::<u64>().ok().map(|rest| rest.div_ceil(1000));
            memory.add(MeasuredKey { name, type_name, bytes, length: None, expiry });
        }
        Ok(())
    }

    /// Only the largest keys are worth another command each.
    async fn count_parts(&mut self, memory: &mut KeyMemory) -> Result<()> {
        let command = |key: &MeasuredKey| {
            let kind = KeyKind::from_type_name(&key.type_name).filter(|kind| !kind.is_single())?;
            Some(vec![kind.length_command()?.into(), key.name.clone()])
        };
        let unknown = memory.largest.iter_mut().filter(|key| key.length.is_none());
        let (keys, commands): (Vec<_>, Vec<_>) =
            unknown.filter_map(|key| Some((command(key)?, key))).map(|(c, k)| (k, c)).unzip();
        if commands.is_empty() {
            return Ok(());
        }
        for (key, length) in keys.into_iter().zip(self.send(&commands).await?) {
            key.length = length.accepted().ok().and_then(|length| length.into_text().parse().ok());
        }
        Ok(())
    }
}
