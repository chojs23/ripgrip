//! What is between the driver for Oracle and the server.
//!
//! The driver only speaks over a plain connection of its own, and it has no way to stop a statement. So it connects to
//! a port of this computer, and all it says goes on from here: through the tunnel or the proxy, inside of TLS, and with
//! a signal in between when somebody stops a statement.

use std::{
    io,
    net::Ipv4Addr,
    sync::{Arc, LazyLock, Mutex},
};

use regex::Regex;
use rustls::{ClientConfig, pki_types::ServerName};
use tokio::{
    io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, copy, split},
    net::{TcpListener, TcpStream},
    sync::{mpsc, oneshot},
    task::AbortHandle,
};
use tokio_rustls::{TlsConnector, client::TlsStream};

use crate::{
    DbError, Result,
    session::{connection_error, patience::watch},
    ways::{Place, Ways},
};

/// Tells the server to stop what it is doing. It can stand between any two packets.
const STOP: [u8; 11] = [0, 0, 0, 11, MARKER, 0, 0, 0, 1, 0, 3];

const ACCEPT: u8 = 2;
const REFUSE: u8 = 4;
const REDIRECT: u8 = 5;
const DATA: u8 = 6;
const RESEND: u8 = 11;
const MARKER: u8 = 12;

/// Length, checksum, kind, flags, and another checksum.
const HEADER: usize = 8;
/// Another two bytes of flags come first in a packet with data.
const DATA_START: usize = HEADER + 2;

/// The server goes on in another process, and that one starts TLS from the beginning.
const NEW_TLS: u8 = 0x08;

pub struct Relay {
    /// The port for the driver.
    pub port: u16,
    signals: mpsc::UnboundedSender<oneshot::Sender<()>>,
    task: AbortHandle,
    problem: Arc<Mutex<Option<DbError>>>,
}

impl Relay {
    /// Connects to the server at once, as the driver could not tell why that fails.
    pub async fn open(ways: Arc<Ways>, server: Place, tls: Option<Arc<ClientConfig>>) -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.map_err(connection_error)?;
        let port = listener.local_addr().map_err(connection_error)?.port();
        let way = Way { ways, tls, port };
        let first = way.to(server).await?;
        let (signals, wanted) = mpsc::unbounded_channel();
        let problem = Arc::new(Mutex::new(None));
        let told = problem.clone();
        let task = tokio::spawn(async move {
            if let Err(error) = way.serve(listener, first, wanted).await {
                *told.lock().unwrap() = Some(error);
            }
        });
        Ok(Self { port, signals, task: task.abort_handle(), problem })
    }

    /// The receiver hears about it once the signal is on its way.
    pub fn stop_statement(&self) -> oneshot::Receiver<()> {
        let (sent, hears) = oneshot::channel();
        // Without the other side, there is no statement any more either.
        let _ = self.signals.send(sent);
        hears
    }

    /// Ends the connection under whatever the driver waits for.
    pub fn close(&self) {
        self.task.abort();
    }

    /// Why the connection has ended, if the driver does not know it.
    pub fn problem(&self) -> Option<DbError> {
        self.problem.lock().unwrap().clone()
    }
}

// ============================================================================
// The way to the server
// ============================================================================

struct Way {
    ways: Arc<Ways>,
    tls: Option<Arc<ClientConfig>>,
    /// Where the driver comes to.
    port: u16,
}

trait Wire: AsyncRead + AsyncWrite + Unpin + Send {
    fn into_socket(self: Box<Self>) -> TcpStream;
}

impl Wire for TcpStream {
    fn into_socket(self: Box<Self>) -> TcpStream {
        *self
    }
}

impl Wire for TlsStream<TcpStream> {
    fn into_socket(self: Box<Self>) -> TcpStream {
        self.into_inner().0
    }
}

/// A connection that gives one packet after the other.
struct Packets<S> {
    stream: S,
    read: Vec<u8>,
}

impl<S: AsyncRead + Unpin> Packets<S> {
    fn new(stream: S) -> Self {
        Self { stream, read: Vec::new() }
    }

    /// `None` at the end. Nothing is lost if this is dropped while it waits.
    async fn next(&mut self, has_long_length: bool) -> io::Result<Option<Vec<u8>>> {
        loop {
            if let Some(start) = self.read.first_chunk::<4>() {
                let length = match has_long_length {
                    true => u32::from_be_bytes(*start) as usize,
                    false => u16::from_be_bytes([start[0], start[1]]).into(),
                };
                if length < HEADER {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "The server does not answer like Oracle"));
                }
                if self.read.len() >= length {
                    let rest = self.read.split_off(length);
                    return Ok(Some(std::mem::replace(&mut self.read, rest)));
                }
            }
            if self.stream.read_buf(&mut self.read).await? == 0 {
                return Ok(None);
            }
        }
    }
}

enum End {
    Over,
    /// The listener has sent the driver somewhere else.
    Redirect(Place),
}

impl Way {
    async fn to(&self, place: Place) -> Result<(Box<dyn Wire>, Place)> {
        let way = self.ways.to(&place).await?;
        let wire = async {
            let stream = TcpStream::connect((way.address.as_str(), way.port)).await.map_err(connection_error)?;
            watch(&stream);
            let _ = stream.set_nodelay(true);
            self.protect(stream, &place.0).await
        };
        match wire.await {
            Ok(wire) => Ok((wire, place)),
            Err(error) => Err(way.explain(error).await),
        }
    }

