//! Lends the data sources of the app to AI tools, over the [Model Context Protocol].
//!
//! The tool never sees a password. It asks the running app, which has the connections, the tunnels and the
//! passwords already, and only gets the structure and the rows. Three things keep this safe:
//!
//! - Nothing is lent unless the user has chosen it. See [`Host::sources`].
//! - Nothing is changed unless the user has seen the statement and allowed it. See [`Host::approve`], and
//!   [`ripgrip_db::Reader`] for everything else.
//! - Nobody else can ask. The server only listens on this computer, and wants a key. A web page in the browser
//!   of the user could reach it too, so a request that says it comes from a page is refused.
//!
//! The protocol knows a second way, where the AI tool starts a program and talks to it through its standard
//! input. It is left out, as that program would still have to ask the app for all of this.
//!
//! [Model Context Protocol]: https://modelcontextprotocol.io

pub mod clients;
mod describe;
mod http;
mod protocol;
mod readers;
mod tools;

use std::{io, net::Ipv4Addr, sync::Arc};

use ripgrip_db::{DataSource, Result, Session, undo::Keeper};
use tokio::{net::TcpListener, task::JoinHandle};

use crate::{http::Service, readers::Readers};

/// The app, as this server needs it.
pub trait Host: Send + Sync + 'static {
    /// The data sources that the user lends. The server asks each time.
    fn sources(&self) -> Vec<Lent>;
    fn connect(&self, source: DataSource) -> impl Future<Output = Result<Session>> + Send;
    /// Shows a statement to the user, and returns `None` if they refuse it. If this is dropped, nobody waits for
    /// the answer any more.
    fn approve(&self, wish: Wish) -> impl Future<Output = Option<Approval>> + Send;
    /// A statement that the user has allowed is over, also if it has failed.
    fn has_run(&self, wish: Wish);
}

/// The user has allowed a statement.
#[derive(Default)]
pub struct Approval {
    /// Keeps the rows that it changes, if the user wants that.
    pub keeper: Option<Keeper>,
}

#[derive(Debug, Clone)]
pub struct Lent {
    pub source: DataSource,
    /// Otherwise it can only be read.
    pub may_write: bool,
}

/// A statement that is no query.
#[derive(Debug, Clone)]
pub struct Wish {
    /// The name of the tool, as it says itself.
    pub asker: String,
    pub source: DataSource,
    pub sql: String,
}

/// Runs until it is stopped or dropped. Then its sessions end too, also those at work.
pub struct Server {
    port: u16,
    work: JoinHandle<()>,
}

impl Server {
    /// Fails if another program has the port. Zero takes any free one.
    pub async fn start(host: impl Host, key: &str, port: u16) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
        let port = listener.local_addr()?.port();
        let service = Arc::new(Service::new(Readers::new(host), key));
        Ok(Self { port, work: tokio::spawn(http::serve(listener, service)) })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Returns when the port is free again.
    pub async fn stop(mut self) {
        self.work.abort();
        let _ = (&mut self.work).await;
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.work.abort();
    }
}

/// Where the AI tools find a server.
pub fn address(port: u16) -> String {
    format!("http://127.0.0.1:{port}{}", http::PATH)
}
