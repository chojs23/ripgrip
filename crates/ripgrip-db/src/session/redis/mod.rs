mod browse;
mod changes;
mod channels;
mod groups;
mod memory;
mod protocol;
mod rows;
mod status;

use std::{
    collections::BTreeMap,
    net::Ipv4Addr,
    sync::Arc,
    time::{Duration, Instant},
};

use ripgrip_sql::{Effect, redis_arguments, redis_command};
use rustls::{ClientConfig, pki_types::ServerName};
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt as _, BufReader},
    net::TcpStream,
    sync::Notify,
    time::timeout,
};
use tokio_rustls::TlsConnector;

use self::protocol::Reply;
use super::{Finish, Sink, connection_error, patience};
use crate::{
    Catalog, DataSource, DbError, ErrorKind, Flow, Result, TlsMode, Window,
    sql_log::{self, Answer, SessionLog},
    tls::Tls,
};

pub struct Connection {
    server: Server,
    /// `None` after a command was cancelled, as its reply may still come.
    stream: Option<Stream>,
    cancelled: Arc<Notify>,
    /// Where the last page ended.
    reader: Option<browse::Reader>,
    notices: Vec<String>,
    /// For each command that waits in a transaction, the database that it chooses.
    queued: Vec<Option<String>>,
    pub(super) log: Option<SessionLog>,
}

/// What it takes to connect again.
struct Server {
    host: String,
    port: u16,
    tls: Option<(TlsConnector, ServerName<'static>)>,
    user: String,
    password: String,
    database: String,
    read_only: bool,
    time_to_connect: Duration,
}

struct Stream {
    wire: BufReader<Box<dyn Wire>>,
    /// Redis 6 and later. They have the new protocol, and `SCAN` can look for a type.
    is_modern: bool,
}

trait Wire: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Wire for T {}

/// A server cannot be told to stop a command. But waiting for it can end.
#[derive(Clone)]
pub struct Canceller(Arc<Notify>);

impl Canceller {
    pub fn cancel(&self) {
        self.0.notify_waiters();
    }
}

impl Connection {
    /// `tunnel` is the local port that leads to the server, if there is one.
    pub async fn open(source: &DataSource, password: Option<&str>, tunnel: Option<u16>) -> Result<Self> {
        // Redis cannot say whether it wants encryption, so "prefer" has no meaning here and
        // counts as the safe choice.
        let tls = match source.tls {
            TlsMode::Disable => None,
            _ => {
                let config: ClientConfig = Tls::load(source).await?.config()?;
                // The certificate is still checked against `host` if there is a tunnel.
                let name = ServerName::try_from(source.host.clone()).map_err(connection_error)?;
                Some((TlsConnector::from(Arc::new(config)), name))
            }
        };
        let server = Server {
            host: if tunnel.is_some() { Ipv4Addr::LOCALHOST.to_string() } else { source.host.clone() },
            port: tunnel.unwrap_or(source.port),
            tls,
            user: source.user.clone(),
            password: password.unwrap_or_default().to_owned(),
            database: source.database_number().to_owned(),
            read_only: source.read_only,
            time_to_connect: source.times.to_connect(patience::ANSWER_TIME),
        };
        let stream = Some(server.connect().await?);
        let (reader, notices, queued) = (None, Vec::new(), Vec::new());
        Ok(Self { server, stream, cancelled: Arc::default(), reader, notices, queued, log: None })
    }

    pub fn canceller(&self) -> Canceller {
        Canceller(self.cancelled.clone())
    }

    pub async fn ping(&mut self) -> Result<()> {
        // The log is for what the user or the app wants to know.
        let log = self.log.take();
        let answer = self.call(&["PING"]).await;
        self.log = log;
        answer.map(|_| ())
    }

