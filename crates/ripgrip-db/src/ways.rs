//! The ways to servers that belong together, such as those of a replica set.
//!
//! Which ones there are is only known after the first one has told, and it can change at any time. So their
//! connections cannot get one tunnel at the start, as those to a single server do.

use std::{collections::HashMap, sync::Arc, time::Duration};

use futures_util::{StreamExt as _, future::BoxFuture, stream::FuturesUnordered};
use tokio::{sync::Mutex, time::sleep};

use crate::{
    Credentials, DataSource, DbError, ErrorKind, ProxyLogin, Result,
    tunnel::{Tunnel, Tunnels},
};

/// A server that is gone may never answer. After this time, the next one is asked as well.
pub(crate) const HEAD_START: Duration = Duration::from_millis(500);

/// The name and the port of a server, as the others know it.
pub(crate) type Place = (String, u16);

pub(crate) struct Ways {
    source: DataSource,
    credentials: Credentials,
    proxy: Option<ProxyLogin>,
    tunnels: Tunnels,
    /// Logging in to an SSH server takes a moment, so they stay for as long as this does.
    open: Mutex<HashMap<Place, Arc<Tunnel>>>,
}

/// Where to connect to for a server.
pub(crate) struct Way {
    pub address: String,
    pub port: u16,
    tunnel: Option<Arc<Tunnel>>,
}

impl Ways {
    pub fn new(source: &DataSource, credentials: &Credentials, proxy: Option<&ProxyLogin>, tunnels: &Tunnels) -> Self {
        Self {
            source: source.clone(),
            credentials: credentials.clone(),
            proxy: proxy.cloned(),
            tunnels: tunnels.clone(),
            open: Mutex::default(),
        }
    }

    pub async fn to(&self, (host, port): &Place) -> Result<Way> {
        let mut open = self.open.lock().await;
        let mut source = DataSource { host: host.clone(), port: *port, ..self.source.clone() };
        // Only one of them can have the port that the user has chosen.
        let place = (host.clone(), *port);
        if let Some(ssh) = &mut source.ssh
            && open.keys().any(|other| *other != place)
        {
            ssh.local_port = None;
        }
        let tunnel = match open.get(&place).filter(|tunnel| tunnel.is_open()) {
            Some(tunnel) => Some(tunnel.clone()),
            None => self.tunnels.way_to(&source, &self.credentials, self.proxy.as_ref()).await?,
        };
        if let Some(tunnel) = &tunnel {
            open.insert(place, tunnel.clone());
        }
        Ok(match tunnel {
            Some(tunnel) => Way { address: "127.0.0.1".into(), port: tunnel.port, tunnel: Some(tunnel) },
            None => Way { address: host.clone(), port: *port, tunnel: None },
        })
    }
}

/// Returns the first of these that works. The next one starts if one has failed, or takes long.
pub(crate) async fn first_of<T>(ways: Vec<BoxFuture<'_, Result<T>>>) -> Result<T> {
    let mut waiting = ways.into_iter();
    let mut running = FuturesUnordered::new();
    let mut problem = None;
    loop {
        if running.is_empty() {
            match (waiting.next(), problem.take()) {
                (Some(next), last) => (problem, _) = (last, running.push(next)),
                (None, Some(problem)) => return Err(problem),
                (None, None) => return Err(DbError::new(ErrorKind::Connection, "There is no server to connect to")),
            }
        }
        tokio::select! {
            Some(result) = running.next() => match result {
                // The others have the same login, and too many wrong passwords can lock somebody out.
                Err(error) if error.kind == ErrorKind::Connection => _ = problem.get_or_insert(error),
                result => return result,
            },
            () = sleep(HEAD_START) => running.extend(waiting.next()),
        }
    }
}

impl Way {
    /// Adds what the tunnel knows about the end of a connection.
    pub async fn explain(&self, error: DbError) -> DbError {
        match &self.tunnel {
            Some(tunnel) => tunnel.explain(error).await,
            None => error,
        }
    }
}
