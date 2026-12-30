//! Answers the questions of `ssh`: for the user's password, and whether a server that is new to it is the right one.
//!
//! `ssh` takes an answer only from a terminal, or from a program that it starts for every
//! question. That program is this app: `ssh` starts it once more, with the question as the
//! argument, and [`answer_ssh`] gets the answer from the app that is already running.
//!
//! The way in between is a port that only this computer can reach. The other process shows
//! with a random word that it may ask. The password itself never is in the arguments or the
//! environment of a process, which other programs can read.

use std::{
    collections::HashSet,
    env,
    io::{Read as _, Write as _},
    net::{Ipv4Addr, Shutdown, TcpStream},
    path::Path,
    process::ExitCode,
    sync::{Arc, Mutex},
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

/// What the user has to say to `ssh`.
pub struct Known {
    /// It is for one of these names that `ssh` has for the server. A jump host asks too, and must not get the
    /// password of the server behind it.
    pub password: Option<(String, Purpose, Vec<String>)>,
    /// The fingerprints of the keys that the user has accepted.
    pub keys: HashSet<String>,
}

/// An SSH server that `ssh` does not know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewHost {
    pub name: String,
    pub fingerprint: String,
}

impl NewHost {
    /// Reads a question such as this one, of which every version of `ssh` has its own:
    ///
    /// ```text
    /// The authenticity of host 'example.com (203.0.113.7)' can't be established.
    /// ED25519 key fingerprint is SHA256:47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU.
    /// Are you sure you want to continue connecting (yes/no/[fingerprint])?
    /// ```
    fn asked_about(question: &str) -> Option<Self> {
        let name = question.split_once("authenticity of host '")?.1.split_once("' can't be")?.0;
        let start = question.find("SHA256:")?;
        let is_part = |c: char| c.is_ascii_alphanumeric() || "+/:".contains(c);
        let fingerprint = question[start..].split(|c| !is_part(c)).next()?;
        Some(Self { name: name.to_owned(), fingerprint: fingerprint.to_owned() })
    }
}

/// Answers `ssh` until it is dropped.
pub struct Answers {
    task: JoinHandle<()>,
    address: String,
    new_host: Arc<Mutex<Option<NewHost>>>,
}

impl Answers {
    pub async fn give(known: Known) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let word = Uuid::new_v4().to_string();
        let address = format!("{} {word}", listener.local_addr()?.port());
        let new_host = Arc::<Mutex<Option<NewHost>>>::default();
        let unanswered = new_host.clone();
        let task = tokio::spawn(async move {
            let Known { mut password, keys } = known;
            while let Ok((mut other, _)) = listener.accept().await {
                let mut request = Vec::new();
                let asked = (&mut other).take(4096).read_to_end(&mut request).await.is_ok();
                let request = String::from_utf8_lossy(&request);
                let question = request.strip_prefix(&word).filter(|_| asked);
                let answer = question.and_then(|question| match NewHost::asked_about(question) {
                    Some(host) if keys.contains(&host.fingerprint) => Some("yes".to_owned()),
                    Some(host) => {
                        *unanswered.lock().unwrap() = Some(host);
                        None
                    }
                    // Only once, as a wrong password does not get better.
                    None => password.take_if(|(_, purpose, hosts)| fits(question.trim(), *purpose, hosts)).map(|p| p.0),
                });
                if let Some(answer) = answer {
                    let _ = other.write_all(answer.as_bytes()).await;
                }
                let _ = other.shutdown().await;
            }
        });
        Ok(Self { task, address, new_host })
    }

    /// The server that `ssh` has asked about in vain.
    pub fn new_host(&self) -> Option<NewHost> {
        self.new_host.lock().unwrap().clone()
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