    pub fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    /// Sends commands together and waits for all replies.
    async fn send(&mut self, commands: &[Vec<Vec<u8>>]) -> Result<Vec<Reply>> {
        // It stays away if this does not come to its end.
        let mut stream = match self.stream.take() {
            Some(stream) => stream,
            None => self.server.connect().await?,
        };
        let started = Instant::now();
        let replies = tokio::select! {
            replies = stream.exchange(commands) => replies,
            () = self.cancelled.notified() => {
                Err(DbError::new(ErrorKind::Cancelled, "Cancelled. The server may still be working on it."))
            }
        };
        if let Some(log) = &self.log {
            write_down(log, commands, &replies, started);
        }
        let replies = replies?;
        self.stream = Some(stream);
        Ok(replies)
    }

    async fn call<A: AsRef<[u8]>>(&mut self, command: &[A]) -> Result<Reply> {
        let command = command.iter().map(|argument| argument.as_ref().to_vec()).collect();
        let replies = self.send(&[command]).await?;
        replies.into_iter().next().unwrap_or(Reply::Nil).accepted()
    }

    /// Runs a command that somebody has typed.
    pub async fn fetch(&mut self, command: &str, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        let arguments = self.read(command).await?;
        let reply = self.call(&arguments).await?;
        let is = |name: &str| arguments.first().is_some_and(|word| word.eq_ignore_ascii_case(name.as_bytes()));
        if is("RESET") || is("QUIT") {
            // The server has forgotten who this is, so the next command has to log in again.
            self.stream = None;
        }
        if is("RESET") {
            self.server.database = "0".to_owned();
        }
        // Stopping a command ends the connection. The next one has to go on in the same database.
        let chosen = match &*arguments {
            [_, database] if is("SELECT") => Some(String::from_utf8_lossy(database).into_owned()),
            _ => None,
        };
        if is("MULTI") {
            self.queued.clear();
        }
        match &reply {
            Reply::Status(status) if status == "OK" => {
                if let Some(database) = chosen {
                    self.server.database = database;
                }
                return Ok(Finish::Done);
            }
            Reply::Status(status) if status == "QUEUED" => self.queued.push(chosen),
            Reply::List(results) if is("EXEC") => {
                let done =
                    self.queued.drain(..).zip(results).filter(|(_, result)| **result == Reply::Status("OK".into()));
                if let Some(database) = done.filter_map(|(chosen, _)| chosen).next_back() {
                    self.server.database = database;
                }
            }
            _ => {}
        }
        let (columns, rows) = rows::table(reply);
        sink.begin(columns)?;
        for row in rows.into_iter().skip(window.offset) {
            if sink.row(row)? == Flow::Stop {
                break;
            }
        }
        Ok(Finish::Rows)
    }

    /// Runs all of these commands, and does not wait for one before it sends the next. After an
    /// error, the others still count.
    pub async fn execute(&mut self, commands: &[String]) -> Result<()> {
        let mut packet = Vec::with_capacity(commands.len());
        for command in commands {
            packet.push(self.read(command).await?);
        }
        for reply in self.send(&packet).await? {
            reply.accepted().map_err(|error| match commands.len() {
                1 => error,
                _ => {
                    let note = "Redis undoes nothing, so the other commands may have taken effect.";
                    DbError { message: format!("{}\n{note}", error.message), ..error }
                }
            })?;
        }
        Ok(())
    }

    /// Takes a command apart, if it may run here.
    async fn read(&mut self, command: &str) -> Result<Vec<Vec<u8>>> {
        let arguments = redis_arguments(command)
            .map_err(|bad| DbError { position: Some(bad.offset), ..DbError::query(bad.message) })?;
        self.check(&arguments).await?;
        Ok(arguments)
    }

