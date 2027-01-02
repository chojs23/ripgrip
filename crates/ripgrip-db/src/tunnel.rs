//! Connections through an SSH server.
//!
//! This runs the `ssh` program of the system instead of a library. It brings along the
//! user's `~/.ssh/config`, agent, jump hosts and known hosts, so the app does not need
//! its own version of those checks.

use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    net::{Ipv4Addr, TcpListener},
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncBufReadExt as _, BufReader},
    process::{Child, Command},
    task::JoinHandle,
};

use crate::{
    Credentials, DataSource, DbError, Engine, ErrorKind, ProxyLogin, Result, Secret,
    askpass::{Answers, Known, NewHost, Purpose},
    proxy,
    session::patience::ANSWER_TIME,
    source::expand,
};

/// For a touch on a security key, after the server was reached.
const TOUCH: Duration = Duration::from_secs(20);
const PORT_RELEASE: Duration = Duration::from_secs(2);
const READY: &str = "ready";
/// `CREATE_NO_WINDOW`: an app without a console would open one for `ssh`.
#[cfg(windows)]
pub(crate) const NO_WINDOW: u32 = 0x0800_0000;

/// Ends `ssh` when this app closes the input of the shell. That also happens when the app
/// crashes, which would otherwise leave the tunnel open for good.
#[cfg(unix)]
const WATCHDOG: &str = r#"
    ssh "$@" < /dev/null &
    exec > /dev/null 2>&1
    read -r _
    kill $!
"#;

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Ssh {
    /// `user@host:port`, of which only the host is needed. It can be a name from
    /// `~/.ssh/config`.
    pub server: String,
    /// Empty for the agent and the usual keys.
    #[serde(default)]
    pub key_file: String,
    /// The port on this computer that leads to the database. `None` for any free one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_port: Option<u16>,
}

impl Ssh {
    /// The server without its port, and the port. Without one, `~/.ssh/config` decides.
    pub fn address(&self) -> (&str, Option<&str>) {
        match self.server.rsplit_once(':') {
            Some((server, port)) if !server.contains(':') || server.ends_with(']') => (server, Some(port)),
            _ => (&self.server, None),
        }
    }

    /// The other way round. A port that is a part of `server` gives way to this one.
    pub fn at(server: &str, port: Option<u16>) -> Self {
        let whole = Self { server: server.to_owned(), ..Self::default() };
        let Some(port) = port else { return whole };
        let (server, _) = whole.address();
        let server = match server.rsplit_once('@') {
            _ if !server.contains(':') || server.ends_with(']') => format!("{server}:{port}"),
            Some((user, host)) => format!("{user}@[{host}]:{port}"),
            None => format!("[{server}]:{port}"),
        };
        Self { server, ..Self::default() }
    }

    /// The server in the form that `ssh` takes.
    fn destination(&self) -> Vec<String> {
        let (server, port) = self.address();
        // The brackets of an IPv6 address are for the port behind it, and `ssh` takes none.
        let server = ["--".to_owned(), server.replace(['[', ']'], "")];
        port.into_iter().flat_map(|port| ["-p".to_owned(), port.to_owned()]).chain(server).collect()
    }

    fn problem(&self, message: &str) -> DbError {
        let hint = if message.contains("Host key verification failed") {
            let command = self.destination().join(" ").replace("-- ", "");
            format!(" Run `ssh {command}` in a terminal once, to check and accept the key of the server.")
        } else {
            String::new()
        };
        // In the end, `ssh` lists the ways to log in that are left.
        let refused = message.contains("Permission denied");
        let takes_password = message.contains("password") || message.contains("keyboard-interactive");
        let needs_secret = refused && if self.key_file.is_empty() { takes_password } else { self.key_is_locked() };
        let kind = if needs_secret { ErrorKind::SshAuth } else { ErrorKind::Connection };
        let message = message.trim_start_matches("ssh: ");
        DbError::new(kind, format!("SSH: {message}{hint}"))
    }

    /// Whether the key file only opens with a passphrase.
    fn key_is_locked(&self) -> bool {
        // The start of a key without one, in the format that `ssh-keygen` writes: its name,
        // and `none` as the cipher.
        const OPEN: &str = "b3BlbnNzaC1rZXktdjEAAAAABG5vbmU";
        let text = std::fs::read_to_string(expand(&self.key_file)).unwrap_or_default();
        text.contains("ENCRYPTED") || text.contains("BEGIN OPENSSH PRIVATE KEY") && !text.contains(OPEN)
    }
}

