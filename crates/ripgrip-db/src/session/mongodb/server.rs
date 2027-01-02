//! The way to a server: its protocol and the login.
//!
//! Every message is a document with a command, and one comes back. There is a library for all of
//! this, but it keeps many connections in the background, and none of them can be told to stop.
//!
//! Several servers can have the same data, as a replica set. One of them takes the changes, the primary. If it is
//! gone, the others choose a new one, so each connection looks for the right one again.

use std::{
    collections::{HashSet, VecDeque},
    io,
    sync::{Arc, Mutex},
    time::Duration,
};

use base64::prelude::{BASE64_STANDARD, Engine as _};
use bson::{Bson, Document, RawDocument, Utf8Lossy, doc, spec::BinarySubtype};
use futures_util::{StreamExt as _, stream::FuturesUnordered};
use md5::{Digest as _, Md5};
use ring::{
    digest, hmac, pbkdf2,
    rand::{SecureRandom as _, SystemRandom},
};
use rustls::{ClientConfig, pki_types::ServerName};
use tokio::{
    io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, BufReader},
    net::TcpStream,
    time::{Instant, sleep, timeout},
};
use tokio_rustls::TlsConnector;

use aws_credential_types::provider::SharedCredentialsProvider;

use super::{
    super::{connection_error, patience},
    logins::unknown_user,
};
use crate::{
    DataSource, DbError, ErrorKind, MongoLogin, MongoOptions, ProxyLogin, ReadsFrom, Result, TlsMode, aws, cluster,
    oauth::{self, Browser},
    tls::Tls,
    ways::{HEAD_START, Place, Way, Ways},
};

/// The number of the only kind of message that is left.
const OP_MSG: i32 = 2013;
const HEADER: usize = 16;
/// A document has up to 16 MB, and a reply can have a few more bytes around it.
const LARGEST_MESSAGE: usize = 64 << 20;
/// So long, one that is better than nothing waits for a better one.
const SPARE_TIME: Duration = Duration::from_secs(3);
/// The servers need up to 10 s to notice that the primary is gone, and a moment to choose a new one.
const ELECTION: Duration = Duration::from_secs(15);

/// What it takes to connect again, to the same server or to another one with the same data.
pub struct Server {
    ways: Ways,
    /// Those that the user has named.
    pub(super) seeds: Vec<Place>,
    /// Those that the servers have named. The one that was good the last time is the first.
    known: Mutex<Vec<Place>>,
    tls: Option<TlsConnector>,
    /// A server without encryption is fine too.
    can_be_plain: bool,
    pub(super) user: String,
    password: String,
    /// Who the user is there, for a login that asks AWS.
    pub(super) aws: Option<SharedCredentialsProvider>,
    pub(super) aws_profile: String,
    /// Whether this is sure to be the server that the user means.
    pub(super) is_verified: bool,
    pub(super) browser: Browser,
    /// For the way to whoever knows the user.
    pub(super) proxy: Option<ProxyLogin>,
    /// The database that can know the user as well, if `admin` does not.
    database: String,
    options: MongoOptions,
    time_to_connect: Duration,
}

/// What a connection is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Need {
    Reads,
    Changes,
}

/// A server that somebody is logged in to.
pub struct Stream {
    wire: BufReader<Box<dyn Wire>>,
    messages: i32,
    pub place: Place,
    is_encrypted: bool,
    /// All others only have a copy, and reading from them has to be asked for.
    pub takes_changes: bool,
    is_secondary: bool,
    /// It belongs to no others, or passes everything on to the right one.
    is_alone: bool,
    pub is_router: bool,
    /// Those that it belongs to, with the primary as the first.
    others: Vec<Place>,
    /// Only servers that belong together have them, also if there is just one.
    pub has_transactions: bool,
    pub has_sessions: bool,
}

/// What came out when all servers were asked.
enum Search {
    Found(Stream),
    /// They answer, but none of them does now.
    Nobody(DbError),
}

