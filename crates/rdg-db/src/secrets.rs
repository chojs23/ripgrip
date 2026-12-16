use std::{collections::HashMap, sync::Mutex};

use uuid::Uuid;

use crate::{DbError, ErrorKind, Result};

/// Keeps data source passwords out of the settings files.
pub trait SecretStore: Send + Sync {
    fn get(&self, source: Uuid) -> Result<Option<String>>;
    fn set(&self, source: Uuid, password: &str) -> Result<()>;
    fn remove(&self, source: Uuid) -> Result<()>;
}

/// The system keychain: Keychain on macOS, Credential Manager on Windows,
/// Secret Service on Linux.
pub struct KeychainSecrets;

impl KeychainSecrets {
    fn entry(source: Uuid) -> Result<keyring::Entry> {
        keyring::Entry::new("ripdatagrip", &source.to_string()).map_err(keychain_error)
    }
}

fn keychain_error(error: keyring::Error) -> DbError {
    DbError::new(ErrorKind::Io, format!("Keychain: {error}"))
}

impl SecretStore for KeychainSecrets {
    fn get(&self, source: Uuid) -> Result<Option<String>> {
        match Self::entry(source)?.get_password() {
            Ok(password) => Ok(Some(password)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn set(&self, source: Uuid, password: &str) -> Result<()> {
        Self::entry(source)?.set_password(password).map_err(keychain_error)
    }

    fn remove(&self, source: Uuid) -> Result<()> {
        match Self::entry(source)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }
}

/// Passwords that are forgotten when the app closes.
#[derive(Default)]
pub struct MemorySecrets(Mutex<HashMap<Uuid, String>>);

impl SecretStore for MemorySecrets {
    fn get(&self, source: Uuid) -> Result<Option<String>> {
        Ok(self.0.lock().unwrap().get(&source).cloned())
    }

    fn set(&self, source: Uuid, password: &str) -> Result<()> {
        self.0.lock().unwrap().insert(source, password.to_owned());
        Ok(())
    }

    fn remove(&self, source: Uuid) -> Result<()> {
        self.0.lock().unwrap().remove(&source);
        Ok(())
    }
}
