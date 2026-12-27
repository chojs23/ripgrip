//! Lends the data sources of the app to AI tools, over the [Model Context Protocol].
//!
//! The tool never sees a password. It asks the running app, which has the connections, the tunnels and the
//! passwords already, and only gets the structure and the rows. Three things keep this safe:
//!
//! - Nothing is lent unless the user has chosen it. See [`Host::sources`].
//! - Nothing can be changed. See [`ripgrip_db::Reader`].
//! - Nobody else can ask. The server only listens on this computer, and wants a key. A web page in the browser
//!   of the user could reach it too, so a request that says it comes from a page is refused.
//!
//! The protocol knows a second way, where the AI tool starts a program and talks to it through its standard
//! input. It is left out, as that program would still have to ask the app for all of this.
//!
//! [Model Context Protocol]: https://modelcontextprotocol.io

mod describe;
mod http;
mod protocol;
mod readers;
mod tools;

use std::{io, net::Ipv4Addr, sync::Arc};

use ripgrip_db::{DataSource, Result, Session};
use tokio::{net::TcpListener, task::JoinHandle};

use crate::{http::Service, readers::Readers};

/// The app, as this server needs it.
pub trait Host: Send + Sync + 'static {
    /// The data sources that the user lends. The server asks each time.
    fn sources(&self) -> Vec<DataSource>;
    fn connect(&self, source: DataSource) -> impl Future<Output = Result<Session>> + Send;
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
