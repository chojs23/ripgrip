//! The way to a server: its protocol and the login.
//!
//! Every message is a document with a command, and one comes back. There is a library for all of
//! this, but it keeps many connections in the background, and none of them can be told to stop.

use std::{io, sync::Arc, time::Duration};

use base64::prelude::{BASE64_STANDARD, Engine as _};
use bson::{Bson, Document, doc, spec::BinarySubtype};
use md5::{Digest as _, Md5};
use ring::{
    digest, hmac, pbkdf2,
    rand::{SecureRandom as _, SystemRandom},
};
use rustls::{ClientConfig, pki_types::ServerName};
use tokio::{
    io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, BufReader},
    net::TcpStream,
    time::timeout,
};
use tokio_rustls::TlsConnector;

use super::super::{connection_error, patience};
use crate::{DataSource, DbError, ErrorKind, Result, TlsMode, tls::Tls};

/// The number of the only kind of message that is left.
const OP_MSG: i32 = 2013;
const HEADER: usize = 16;
/// A document has up to 16 MB, and a reply can have a few more bytes around it.
const LARGEST_MESSAGE: usize = 64 << 20;

/// What it takes to connect again.
pub struct Server {
    host: String,
    port: u16,
    tls: Option<TlsConnector>,
    /// A server without encryption is fine too.
    can_be_plain: bool,
    user: String,
    password: String,
    /// The database that knows the user, if it is not `admin`.
    database: String,
    /// Whether other servers can be reached by the names that they have for each other.
    follows: bool,
    time_to_connect: Duration,
}

/// A server that somebody is logged in to.
pub struct Stream {
    wire: BufReader<Box<dyn Wire>>,
    messages: i32,
    /// It is one of several with the same data, and not the one that takes changes. Reading from it has
    /// to be asked for.
    pub is_secondary: bool,
    /// Only servers that belong together have them, also if there is just one.
    pub has_transactions: bool,
    pub has_sessions: bool,
}

trait Wire: AsyncRead + AsyncWrite + Unpin + Send + Sync {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + Sync> Wire for T {}

impl Server {
    /// `tunnel` is the local port that leads to the server, if there is one.
    pub async fn new(source: &DataSource, password: Option<&str>, tunnel: Option<u16>) -> Result<Self> {
        let tls = match source.tls {
            TlsMode::Disable => None,
            _ => {
                let config: ClientConfig = Tls::load(source).await?.config()?;
                Some(TlsConnector::from(Arc::new(config)))
            }
        };
        Ok(Self {
            host: source.host.clone(),
            port: tunnel.unwrap_or(source.port),
            tls,
            can_be_plain: matches!(source.tls, TlsMode::Prefer | TlsMode::Disable),
            user: source.user.clone(),
            password: password.unwrap_or_default().to_owned(),
            database: source.database.clone(),
            follows: tunnel.is_none(),
            time_to_connect: source.times.to_connect(patience::ANSWER_TIME),
        })
    }

    /// The address to connect to, which is another one behind a tunnel.
    fn address(&self) -> &str {
        if self.follows { &self.host } else { "127.0.0.1" }
    }

    pub async fn connect(&self) -> Result<Stream> {
        let (stream, primary) = self.connect_to(self.address(), &self.host, self.port).await?;
        // Any of the servers can be the one that takes changes, and that can be another one tomorrow.
        let Some((host, port)) = primary.filter(|_| self.follows) else { return Ok(stream) };
        // They may have names for each other that mean nothing here. To read, this one is good enough.
        Ok(self.connect_to(&host, &host, port).await.map_or(stream, |(primary, _)| primary))
    }

    /// Also returns where the server is that takes changes, if this one does not.
    async fn connect_to(&self, address: &str, name: &str, port: u16) -> Result<(Stream, Option<(String, u16)>)> {
        let connecting = async {
            let (mut stream, hello) = match self.greet(address, name, port, self.tls.as_ref()).await {
                Err(_) if self.tls.is_some() && self.can_be_plain => self.greet(address, name, port, None).await?,
                greeted => greeted?,
            };
            if !self.user.is_empty() {
                self.log_in(&mut stream, &hello).await?;
            }
            let primary = hello.get_str("primary").ok().filter(|_| stream.is_secondary);
            let primary = primary.and_then(|primary| {
                let (host, port) = primary.rsplit_once(':')?;
                Some((host.to_owned(), port.parse().ok()?))
            });
            Ok((stream, primary))
        };
        timeout(self.time_to_connect, connecting)
            .await
            .unwrap_or_else(|_| Err(connection_error(format!("{name}:{port} does not answer"))))
    }

