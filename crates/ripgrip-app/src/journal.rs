//! What the sessions of a tab have done since it was opened, for the output panel.

use std::{
    sync::Arc,
    time::{Duration, SystemTime},
};

use gpui_kit::{Context, Entity, Task, prelude::*};
use ripgrip_db::{Answer, DataSource, Engine, LogStep, loggable, undo::Kept};
use tokio::sync::mpsc;

use crate::{
    backend::Stopper,
    language::{counted, message, time_span, tr},
    log_lines::{LogKind, LogLines},
};

/// Something that a session tells about itself.
pub enum Note {
    Connected(Duration),
    /// It could not connect.
    Refused(String),
    /// The connection was lost while there was nothing to do.
    Lost(String),
    /// Nobody has used the connection for so long.
    Closed(Duration),
    /// The user has ended it.
    Left,
    Step(LogStep),
    /// What there is to undo of the last statement.
    Kept(Kept),
    /// What the user has asked for did not work. That can be before a statement gets to the server,
    /// such as one that changes something in a data source that is only for reading.
    Failed {
        sql: Option<String>,
        message: String,
    },
}

/// How many notes are written down before the window is drawn again.
const BATCH: usize = 1000;

/// Writes down what one session does, from any thread.
#[derive(Clone)]
pub struct Writer {
    author: Arc<Author>,
    notes: mpsc::UnboundedSender<Entry>,
}

/// The time is that of the note, as the window may only get to it later.
type Entry = (Arc<Author>, SystemTime, Note);

struct Author {
    /// The name of the data source.
    place: String,
    engine: Engine,
    stopper: Stopper,
}

impl Writer {
    pub fn write(&self, note: Note) {
        // Nobody reads it any more once the tab is closed.
        let _ = self.notes.send((self.author.clone(), SystemTime::now(), note));
    }
}

pub struct Journal {
    pub lines: Entity<LogLines>,
    /// The sessions that run a statement now.
    running: Vec<Arc<Author>>,
    /// The time that the last statement took.
    pub took: Option<Duration>,
    /// The error in the last line, until the one who asked hears about it.
    error: Option<String>,
    notes: mpsc::UnboundedSender<Entry>,
    _listener: Task<()>,
}

impl Journal {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let (sender, mut notes) = mpsc::unbounded_channel();
        let listener = cx.spawn(async move |journal, cx| {
            let mut batch = Vec::new();
            while notes.recv_many(&mut batch, BATCH).await > 0 {
                let read = |journal: &mut Self, cx: &mut Context<Self>| {
                    batch.drain(..).for_each(|(author, at, note)| journal.add(&author, at, note, cx));
                    cx.notify();
                };
                if journal.update(cx, read).is_err() {
                    break;
                }
            }
        });
        let lines = cx.new(|_| LogLines::default());
        Self { lines, running: Vec::new(), took: None, error: None, notes: sender, _listener: listener }
    }

    /// For one more session.
    pub fn writer(&self, source: &DataSource, stopper: Stopper) -> Writer {
        let author = Author { place: source.title(), engine: source.engine, stopper };
        Writer { author: Arc::new(author), notes: self.notes.clone() }
    }

    pub fn is_running(&self) -> bool {
        !self.running.is_empty()
    }

    /// Stops what runs now.
    pub fn stop(&self) {
        self.running.iter().for_each(|author| author.stopper.cancel());
    }

    fn add(&mut self, author: &Arc<Author>, now: SystemTime, note: Note, cx: &mut Context<Self>) {
        let (at, kind, text) = match note {
            Note::Connected(took) => (now, LogKind::Info, tr!("connected {took}", took = taken(took))),
            Note::Refused(message) => (now, LogKind::Error, message),
            // What comes next is not about this, so it is told even if it says the same.
            Note::Lost(message) => {
                return self.add_error(now, &message, cx);
            }
            Note::Closed(rest) => {
                (now, LogKind::Info, tr!("disconnected after {time} without use", time = time_span(rest.as_secs())))
            }
            Note::Left => (now, LogKind::Info, tr!("disconnected").into()),
            Note::Failed { sql, message } => {
                let said = self.error.take();
                // The server has said it already.
                if said.as_ref().is_some_and(|said| message.contains(said)) {
                    return;
                }
                // This can also be the reason for what the server has said about the statement above.
                if let Some(sql) = sql.filter(|_| said.is_none()) {
                    self.add_statement(author, now, &loggable(&sql, author.engine), cx);
                }
                return self.add_error(now, &message, cx);
            }
            Note::Kept(kept) => (now, LogKind::Info, about_kept(&kept)),
            Note::Step(LogStep::Notice(text)) => (now, LogKind::Info, text),
            Note::Step(LogStep::Started { at, sql }) => {
                self.running.push(author.clone());
                return self.add_statement(author, at, &sql, cx);
            }
            Note::Step(LogStep::Ended { at, took, answer }) => {
                self.running.retain(|other| !Arc::ptr_eq(other, author));
                self.took = Some(took);
                match answer {
                    Ok(answer) => (at, LogKind::Info, told(&answer, took)),
                    Err(message) => (at, LogKind::Error, message),
                }
            }
        };
        if kind == LogKind::Error {
            self.add_error(at, &text, cx);
            self.error = Some(text);
            return;
        }
        self.error = None;
        self.lines.update(cx, |lines, cx| lines.add(at, kind, &text, cx));
    }

    /// What the app itself says is in the language of the user. What a server says stays as it is.
    fn add_error(&self, at: SystemTime, text: &str, cx: &mut Context<Self>) {
        self.lines.update(cx, |lines, cx| lines.add(at, LogKind::Error, &message(text), cx));
    }

    fn add_statement(&mut self, author: &Author, at: SystemTime, sql: &str, cx: &mut Context<Self>) {
        self.error = None;
        self.lines.update(cx, |lines, cx| lines.add_statement(at, &author.place, sql, author.engine, cx));
    }
}

fn taken(time: Duration) -> String {
    tr!("in {time} ms", time = time.as_millis())
}

fn about_kept(kept: &Kept) -> String {
    match kept {
        Kept::Rows { count, missed } => {
            let text = tr!("{rows} kept for undo", rows = counted(*count, "row"));
            match missed {
                0 => text,
                _ => format!("{text}. {}", tr!("{rows} more changed at the same time", rows = counted(*missed, "row"))),
            }
        }
        Kept::Nothing(reason) => tr!("This cannot be undone: {reason}", reason = message(reason)),
    }
}

fn told(answer: &Answer, time: Duration) -> String {
    let took = taken(time);
    match answer {
        Answer::Done => tr!("completed {took}", took),
        Answer::Affected(rows) => tr!("{rows} affected {took}", rows = counted(*rows, "row"), took),
        Answer::Rows { counts, offset, waited } => {
            let parts = tr!(
                "(execution: {execution} ms, fetching: {fetching} ms)",
                execution = waited.as_millis(),
                fetching = time.saturating_sub(*waited).as_millis()
            );
            let line = |count: &u64| {
                let (rows, first) = (counted(*count, "row"), offset + 1);
                format!("{} {parts}", tr!("{rows} retrieved starting from {first} {took}", rows, first, took))
            };
            counts.iter().map(line).collect::<Vec<_>>().join("\n")
        }
    }
}
