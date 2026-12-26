//! Lets a session read the tables of all data sources.

use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

use ripgrip_db::{
    DataSource, Result, Session,
    joined::{Connecting, Reach},
};
use tokio::sync::mpsc::UnboundedSender;

use super::{Access, Event, PROGRESS_INTERVAL, connect};

struct Everywhere {
    access: Arc<Access>,
    /// Whom to tell how far a table is, if there is anybody.
    events: Option<UnboundedSender<Event>>,
    told: Mutex<Instant>,
}

pub(super) fn join(access: &Arc<Access>, events: Option<UnboundedSender<Event>>) -> Result<Session> {
    let mut session =
        Session::join(Arc::new(Everywhere { access: access.clone(), events, told: Mutex::new(Instant::now()) }))?;
    session.log_to(&access.log, &DataSource::joining(""));
    Ok(session)
}

impl Reach for Everywhere {
    fn sources(&self) -> Vec<DataSource> {
        self.access.sources.lock().unwrap().clone()
    }

    fn connect(&self, source: DataSource) -> Connecting<'_> {
        Box::pin(async move { connect(&source, &self.access).await })
    }

    fn loading(&self, table: &str, rows: usize) {
        let mut told = self.told.lock().unwrap();
        if let Some(events) = &self.events
            && told.elapsed() >= PROGRESS_INTERVAL
        {
            *told = Instant::now();
            let _ = events.send(Event::Loading { table: table.to_owned(), rows });
        }
    }
}