    async fn greet(
        &self,
        address: &str,
        name: &str,
        port: u16,
        tls: Option<&TlsConnector>,
    ) -> Result<(Stream, Document)> {
        let socket = TcpStream::connect((address, port)).await.map_err(|error| {
            // Such a name is only good for a question to the name server, and not for a connection.
            let is_cluster = name.ends_with(".mongodb.net") && !name.contains("-shard-");
            match error.kind() {
                io::ErrorKind::ConnectionRefused | io::ErrorKind::TimedOut => connection_error(error),
                _ if is_cluster => connection_error(format!(
                    "{name} is the name of a whole cluster. Switch on mongodb+srv next to the host"
                )),
                _ => connection_error(error),
            }
        })?;
        socket.set_nodelay(true).map_err(connection_error)?;
        patience::watch(&socket);
        let wire: Box<dyn Wire> = match tls {
            Some(connector) => {
                let host = name;
                let name = ServerName::try_from(host.to_owned()).map_err(connection_error)?;
                Box::new(connector.connect(name, socket).await.map_err(|error| no_way_in(host, &error))?)
            }
            None => Box::new(socket),
        };
        let mut stream = Stream {
            wire: BufReader::new(wire),
            messages: 0,
            is_secondary: false,
            has_transactions: false,
            has_sessions: false,
        };
        let client = doc! {
            "application": { "name": "ripgrip" },
            "driver": { "name": "ripgrip", "version": env!("CARGO_PKG_VERSION") },
            "os": { "type": std::env::consts::OS },
        };
        let mut hello = doc! { "hello": 1, "client": client.clone(), "$db": "admin" };
        if !self.user.is_empty() {
            hello.insert("saslSupportedMechs", format!("admin.{}", self.user));
        }
        let mut found = stream.exchange(&hello).await?;
        // The word is newer than some servers.
        if found.get_str("codeName").is_ok_and(|code| code == "CommandNotFound") {
            found = stream.exchange(&doc! { "isMaster": 1, "client": client, "$db": "admin" }).await?;
        }
        let found = accepted(found)?;
        let is = |name: &str| found.get_bool(name).unwrap_or_default();
        let is_router = found.get_str("msg").is_ok_and(|text| text == "isdbgrid");
        stream.is_secondary = !is("isWritablePrimary") && !is("ismaster");
        stream.has_sessions = found.contains_key("logicalSessionTimeoutMinutes");
        stream.has_transactions = stream.has_sessions && (is_router || found.contains_key("setName"));
        Ok((stream, found))
    }

    async fn log_in(&self, stream: &mut Stream, hello: &Document) -> Result<()> {
        let knows = |name: &str| {
            let known = hello.get_array("saslSupportedMechs");
            known.is_ok_and(|known| known.iter().any(|known| known.as_str() == Some(name)))
        };
        // A server says nothing about users that it does not know, and older ones never do.
        let hash = if knows("SCRAM-SHA-256") { Hash::Sha256 } else { Hash::Sha1 };
        let first = self.prove(stream, "admin", hash).await;
        // A user can also belong to the database that it is for.
        let refused = |error: &DbError| error.kind == ErrorKind::Auth;
        if first.as_ref().is_err_and(refused) && !matches!(self.database.as_str(), "" | "admin") {
            for hash in [Hash::Sha256, Hash::Sha1] {
                if self.prove(stream, &self.database, hash).await.is_ok() {
                    return Ok(());
                }
            }
        }
        first
    }

