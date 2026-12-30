//! Changes to the list of data sources that come from the command line.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{DataSource, DbError, Engine, Result, Secret, SecretStore, Store, UrlExtras, source_folders};

/// The data source to change is given by its name or its id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceChange {
    Add { name: Option<String>, url: String },
    Change { source: String, name: Option<String>, url: Option<String> },
    Remove { source: String },
}

/// What such a change means for the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceStep {
    Put(Box<DataSource>),
    Remove(Uuid),
}

/// What programs get to know about a data source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedSource {
    pub id: Uuid,
    pub name: String,
    pub engine: Engine,
    /// Without the password. Empty for DynamoDB.
    pub url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
    pub read_only: bool,
}

impl From<&DataSource> for ListedSource {
    fn from(source: &DataSource) -> Self {
        Self {
            id: source.id,
            name: source.name.clone(),
            engine: source.engine,
            url: source.url(),
            folder: source.folder.clone(),
            read_only: source.read_only,
        }
    }
}

impl SourceChange {
    pub fn step(&self, sources: &[DataSource]) -> Result<SourceStep> {
        let put = |mut source: DataSource, name: &Option<String>, url: &Option<String>| {
            if let Some(url) = url {
                read(&mut source, url)?;
            }
            if let Some(name) = name {
                source.name.clone_from(name);
            }
            if source.name.is_empty() {
                source.name = source.suggested_name();
            }
            Ok(SourceStep::Put(Box::new(source)))
        };
        match self {
            Self::Add { name, url } => put(DataSource::new(Engine::Postgres), name, &Some(url.clone())),
            Self::Change { source, name, url } => put(find(sources, source)?.clone(), name, url),
            Self::Remove { source } => Ok(SourceStep::Remove(find(sources, source)?.id)),
        }
    }
}

/// Other programs of this computer can see the arguments of a command.
fn read(source: &mut DataSource, url: &str) -> Result<()> {
    let UrlExtras { password, unused } = source.read_url(url)?;
    if password.is_some() {
        return Err(DbError::query("Leave out the password. ripgrip asks for it when it connects"));
    }
    match unused.is_empty() {
        true => Ok(()),
        false => Err(DbError::query(format!("Not known in an address: {}", unused.join(", ")))),
    }
}

fn find<'a>(sources: &'a [DataSource], wanted: &str) -> Result<&'a DataSource> {
    let is_wanted = |source: &&DataSource| source.name == wanted || source.id.to_string() == wanted;
    let found: Vec<_> = sources.iter().filter(is_wanted).collect();
    match found[..] {
        [source] => Ok(source),
        [] => Err(DbError::query(format!("There is no data source {wanted}"))),
        _ => Err(DbError::query(format!("Several data sources are called {wanted}. Use the id instead"))),
    }
}

impl Store {
    /// For when the app does not run. Otherwise it would save its own list over this one.
    pub fn change_sources(&self, change: &SourceChange, secrets: &dyn SecretStore) -> Result<ListedSource> {
        let mut sources = self.load_sources()?;
        let mut forgotten = Ok(());
        let listed = match change.step(&sources)? {
            SourceStep::Put(source) => {
                let listed = ListedSource::from(&*source);
                match sources.iter_mut().find(|known| known.id == source.id) {
                    Some(known) => *known = *source,
                    None => sources.push(*source),
                }
                listed
            }
            SourceStep::Remove(id) => {
                let mut lines = source_folders::lines(&sources, &self.load_source_folders()?);
                lines.retain(|line| line.source != Some(id));
                let place = sources.iter().position(|source| source.id == id).expect("it is from this list");
                let removed = sources.remove(place);
                self.save_source_folders(&source_folders::arrange(&mut sources, lines))?;
                // Without this, the system would ask about passwords that are not there.
                if removed.save_password {
                    forgotten = Secret::ALL.into_iter().try_for_each(|secret| secrets.remove(id, secret));
                }
                forgotten = self.forget_source(id).and(forgotten);
                ListedSource::from(&removed)
            }
        };
        self.save_sources(&sources).and(forgotten).map(|()| listed)
    }

    /// Everything that is kept about it, except its consoles.
    pub fn forget_source(&self, id: Uuid) -> Result<()> {
        let forgotten = self.forget_history(id).and(self.forget_table_notes(id));
        let mut forgotten = self.forget_changes(Some(id)).and(forgotten);
        let mut mariadb = self.load_mariadb()?;
        if mariadb.remove(&id) {
            forgotten = self.save_mariadb(&mariadb).and(forgotten);
        }
        let (mut shown, _) = self.load_shown_schemas();
        let (hidden, added) = (shown.hidden.remove(&id), shown.added.remove(&id));
        if hidden.is_some() || added.is_some() {
            forgotten = self.save_shown_schemas(&shown).and(forgotten);
        }
        forgotten
    }
}
