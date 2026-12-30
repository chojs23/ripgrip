//! Reaches servers through a proxy, for networks that let nothing else out.
//!
//! The database drivers cannot do this by themselves. So they connect to a port on this computer,
//! and everything that arrives there goes on through the proxy.

use std::{
    io,
    net::{IpAddr, Ipv4Addr},
    sync::{Arc, Mutex},
    time::Duration,
};

use base64::{Engine as _, prelude::BASE64_STANDARD};
use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _, copy_bidirectional},
    net::{TcpListener, TcpStream},
    task::JoinSet,
    time::timeout,
};
use uuid::Uuid;

use crate::{DataSource, DbError, Engine, ErrorKind, Result, session::patience};

pub(crate) const TIMEOUT: Duration = Duration::from_secs(20);
/// Bytes of the answer of an HTTP proxy, which only has a few headers.
const MAX_ANSWER: usize = 64 << 10;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProxyKind {
    #[default]
    Socks5,
    Http,
}

/// The password is not a field, so that it does not get into the settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proxy {
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
    /// Empty for a proxy without a login.
    #[serde(default)]
    pub user: String,
    /// Servers that are reached without it, with commas between them. `example.com` also stands for
    /// what ends with `.example.com`, and `10.*` for all that starts with `10.`.
    #[serde(default)]
    pub except: String,
}

/// This has no `Debug`, so that the password cannot end up in a log.
#[derive(Clone)]
pub struct ProxyLogin {
    pub proxy: Proxy,
    pub password: Option<String>,
}

impl Proxy {
    /// Whether the way to a data source leads through the proxy.
    ///
    /// One with SSH goes by `~/.ssh/config`, which can have a `ProxyCommand`.
    pub fn is_for(&self, source: &DataSource) -> bool {
        if source.engine.is_file() || source.ssh.is_some() {
            return false;
        }
        if source.has_several_hosts() {
            let is_for = |(host, port)| self.is_for(&DataSource { host, port, ..source.clone() });
            return source.hosts().is_ok_and(|hosts| hosts.into_iter().any(is_for));
        }
        let host = match source.engine {
            // That of AWS itself, whose name depends on the region.
            Engine::DynamoDb if source.host.is_empty() => "amazonaws.com",
            Engine::DynamoDb => {
                let address = source.host.split_once("://").map_or(source.host.as_str(), |(_, address)| address);
                let address = address.split('/').next().unwrap_or_default();
                match address.rsplit_once(':') {
                    Some((host, port)) if port.parse::<u16>().is_ok() => host,
                    _ => address,
                }
            }
            _ => source.server().0,
        };
        // PostgreSQL takes a path for a socket.
        !host.starts_with('/') && !is_this_computer(host) && !self.excepts(host)
    }

    pub(crate) fn excepts(&self, host: &str) -> bool {
        let host = host.to_lowercase();
        self.exceptions().any(|name| match name.strip_suffix('*') {
            Some(start) => host.starts_with(start),
            None => host == name || host.strip_suffix(&name).is_some_and(|rest| rest.ends_with('.')),
        })
    }

    pub(crate) fn exceptions(&self) -> impl Iterator<Item = String> {
        let names =
            self.except.split([',', ' ', '\n']).map(|name| name.trim_start_matches("*.").trim_start_matches('.'));
        names.filter(|name| !name.is_empty()).map(str::to_lowercase)
    }
}

pub(crate) fn is_this_computer(host: &str) -> bool {
    let address = host.trim_matches(['[', ']']).parse::<IpAddr>();
    host.eq_ignore_ascii_case("localhost") || address.is_ok_and(|address| address.is_loopback())
}

impl ProxyLogin {
    /// The password is kept like that of a data source with this id.
    pub const ID: Uuid = Uuid::from_u128(0x7072_6f78_7900_4000_8000_0000_0000_0001);

    fn login(&self) -> Option<(&str, &str)> {
        let user = &self.proxy.user;
        (!user.is_empty()).then(|| (user.as_str(), self.password.as_deref().unwrap_or_default()))
    }