    /// Both sides show that they know the password, without sending it.
    async fn prove(&self, stream: &mut Stream, database: &str, hash: Hash) -> Result<()> {
        let refused = |message: &str| DbError::new(ErrorKind::Auth, message);
        let text = |document: &Document| {
            let payload = document.get_binary_generic("payload").map_err(connection_error)?;
            String::from_utf8(payload.clone()).map_err(connection_error)
        };
        let part = |text: &str, name: &str| {
            text.split(',').find_map(|part| part.strip_prefix(name)?.strip_prefix('=')).map(ToOwned::to_owned)
        };

        let mut random = [0; 24];
        SystemRandom::new().fill(&mut random).map_err(|_| connection_error("There are no random numbers"))?;
        let user = self.user.replace('=', "=3D").replace(',', "=2C");
        let first = format!("n={user},r={}", BASE64_STANDARD.encode(random));
        let start = doc! {
            "saslStart": 1,
            "mechanism": hash.name(),
            "payload": binary(format!("n,,{first}")),
            "options": { "skipEmptyExchange": true },
            "$db": database,
        };
        let reply = accepted(stream.exchange(&start).await?)?;
        let challenge = text(&reply)?;
        let fields = part(&challenge, "r").zip(part(&challenge, "s")).zip(part(&challenge, "i"));
        let Some(((nonce, salt), rounds)) = fields else { return Err(refused("The login has failed")) };
        let salt = BASE64_STANDARD.decode(salt).map_err(connection_error)?;
        // Fewer would make the password easy to guess for whoever listens.
        let rounds = rounds.parse().ok().filter(|rounds| *rounds >= 4096);
        let rounds = rounds.ok_or_else(|| refused("The login has failed: the server asks for a weak proof"))?;

        let salted = hash.salted(&hash.prepared(&self.user, &self.password), &salt, rounds);
        let client_key = hash.sign(&salted, b"Client Key");
        let last = format!("c=biws,r={nonce}");
        let all = format!("{first},{challenge},{last}");
        let signature = hash.sign(&hash.digest(&client_key), all.as_bytes());
        let proof: Vec<u8> = client_key.iter().zip(&signature).map(|(a, b)| a ^ b).collect();
        let conversation = reply.get("conversationId").cloned().unwrap_or(Bson::Int32(1));
        let go_on = |payload: String| {
            doc! { "saslContinue": 1, "conversationId": conversation.clone(), "payload": binary(payload), "$db": database }
        };
        let last = go_on(format!("{last},p={}", BASE64_STANDARD.encode(proof)));
        let mut reply = accepted(stream.exchange(&last).await?)?;

        let server_key = hash.sign(&salted, b"Server Key");
        let shown = part(&text(&reply)?, "v").and_then(|shown| BASE64_STANDARD.decode(shown).ok());
        if !shown.is_some_and(|shown| hash.is_signed(&server_key, all.as_bytes(), &shown)) {
            return Err(refused("The server does not know the password either, so it may be another one"));
        }
        while !reply.get_bool("done").unwrap_or(true) {
            reply = accepted(stream.exchange(&go_on(String::new())).await?)?;
        }
        Ok(())
    }
}

/// Atlas greets strangers with an error that says nothing.
fn no_way_in(host: &str, error: &io::Error) -> DbError {
    match host.ends_with(".mongodb.net") && error.to_string().contains("InternalError") {
        true => connection_error("Atlas does not let this computer in. Add its address to the IP access list there"),
        false => connection_error(error),
    }
}

fn binary(payload: String) -> bson::Binary {
    bson::Binary { subtype: BinarySubtype::Generic, bytes: payload.into_bytes() }
}

/// Newer users have the first. Many servers in clouds only know the second.
#[derive(Clone, Copy)]
enum Hash {
    Sha256,
    Sha1,
}

impl Hash {
    fn name(self) -> &'static str {
        match self {
            Hash::Sha256 => "SCRAM-SHA-256",
            Hash::Sha1 => "SCRAM-SHA-1",
        }
    }

    fn prepared(self, user: &str, password: &str) -> String {
        match self {
            // Letters that look the same count as the same.
            Hash::Sha256 => stringprep::saslprep(password).map_or_else(|_| password.to_owned(), Into::into),
            Hash::Sha1 => {
                let digest = Md5::digest(format!("{user}:mongo:{password}"));
                crate::value::hex(&digest)
            }
        }
    }

    fn salted(self, password: &str, salt: &[u8], rounds: u32) -> Vec<u8> {
        let (algorithm, length) = match self {
            Hash::Sha256 => (pbkdf2::PBKDF2_HMAC_SHA256, 32),
            Hash::Sha1 => (pbkdf2::PBKDF2_HMAC_SHA1, 20),
        };
        let mut salted = vec![0; length];
        let rounds = rounds.try_into().expect("there are at least 4096");
        pbkdf2::derive(algorithm, rounds, salt, password.as_bytes(), &mut salted);
        salted
    }

