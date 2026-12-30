//! What goes over the wire to and from SQL Server: TDS in its version 7.4.
//!
//! This is written down here like the protocol of Redis, as the libraries for it are made for
//! programs. They drop what a console has to show: how many rows a statement has changed, what
//! `PRINT` says, and digits of `money`.

use std::{
    io,
    net::Ipv4Addr,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, ready},
    time::Duration,
};

use rustls::{ClientConfig, pki_types::ServerName};
use tokio::{
    io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, BufReader, ReadBuf},
    net::{TcpStream, UdpSocket},
    sync::Notify,
    time::timeout,
};
use tokio_rustls::TlsConnector;

use crate::{
    Result,
    session::{connection_error, patience},
};

const HEADER: usize = 8;
/// The end of a message is here, and not only that of a packet.
const IS_LAST: u8 = 1;
/// Before the login, both sides use this one.
const FIRST_PACKET_SIZE: usize = 4096;
/// The usual one of other clients. The server can choose a smaller one.
const PACKET_SIZE: u32 = 8000;

/// What a message is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Message {
    Batch = 0x01,
    /// Stops the running statement.
    Attention = 0x06,
    /// A token of Microsoft Entra ID, after the server has said where to get it.
    Token = 0x08,
    Login = 0x10,
    /// The next step of a login with the Windows account.
    Windows = 0x11,
    Prelogin = 0x12,
}

/// Whether the connection is encrypted, in the numbers of the protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encryption {
    On = 1,
    NotSupported = 2,
}

pub struct Wire {
    stream: BufReader<Box<dyn Duplex>>,
    /// The packet that is coming in, with its header.
    packet: Vec<u8>,
    /// What the packets had in them, and how much of it is read already.
    data: Vec<u8>,
    place: usize,
    /// The message has no more packets.
    is_last: bool,
    pub packet_size: usize,
    /// Whether the server insists on a token. `None` if it does not know them.
    pub wants_token: Option<bool>,
    /// Asks to stop the running statement.
    stop: Arc<Notify>,
    /// The server was told to stop, and has not said yet that it did.
    pub is_stopping: bool,
}

pub trait Duplex: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Duplex for T {}

impl Wire {
    /// Connects up to where the login can be sent. `None` as `tls` leaves everything readable, also
    /// the password. The second result is the wish of the server.
    pub async fn connect(
        address: (&str, u16),
        tls: Option<(ClientConfig, &str)>,
        has_token: bool,
        stop: Arc<Notify>,
    ) -> Result<(Self, Encryption)> {
        let mut stream = TcpStream::connect(address).await.map_err(connection_error)?;
        let _ = stream.set_nodelay(true);
        patience::watch(&stream);
        let wanted = if tls.is_some() { Encryption::On } else { Encryption::NotSupported };
        let first = packets(Message::Prelogin, &prelogin(wanted, has_token), FIRST_PACKET_SIZE);
        stream.write_all(&first).await.map_err(lost)?;

        let mut wire = Self::over(Box::new(stream), stop.clone());
        let answer = wire.message().await?;
        // Only without a certificate does a server offer nothing. Such a one is hard to find, as it
        // makes one for itself.
        let offered = match option(&answer, 1).and_then(|bytes| bytes.first()) {
            Some(0 | 2) | None => Encryption::NotSupported,
            Some(_) => Encryption::On,
        };
        if let (Some((config, name)), Encryption::On) = (tls, offered) {
            let name = ServerName::try_from(name.to_owned()).map_err(connection_error)?;
            let wrapped = Wrapped::new(wire.stream.into_inner());
            let mut stream =
                TlsConnector::from(Arc::new(config)).connect(name, wrapped).await.map_err(connection_error)?;
            stream.get_mut().0.wraps = false;
            wire = Self::over(Box::new(stream), stop);
        }
        wire.wants_token = option(&answer, 6).and_then(|bytes| bytes.first()).map(|wants| *wants != 0);
        Ok((wire, offered))
    }