    /// For the library that talks to AWS. Others who are only asked over HTTP go the same way.
    pub(crate) fn for_http(&self, whom: &str) -> Result<aws_smithy_http_client::proxy::ProxyConfig> {
        let Proxy { kind, host, port, .. } = &self.proxy;
        if *kind == ProxyKind::Socks5 {
            return Err(problem(&format!(
                "{whom} can only be reached through an HTTP proxy, and yours is a SOCKS proxy"
            )));
        }
        let config = aws_smithy_http_client::proxy::ProxyConfig::all(format!("http://{}:{port}", bracketed(host)));
        let config = config.map_err(|error| problem(&error.to_string()))?;
        let exceptions = self.proxy.exceptions().collect::<Vec<_>>().join(",");
        let config = config.no_proxy(exceptions);
        Ok(match self.login() {
            Some((user, password)) => config.with_basic_auth(user, password),
            None => config,
        })
    }

    async fn connect(&self, host: &str, port: u16, time: Duration) -> Result<TcpStream> {
        let Proxy { kind, host: proxy, port: proxy_port, .. } = &self.proxy;
        let connect = async {
            let stream = TcpStream::connect((proxy.as_str(), *proxy_port)).await.map_err(lost)?;
            let _ = stream.set_nodelay(true);
            patience::watch(&stream);
            let mut talk = Talk(stream);
            match kind {
                ProxyKind::Socks5 => self.ask_socks(&mut talk, host, port).await?,
                ProxyKind::Http => self.ask_http(&mut talk, host, port).await?,
            }
            Ok(talk.0)
        };
        timeout(time, connect).await.map_err(|_| problem("it does not answer"))?
    }

    /// RFC 1928, and RFC 1929 for the password.
    async fn ask_socks(&self, talk: &mut Talk, host: &str, port: u16) -> Result<()> {
        const NO_LOGIN: u8 = 0;
        const PASSWORD: u8 = 2;
        // Each text comes with its length in one byte.
        let text = |text: &str| -> Result<Vec<u8>> {
            let length = u8::try_from(text.len()).map_err(|_| problem("a name or the password is too long for it"))?;
            Ok([&[length], text.as_bytes()].concat())
        };
        match self.login() {
            Some(_) => talk.say(&[5, 2, NO_LOGIN, PASSWORD]).await?,
            None => talk.say(&[5, 1, NO_LOGIN]).await?,
        }
        match (talk.hear().await?, self.login()) {
            ([5, NO_LOGIN], _) => {}
            ([5, PASSWORD], Some((user, password))) => {
                talk.say(&[vec![1], text(user)?, text(password)?].concat()).await?;
                let [_, refused] = talk.hear().await?;
                if refused != 0 {
                    return Err(problem("it refuses the user or the password"));
                }
            }
            ([5, _], _) => return Err(problem("it wants a login")),
            _ => return Err(problem("it does not answer like a SOCKS5 proxy")),
        }

        // The proxy looks up the name, as this computer may not know it.
        let address = match host.trim_matches(['[', ']']).parse() {
            Ok(IpAddr::V4(address)) => [&[1], &address.octets()[..]].concat(),
            Ok(IpAddr::V6(address)) => [&[4], &address.octets()[..]].concat(),
            Err(_) => [vec![3], text(host)?].concat(),
        };
        talk.say(&[&[5, 1, 0], &address[..], &port.to_be_bytes()].concat()).await?;
        let [_, reason, _, address] = talk.hear().await?;
        let reason = match reason {
            0 => {
                // The address of the proxy on the other side, and its port. Nobody needs them.
                let length = match address {
                    1 => 4,
                    4 => 16,
                    _ => usize::from(talk.hear::<1>().await?[0]),
                };
                for _ in 0..length + 2 {
                    talk.hear::<1>().await?;
                }
                return Ok(());
            }
            2 => "its rules do not allow this server",
            3 => "the network cannot be reached from there",
            4 => "the server cannot be reached from there",
            5 => "the server refuses the connection",
            6 => "the server does not answer",
            _ => "it cannot connect to the server",
        };
        Err(problem(reason))
    }

