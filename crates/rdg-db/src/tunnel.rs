//! Connections through an SSH server.
//!
//! This runs the `ssh` program of the system instead of a library. It brings along the
//! user's `~/.ssh/config`, agent, jump hosts and known hosts, so the app does not need
//! its own version of those checks. The price is that logging in with a password does not
//! work, as `ssh` only asks for one in a terminal.

use std::{
    collections::HashMap,
    net::{Ipv4Addr, TcpListener},
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncBufReadExt as _, BufReader},
    process::{Child, Command},
    task::JoinHandle,
};

use crate::{DataSource, DbError, ErrorKind, Result};

/// Includes the time for a touch on a security key.
const TIMEOUT: Duration = Duration::from_secs(30);
const READY: &str = "ready";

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
}

impl Ssh {
    /// The server in the form that `ssh` takes.
    fn destination(&self) -> Vec<&str> {
        match self.server.rsplit_once(':') {
            Some((host, port)) if !host.contains(':') => vec!["-p", port, "--", host],
            _ => vec!["--", &self.server],
        }
    }

    fn problem(&self, message: &str) -> DbError {
        let hint = if message.contains("Host key verification failed") {
            let command = self.destination().join(" ").replace("-- ", "");
            format!(" Run `ssh {command}` in a terminal once, to check and accept the key of the server.")
        } else if message.contains("Permission denied") {
            " The app logs in with your SSH agent, keys and ~/.ssh/config, but not with a password.".into()
        } else {
            String::new()
        };
        let message = message.trim_start_matches("ssh: ");
        DbError::new(ErrorKind::Connection, format!("SSH: {message}{hint}"))
    }
}

/// The open tunnels. All sessions on a server share one, and it ends with the last of
/// them.
#[derive(Default)]
pub struct Tunnels {
    config_file: Option<PathBuf>,
    slots: Mutex<HashMap<Route, Arc<Slot>>>,
}

/// The SSH server, and the database server behind it.
type Route = (Ssh, String, u16);

/// Is locked while `ssh` logs in, so that other sessions wait for the same tunnel.
type Slot = tokio::sync::Mutex<Weak<Tunnel>>;

impl Tunnels {
    /// Reads another file than `~/.ssh/config`.
    pub fn with_config(config_file: PathBuf) -> Self {
        Self { config_file: Some(config_file), ..Self::default() }
    }

    /// Returns `None` for a data source without SSH.
    pub(crate) async fn open(&self, source: &DataSource) -> Result<Option<Arc<Tunnel>>> {
        let Some(ssh) = &source.ssh else { return Ok(None) };
        let route = (ssh.clone(), source.host.clone(), source.port);
        let slot = self.slots.lock().unwrap().entry(route).or_default().clone();
        let mut slot = slot.lock().await;
        if let Some(tunnel) = slot.upgrade().filter(|tunnel| !tunnel.reader.is_finished()) {
            return Ok(Some(tunnel));
        }
        let tunnel = Arc::new(Tunnel::open(ssh, &source.host, source.port, self.config_file.as_ref()).await?);
        *slot = Arc::downgrade(&tunnel);
        Ok(Some(tunnel))
    }
}

/// A port on this computer that leads to the database server.
pub(crate) struct Tunnel {
    pub port: u16,
    /// Follows the messages of `ssh` until it ends.
    reader: JoinHandle<()>,
    message: Arc<Mutex<String>>,
    /// Dropping this ends the tunnel.
    _process: Child,
    #[cfg(windows)]
    _job: Option<win32job::Job>,
}

impl Tunnel {
    async fn open(ssh: &Ssh, host: &str, port: u16, config_file: Option<&PathBuf>) -> Result<Self> {
        // `ssh` cannot choose a free port and tell which one. If another program takes
        // this one in the meantime, `ssh` fails because of `ExitOnForwardFailure`.
        let local = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port();
        let host = if host.contains(':') { format!("[{host}]") } else { host.to_owned() };

        let mut command = command();
        command.args(["-N", "-T", "-L", &format!("127.0.0.1:{local}:{host}:{port}")]);
        for option in [
            // Fail instead of asking in a terminal that nobody sees.
            "BatchMode=yes",
            "ExitOnForwardFailure=yes",
            "ConnectTimeout=10",
            "ServerAliveInterval=30",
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
        if let Some(file) = config_file {
            command.arg("-F").arg(file);
        }
        command.args(ssh.destination());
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
        match tokio::time::timeout(TIMEOUT, output.next_line()).await {
            Ok(Ok(Some(line))) if line.trim() == READY => Ok(Self {
                port: local,
                reader,
                message,
                _process: process,
                #[cfg(windows)]
                _job: job,
            }),
            Ok(_) => {
                // The output ends when `ssh` does, and so do its messages.
                let _ = reader.await;
                let message = message.lock().unwrap().clone();
                Err(ssh.problem(if message.is_empty() { "the program ended without a message" } else { &message }))
            }
            Err(_) => Err(ssh.problem(&format!("no login after {} seconds", TIMEOUT.as_secs()))),
        }
    }

    /// Adds what `ssh` reports to the error of a database driver, which only sees that
    /// the connection was closed.
    pub async fn explain(&self, mut error: DbError) -> DbError {
        if error.kind == ErrorKind::Connection {
            // The message can arrive slightly later than the end of the connection.
            tokio::time::sleep(Duration::from_millis(50)).await;
            let message = std::mem::take(&mut *self.message.lock().unwrap());
            if !message.is_empty() {
                error.message = format!("{} (SSH: {message})", error.message);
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
    // `CREATE_NO_WINDOW`: an app without a console would open one for `ssh`.
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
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