/// The open tunnels. All sessions on a server share one, and it ends with the last of
/// them.
#[derive(Clone, Default)]
pub struct Tunnels {
    config_file: Option<PathBuf>,
    askpass: Option<PathBuf>,
    slots: Arc<Mutex<HashMap<Route, Arc<Slot>>>>,
    /// The fingerprints of new servers that the user has accepted. `ssh` keeps the keys in its known hosts.
    accepted: Arc<Mutex<HashSet<String>>>,
}

/// The SSH server, and the database server behind it.
type Route = (Ssh, String, u16);

/// Is locked while `ssh` logs in, so that other sessions wait for the same tunnel.
type Slot = tokio::sync::Mutex<Attempt>;

/// How the last login ended.
#[derive(Default)]
struct Attempt {
    tunnel: Weak<Tunnel>,
    failure: Option<Failure>,
}

struct Failure {
    at: Instant,
    password: Option<String>,
    error: DbError,
}

impl Tunnels {
    /// Reads another file than `~/.ssh/config`.
    pub fn with_config(config_file: PathBuf) -> Self {
        Self { config_file: Some(config_file), ..Self::default() }
    }

    /// Has a program that calls [`crate::answer_ssh`] in its `main`. Without this, it has to
    /// be the running one.
    pub fn with_askpass(self, program: PathBuf) -> Self {
        Self { askpass: Some(program), ..self }
    }

    /// Lets `ssh` go on with a server that it does not know, if its key has this fingerprint.
    pub fn accept(&self, fingerprint: &str) {
        self.accepted.lock().unwrap().insert(fingerprint.to_owned());
    }

    /// Opens what it takes to get to the server of a data source. Usually, that is nothing.
    pub(crate) async fn way_to(
        &self,
        source: &DataSource,
        credentials: &Credentials,
        proxy: Option<&ProxyLogin>,
    ) -> Result<Option<Arc<Tunnel>>> {
        match proxy.filter(|login| login.proxy.is_for(source)) {
            // AWS has many servers, and its library finds the way to them itself.
            Some(proxy) if source.engine != Engine::DynamoDb => {
                Ok(Some(Arc::new(Tunnel::through(proxy, source).await?)))
            }
            _ => self.open(source, credentials.get(Secret::Ssh)).await,
        }
    }

    /// Returns `None` for a data source without SSH. The password is for the server, or for
    /// the key file if there is one.
    async fn open(&self, source: &DataSource, password: Option<&str>) -> Result<Option<Arc<Tunnel>>> {
        let Some(ssh) = &source.ssh else { return Ok(None) };
        let (host, port) = (source.host_behind_tunnel()?, source.port);
        let route = (ssh.clone(), host.to_owned(), port);
        let slot = self.slots.lock().unwrap().entry(route).or_default().clone();
        let password = password.filter(|password| !password.is_empty());
        let asked = Instant::now();
        let mut last = slot.lock().await;
        if let Some(tunnel) = last.tunnel.upgrade().filter(|tunnel| tunnel.is_open()) {
            return Ok(Some(tunnel));
        }
        // The login failed while this session was waiting for it. Many servers block a computer
        // for a while after a few failures, so all open tabs together only try once.
        if let Some(failure) = &last.failure
            && failure.at > asked
            && failure.password.as_deref() == password
        {
            return Err(failure.error.clone());
        }
        match self.log_in(ssh, host, port, password, source.times.to_connect(ANSWER_TIME)).await {
            Ok(tunnel) => {
                let tunnel = Arc::new(tunnel);
                *last = Attempt { tunnel: Arc::downgrade(&tunnel), failure: None };
                Ok(Some(tunnel))
            }
            Err(error) => {
                let password = password.map(str::to_owned);
                last.failure = Some(Failure { at: Instant::now(), password, error: error.clone() });
                Err(error)
            }
        }
    }