    async fn protect(&self, stream: TcpStream, host: &str) -> Result<Box<dyn Wire>> {
        let Some(config) = &self.tls else { return Ok(Box::new(stream)) };
        let name = ServerName::try_from(host.to_owned()).map_err(connection_error)?;
        Ok(Box::new(TlsConnector::from(config.clone()).connect(name, stream).await.map_err(connection_error)?))
    }

    async fn serve(
        &self,
        listener: TcpListener,
        mut server: (Box<dyn Wire>, Place),
        mut signals: mpsc::UnboundedReceiver<oneshot::Sender<()>>,
    ) -> Result<()> {
        loop {
            let (driver, _) = listener.accept().await.map_err(connection_error)?;
            let _ = driver.set_nodelay(true);
            match self.pass(Packets::new(driver), server, &mut signals).await? {
                End::Over => return Ok(()),
                End::Redirect(place) => server = self.to(place).await?,
            }
        }
    }

    /// Passes everything on until the server takes the connection. Both sides speak in turns until then.
    async fn pass(
        &self,
        mut driver: Packets<TcpStream>,
        (wire, place): (Box<dyn Wire>, Place),
        signals: &mut mpsc::UnboundedReceiver<oneshot::Sender<()>>,
    ) -> Result<End> {
        let mut server = Packets::new(wire);
        loop {
            let packet = tokio::select! {
                packet = driver.next(false) => {
                    let Some(packet) = packet.map_err(connection_error)? else { return Ok(End::Over) };
                    server.stream.write_all(&packet).await.map_err(connection_error)?;
                    continue;
                }
                packet = server.next(false) => packet.map_err(connection_error)?,
            };
            let Some(mut packet) = packet else {
                return Err(connection_error("The server closed the connection"));
            };
            let mut target = None;
            match packet[4] {
                REDIRECT => {
                    let Some(data) = server.next(false).await.map_err(connection_error)? else {
                        return Err(connection_error("The server closed the connection"));
                    };
                    let (answer, place) = redirect(&data, self.port)?;
                    (packet, target) = (answer, Some(place));
                }
                RESEND if packet[5] & NEW_TLS != 0 => {
                    // This is not for the driver, which knows nothing about TLS.
                    packet[5] &= !NEW_TLS;
                    server = Packets::new(self.protect(server.stream.into_socket(), &place.0).await?);
                }
                _ => {}
            }
            let kind = packet[4];
            driver.stream.write_all(&packet).await.map_err(connection_error)?;
            if let Some(place) = target {
                return Ok(End::Redirect(place));
            }
            if kind == REFUSE {
                // The driver knows what to make of it. The server only closes the connection now.
                return Ok(End::Over);
            }
            if kind == ACCEPT {
                driver.stream.write_all(&std::mem::take(&mut server.read)).await.map_err(connection_error)?;
                return talk(driver, server.stream, signals).await;
            }
        }
    }
}

/// Passes everything on in both directions at once, until one side has nothing more to say.
async fn talk(
    driver: Packets<TcpStream>,
    server: Box<dyn Wire>,
    signals: &mut mpsc::UnboundedReceiver<oneshot::Sender<()>>,
) -> Result<End> {
    let (from_driver, mut to_driver) = split(driver.stream);
    let (mut from_server, mut to_server) = split(server);
    let mut asked = Packets { stream: from_driver, read: driver.read };
    let asks = async {
        loop {
            tokio::select! {
                packet = asked.next(true) => {
                    let Some(packet) = packet? else { return Ok(()) };
                    to_server.write_all(&packet).await?;
                    to_server.flush().await?;
                }
                Some(sent) = signals.recv() => {
                    to_server.write_all(&STOP).await?;
                    to_server.flush().await?;
                    let _ = sent.send(());
                }
            }
        }
    };
    let ended = tokio::select! {
        ended = asks => ended,
        ended = copy(&mut from_server, &mut to_driver) => ended.map(|_| ()),
    };
    ended.map_err(connection_error).map(|()| End::Over)
}

/// Sends the driver back to this computer, and returns where it should have gone to.
fn redirect(data: &[u8], port: u16) -> Result<(Vec<u8>, Place)> {
    static HOST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\(\s*HOST\s*=\s*([^()\s]+)\s*\)").unwrap());
    static PORT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\(\s*PORT\s*=\s*(\d+)\s*\)").unwrap());
    let text = data.get(DATA_START..).filter(|_| data[4] == DATA).map(String::from_utf8_lossy).unwrap_or_default();
    // The address, and then what the driver has to say there.
    let (address, rest) = text.split_once('\0').unwrap_or((&text, ""));
    let part = |pattern: &Regex| pattern.captures(address).map(|found| found[1].to_owned());
    let place = part(&HOST).zip(part(&PORT).and_then(|port| port.parse().ok()));
    let place = place.ok_or_else(|| connection_error("The server does not answer like Oracle"))?;

    let text = format!("(ADDRESS=(PROTOCOL=tcp)(HOST=127.0.0.1)(PORT={port}))\0{rest}");
    let length = |length: usize| u16::try_from(length).map(u16::to_be_bytes).map_err(connection_error);
    let mut answer = Vec::new();
    for (kind, flags, content) in [(REDIRECT, 0, &length(text.len())?[..]), (DATA, 2, text.as_bytes())] {
        answer.extend(length(HEADER + flags + content.len())?);
        answer.extend([0, 0, kind, 0, 0, 0]);
        answer.extend(std::iter::repeat_n(0, flags));
        answer.extend(content);
    }
    Ok((answer, place))
}