    async fn ask_http(&self, talk: &mut Talk, host: &str, port: u16) -> Result<()> {
        let server = format!("{}:{port}", bracketed(host));
        let mut question = format!("CONNECT {server} HTTP/1.1\r\nHost: {server}\r\n");
        if let Some((user, password)) = self.login() {
            let login = BASE64_STANDARD.encode(format!("{user}:{password}"));
            question += &format!("Proxy-Authorization: Basic {login}\r\n");
        }
        talk.say((question + "\r\n").as_bytes()).await?;
        // Byte by byte, as what follows the empty line is from the server.
        let mut answer = Vec::new();
        while !answer.ends_with(b"\r\n\r\n") {
            answer.extend(talk.hear::<1>().await?);
            if answer.len() > MAX_ANSWER {
                return Err(problem("it does not answer like an HTTP proxy"));
            }
        }
        let answer = String::from_utf8_lossy(&answer);
        let (version, status) = answer.lines().next().and_then(|line| line.split_once(' ')).unwrap_or_default();
        match status.split(' ').next().unwrap_or_default() {
            _ if !version.starts_with("HTTP/") => Err(problem("it does not answer like an HTTP proxy")),
            code if code.starts_with('2') => Ok(()),
            "407" if self.proxy.user.is_empty() => Err(problem("it wants a login")),
            // Some mean the server with 401, but there is none yet.
            "401" | "407" => Err(problem("it refuses the user or the password")),
            _ => Err(problem(&format!("it answers “{status}”"))),
        }
    }

    /// Opens a port on this computer that leads to a server. The work ends when its future is
    /// dropped, and so do the connections. What goes wrong later is written to `message`.
    pub(crate) async fn listen(
        self,
        host: String,
        port: u16,
        time: Duration,
        message: Arc<Mutex<String>>,
    ) -> Result<(u16, impl Future<Output = ()> + Send + 'static)> {
        // Right away, as a driver would only see that the connection was closed.
        let mut first = Some(self.connect(&host, port, time).await?);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let local = listener.local_addr()?.port();
        let work = async move {
            let mut connections = JoinSet::new();
            while let Ok((mut here, _)) = listener.accept().await {
                let (first, login, host, message) = (first.take(), self.clone(), host.clone(), message.clone());
                connections.spawn(async move {
                    let there = match first {
                        Some(stream) => Ok(stream),
                        None => login.connect(&host, port, time).await,
                    };
                    match there {
                        Ok(mut there) => drop(copy_bidirectional(&mut here, &mut there).await),
                        Err(error) => *message.lock().unwrap() = error.message,
                    }
                });
                while connections.try_join_next().is_some() {}
            }
        };
        Ok((local, work))
    }
}

/// The words with the proxy before it connects.
struct Talk(TcpStream);

impl Talk {
    async fn say(&mut self, bytes: &[u8]) -> Result<()> {
        self.0.write_all(bytes).await.map_err(lost)
    }

    async fn hear<const LENGTH: usize>(&mut self) -> Result<[u8; LENGTH]> {
        let mut bytes = [0; LENGTH];
        self.0.read_exact(&mut bytes).await.map_err(lost)?;
        Ok(bytes)
    }
}

fn lost(error: io::Error) -> DbError {
    match error.kind() {
        io::ErrorKind::UnexpectedEof => problem("it has closed the connection"),
        _ => problem(&error.to_string()),
    }
}

fn bracketed(host: &str) -> String {
    if host.contains(':') && !host.starts_with('[') { format!("[{host}]") } else { host.to_owned() }
}

fn problem(reason: &str) -> DbError {
    DbError::new(ErrorKind::Connection, format!("The proxy cannot be used: {reason}"))
}