trait Wire: AsyncRead + AsyncWrite + Unpin + Send + Sync {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + Sync> Wire for T {}

impl Server {
    pub async fn new(
        source: &DataSource,
        password: Option<&str>,
        ways: Ways,
        proxy: Option<&ProxyLogin>,
    ) -> Result<Self> {
        let options = source.mongo.clone();
        if options.login == MongoLogin::X509 && !(source.tls.insists() && has_certificate(source)) {
            let problem = "The login with a client certificate needs TLS, and the files of the certificate and its key";
            return Err(connection_error(problem));
        }
        let tls = match source.tls {
            TlsMode::Disable => None,
            _ => {
                let config: ClientConfig = Tls::load(source).await?.config()?;
                Some(TlsConnector::from(Arc::new(config)))
            }
        };
        let seeds = if source.is_cluster { cluster::servers(&source.host).await? } else { source.hosts()? };
        if seeds.is_empty() {
            return Err(connection_error(format!("The cluster {} has no servers", source.host)));
        }
        Ok(Self {
            ways,
            seeds,
            known: Mutex::default(),
            tls,
            can_be_plain: matches!(source.tls, TlsMode::Prefer | TlsMode::Disable),
            user: source.user.clone(),
            password: password.unwrap_or_default().to_owned(),
            aws: match options.login {
                MongoLogin::Aws => aws::credentials(source, password, proxy).await?,
                _ => None,
            },
            aws_profile: source.aws_profile.clone(),
            is_verified: source.tls == TlsMode::VerifyFull,
            browser: oauth::browser,
            proxy: proxy.cloned(),
            database: source.database.clone(),
            options,
            time_to_connect: source.times.to_connect(patience::ANSWER_TIME),
        })
    }

    pub fn reads_from(&self) -> ReadsFrom {
        self.options.reads_from
    }

    /// Whether everything stays with one server.
    pub fn is_direct(&self) -> bool {
        self.options.is_direct
    }

    /// Whether what is read comes from the server that also takes the changes, if that is there.
    pub fn reads_from_primary(&self) -> bool {
        self.is_direct() || matches!(self.reads_from(), ReadsFrom::Primary | ReadsFrom::PrimaryPreferred)
    }

    /// Finds the right server and logs in. For changes, this waits while the servers choose a new primary.
    pub async fn connect(&self, need: Need) -> Result<Stream> {
        let start = Instant::now();
        loop {
            match self.search(need).await? {
                Search::Found(mut stream) => {
                    self.log_in(&mut stream).await?;
                    let mut known = vec![stream.place.clone()];
                    known.append(&mut stream.others);
                    *self.known.lock().unwrap() = known;
                    return Ok(stream);
                }
                Search::Nobody(problem) if need == Need::Reads || start.elapsed() > ELECTION => return Err(problem),
                Search::Nobody(_) => sleep(HEAD_START).await,
            }
        }
    }

    /// Connects to one server, whatever it is.
    pub async fn connect_to(&self, place: Place) -> Result<Stream> {
        let mut stream = self.ask(place).await?;
        self.log_in(&mut stream).await?;
        Ok(stream)
    }

    /// Asks one server after the other. Each can name more of them, and which one is the primary.
    async fn search(&self, need: Need) -> Result<Search> {
        let known = self.known.lock().unwrap().clone();
        let mut waiting: VecDeque<Place> = known.into_iter().chain(self.seeds.iter().cloned()).collect();
        if self.is_direct() {
            waiting = self.seeds.first().cloned().into_iter().collect();
        }
        let mut asked = HashSet::new();
        let mut asking = FuturesUnordered::new();
        let (mut spare, mut answers, mut problem) = (None, 0, None);
        let start = Instant::now();
        if need == Need::Reads && self.reads_from() == ReadsFrom::Nearest {
            asked.extend(waiting.iter().cloned());
            asking.extend(waiting.drain(..).map(|place| self.ask(place)));
        }
        loop {
            let mut next = || std::iter::from_fn(|| waiting.pop_front()).find(|place| asked.insert(place.clone()));
            if asking.is_empty() {
                let Some(place) = next() else { break };
                asking.push(self.ask(place));
            }
            let answer = tokio::select! {
                Some(answer) = asking.next() => answer,
                () = sleep(HEAD_START) => {
                    if spare.is_some() && start.elapsed() > SPARE_TIME {
                        break;
                    }
                    asking.extend(next().map(|place| self.ask(place)));
                    continue;
                }
            };
            match answer {
                Ok(stream) => {
                    answers += 1;
                    if !self.is_direct() {
                        stream.others.iter().rev().for_each(|other| waiting.push_front(other.clone()));
                    }
                    match self.fits(need, &stream) {
                        Some(true) => return Ok(Search::Found(stream)),
                        Some(false) => {
                            spare.get_or_insert(stream);
                        }
                        None => {}
                    }
                }
                // The way to the others has the same login, and too many wrong passwords can lock somebody out.
                Err(error) if matches!(error.kind, ErrorKind::SshAuth | ErrorKind::SshHost) => return Err(error),
                Err(error) => {
                    problem.get_or_insert(error);
                }
            }
        }
        if let Some(spare) = spare {
            return Ok(Search::Found(spare));
        }
        let missing = match need {
            Need::Reads if self.reads_from() == ReadsFrom::Secondary => "None of the servers is a secondary",
            _ => "None of the servers takes changes now",
        };
        match problem {
            Some(problem) if answers == 0 => Err(problem),
            Some(problem) => Ok(Search::Nobody(connection_error(format!("{missing}\n{}", problem.message)))),
            None => Ok(Search::Nobody(connection_error(missing))),
        }
    }

