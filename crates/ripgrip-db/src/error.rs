use std::fmt;

use crate::Secret;

pub type Result<T, E = DbError> = std::result::Result<T, E>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The server could not be reached or dropped the connection.
    Connection,
    /// The server refused the user name or password.
    Auth,
    /// The SSH server did, or there is no passphrase for the key.
    SshAuth,
    /// The user has never been on this SSH server, so nobody has checked its key yet.
    SshHost,
    /// The server rejected or failed the statement.
    Query,
    /// The user stopped the statement.
    Cancelled,
    /// It failed or was stopped, and what it did before that could not be undone.
    Partial,
    /// Reading or writing a local file failed.
    Io,
}

#[derive(Debug, Clone)]
pub struct DbError {
    pub kind: ErrorKind,
    pub message: String,
    /// Byte offset of the problem in the statement that was sent.
    pub position: Option<usize>,
}

impl DbError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into(), position: None }
    }

    /// What to ask the user for before the next try.
    pub fn missing_secret(&self) -> Option<Secret> {
        match self.kind {
            ErrorKind::Auth => Some(Secret::Password),
            ErrorKind::SshAuth => Some(Secret::Ssh),
            _ => None,
        }
    }

    /// The fingerprint that the user has to accept before the next try. It is the last word of the message.
    pub fn unknown_key(&self) -> Option<&str> {
        self.message.split_whitespace().last().filter(|_| self.kind == ErrorKind::SshHost)
    }

    /// For a statement that was not even tried, as it counts on something that was lost before it.
    pub fn not_run_after(loss: &str) -> Self {
        let note = "Nothing was run, as the connection was lost. The next run starts a new session.";
        Self::new(ErrorKind::Connection, format!("{note}\n{loss}"))
    }

    pub fn query(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Query, message)
    }
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for DbError {}

impl From<std::io::Error> for DbError {
    fn from(error: std::io::Error) -> Self {
        Self::new(ErrorKind::Io, error.to_string())
    }
}

impl From<serde_json::Error> for DbError {
    fn from(error: serde_json::Error) -> Self {
        Self::new(ErrorKind::Io, error.to_string())
    }
}