    fn over(stream: Box<dyn Duplex>, stop: Arc<Notify>) -> Self {
        Self {
            stream: BufReader::with_capacity(32 * 1024, stream),
            packet: Vec::new(),
            data: Vec::new(),
            place: 0,
            is_last: true,
            packet_size: FIRST_PACKET_SIZE,
            wants_token: None,
            stop,
            is_stopping: false,
        }
    }

    pub async fn send(&mut self, message: Message, payload: &[u8]) -> Result<()> {
        // Inside of TLS, the server wants each packet in a record of its own. It hangs up otherwise.
        for packet in packets(message, payload, self.packet_size).chunks(self.packet_size) {
            self.stream.write_all(packet).await.map_err(lost)?;
        }
        self.stream.flush().await.map_err(lost)?;
        if message != Message::Attention {
            self.start_message();
        }
        Ok(())
    }

    /// Goes on to the next message of the server.
    pub fn start_message(&mut self) {
        self.data.clear();
        (self.place, self.is_last) = (0, false);
    }

    /// Tells the server to stop. It still has to be read until it says that it did.
    pub async fn stop(&mut self) -> Result<()> {
        if !self.is_stopping {
            self.is_stopping = true;
            self.send(Message::Attention, &[]).await?;
        }
        Ok(())
    }

    pub async fn is_at_end(&mut self) -> Result<bool> {
        while self.place == self.data.len() && !self.is_last {
            self.receive().await?;
        }
        Ok(self.place == self.data.len())
    }

    /// The next bytes of the message.
    pub async fn bytes(&mut self, count: usize) -> Result<&[u8]> {
        while self.data.len() - self.place < count {
            if self.is_last {
                return Err(not_tds());
            }
            self.receive().await?;
        }
        let start = self.place;
        self.place += count;
        Ok(&self.data[start..self.place])
    }

    pub async fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.bytes(N).await?.try_into().expect("as many as it asked for"))
    }

    pub async fn u8(&mut self) -> Result<u8> {
        Ok(self.array::<1>().await?[0])
    }

    pub async fn u16(&mut self) -> Result<u16> {
        self.array().await.map(u16::from_le_bytes)
    }

    pub async fn u32(&mut self) -> Result<u32> {
        self.array().await.map(u32::from_le_bytes)
    }

    pub async fn u64(&mut self) -> Result<u64> {
        self.array().await.map(u64::from_le_bytes)
    }

    /// A text of this many units of UTF-16.
    pub async fn text(&mut self, length: usize) -> Result<String> {
        self.bytes(length * 2).await.map(utf16)
    }

    /// A text with its length in one byte before it.
    pub async fn short_text(&mut self) -> Result<String> {
        let length = self.u8().await?;
        self.text(length.into()).await
    }

    /// A text with its length in two bytes before it.
    pub async fn long_text(&mut self) -> Result<String> {
        let length = self.u16().await?;
        self.text(length.into()).await
    }

    async fn message(&mut self) -> Result<Vec<u8>> {
        self.start_message();
        while !self.is_last {
            self.receive().await?;
        }
        Ok(std::mem::take(&mut self.data))
    }

    /// Waits for the next packet, and for the wish to stop.
    async fn receive(&mut self) -> Result<()> {
        loop {
            let wanted = match self.packet.get(2..4) {
                Some(length) if self.packet.len() >= HEADER => usize::from(length[0]) << 8 | usize::from(length[1]),
                _ => HEADER,
            };
            if wanted < HEADER {
                return Err(not_tds());
            }
            if self.packet.len() >= HEADER && self.packet.len() == wanted {
                self.data.drain(..std::mem::take(&mut self.place));
                self.data.extend_from_slice(&self.packet[HEADER..]);
                self.is_last = self.packet[1] & IS_LAST != 0;
                self.packet.clear();
                return Ok(());
            }
            // Only what belongs to the packet, so that nothing is lost if this gives way.
            let mut rest = (&mut self.stream).take((wanted - self.packet.len()) as u64);
            tokio::select! {
                read = rest.read_buf(&mut self.packet) => if read.map_err(lost)? == 0 {
                    return Err(connection_error("The server closed the connection"));
                },
                () = self.stop.notified(), if !self.is_stopping => self.stop().await?,
            }
        }
    }
}

