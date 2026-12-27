//! All statements of this run, also those that the app needs for itself.
//!
//! They are only in memory. The values in them can be those of customers, and a file with all of
//! them would be there without anybody knowing.

use std::{
    borrow::Cow,
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use jiff::{Timestamp, tz::TimeZone};
use ripgrip_sql::{StatementKind, statement_kind};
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
    /// The AI tool that has asked for it. `None` for the user and for the app itself.
    pub asker: Option<Arc<str>>,
    pub engine: Engine,
    pub sql: String,
    /// The number of rows if there is one, or what went wrong.
    pub ended: Result<Option<u64>, String>,
}

/// What came of a statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Rows {
        /// The number of rows of each result.
        counts: Vec<u64>,
        /// How many there are before the first one.
        offset: usize,
        /// The time until the first row was there. The rest went into reading them.
        waited: Duration,
    },
    Affected(u64),
    Done,
}

impl Answer {
    fn count(&self) -> Option<u64> {
        match self {
            Answer::Rows { counts, .. } => Some(counts.iter().sum()),
            Answer::Affected(count) => Some(*count),
            Answer::Done => None,
        }
    }
}

/// What a session tells about each statement while it works.
#[derive(Debug, Clone)]
pub enum LogStep {
    Started {
        at: SystemTime,
        sql: String,
    },
    /// The server has said this while the statement ran.
    Notice(String),
    Ended {
        at: SystemTime,
        took: Duration,
        answer: Result<Answer, String>,
    },
}

pub type OnStep = Arc<dyn Fn(LogStep) + Send + Sync>;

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
    pub asker: Option<Arc<str>>,
    pub on_step: Option<OnStep>,
}

impl SessionLog {
    pub fn new(log: SqlLog, source: &DataSource) -> Self {
        let (source, source_name, engine) = (source.id, source.title().into(), source.engine);
        Self { log, source, source_name, engine, asker: None, on_step: None }
    }

    /// Tells that a statement runs. [`Self::add`] has to follow.
    pub fn begin(&self, sql: &str, started: Instant) {
        if let Some(on_step) = &self.on_step {
            let sql = loggable(sql, self.engine).into_owned();
            on_step(LogStep::Started { at: before(started.elapsed()), sql });
        }
    }

    pub fn add(&self, sql: &str, started: Instant, ended: Result<Answer, &DbError>) {
        let (took, sql) = (started.elapsed(), loggable(sql, self.engine));
        // Servers also count rows for a statement like `SET`, where the number says nothing.
        let changes_rows = !self.engine.is_relational()
            || !matches!(ended, Ok(Answer::Affected(_)))
            || statement_kind(&sql, self.engine.dialect()) == StatementKind::Write;
        let ended = ended.map(|answer| if changes_rows { answer } else { Answer::Done });
        if let Some(on_step) = &self.on_step {
            let answer = ended.clone().map_err(|error| error.message.clone());
            on_step(LogStep::Ended { at: SystemTime::now(), took, answer });
        }
        // That a statement is wrong is not a problem of the app. A lost connection can be one.
        if let Err(error) = &ended
            && !matches!(error.kind, ErrorKind::Query | ErrorKind::Cancelled)
        {
            log::warn!("{} {}: {}", self.engine.label(), self.source_name, error.message);
        }
        self.log.add(LogEntry {
            started: before(took),
            took,
            source: self.source,
            source_name: self.source_name.clone(),
            asker: self.asker.clone(),
            engine: self.engine,
            sql: sql.into_owned(),
            ended: ended.map(|answer| answer.count()).map_err(|error| error.message.clone()),
        });
    }
}

/// The statement without what is too long, and without passwords.
pub fn loggable(sql: &str, engine: Engine) -> Cow<'_, str> {
    let end = sql.char_indices().nth(LENGTH).map(|(end, _)| end);
    let kept = &sql[..end.unwrap_or(sql.len())];
    match names_a_password(kept, engine.dialect()) {
        true => format!("{} …", kept.split_whitespace().next().unwrap_or_default()).into(),
        false if end.is_some() => format!("{kept} …").into(),
        false => kept.into(),
    }
}

fn before(time: Duration) -> SystemTime {
    SystemTime::now().checked_sub(time).unwrap_or(SystemTime::UNIX_EPOCH)
}

/// Such as `2026-12-26 09:30:00`, where the user is.
pub fn local_time(time: SystemTime) -> String {
    local(time, "%Y-%m-%d %H:%M:%S")
}

/// The same with milliseconds.
pub fn exact_time(time: SystemTime) -> String {
    local(time, "%Y-%m-%d %H:%M:%S%.3f")
}

fn local(time: SystemTime, format: &str) -> String {
    let time = Timestamp::try_from(time).unwrap_or(Timestamp::UNIX_EPOCH);
    time.to_zoned_datetime(TimeZone::system()).strftime(format).to_string()
}
