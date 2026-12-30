//! The data sources that the user has chosen for files. A folder stands for all files in it, so that a script for one
//! database does not run on another one because that was open last.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{DataSource, Result, Store, store::write_atomic};

/// Where the SQL of a file runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub source: Uuid,
    /// The database on its server, unless that is the one of the data source itself.
    pub database: Option<String>,
}

impl Target {
    /// Its name for somebody to read.
    pub fn title(&self, source: &DataSource) -> String {
        match &self.database {
            Some(database) => source.for_database(database).title(),
            None => source.title(),
        }
    }
}

impl From<&DataSource> for Target {
    fn from(source: &DataSource) -> Self {
        Self { source: source.root(), database: source.parent.map(|_| source.database.clone()) }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FileSources(BTreeMap<PathBuf, Target>);

impl FileSources {
    /// What was chosen for just this file or folder.
    pub fn own(&self, path: &Path) -> Option<&Target> {
        self.0.get(path)
    }

    /// What holds for a file: its own choice, or that of the nearest folder. `exists` leaves out data sources that are
    /// gone.
    pub fn of(&self, path: &Path, exists: impl Fn(&Target) -> bool) -> Option<&Target> {
        path.ancestors().filter_map(|path| self.0.get(path)).find(|target| exists(target))
    }

    pub fn set(&mut self, path: &Path, target: Option<Target>) {
        match target {
            Some(target) => self.0.insert(path.to_owned(), target),
            None => self.0.remove(path),
        };
    }

    /// `moved` says where a file is now, if it has another place.
    pub fn follow(&mut self, moved: impl Fn(&Path) -> Option<PathBuf>) {
        let old = std::mem::take(&mut self.0).into_iter();
        self.0 = old.map(|(path, target)| (moved(&path).unwrap_or(path), target)).collect();
    }

    pub fn forget(&mut self, source: Uuid) {
        self.0.retain(|_, target| target.source != source);
    }
}

impl Store {
    pub fn load_file_sources(&self) -> Result<FileSources> {
        self.load_or_keep("file_sources.json")
    }

    pub fn save_file_sources(&self, sources: &FileSources) -> Result<()> {
        write_atomic(&self.root.join("file_sources.json"), &serde_json::to_string_pretty(sources)?)
    }
}