/// Puts a message into packets.
fn packets(message: Message, payload: &[u8], size: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + HEADER);
    let mut parts = payload.chunks(size - HEADER).peekable();
    let mut number = 1_u8;
    loop {
        let part = parts.next().unwrap_or_default();
        let is_last = parts.peek().is_none();
        let length = u16::try_from(part.len() + HEADER).expect("a packet is smaller than that");
        out.extend_from_slice(&[message as u8, if is_last { IS_LAST } else { 0 }]);
        out.extend_from_slice(&length.to_be_bytes());
        out.extend_from_slice(&[0, 0, number, 0]);
        out.extend_from_slice(part);
        number = number.wrapping_add(1);
        if is_last {
            return out;
        }
    }
}

/// The first message: what this client can do. Each option has its place and length in a list
/// before them.
fn prelogin(encryption: Encryption, has_token: bool) -> Vec<u8> {
    let encryption = [encryption as u8];
    let mut options: Vec<(u8, &[u8])> =
        vec![(0, &[1, 0, 0, 0, 0, 0]), (1, &encryption), (2, &[0]), (3, &[0; 4]), (4, &[0])];
    if has_token {
        options.push((6, &[1]));
    }
    let mut place = options.len() * 5 + 1;
    let (mut list, mut values) = (Vec::new(), Vec::new());
    for (number, value) in options {
        list.push(number);
        list.extend_from_slice(&(place as u16).to_be_bytes());
        list.extend_from_slice(&(value.len() as u16).to_be_bytes());
        values.extend_from_slice(value);
        place += value.len();
    }
    list.push(0xFF);
    [list, values].concat()
}

/// Finds an option in the answer to that.
fn option(answer: &[u8], wanted: u8) -> Option<&[u8]> {
    let entry =
        answer.as_chunks::<5>().0.iter().take_while(|entry| entry[0] != 0xFF).find(|entry| entry[0] == wanted)?;
    let number = |at: usize| usize::from(entry[at]) << 8 | usize::from(entry[at + 1]);
    answer.get(number(1)..number(1) + number(3))
}

/// How somebody shows who it is.
#[derive(Clone, Copy)]
pub enum Proof<'a> {
    Password {
        user: &'a str,
        password: &'a str,
    },
    /// The server first has to say where to get a token.
    Token {
        /// In the numbers of the protocol. The server only counts them.
        way: u8,
        /// What the server has said about [`Wire::wants_token`]. It hears it again, as the first messages are not
        /// encrypted, and somebody could have changed them.
        is_wanted: bool,
    },
    /// The first message of Windows. It takes several until both sides know each other.
    Windows(&'a [u8]),
}

pub struct Login<'a> {
    pub proof: Proof<'a>,
    /// Azure looks at it, as many servers share one address there.
    pub server: &'a str,
    pub database: &'a str,
}

