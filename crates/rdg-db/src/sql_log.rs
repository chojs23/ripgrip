//! All statements of this run, also those that the app needs for itself.
//!
//! They are only in memory. The values in them can be those of customers, and a file with all of
//! them would be there without anybody knowing.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use jiff::{Timestamp, tz::TimeZone};
use uuid::Uuid;

use crate::{DataSource, DbError, Engine, ErrorKind, history::names_a_password};

const KEPT: usize = 2000;
/// Letters of a statement. An import has megabytes of values in each.
pub(crate) const LENGTH: usize = 10_000;

#[derive(Debug, Clone)]
pub struct LogEntry {
    pub started: SystemTime,
    pub took: Duration,
    pub source: Uuid,
    pub source_name: Arc<str>,
    pub engine: Engine,
    pub sql: String,
    /// The number of rows if there is one, or what went wrong.
    pub ended: Result<Option<u64>, String>,
}

/// Cloning it gives another handle to the same entries.
#[derive(Clone, Default)]
pub struct SqlLog(Arc<Mutex<VecDeque<LogEntry>>>);

impl SqlLog {
    /// The newest comes first.
    pub fn entries(&self) -> Vec<LogEntry> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).iter().cloned().collect()
    }

    fn add(&self, entry: LogEntry) {
        let mut entries = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        entries.push_front(entry);
        entries.truncate(KEPT);
    }
}

/// Writes down what one session does.
#[derive(Clone)]
pub(crate) struct SessionLog {
    log: SqlLog,
    source: Uuid,
    source_name: Arc<str>,
    engine: Engine,
}

impl SessionLog {
    pub fn new(log: SqlLog, source: &DataSource) -> Self {
        Self { log, source: source.id, source_name: source.title().into(), engine: source.engine }
    }

    pub fn add(&self, sql: &str, started: Instant, ended: Result<Option<u64>, &DbError>) {
        let took = started.elapsed();
        // That a statement is wrong is not a problem of the app. A lost connection can be one.
        if let Err(error) = ended
            && !matches!(error.kind, ErrorKind::Query | ErrorKind::Cancelled)
        {
            log::warn!("{} {}: {}", self.engine.label(), self.source_name, error.message);
        }
        let end = sql.char_indices().nth(LENGTH).map(|(end, _)| end);
        let kept = &sql[..end.unwrap_or(sql.len())];
        let sql = match names_a_password(kept, self.engine.dialect()) {
            true => format!("{} …", kept.split_whitespace().next().unwrap_or_default()),
            false if end.is_some() => format!("{kept} …"),
            false => kept.to_owned(),
        };
        self.log.add(LogEntry {
            started: SystemTime::now().checked_sub(took).unwrap_or(SystemTime::UNIX_EPOCH),
            took,
            source: self.source,
            source_name: self.source_name.clone(),
            engine: self.engine,
            sql,
            ended: ended.map_err(|error| error.message.clone()),
        });
    }
}

/// Such as `2026-12-26 09:30:00`, where the user is.
pub fn local_time(time: SystemTime) -> String {
    let time = Timestamp::try_from(time).unwrap_or(Timestamp::UNIX_EPOCH);
    time.to_zoned_datetime(TimeZone::system()).strftime("%Y-%m-%d %H:%M:%S").to_string()
}
