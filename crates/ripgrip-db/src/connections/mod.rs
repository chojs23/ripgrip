//! Reads the connections of other tools, so that nobody has to type them again.
//!
//! - [`dbeaver`]: `data-sources.json`, with the passwords from the file next to it
//! - [`tableplus`]: `Connections.plist`. Its passwords are in the keychain, which gives them to TablePlus alone.
//! - [`compose`]: the databases in a file of Docker Compose

mod compose;
mod dbeaver;
mod tableplus;

use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

use crate::{Credentials, DataSource, DbError, Engine, ErrorKind, Result, Ssh, TlsMode};

/// Far more than such a file ever has.
const MAX_SIZE: u64 = 16 * 1024 * 1024;

/// A connection of another tool as a data source. It has no `Debug`, like the passwords in it.
#[derive(Clone)]
pub struct Connection {
    pub source: DataSource,
    pub credentials: Credentials,
    /// The name of the tool or the file.
    pub origin: String,
}

#[derive(Default)]
pub struct Found {
    pub connections: Vec<Connection>,
    pub problems: Vec<Problem>,
}

/// Why a connection is missing or not complete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Of the connection or the file.
    pub name: String,
    pub reason: Reason,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// The app does not know this kind of database.
    Unknown(String),
    /// The container is not reachable from outside.
    NoPort,
    NoHost,
    /// The connection is there, but the way to it leads through another SSH server.
    JumpServer,
    Broken(String),
}

impl Found {
    fn add(&mut self, name: &str, origin: &str, read: std::result::Result<(DataSource, Credentials), Reason>) {
        match read {
            Ok((source, credentials)) => {
                let source = DataSource { name: name.to_owned(), ..source };
                self.connections.push(Connection { source, credentials, origin: origin.to_owned() });
            }
            Err(reason) => self.problem(name, reason),
        }
    }

    fn problem(&mut self, name: &str, reason: Reason) {
        self.problems.push(Problem { name: name.to_owned(), reason });
    }

    /// Adds a file that is at its usual place. One that cannot be read does not hide the others.
    fn add_file(&mut self, path: &Path, read: fn(&Path, &mut Found) -> Result<()>) {
        if let Err(error) = read(path, self) {
            self.problem(&path.display().to_string(), Reason::Broken(error.message));
        }
    }
}

/// Looks at the places where the other tools keep their connections for the user with this home folder.
pub fn find(home: &Path) -> Found {
    let mut found = Found::default();
    dbeaver::files(home).iter().for_each(|path| found.add_file(path, dbeaver::read));
    tableplus::files(home).iter().for_each(|path| found.add_file(path, tableplus::read));
    found
}

/// Reads a file that the user has chosen.
pub fn read_file(path: &Path) -> Result<Found> {
    let ending = path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let read = match ending.as_str() {
        "json" => dbeaver::read,
        "plist" => tableplus::read,
        "yaml" | "yml" => compose::read,
        _ => return Err(no_connections()),
    };
    let mut found = Found::default();
    read(path, &mut found)?;
    Ok(found)
}

fn no_connections() -> DbError {
    DbError::query("This is not a connection file of DBeaver, TablePlus or Docker Compose")
}

fn bytes(path: &Path) -> Result<Vec<u8>> {
    let problem = |error: std::io::Error| DbError::new(ErrorKind::Io, error.to_string());
    let mut bytes = Vec::new();
    File::open(path).map_err(problem)?.take(MAX_SIZE + 1).read_to_end(&mut bytes).map_err(problem)?;
    if bytes.len() as u64 > MAX_SIZE { Err(no_connections()) } else { Ok(bytes) }
}

/// The folders in a folder, in the order of their names.
fn folders(path: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(path).into_iter().flatten().flatten();
    let mut folders: Vec<_> = entries.map(|entry| entry.path()).filter(|path| path.is_dir()).collect();
    folders.sort();
    folders
}

/// A server with the usual settings, which the other tool may change.
fn server(engine: Engine, host: &str, port: Option<u16>) -> std::result::Result<DataSource, Reason> {
    if host.is_empty() {
        return Err(Reason::NoHost);
    }
    Ok(DataSource { host: host.to_owned(), port: port.unwrap_or(engine.default_port()), ..DataSource::new(engine) })
}

fn ssh(user: &str, host: &str, port: Option<u16>, key_file: &str) -> Ssh {
    let server = if user.is_empty() { host.to_owned() } else { format!("{user}@{host}") };
    Ssh { key_file: key_file.to_owned(), ..Ssh::at(&server, port) }
}

/// An unknown mode has to be at least as strict as what the user had chosen.
fn tls_at(modes: &[TlsMode], index: i64) -> TlsMode {
    usize::try_from(index).ok().and_then(|index| modes.get(index)).copied().unwrap_or(TlsMode::VerifyFull)
}

fn some(text: impl Into<String>) -> Option<String> {
    Some(text.into()).filter(|text| !text.is_empty())
}