    /// Refuses what a console cannot show, and what must not run on a server that is only
    /// there to be read. Redis has no setting that would make it watch over that.
    async fn check(&mut self, arguments: &[Vec<u8>]) -> Result<()> {
        let words: Vec<String> = arguments.iter().take(2).map(|word| String::from_utf8_lossy(word).into()).collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let name = words.first().copied().unwrap_or_default().to_ascii_uppercase();
        // The new protocol also confirms the end of listening with a message in place of a reply.
        let is_stream = matches!(
            name.as_str(),
            "SUBSCRIBE"
                | "PSUBSCRIBE"
                | "SSUBSCRIBE"
                | "UNSUBSCRIBE"
                | "PUNSUBSCRIBE"
                | "SUNSUBSCRIBE"
                | "MONITOR"
                | "SYNC"
                | "PSYNC"
        );
        if is_stream || name == "CLIENT" && words.get(1).is_some_and(|word| word.eq_ignore_ascii_case("REPLY")) {
            return Err(DbError::query(format!("{name} does not end with a reply, so a console cannot show it")));
        }
        if !self.server.read_only {
            return Ok(());
        }
        let is_allowed = match redis_command(words.iter().copied()) {
            Some(command) => command.effect != Effect::Writes,
            // A command of a module, or a new one. The server knows what it does.
            None => self.only_reads(&words).await?,
        };
        if is_allowed {
            return Ok(());
        }
        Err(DbError::query(format!("{name} can change data, and this data source is read-only")))
    }

    async fn only_reads(&mut self, words: &[&str]) -> Result<bool> {
        // `FT.CONFIG` reads, but its `FT.CONFIG SET` does not. If there is no such subcommand, it is an argument.
        let (command, subcommand) = (words.first().copied().unwrap_or_default(), words.join("|"));
        let found = self.call(&["COMMAND", "INFO", command, &subcommand]).await?.into_list();
        let command = found.into_iter().rfind(|command| *command != Reply::Nil).map(Reply::into_list);
        let flags = command.unwrap_or_default().into_iter().nth(2).map(Reply::into_list).unwrap_or_default();
        Ok(flags.into_iter().any(|flag| flag.into_text() == "readonly"))
    }

    /// The databases of the server that hold keys, starting with the own one.
    pub async fn introspect(&mut self) -> Result<Catalog> {
        // Such as `db0:keys=12,expires=3,avg_ttl=0`.
        let info = self.call(&["INFO", "keyspace"]).await?.into_text();
        let database = |line: &str| {
            let (name, facts) = line.strip_prefix("db")?.split_once(":keys=")?;
            let keys = facts.split(',').next()?.trim().parse().ok()?;
            Some((name.parse::<u64>().ok()?, keys))
        };
        let own = self.server.database.clone();
        let found: BTreeMap<u64, u64> = info.lines().filter_map(database).collect();
        let mut key_counts: BTreeMap<String, u64> = [(own.clone(), 0)].into();
        key_counts.extend(found.iter().map(|(name, keys)| (name.to_string(), *keys)));
        let others = found.keys().map(u64::to_string).filter(|name| *name != own);
        Ok(Catalog {
            databases: std::iter::once(own.clone()).chain(others).collect(),
            key_counts,
            ..Catalog::default()
        })
    }
}

impl Server {
    async fn connect(&self) -> Result<Stream> {
        let connecting = async {
            let mut wire = self.wire().await?;
            let is_modern = self.log_in(&mut wire).await?;
            Ok(Stream { wire, is_modern })
        };
        timeout(self.time_to_connect, connecting)
            .await
            .unwrap_or_else(|_| Err(connection_error(format!("{}:{} does not answer", self.host, self.port))))
    }

    async fn wire(&self) -> Result<BufReader<Box<dyn Wire>>> {
        let socket = TcpStream::connect((self.host.as_str(), self.port)).await.map_err(connection_error)?;
        // A command is one small packet that must not wait for another.
        socket.set_nodelay(true).map_err(connection_error)?;
        patience::watch(&socket);
        let wire: Box<dyn Wire> = match &self.tls {
            Some((connector, name)) => {
                Box::new(connector.connect(name.clone(), socket).await.map_err(connection_error)?)
            }
            None => Box::new(socket),
        };
        Ok(BufReader::new(wire))
    }