    async fn log_in(&self, ssh: &Ssh, host: &str, port: u16, password: Option<&str>, time: Duration) -> Result<Tunnel> {
        // `ssh` cannot choose a free port and tell which one. If another program takes
        // this one in the meantime, `ssh` fails because of `ExitOnForwardFailure`.
        let local = match ssh.local_port {
            Some(port) => free(port).await?,
            None => TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port(),
        };
        let host = if host.contains(':') { format!("[{host}]") } else { host.to_owned() };

        let mut command = command();
        command.args(["-N", "-T", "-L", &format!("127.0.0.1:{local}:{host}:{port}")]);
        for option in [
            "ExitOnForwardFailure=yes",
            &format!("ConnectTimeout={}", time.as_secs()),
            // Three missed answers end it, as after the computer has slept. Until then, new sessions would wait in vain.
            "ServerAliveInterval=15",
            // A shared connection would not end with this process.
            "ControlMaster=no",
            "ControlPath=none",
            // Runs after the login, and once the local port is open.
            "PermitLocalCommand=yes",
            &format!("LocalCommand=echo {READY}"),
            // Less would hide why the database server cannot be reached.
            "LogLevel=INFO",
        ] {
            command.args(["-o", option]);
        }
        if !ssh.key_file.is_empty() {
            command.args(["-o", "IdentitiesOnly=yes", "-i", &ssh.key_file]);
        }
        // Lives until the login is done.
        let answers = self.answer(&mut command, ssh, password).await?;
        command.args(self.destination(ssh));
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut process = command.spawn().map_err(|error| ssh.problem(&error.to_string()))?;
        #[cfg(windows)]
        let job = job_of(&process);

        let message = Arc::new(Mutex::new(String::new()));
        let (errors, last) = (process.stderr.take().expect("is piped"), message.clone());
        let reader = tokio::spawn(async move {
            let mut lines = BufReader::new(errors).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if !line.trim().is_empty() {
                    *last.lock().unwrap() = line.trim().to_owned();
                }
            }
        });
        let mut output = BufReader::new(process.stdout.take().expect("is piped")).lines();
        match tokio::time::timeout(time + TOUCH, output.next_line()).await {
            Ok(Ok(Some(line))) if line.trim() == READY => Ok(Tunnel {
                port: local,
                worker: reader,
                message,
                ssh: Some(process),
                #[cfg(windows)]
                _job: job,
            }),
            Ok(_) => {
                // The output ends when `ssh` does, and so do its messages.
                let _ = reader.await;
                if let Some(NewHost { name, fingerprint }) = answers.new_host() {
                    let message = format!("SSH: {name} is not known yet. The fingerprint of its key is {fingerprint}");
                    return Err(DbError::new(ErrorKind::SshHost, message));
                }
                let message = message.lock().unwrap().clone();
                Err(ssh.problem(if message.is_empty() { "the program ended without a message" } else { &message }))
            }
            Err(_) => Err(ssh.problem(&format!("no login after {} s", (time + TOUCH).as_secs()))),
        }
    }

    /// Lets `ssh` ask for the password, and about a server that it does not know.
    async fn answer(&self, command: &mut Command, ssh: &Ssh, password: Option<&str>) -> Result<Answers> {
        let program = self.askpass.clone().map_or_else(std::env::current_exe, Ok)?;
        let purpose = if ssh.key_file.is_empty() { Purpose::Server } else { Purpose::KeyFile };
        let password = match password {
            Some(password) => Some((password.to_owned(), purpose, self.names_of(ssh).await)),
            None => None,
        };
        command.args(["-o", "NumberOfPasswordPrompts=1"]);
        match (&password, purpose) {
            // The server would count an empty one as a failed login.
            (None, _) => command.args(["-o", "PasswordAuthentication=no", "-o", "KbdInteractiveAuthentication=no"]),
            // A server can close the connection after a few keys that it does not know.
            (_, Purpose::Server) => {
                command.args(["-o", "PreferredAuthentications=password,keyboard-interactive,publickey"])
            }
            (_, Purpose::KeyFile) => command,
        };
        let keys = self.accepted.lock().unwrap().clone();
        let answers = Answers::give(Known { password, keys }).await?;
        command.envs(answers.environment(&program));
        Ok(answers)
    }

    /// The names that `ssh` can use for the server when it asks for a password.
    async fn names_of(&self, ssh: &Ssh) -> Vec<String> {
        let mut command = Command::new("ssh");
        command.arg("-G").args(self.destination(ssh)).stdin(Stdio::null()).kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(NO_WINDOW);
        let settings = command.output().await.map(|output| output.stdout).unwrap_or_default();
        let settings = String::from_utf8_lossy(&settings);
        let settings = settings.lines().filter_map(|line| line.split_once(' '));
        let names = settings.filter(|(key, _)| ["host", "hostname", "hostkeyalias"].contains(key));
        names.map(|(_, name)| name.trim().to_owned()).collect()
    }

    fn destination(&self, ssh: &Ssh) -> Vec<OsString> {
        let config = self.config_file.iter().flat_map(|file| ["-F".into(), file.into()]);
        config.chain(ssh.destination().into_iter().map(OsString::from)).collect()
    }
}

