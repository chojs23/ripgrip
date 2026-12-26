//! Gives the user's SSH password to `ssh`.
//!
//! `ssh` takes a password only from a terminal, or from a program that it starts for every
//! question. That program is this app: `ssh` starts it once more, with the question as the
//! argument, and [`answer_ssh`] gets the password from the app that is already running.
//!
//! The way in between is a port that only this computer can reach. The other process shows
//! with a random word that it may ask. The password itself never is in the arguments or the
//! environment of a process, which other programs can read.

use std::{
    env,
    io::{Read as _, Write as _},
    net::{Ipv4Addr, Shutdown, TcpStream},
    path::Path,
    process::ExitCode,
};

use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::TcpListener,
    task::JoinHandle,
};
use uuid::Uuid;

/// Holds the port and the random word.
const VARIABLE: &str = "RIPGRIP_ASKPASS";

/// Has to come first in `main`. If `ssh` has started this process, it answers the question of
/// `ssh` and returns how the process has to end.
pub fn answer_ssh() -> Option<ExitCode> {
    let address = env::var(VARIABLE).ok()?;
    let question = env::args().nth(1).unwrap_or_default();
    // Without an answer, `ssh` tries the next way to log in.
    Some(match ask_app(&address, &question) {
        Some(password) if writeln!(std::io::stdout(), "{password}").is_ok() => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    })
}

fn ask_app(address: &str, question: &str) -> Option<String> {
    let (port, word) = address.split_once(' ')?;
    let mut app = TcpStream::connect((Ipv4Addr::LOCALHOST, port.parse().ok()?)).ok()?;
    write!(app, "{word} {question}").ok()?;
    app.shutdown(Shutdown::Write).ok()?;
    let mut answer = String::new();
    app.read_to_string(&mut answer).ok()?;
    Some(answer).filter(|answer| !answer.is_empty())
}

/// What the password of the user is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// Logging in to the server.
    Server,
    /// Reading the key file. It must not go to the server.
    KeyFile,
}

/// Answers `ssh` until it is dropped.
pub struct Answers {
    task: JoinHandle<()>,
    address: String,
}

impl Answers {
    /// `hosts` are the names that `ssh` has for the server. A jump host asks too, and must
    /// not get the password of the server behind it.
    pub async fn give(password: String, purpose: Purpose, hosts: Vec<String>) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let word = Uuid::new_v4().to_string();
        let address = format!("{} {word}", listener.local_addr()?.port());
        let task = tokio::spawn(async move {
            // Only once, as a wrong password does not get better.
            let mut password = Some(password);
            while let Ok((mut other, _)) = listener.accept().await {
                let mut request = Vec::new();
                let asked = (&mut other).take(4096).read_to_end(&mut request).await.is_ok();
                let request = String::from_utf8_lossy(&request);
                let question = request.strip_prefix(&word).filter(|_| asked);
                if question.is_some_and(|question| fits(question.trim(), purpose, &hosts))
                    && let Some(password) = password.take()
                {
                    let _ = other.write_all(password.as_bytes()).await;
                }
                let _ = other.shutdown().await;
            }
        });
        Ok(Self { task, address })
    }

    /// What `ssh` needs in its environment. `program` calls [`answer_ssh`].
    pub fn environment<'a>(&'a self, program: &'a Path) -> [(&'static str, &'a std::ffi::OsStr); 4] {
        [
            (VARIABLE, self.address.as_ref()),
            ("SSH_ASKPASS", program.as_os_str()),
            ("SSH_ASKPASS_REQUIRE", "force".as_ref()),
            // The `ssh` of Windows 10 does not know the line above, and needs this one.
            ("DISPLAY", "none".as_ref()),
        ]
    }
}

impl Drop for Answers {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Whether the password is the answer to a question such as these:
///
/// ```text
/// me@example.com's password:
/// (me@example.com) Password:
/// Enter passphrase for key '/home/me/.ssh/id_ed25519':
/// Are you sure you want to continue connecting (yes/no/[fingerprint])?
/// ```
fn fits(question: &str, purpose: Purpose, hosts: &[String]) -> bool {
    let lower = question.to_lowercase();
    if purpose == Purpose::KeyFile || lower.contains("passphrase") {
        return purpose == Purpose::KeyFile && lower.contains("passphrase");
    }
    let login = match question.strip_prefix('(') {
        Some(rest) => rest.split_once(") ").map(|(login, _)| login),
        None => question.strip_suffix("'s password:"),
    };
    match login.and_then(|login| login.rsplit_once('@')) {
        Some((_, host)) => hosts.iter().any(|known| known.eq_ignore_ascii_case(host)),
        // Older versions do not always say which server asks.
        None => lower.starts_with("password"),
    }
}
