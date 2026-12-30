#[cfg(target_os = "macos")]
mod mac;
mod one_item;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use keyring::Error;
use uuid::Uuid;

use self::one_item::OneItem;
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

/// The system keychain: Keychain on macOS, Credential Manager on Windows, Secret Service on Linux.
pub fn keychain() -> Arc<dyn SecretStore> {
    // Only macOS asks the user about each item. Windows has no room for all passwords in one.
    match cfg!(target_os = "macos") {
        true => Arc::new(OneItem::new(SystemItems)),
        false => Arc::new(EachItem(SystemItems)),
    }
}

/// Texts that the system keeps under a name.
trait Items: Send + Sync {
    fn read(&self, name: &str) -> Result<Option<String>>;
    fn write(&self, name: &str, text: &str) -> Result<()>;
    fn delete(&self, name: &str) -> Result<()>;
}

struct SystemItems;

fn entry(name: &str) -> keyring::Result<keyring::Entry> {
    keyring::Entry::new("ripgrip", name)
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

impl Items for SystemItems {
    fn read(&self, name: &str) -> Result<Option<String>> {
        #[cfg(target_os = "macos")]
        let read = mac::read(name);
        #[cfg(not(target_os = "macos"))]
        let read = entry(name).and_then(|entry| entry.get_password());
        match read {
            Ok(text) => Ok(Some(text)),
            Err(Error::NoEntry | Error::NoDefaultStore) => Ok(None),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn write(&self, name: &str, text: &str) -> Result<()> {
        #[cfg(target_os = "macos")]
        let written = mac::write(name, text);
        #[cfg(not(target_os = "macos"))]
        let written = entry(name).and_then(|entry| entry.set_password(text));
        written.map_err(keychain_error)
    }

    fn delete(&self, name: &str) -> Result<()> {
        #[cfg(target_os = "macos")]
        let deleted = mac::delete(name);
        #[cfg(not(target_os = "macos"))]
        let deleted = entry(name).and_then(|entry| entry.delete_credential());
        match deleted {
            Ok(()) | Err(Error::NoEntry | Error::NoDefaultStore) => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }
}

fn item_name(source: Uuid, secret: Secret) -> String {
    match secret {
        Secret::Password => source.to_string(),
        Secret::Ssh => format!("{source} ssh"),
    }
}

/// Every password has an item of its own.
struct EachItem<I>(I);

impl<I: Items> SecretStore for EachItem<I> {
    fn get(&self, source: Uuid, secret: Secret) -> Result<Option<String>> {
        self.0.read(&item_name(source, secret))
    }

    fn set(&self, source: Uuid, secret: Secret, password: &str) -> Result<()> {
        self.0.write(&item_name(source, secret), password)
    }

    fn remove(&self, source: Uuid, secret: Secret) -> Result<()> {
        self.0.delete(&item_name(source, secret))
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