    /// Returns whether the server knows the new protocol.
    async fn log_in(&self, wire: &mut BufReader<Box<dyn Wire>>) -> Result<bool> {
        if !self.password.is_empty() || !self.user.is_empty() {
            let mut login = vec!["AUTH"];
            // Users are new in Redis 6. A password alone works everywhere.
            login.extend(Some(self.user.as_str()).filter(|user| !user.is_empty()));
            login.push(&self.password);
            match ask(wire, &login).await?.accepted() {
                // The server lets everybody in, so a needless password does no harm.
                Err(error)
                    if self.user.is_empty() && error.message.contains("password") && error.kind != ErrorKind::Auth => {}
                result => {
                    result.map_err(|error| DbError { kind: ErrorKind::Auth, ..error })?;
                }
            }
        }
        // The new protocol tells pairs from lists. Old servers do not know it, and go on with
        // the other one.
        let is_modern = match ask(wire, &["HELLO", "3", "SETNAME", "ripgrip"]).await?.accepted() {
            Err(error) if error.kind == ErrorKind::Auth => return Err(error),
            answer => answer.is_ok(),
        };
        // This also makes an old server ask for a missing password.
        ask(wire, &["SELECT", &self.database]).await?.accepted()?;
        Ok(is_modern)
    }
}

/// Commands that were sent together are one entry, as a page of keys takes hundreds of them.
fn write_down(log: &SessionLog, commands: &[Vec<Vec<u8>>], replies: &Result<Vec<Reply>>, started: Instant) {
    let mut text = String::new();
    for command in commands {
        for (index, argument) in command.iter().enumerate() {
            // The value of a key can be large, and the log does not keep all of it anyway.
            let argument = String::from_utf8_lossy(&argument[..argument.len().min(sql_log::LENGTH)]);
            let is_plain = !argument.is_empty() && !argument.contains(|c: char| c.is_whitespace() || c == '"');
            text += if index > 0 {
                " "
            } else if text.is_empty() {
                ""
            } else {
                "\n"
            };
            text += &if is_plain { argument.into_owned() } else { format!("{argument:?}") };
        }
        if text.len() > sql_log::LENGTH {
            break;
        }
    }
    let refused = replies.iter().flatten().find_map(|reply| match reply {
        Reply::Error(message) => Some(DbError::query(message.clone())),
        _ => None,
    });
    // `SCAN` and its kind answer with a place to go on from, and with a list.
    let scans = commands.iter().filter_map(|command| command.first()).any(|name| name.ends_with(b"SCAN"));
    let answer = match replies.as_deref() {
        Ok([Reply::List(list)]) if !scans => {
            Answer::Rows { counts: vec![list.len() as u64], offset: 0, waited: started.elapsed() }
        }
        _ => Answer::Done,
    };
    log.begin(&text, started);
    log.add(
        &text,
        started,
        match (replies, &refused) {
            (Err(error), _) | (_, Some(error)) => Err(error),
            _ => Ok(answer),
        },
    );
}

async fn ask(wire: &mut BufReader<Box<dyn Wire>>, command: &[&str]) -> Result<Reply> {
    let mut packet = Vec::new();
    protocol::write(&mut packet, command);
    wire.write_all(&packet).await.map_err(connection_error)?;
    wire.flush().await.map_err(connection_error)?;
    protocol::read(wire).await
}

impl Stream {
    async fn exchange(&mut self, commands: &[Vec<Vec<u8>>]) -> Result<Vec<Reply>> {
        let mut packet = Vec::new();
        commands.iter().for_each(|command| protocol::write(&mut packet, command));
        self.wire.write_all(&packet).await.map_err(connection_error)?;
        self.wire.flush().await.map_err(connection_error)?;
        let mut replies = Vec::with_capacity(commands.len());
        for _ in commands {
            replies.push(protocol::read(&mut self.wire).await?);
        }
        Ok(replies)
    }
}