impl Login<'_> {
    pub fn message(&self) -> Vec<u8> {
        const FIXED: usize = 94;
        const VERSION: u32 = 0x7400_0004;
        // A database that cannot be opened is an error, and so is a language.
        const OPTIONS_1: u8 = 0xE0;
        // The settings that the standard asks for, such as quotes around names. Other clients have
        // them too, and indexes of calculated columns need them.
        const OPTIONS_2: u8 = 0x03;

        /// Says that Windows knows who logs in, among the second options.
        const WINDOWS: u8 = 0x80;
        /// Says that the field after the name of the server is in use, among the third options.
        const HAS_FEATURES: u8 = 0x10;
        const TOKENS: u8 = 0x02;
        const END: u8 = 0xFF;

        // No name of this computer, as that can be the name of its owner.
        let [host, language, file, new_password] = [""; 4];
        let (user, password, features) = match self.proof {
            Proof::Password { user, password } => (user, password, Vec::new()),
            Proof::Windows(_) => ("", "", Vec::new()),
            Proof::Token { way, is_wanted } => {
                // The library that asks for the token, in the upper seven bits. The documentation can also be read the
                // other way around, but the drivers of Microsoft do it like this.
                const LIBRARY: u8 = 2;
                (
                    "",
                    "",
                    [&[TOKENS][..], &2_u32.to_le_bytes(), &[LIBRARY << 1 | u8::from(is_wanted), way, END]].concat(),
                )
            }
        };
        let (options_2, windows) = match self.proof {
            Proof::Windows(first) => (OPTIONS_2 | WINDOWS, first.to_vec()),
            _ => (OPTIONS_2, Vec::new()),
        };
        let options_3 = if features.is_empty() { 0 } else { HAS_FEATURES };
        let password: Vec<u8> = bytes_of(password).iter().map(|byte| byte.rotate_left(4) ^ 0xA5).collect();
        // The length of a text is in letters, and that of everything else in bytes.
        let (text, bytes) = (|text: &str| (bytes_of(text), 2), |bytes: Vec<u8>| (bytes, 1));
        let mut before = [
            text(host),
            text(user),
            (password, 2),
            text("ripgrip"),
            text(self.server),
            bytes(vec![0; if features.is_empty() { 0 } else { 4 }]),
            text("ripgrip"),
            text(language),
            text(self.database),
        ];
        let after = [bytes(windows), text(file), text(new_password)];
        if !features.is_empty() {
            // They come behind everything else, and only the place where they start is among the fields.
            let start = FIXED + before.iter().chain(&after).map(|(value, _)| value.len()).sum::<usize>();
            before[5].0 = (start as u32).to_le_bytes().into();
        }

        let (mut places, mut values) = (Vec::new(), Vec::new());
        let mut put = |places: &mut Vec<u8>, (value, unit): &(Vec<u8>, usize)| {
            places.extend_from_slice(&((FIXED + values.len()) as u16).to_le_bytes());
            places.extend_from_slice(&((value.len() / unit) as u16).to_le_bytes());
            values.extend_from_slice(value);
        };
        before.iter().for_each(|field| put(&mut places, field));
        places.extend_from_slice(&[0; 6]);
        after.iter().for_each(|field| put(&mut places, field));
        places.extend_from_slice(&[0; 4]);
        values.extend_from_slice(&features);

        let mut out = Vec::new();
        for number in [(FIXED + values.len()) as u32, VERSION, PACKET_SIZE, 0, std::process::id(), 0] {
            out.extend_from_slice(&number.to_le_bytes());
        }
        out.extend_from_slice(&[OPTIONS_1, options_2, 0, options_3]);
        // Time zone and language of the client, which no server looks at.
        out.extend_from_slice(&[0; 8]);
        out.extend_from_slice(&places);
        out.extend_from_slice(&values);
        out
    }
}

/// The content of [`Message::Token`].
pub fn token(text: &str) -> Vec<u8> {
    let text = bytes_of(text);
    let length = text.len() as u32;
    [&(length + 4).to_le_bytes()[..], &length.to_le_bytes(), &text].concat()
}

/// A batch of statements, with the transaction that it belongs to.
pub fn batch(sql: &str, transaction: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(22 + sql.len() * 2);
    out.extend_from_slice(&22_u32.to_le_bytes());
    out.extend_from_slice(&18_u32.to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&transaction.to_le_bytes());
    out.extend_from_slice(&1_u32.to_le_bytes());
    out.extend(sql.encode_utf16().flat_map(u16::to_le_bytes));
    out
}

fn bytes_of(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

pub fn utf16(bytes: &[u8]) -> String {
    let units = bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair));
    char::decode_utf16(units).map(|letter| letter.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
}

