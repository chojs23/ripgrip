use std::{collections::HashMap, sync::Mutex};

use keyring::Error;
use uuid::Uuid;

use crate::{DbError, ErrorKind, Result};

/// What a data source can have a password for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Secret {
    /// The database.
    Password,
    /// The SSH server, or the key file for it.
    Ssh,
}

impl Secret {
    pub const ALL: [Secret; 2] = [Secret::Password, Secret::Ssh];
}

/// The passwords of one data source, as far as they are known.
///
/// This has no `Debug`, so that they cannot end up in a log.
#[derive(Clone, Default)]
pub struct Credentials {
    pub password: Option<String>,
    pub ssh: Option<String>,
}

impl Credentials {
    pub fn get(&self, secret: Secret) -> Option<&str> {
        match secret {
            Secret::Password => self.password.as_deref(),
            Secret::Ssh => self.ssh.as_deref(),
        }
    }

    pub fn set(&mut self, secret: Secret, value: Option<String>) {
        match secret {
            Secret::Password => self.password = value,
            Secret::Ssh => self.ssh = value,
        }
    }
}

/// Keeps the passwords of data sources out of the settings files.
pub trait SecretStore: Send + Sync {
    fn get(&self, source: Uuid, secret: Secret) -> Result<Option<String>>;
    fn set(&self, source: Uuid, secret: Secret, password: &str) -> Result<()>;
    fn remove(&self, source: Uuid, secret: Secret) -> Result<()>;
}

/// The system keychain: Keychain on macOS, Credential Manager on Windows,
/// Secret Service on Linux.
pub struct KeychainSecrets;

impl KeychainSecrets {
    fn entry(source: Uuid, secret: Secret) -> keyring::Result<keyring::Entry> {
        let name = match secret {
            Secret::Password => source.to_string(),
            Secret::Ssh => format!("{source} ssh"),
        };
        keyring::Entry::new("ripgrip", &name)
    }
}

fn keychain_error(error: keyring::Error) -> DbError {
    let message = match error {
        Error::NoDefaultStore => "The password is only kept until the app closes, as this system has no keychain. \
             On Linux, GNOME Keyring or KWallet provides one."
            .into(),
        error => format!("Keychain: {error}"),
    };
    DbError::new(ErrorKind::Io, message)
}

impl SecretStore for KeychainSecrets {
    fn get(&self, source: Uuid, secret: Secret) -> Result<Option<String>> {
        match Self::entry(source, secret).and_then(|entry| entry.get_password()) {
            Ok(password) => Ok(Some(password)),
            Err(Error::NoEntry | Error::NoDefaultStore) => Ok(None),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn set(&self, source: Uuid, secret: Secret, password: &str) -> Result<()> {
        Self::entry(source, secret).and_then(|entry| entry.set_password(password)).map_err(keychain_error)
    }

    fn remove(&self, source: Uuid, secret: Secret) -> Result<()> {
        match Self::entry(source, secret).and_then(|entry| entry.delete_credential()) {
            Ok(()) | Err(Error::NoEntry | Error::NoDefaultStore) => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }
}

/// Passwords that are forgotten when the app closes.
#[derive(Default)]
pub struct MemorySecrets(Mutex<HashMap<(Uuid, Secret), String>>);

impl SecretStore for MemorySecrets {
    fn get(&self, source: Uuid, secret: Secret) -> Result<Option<String>> {
        Ok(self.0.lock().unwrap().get(&(source, secret)).cloned())
    }

    fn set(&self, source: Uuid, secret: Secret, password: &str) -> Result<()> {
        self.0.lock().unwrap().insert((source, secret), password.to_owned());
        Ok(())
    }

    fn remove(&self, source: Uuid, secret: Secret) -> Result<()> {
        self.0.lock().unwrap().remove(&(source, secret));
        Ok(())
    }
}