    /// Whether a server is the right one. `Some(false)` stands for one that is better than nothing.
    pub fn fits(&self, need: Need, stream: &Stream) -> Option<bool> {
        if self.is_direct() || stream.is_alone {
            return Some(true);
        }
        let (primary, secondary) = match (need, self.reads_from()) {
            (Need::Changes, _) | (_, ReadsFrom::Primary) => (Some(true), None),
            (_, ReadsFrom::PrimaryPreferred) => (Some(true), Some(false)),
            (_, ReadsFrom::SecondaryPreferred) => (Some(false), Some(true)),
            (_, ReadsFrom::Secondary) => (None, Some(true)),
            (_, ReadsFrom::Nearest) => (Some(true), Some(true)),
        };
        match (stream.takes_changes, stream.is_secondary) {
            (true, _) => primary,
            (_, true) => secondary,
            // It only votes, or it is still starting.
            _ => None,
        }
    }

    async fn ask(&self, place: Place) -> Result<Stream> {
        // A tunnel has a time limit of its own, as somebody may have to touch a key for it.
        let way = self.ways.to(&place).await?;
        let asking = async {
            let stream = match self.greet(&way, &place, self.tls.as_ref()).await {
                Err(_) if self.tls.is_some() && self.can_be_plain => self.greet(&way, &place, None).await,
                greeted => greeted,
            };
            match stream {
                Err(error) => Err(way.explain(error).await),
                stream => stream,
            }
        };
        let silence = || Err(connection_error(format!("{}:{} does not answer", place.0, place.1)));
        timeout(self.time_to_connect, asking).await.unwrap_or_else(|_| silence())
    }

    async fn greet(&self, way: &Way, place: &Place, tls: Option<&TlsConnector>) -> Result<Stream> {
        let name = &place.0;
        let socket = TcpStream::connect((way.address.as_str(), way.port)).await.map_err(|error| {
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
                let host = ServerName::try_from(name.to_owned()).map_err(connection_error)?;
                Box::new(connector.connect(host, socket).await.map_err(|error| no_way_in(name, &error))?)
            }
            None => Box::new(socket),
        };
        let mut stream = Stream {
            wire: BufReader::new(wire),
            messages: 0,
            place: place.clone(),
            is_encrypted: tls.is_some(),
            takes_changes: false,
            is_secondary: false,
            is_alone: false,
            is_router: false,
            others: Vec::new(),
            has_transactions: false,
            has_sessions: false,
        };
        let client = doc! {
            "application": { "name": "ripgrip" },
            "driver": { "name": "ripgrip", "version": env!("CARGO_PKG_VERSION") },
            "os": { "type": std::env::consts::OS },
        };
        let hello = doc! { "hello": 1, "client": client.clone(), "$db": "admin" };
        let mut found = stream.exchange(&hello).await?;
        // The word is newer than some servers.
        if found.get_str("codeName").is_ok_and(|code| code == "CommandNotFound") {
            found = stream.exchange(&doc! { "isMaster": 1, "client": client, "$db": "admin" }).await?;
        }
        let found = accepted(found)?;
        let is = |name: &str| found.get_bool(name).unwrap_or_default();
        let set = found.get_str("setName").ok();
        let wanted = self.options.replica_set.as_str();
        if !wanted.is_empty() && set != Some(wanted) {
            let (name, port) = place;
            return Err(connection_error(format!("{name}:{port} does not belong to the replica set {wanted}")));
        }
        stream.takes_changes = is("isWritablePrimary") || is("ismaster");
        stream.is_secondary = is("secondary");
        stream.is_router = found.get_str("msg").is_ok_and(|text| text == "isdbgrid");
        stream.is_alone = stream.is_router || set.is_none();
        stream.has_sessions = found.contains_key("logicalSessionTimeoutMinutes");
        stream.has_transactions = stream.has_sessions && (stream.is_router || set.is_some());
        let others = ["hosts", "passives"].iter().filter_map(|list| found.get_array(*list).ok()).flatten();
        let others = found.get("primary").into_iter().chain(others).filter_map(|place| {
            let (host, port) = place.as_str()?.rsplit_once(':')?;
            Some((host.trim_matches(['[', ']']).to_owned(), port.parse().ok()?))
        });
        stream.others = others.collect();
        Ok(stream)
    }

