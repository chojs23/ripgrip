//! What is remembered for each table.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::PathBuf,
};

use ripgrip_sql::Dialect;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use uuid::Uuid;

use crate::{
    DataSource, Result, Store,
    history::may_be_kept,
    store::{read_optional, write_private},
};

/// Something that the files have for each table, unless it is the default.
pub trait TableNote: Clone + Default + PartialEq + Serialize + DeserializeOwned {
    /// It has a file for each data source.
    const FOLDER: &'static str;
}

/// How the user has arranged the columns.
///
/// Only holds what the user has changed. It names the columns, so that it still fits after
/// others were added or removed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColumnLayout {
    /// These stay at the left, in this order.
    pub pinned: Vec<String>,
    /// The others from left to right. Empty if they are in the order of the table.
    pub order: Vec<String>,
    pub hidden: BTreeSet<String>,
    pub widths: BTreeMap<String, f32>,
}

impl TableNote for ColumnLayout {
    const FOLDER: &'static str = "columns";
}

/// The conditions that the user has filtered the rows with. The last one comes first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UsedFilters(Vec<String>);

impl TableNote for UsedFilters {
    const FOLDER: &'static str = "filters";
}

impl UsedFilters {
    const KEPT: usize = 20;

    pub fn all(&self) -> &[String] {
        &self.0
    }

    pub fn add(&mut self, filter: &str, dialect: Dialect) {
        let filter = filter.trim();
        if !filter.is_empty() && may_be_kept(filter, dialect) {
            self.remove(filter);
            self.0.insert(0, filter.to_owned());
            self.0.truncate(Self::KEPT);
        }
    }

    pub fn remove(&mut self, filter: &str) {
        self.0.retain(|other| other != filter);
    }
}

/// By the id of the database, the schema and the table.
type Notes<T> = BTreeMap<Uuid, BTreeMap<String, BTreeMap<String, T>>>;

impl Store {
    /// A note that cannot be read is worth nothing, so it counts as missing.
    pub fn table_note<T: TableNote>(&self, source: &DataSource, schema: &str, table: &str) -> T {
        let note = |mut notes: Notes<T>| notes.get_mut(&source.id)?.get_mut(schema)?.remove(table);
        self.table_notes(source.root()).ok().and_then(note).unwrap_or_default()
    }

    pub fn save_table_note<T: TableNote>(
        &self,
        source: &DataSource,
        schema: &str,
        table: &str,
        note: &T,
    ) -> Result<()> {
        let mut notes: Notes<T> = self.table_notes(source.root()).unwrap_or_default();
        let tables = notes.entry(source.id).or_default().entry(schema.to_owned()).or_default();
        if *note == T::default() {
            tables.remove(table);
        } else {
            tables.insert(table.to_owned(), note.clone());
        }
        write_private(&self.notes_path(T::FOLDER, source.root()), &serde_json::to_string_pretty(&notes)?)
    }

    pub fn forget_table_notes(&self, root: Uuid) -> Result<()> {
        let forget = |folder| match fs::remove_file(self.notes_path(folder, root)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        };
        forget(ColumnLayout::FOLDER).and(forget(UsedFilters::FOLDER))
    }

    fn table_notes<T: TableNote>(&self, root: Uuid) -> Result<Notes<T>> {
        let text = read_optional(&self.notes_path(T::FOLDER, root))?;
        Ok(text.map(|text| serde_json::from_str(&text)).transpose()?.unwrap_or_default())
    }

    fn notes_path(&self, folder: &str, root: Uuid) -> PathBuf {
        self.root.join(folder).join(format!("{root}.json"))
    }
}
