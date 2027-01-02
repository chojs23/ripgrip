//! The sessions of the AI tools. They are apart from those of the user, whose transactions and settings must not
//! mix with these.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use ripgrip_db::{
    Catalog, DataSource, DbError, ErrorKind, Finish, Plan, Reader, ResultSet, Session, Sink, one_statement,
};
use uuid::Uuid;

use crate::{Host, Wish};

/// Claude Code waits a minute for an answer.
const QUERY_TIME: Duration = Duration::from_secs(30);
const CONNECT_TIME: Duration = Duration::from_secs(25);
/// For the user to read a statement and to decide, together with connecting.
const ANSWER_TIME: Duration = Duration::from_secs(40);
/// What is then left of the minute.
const WRITE_TIME: Duration = Duration::from_secs(15);
/// The structure of a large database takes a while.
const CATALOG_TIME: Duration = Duration::from_secs(50);
/// A session that nobody uses for so long is closed, and a structure so old is read again.
const REST: Duration = Duration::from_secs(300);
/// After this, a session is asked whether it is still there.
const FRESH: Duration = Duration::from_secs(20);

pub(crate) struct Readers<H> {
    pub host: H,
    slots: Mutex<HashMap<Uuid, Arc<Slot>>>,
}

/// One session for each database, which does one thing after the other.
type Slot = tokio::sync::Mutex<State>;

#[derive(Default)]
struct State {
    opened: Option<Opened>,
    catalog: Option<(Instant, DataSource, Arc<Catalog>)>,
}

struct Opened {
    source: DataSource,
    reader: Reader,
    used: Instant,
}

impl<H: Host> Readers<H> {
    pub fn new(host: H) -> Self {
        Self { host, slots: Mutex::default() }
    }

    pub async fn read(
        &self,
        source: &DataSource,
        asker: &str,
        sql: &str,
        limit: usize,
        sink: &mut dyn Sink,
    ) -> Result<(), String> {
        let slot = self.slot(source);
        let mut state = slot.lock().await;
        let mut opened = self.open(&mut state, source, asker).await?;
        let done = opened.reader.read(sql, limit, sink, time_for(source)).await;
        state.give_back(opened, done).map(|_| ())
    }

    /// Runs a statement that may change something, if the user allows it.
    pub async fn write(
        &self,
        source: &DataSource,
        asker: &str,
        text: &str,
        limit: usize,
    ) -> Result<(Vec<ResultSet>, Finish), String> {
        let sql = one_statement(text, source.engine).map_err(|error| error.message)?;
        let wish = Wish { asker: asker.into(), source: source.clone(), sql: sql.into() };
        let ask = async {
            // First of all, so that nobody has to decide about something that cannot run anyway.
            let session = self.connect(DataSource { manual_commit: false, ..source.clone() }).await?;
            match self.host.approve(wish.clone()).await {
                Some(approval) => Ok((session, approval)),
                None => Err("The user has refused this statement. Ask them before you try something else.".to_owned()),
            }
        };
        let (session, approval) = tokio::time::timeout(ANSWER_TIME, ask).await.unwrap_or_else(|_| {
            Err("The user has not answered in time, so nothing has run. ripgrip shows them the statement again when \
                 you call this again."
                .into())
        })?;
        let done =
            session.run_once(asker, sql, limit, approval.keeper.as_ref(), time_for(source).min(WRITE_TIME)).await;
        // The structure may be another one now.
        self.slots.lock().unwrap().remove(&source.id);
        self.host.has_run(wish);
        done.map_err(|error| match error.kind {
            ErrorKind::Connection => "The connection was lost. Look whether the statement has run.".into(),
            _ => error.message,
        })
    }

    pub async fn plan(&self, source: &DataSource, asker: &str, sql: &str) -> Result<Plan, String> {
        let slot = self.slot(source);
        let mut state = slot.lock().await;
        let mut opened = self.open(&mut state, source, asker).await?;
        let plan = opened.reader.plan(sql, time_for(source)).await;
        state.give_back(opened, plan)
    }

    /// The structure. If this one does not have what is asked for, somebody may have made it in the meantime.
    pub async fn catalog(
        &self,
        source: &DataSource,
        asker: &str,
        has_all: impl Fn(&Catalog) -> bool,
    ) -> Result<Arc<Catalog>, String> {
        let slot = self.slot(source);
        let mut state = slot.lock().await;
        if let Some((read, of, catalog)) = &state.catalog
            && of.connects_like(source)
            && (read.elapsed() < FRESH || read.elapsed() < REST && has_all(catalog))
        {
            return Ok(catalog.clone());
        }
        let mut opened = self.open(&mut state, source, asker).await?;
        let catalog = opened.reader.catalog(CATALOG_TIME).await;
        let catalog = Arc::new(state.give_back(opened, catalog)?);
        state.catalog = Some((Instant::now(), source.clone(), catalog.clone()));
        Ok(catalog)
    }

    fn slot(&self, source: &DataSource) -> Arc<Slot> {
        self.slots.lock().unwrap().entry(source.id).or_default().clone()
    }

    /// Takes the session out of its slot. If the request ends before it is back, it is in the middle of
    /// something, and so it is closed.
    async fn open(&self, state: &mut State, source: &DataSource, asker: &str) -> Result<Opened, String> {
        if let Some(mut opened) = state.opened.take()
            && opened.source.connects_like(source)
            && (opened.used.elapsed() < FRESH || opened.reader.is_connected().await)
        {
            opened.reader.on_behalf_of(asker);
            return Ok(opened);
        }
        state.catalog = None;
        let session = self.connect(source.to_read()).await?;
        let mut reader = Reader::new(session).map_err(|error| error.message)?;
        reader.on_behalf_of(asker);
        Ok(Opened { source: source.clone(), reader, used: Instant::now() })
    }

    async fn connect(&self, source: DataSource) -> Result<Session, String> {
        let name = source.title();
        // The errors of a connection have the addresses and names of servers and users in them, which are nothing
        // for an AI service.
        let cannot = || format!("ripgrip cannot connect to {name}. The user can open it in ripgrip to see why.");
        match tokio::time::timeout(CONNECT_TIME, self.host.connect(source)).await {
            Ok(Ok(session)) => Ok(session),
            Ok(Err(error)) if error.missing_secret().is_some() => {
                Err(format!("ripgrip has no password for {name}. The user has to connect to it there first."))
            }
            Ok(Err(_)) | Err(_) => Err(cannot()),
        }
    }

    pub fn close_unused(&self) {
        self.slots.lock().unwrap().retain(|_, slot| {
            // One that is at work cannot be locked.
            slot.try_lock()
                .map_or(true, |state| state.opened.as_ref().is_some_and(|opened| opened.used.elapsed() < REST))
        });
    }
}

impl State {
    fn give_back<T>(&mut self, opened: Opened, result: ripgrip_db::Result<T>) -> Result<T, String> {
        let is_lost = |error: &DbError| error.kind == ErrorKind::Connection;
        if !result.as_ref().is_err_and(is_lost) {
            self.opened = Some(Opened { used: Instant::now(), ..opened });
        }
        result.map_err(|error| match is_lost(&error) {
            true => "The connection was lost. The next try starts a new one.".into(),
            false => error.message,
        })
    }
}

/// The user may have set a shorter time.
fn time_for(source: &DataSource) -> Duration {
    source.times.query.map_or(QUERY_TIME, |seconds| QUERY_TIME.min(Duration::from_secs(seconds.into())))
}