/// Asks a computer for the port of one of its servers. Those with a name, as `SQLEXPRESS` is one,
/// get another port each time that they start.
pub async fn port_of(host: &str, instance: &str) -> Result<u16> {
    let ask = async {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
        socket.connect((host, 1434)).await?;
        socket.send(&[&[4], instance.as_bytes()].concat()).await?;
        let mut answer = vec![0; 2048];
        let length = socket.recv(&mut answer).await?;
        answer.truncate(length);
        io::Result::Ok(answer)
    };
    let answer = timeout(Duration::from_secs(3), ask).await.ok().and_then(Result::ok).unwrap_or_default();
    // `…;tcp;49712;…`, after three bytes with the length.
    let text = String::from_utf8_lossy(answer.get(3..).unwrap_or_default()).into_owned();
    let mut parts = text.split(';');
    parts.find(|part| part.eq_ignore_ascii_case("tcp"));
    parts.next().and_then(|port| port.parse().ok()).ok_or_else(|| {
        connection_error(format!(
            "{host} does not say which port its server {instance} has. Write the port, and the host without \
             \\{instance}"
        ))
    })
}

/// While both sides agree on the encryption, their messages are in packets of TDS. After that it is
/// the other way around.
pub struct Wrapped<S> {
    inner: S,
    pub wraps: bool,
    header: Vec<u8>,
    /// Of the packet that comes in.
    left: usize,
    outgoing: Vec<u8>,
    /// These are packets already.
    ready: Vec<u8>,
}

impl<S: Duplex> AsyncRead for Wrapped<S> {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if !this.wraps {
            return Pin::new(&mut this.inner).poll_read(cx, buffer);
        }
        let mut space = [0; FIRST_PACKET_SIZE];
        while this.left == 0 {
            let mut part = ReadBuf::new(&mut space[..HEADER - this.header.len()]);
            ready!(Pin::new(&mut this.inner).poll_read(cx, &mut part))?;
            if part.filled().is_empty() {
                return Poll::Ready(Ok(()));
            }
            this.header.extend_from_slice(part.filled());
            if this.header.len() == HEADER {
                let length = usize::from(this.header[2]) << 8 | usize::from(this.header[3]);
                this.left = length.checked_sub(HEADER).ok_or(io::ErrorKind::InvalidData)?;
                this.header.clear();
            }
        }
        let size = this.left.min(buffer.remaining()).min(space.len());
        let mut part = ReadBuf::new(&mut space[..size]);
        ready!(Pin::new(&mut this.inner).poll_read(cx, &mut part))?;
        this.left -= part.filled().len();
        buffer.put_slice(part.filled());
        Poll::Ready(Ok(()))
    }
}

impl<S: Duplex> AsyncWrite for Wrapped<S> {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if !this.wraps {
            // The last words of the agreement still go out in packets.
            ready!(this.poll_ready(cx))?;
            return Pin::new(&mut this.inner).poll_write(cx, bytes);
        }
        this.outgoing.extend_from_slice(bytes);
        Poll::Ready(Ok(bytes.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        ready!(this.poll_ready(cx))?;
        Pin::new(&mut this.inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

impl<S: Duplex> Wrapped<S> {
    pub fn new(inner: S) -> Self {
        Self { inner, wraps: true, header: Vec::new(), left: 0, outgoing: Vec::new(), ready: Vec::new() }
    }

    /// Sends what waits, in packets.
    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if !self.outgoing.is_empty() {
            let bytes = std::mem::take(&mut self.outgoing);
            self.ready.extend(packets(Message::Prelogin, &bytes, FIRST_PACKET_SIZE));
        }
        while !self.ready.is_empty() {
            let count = ready!(Pin::new(&mut self.inner).poll_write(cx, &self.ready))?;
            if count == 0 {
                return Poll::Ready(Err(io::ErrorKind::WriteZero.into()));
            }
            self.ready.drain(..count);
        }
        Poll::Ready(Ok(()))
    }
}

fn lost(error: io::Error) -> crate::DbError {
    connection_error(error)
}

pub fn not_tds() -> crate::DbError {
    connection_error("The server does not answer like SQL Server")
}
