//! All passwords in one item of the keychain, so that macOS asks the user about one.

use std::{collections::BTreeMap, sync::Mutex};

use uuid::Uuid;

use super::{Items, Secret, SecretStore, item_name};
use crate::{DbError, ErrorKind, Result};

const NAME: &str = "passwords";

type Passwords = BTreeMap<String, String>;

pub(super) struct OneItem<I> {
    items: I,
    /// What the item holds, once somebody has needed it.
    known: Mutex<Option<Passwords>>,
}

impl<I: Items> OneItem<I> {
    pub(super) fn new(items: I) -> Self {
        Self { items, known: Mutex::default() }
    }

    /// While macOS asks the user, everybody else waits here, and then needs no question.
    fn with<T>(&self, work: impl FnOnce(&mut Passwords) -> Result<T>) -> Result<T> {
        let mut known = self.known.lock().unwrap();
        let passwords = match &mut *known {
            Some(passwords) => passwords,
            None => known.insert(self.load()?),
        };
        work(passwords)
    }

    fn load(&self) -> Result<Passwords> {
        let Some(text) = self.items.read(NAME)? else { return Ok(Passwords::new()) };
        // The error of the parser could quote a password.
        serde_json::from_str(&text)
            .map_err(|_| DbError::new(ErrorKind::Io, "Keychain: the item “passwords” of ripgrip cannot be read"))
    }

    fn change(&self, passwords: &mut Passwords, name: &str, password: Option<&str>) -> Result<()> {
        let mut changed = passwords.clone();
        match password {
            Some(password) => changed.insert(name.to_owned(), password.to_owned()),
            None => changed.remove(name),
        };
        if changed == *passwords {
            return Ok(());
        }
        match changed.is_empty() {
            true => self.items.delete(NAME)?,
            false => self.items.write(NAME, &serde_json::to_string(&changed).expect("texts are valid JSON"))?,
        }
        *passwords = changed;
        Ok(())
    }
}

/// Earlier versions had an item for each password. It moves when it is needed, as macOS asks about each of them.
impl<I: Items> SecretStore for OneItem<I> {
    fn get(&self, source: Uuid, secret: Secret) -> Result<Option<String>> {
        let name = item_name(source, secret);
        self.with(|passwords| {
            if let Some(password) = passwords.get(&name) {
                return Ok(Some(password.clone()));
            }
            let Some(password) = self.items.read(&name)? else { return Ok(None) };
            match self.change(passwords, &name, Some(&password)).and_then(|()| self.items.delete(&name)) {
                Ok(()) => {}
                Err(error) => log::warn!("A password stays in its own item: {error}"),
            }
            Ok(Some(password))
        })
    }

    fn set(&self, source: Uuid, secret: Secret, password: &str) -> Result<()> {
        let name = item_name(source, secret);
        self.with(|passwords| self.change(passwords, &name, Some(password)))?;
        self.items.delete(&name)
    }

    fn remove(&self, source: Uuid, secret: Secret) -> Result<()> {
        let name = item_name(source, secret);
        self.with(|passwords| self.change(passwords, &name, None))?;
        self.items.delete(&name)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    /// Notes which items were read.
    #[derive(Default)]
    struct Kept {
        texts: Mutex<HashMap<String, String>>,
        reads: Mutex<Vec<String>>,
    }

    impl Kept {
        fn names(&self) -> Vec<String> {
            self.texts.lock().unwrap().keys().cloned().collect()
        }
    }

    impl Items for &Kept {
        fn read(&self, name: &str) -> Result<Option<String>> {
            let text = self.texts.lock().unwrap().get(name).cloned();
            self.reads.lock().unwrap().extend(text.is_some().then(|| name.to_owned()));
            Ok(text)
        }

        fn write(&self, name: &str, text: &str) -> Result<()> {
            self.texts.lock().unwrap().insert(name.to_owned(), text.to_owned());
            Ok(())
        }

        fn delete(&self, name: &str) -> Result<()> {
            self.texts.lock().unwrap().remove(name);
            Ok(())
        }
    }

    #[test]
    fn the_passwords_of_all_data_sources_are_read_at_once() {
        let kept = Kept::default();
        let sources = [Uuid::new_v4(), Uuid::new_v4()];
        let first = OneItem::new(&kept);
        for source in sources {
            first.set(source, Secret::Password, "of the server").unwrap();
            first.set(source, Secret::Ssh, "of the tunnel").unwrap();
        }
        assert_eq!(kept.names(), [NAME]);

        let after_restart = OneItem::new(&kept);
        for source in sources {
            assert_eq!(after_restart.get(source, Secret::Password).unwrap().as_deref(), Some("of the server"));
            assert_eq!(after_restart.get(source, Secret::Ssh).unwrap().as_deref(), Some("of the tunnel"));
        }
        assert_eq!(*kept.reads.lock().unwrap(), [NAME]);

        for source in sources {
            Secret::ALL.iter().for_each(|secret| after_restart.remove(source, *secret).unwrap());
        }
        assert!(kept.names().is_empty());
    }

    #[test]
    fn a_password_of_an_earlier_version_moves_to_the_others() {
        let (kept, source) = (Kept::default(), Uuid::new_v4());
        (&kept).write(&item_name(source, Secret::Ssh), "old").unwrap();
        assert_eq!(OneItem::new(&kept).get(source, Secret::Ssh).unwrap().as_deref(), Some("old"));
        assert_eq!(kept.names(), [NAME]);
        assert_eq!(OneItem::new(&kept).get(source, Secret::Ssh).unwrap().as_deref(), Some("old"));
    }
}