    pub async fn log_in(&self, stream: &mut Stream) -> Result<()> {
        match self.options.login {
            MongoLogin::Password if self.user.is_empty() => Ok(()),
            MongoLogin::Password => self.in_time(self.log_in_with_password(stream)).await,
            MongoLogin::X509 => self.in_time(self.show_certificate(stream)).await,
            MongoLogin::Ldap => self.in_time(self.send_password(stream)).await,
            MongoLogin::Kerberos => self.in_time(self.show_ticket(stream)).await,
            MongoLogin::Aws => self.in_time(self.sign_for_aws(stream)).await,
            // Nobody knows how long somebody needs in the browser.
            MongoLogin::Oidc => self.show_token(stream).await,
        }
    }

    /// Runs a step of a login for which nobody has to do anything.
    pub(super) async fn in_time<T>(&self, step: impl Future<Output = Result<T>>) -> Result<T> {
        let silence = || Err(connection_error("The server does not answer any more"));
        timeout(self.time_to_connect, step).await.unwrap_or_else(|_| silence())
    }

    async fn log_in_with_password(&self, stream: &mut Stream) -> Result<()> {
        let wanted = self.options.login_database.as_str();
        let database = if wanted.is_empty() { "admin" } else { wanted };
        let known = doc! { "hello": 1, "saslSupportedMechs": format!("{database}.{}", self.user), "$db": "admin" };
        let known = stream.exchange(&known).await?;
        let known = known.get_array("saslSupportedMechs").cloned().unwrap_or_default();
        // A server says nothing about users that it does not know, and older ones never do.
        let is_new = known.iter().any(|known| known.as_str() == Some("SCRAM-SHA-256"));
        let first = self.prove(stream, database, if is_new { Hash::Sha256 } else { Hash::Sha1 }).await;
        // A user can also belong to the database that it is for.
        let refused = |error: &DbError| error.kind == ErrorKind::Auth;
        let has_other = wanted.is_empty() && !matches!(self.database.as_str(), "" | "admin");
        if first.as_ref().is_err_and(refused) && has_other {
            for hash in [Hash::Sha256, Hash::Sha1] {
                if self.prove(stream, &self.database, hash).await.is_ok() {
                    return Ok(());
                }
            }
        }
        first
    }

    /// The server has seen the certificate already. This only says that it is meant as a login.
    async fn show_certificate(&self, stream: &mut Stream) -> Result<()> {
        let mut login = doc! { "authenticate": 1, "mechanism": "MONGODB-X509", "$db": "$external" };
        if !self.user.is_empty() {
            login.insert("user", &self.user);
        }
        let refused =
            |error| unknown_user(error, "The server has no user for this client certificate, or does not trust it");
        accepted(stream.exchange(&login).await?).map(|_| ()).map_err(refused)
    }

    async fn send_password(&self, stream: &mut Stream) -> Result<()> {
        // Whoever has not switched off the encryption does not expect this.
        if self.tls.is_some() && !stream.is_encrypted {
            return Err(connection_error(
                "The server has no encryption, and a login with LDAP would show the password to everybody on the way",
            ));
        }
        let wanted = self.options.login_database.as_str();
        let start = doc! {
            "saslStart": 1,
            "mechanism": "PLAIN",
            "payload": binary(format!("\0{}\0{}", self.user, self.password)),
            "$db": if wanted.is_empty() { "$external" } else { wanted },
        };
        accepted(stream.exchange(&start).await?).map(|_| ())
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

fn has_certificate(source: &DataSource) -> bool {
    !source.tls_files.certificate.trim().is_empty()
}

/// Whether the server refused a command because it is not the primary, or not any more. Then it has done nothing.
pub fn is_no_primary(reply: &Document) -> bool {
    // NotWritablePrimary, NotPrimaryNoSecondaryOk and NotPrimaryOrSecondary
    matches!(reply.get_i32("code"), Ok(10107 | 13435 | 13436))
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
        let reply = &body[5..];
        Document::from_reader(reply).or_else(|problem| {
            // Old programs have written texts that are not UTF-8. The others around them can still be read.
            let found = RawDocument::from_bytes(reply).and_then(Utf8Lossy::<Document>::try_from);
            found.map(|reply| reply.0).map_err(|_| DbError::query(problem.to_string()))
        })
    }
}

/// Whether the login has ended before the connection. The server has done nothing then.
pub fn is_logged_out(reply: &Document) -> bool {
    const REAUTHENTICATION_REQUIRED: i32 = 391;
    reply.get_i32("code").is_ok_and(|code| code == REAUTHENTICATION_REQUIRED)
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