    fn key(self, key: &[u8]) -> hmac::Key {
        let algorithm = match self {
            Hash::Sha256 => hmac::HMAC_SHA256,
            Hash::Sha1 => hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY,
        };
        hmac::Key::new(algorithm, key)
    }

    fn sign(self, key: &[u8], text: &[u8]) -> Vec<u8> {
        hmac::sign(&self.key(key), text).as_ref().to_vec()
    }

    fn is_signed(self, key: &[u8], text: &[u8], signature: &[u8]) -> bool {
        hmac::verify(&self.key(key), text, signature).is_ok()
    }

    fn digest(self, bytes: &[u8]) -> Vec<u8> {
        let algorithm = match self {
            Hash::Sha256 => &digest::SHA256,
            Hash::Sha1 => &digest::SHA1_FOR_LEGACY_USE_ONLY,
        };
        digest::digest(algorithm, bytes).as_ref().to_vec()
    }
}

impl Stream {
    /// Sends a command and waits for the reply, which can say that it has failed.
    pub async fn exchange(&mut self, command: &Document) -> Result<Document> {
        let body = command.to_vec().map_err(|error| DbError::query(error.to_string()))?;
        self.messages = self.messages.wrapping_add(1);
        // The header, 4 bytes for flags, and one that says that a single document follows.
        let length = i32::try_from(HEADER + 5 + body.len());
        let length = length.map_err(|_| DbError::query("This is too large for one command"))?;
        let mut message = Vec::with_capacity(HEADER + 5 + body.len());
        for number in [length, self.messages, 0, OP_MSG, 0] {
            message.extend(number.to_le_bytes());
        }
        message.push(0);
        message.extend(body);
        self.wire.write_all(&message).await.map_err(connection_error)?;
        self.wire.flush().await.map_err(connection_error)?;

        let mut header = [0; HEADER];
        self.wire.read_exact(&mut header).await.map_err(|error| match error.kind() {
            io::ErrorKind::UnexpectedEof => connection_error("The server has closed the connection"),
            _ => connection_error(error),
        })?;
        let number = |at: usize| i32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]);
        let length = usize::try_from(number(0)).unwrap_or_default();
        if number(12) != OP_MSG || !(HEADER + 5..=LARGEST_MESSAGE).contains(&length) {
            return Err(connection_error("This does not answer like a server of MongoDB"));
        }
        let mut body = vec![0; length - HEADER];
        self.wire.read_exact(&mut body).await.map_err(connection_error)?;
        Document::from_reader(&body[5..]).map_err(connection_error)
    }
}

/// The reply, if the server did what it was told to.
pub fn accepted(reply: Document) -> Result<Document> {
    let is_ok = match reply.get("ok") {
        Some(Bson::Double(ok)) => *ok == 1.0,
        Some(Bson::Int32(ok)) => *ok == 1,
        Some(Bson::Int64(ok)) => *ok == 1,
        Some(Bson::Boolean(ok)) => *ok,
        _ => false,
    };
    if !is_ok {
        return Err(refusal(&reply));
    }
    // Commands that write also succeed if nothing could be written.
    let problems = reply.get_array("writeErrors").ok().and_then(|errors| errors.first()?.as_document());
    match problems.or_else(|| reply.get_document("writeConcernError").ok()) {
        Some(problem) => Err(refusal(problem)),
        None => Ok(reply),
    }
}

fn refusal(problem: &Document) -> DbError {
    let message = problem.get_str("errmsg").unwrap_or("The server did not say why it refused this");
    let mut message = message.to_owned();
    // It says which rule of the collection was broken, and how.
    if let Ok(details) = problem.get_document("errInfo") {
        message.push_str(&format!("\n{}", super::types::node(details.clone().into()).to_shell()));
    }
    let kind = match problem.get_i32("code") {
        // AuthenticationFailed
        Ok(18) => ErrorKind::Auth,
        // Interrupted, and that by `killSessions`
        Ok(11601 | 237) => ErrorKind::Cancelled,
        _ => ErrorKind::Query,
    };
    DbError::new(kind, message)
}