/// Makes sure that nobody else has this port. The tunnel before this one can need a moment to give it back.
async fn free(port: u16) -> Result<u16> {
    let start = Instant::now();
    while let Err(error) = TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
        if start.elapsed() > PORT_RELEASE {
            let problem = match error.kind() {
                std::io::ErrorKind::AddrInUse => format!("The local port {port} is in use"),
                _ => format!("The local port {port} cannot be used: {error}"),
            };
            return Err(DbError::new(ErrorKind::Connection, problem));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Ok(port)
}

/// A port on this computer that leads to the database server.
pub(crate) struct Tunnel {
    pub port: u16,
    /// Follows the messages of `ssh` until it ends, or passes everything on to a proxy.
    worker: JoinHandle<()>,
    message: Arc<Mutex<String>>,
    /// Dropping this ends the tunnel. There is none for a proxy.
    ssh: Option<Child>,
    #[cfg(windows)]
    _job: Option<win32job::Job>,
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.worker.abort();
    }
}

impl Tunnel {
    async fn through(proxy: &ProxyLogin, source: &DataSource) -> Result<Self> {
        let message = Arc::<Mutex<String>>::default();
        let (host, time) = (source.host_behind_tunnel()?.to_owned(), source.times.to_connect(proxy::TIMEOUT));
        let (port, work) = proxy.clone().listen(host, source.port, time, message.clone()).await?;
        Ok(Self {
            port,
            worker: tokio::spawn(work),
            message,
            ssh: None,
            #[cfg(windows)]
            _job: None,
        })
    }

    pub fn is_open(&self) -> bool {
        !self.worker.is_finished()
    }

    /// Adds what `ssh` or the proxy reports to the error of a database driver, which only sees that
    /// the connection was closed.
    pub async fn explain(&self, mut error: DbError) -> DbError {
        if error.kind == ErrorKind::Connection {
            // The message can arrive slightly later than the end of the connection.
            tokio::time::sleep(Duration::from_millis(50)).await;
            let message = std::mem::take(&mut *self.message.lock().unwrap());
            if !message.is_empty() {
                error.message = match self.ssh {
                    Some(_) => format!("{} (SSH: {message})", error.message),
                    None => message,
                };
            }
        }
        error
    }
}

#[cfg(unix)]
fn command() -> Command {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", WATCHDOG, "sh"]).stdin(Stdio::piped());
    command
}

#[cfg(not(unix))]
fn command() -> Command {
    let mut command = Command::new("ssh");
    command.stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(NO_WINDOW);
    command
}

/// Does what `WATCHDOG` does elsewhere. Windows ends the processes of a job when nobody holds
/// the job any more, and that is also the case after a crash of this app.
///
/// The tunnel works without a job too, so a failure is no reason to refuse the connection.
#[cfg(windows)]
fn job_of(process: &Child) -> Option<win32job::Job> {
    let mut limits = win32job::ExtendedLimitInfo::new();
    limits.limit_kill_on_job_close();
    let job = win32job::Job::create_with_limit_info(&limits).ok()?;
    job.assign_process(process.raw_handle()? as isize).ok()?;
    Some(job)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ssh_server_can_be_an_ipv6_address_with_a_port() {
        let ssh = Ssh { server: "me@[fe80::1]:2222".into(), ..Ssh::default() };
        assert_eq!(ssh.destination(), ["-p", "2222", "--", "me@fe80::1"]);
        assert_eq!(Ssh::at("me@fe80::1", Some(2222)), ssh);
    }
}
