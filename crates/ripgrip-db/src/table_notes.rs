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
    Column, DataSource, ForeignKey, ObjectKind, Result, SourceColor, Store, Value, VirtualColumn, VirtualView,
    change::Item,
    copy::size,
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

/// The foreign keys that only the user knows, with the table that has their columns.
impl TableNote for Vec<ForeignKey> {
    const FOLDER: &'static str = "keys";
}

/// Those of a database.
pub type VirtualKeys = TableNotes<Vec<ForeignKey>>;

/// Colors for the rows that have this value in the column.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RowColor {
    pub column: String,
    pub value: Value,
    pub color: SourceColor,
}

/// Those of a table. The first one that fits a row counts, and that is the last one that the user has made.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RowColors(Vec<RowColor>);

impl TableNote for RowColors {
    const FOLDER: &'static str = "colors";
}

impl RowColors {
    /// Hardly any other row has the same long text, and the file would grow with it.
    const MAX_VALUE: usize = 1000;

    pub fn takes(value: &Value) -> bool {
        size(std::slice::from_ref(value)) <= Self::MAX_VALUE
    }

    pub fn set(&mut self, column: String, value: Value, color: Option<SourceColor>) {
        self.0.retain(|known| known.column != column || known.value != value);
        if let Some(color) = color {
            self.0.insert(0, RowColor { column, value, color });
        }
    }

    /// Those for the rows of a result, with the places of their columns. A result can have the columns of several
    /// tables.
    pub fn of_result(columns: &[Column], tables: &TableNotes<Self>) -> Vec<(usize, RowColor)> {
        let of_column = |(place, column): (usize, &Column)| {
            let origin = column.origin.as_ref()?;
            let Self(colors) = tables.get(&origin.schema)?.get(&origin.table)?;
            let colors = colors.iter().enumerate().filter(|(_, color)| color.column == origin.column);
            Some(colors.map(|(rank, color)| (rank, (place, color.clone()))).collect::<Vec<_>>())
        };
        let mut found: Vec<_> = columns.iter().enumerate().filter_map(of_column).flatten().collect();
        found.sort_by_key(|(rank, _)| *rank);
        found.into_iter().map(|(_, color)| color).collect()
    }
}

/// By the schema and the table.
pub type TableNotes<T> = BTreeMap<String, BTreeMap<String, T>>;

/// By the id of the database.
type Notes<T> = BTreeMap<Uuid, TableNotes<T>>;

/// Takes the notes along to the new name of a schema or a table.
pub fn rename_notes<T>(notes: &mut TableNotes<T>, item: &Item, name: &str) {
    match item {
        Item::Schema(old) => {
            if let Some(tables) = notes.remove(old) {
                notes.insert(name.to_owned(), tables);
            }
        }
        Item::Object(old) if matches!(old.kind, ObjectKind::Table(_)) => {
            if let Some(tables) = notes.get_mut(&old.schema)
                && let Some(note) = tables.remove(&old.name)
            {
                tables.insert(name.to_owned(), note);
            }
        }
        _ => {}
    }
}

impl Store {
    /// A note that cannot be read is worth nothing, so it counts as missing.
    pub fn table_note<T: TableNote>(&self, source: &DataSource, schema: &str, table: &str) -> T {
        let note = |mut notes: TableNotes<T>| notes.get_mut(schema)?.remove(table);
        self.notes_of(source).ok().and_then(note).unwrap_or_default()
    }

    /// Those of all tables.
    pub fn notes_of<T: TableNote>(&self, source: &DataSource) -> Result<TableNotes<T>> {
        let mut notes: Notes<T> = self.table_notes(source.root())?;
        Ok(notes.remove(&source.id).unwrap_or_default())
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

    /// Changes those of any table, and returns all of them. Nobody could write them again from memory, so a file that
    /// cannot be read stays as it is.
    pub fn change_notes<T: TableNote>(
        &self,
        source: &DataSource,
        change: impl FnOnce(&mut TableNotes<T>),
    ) -> Result<TableNotes<T>> {
        let mut notes: Notes<T> = self.table_notes(source.root())?;
        let own = notes.entry(source.id).or_default();
        let before = own.clone();
        change(own);
        own.values_mut().for_each(|tables| tables.retain(|_, note| *note != T::default()));
        let own = own.clone();
        if own != before {
            write_private(&self.notes_path(T::FOLDER, source.root()), &serde_json::to_string_pretty(&notes)?)?;
        }
        Ok(own)
    }

    pub fn forget_table_notes(&self, root: Uuid) -> Result<()> {
        let forget = |folder| match fs::remove_file(self.notes_path(folder, root)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        };
        let folders = [
            ColumnLayout::FOLDER,
            UsedFilters::FOLDER,
            Vec::<ForeignKey>::FOLDER,
            RowColors::FOLDER,
            Vec::<VirtualColumn>::FOLDER,
            VirtualView::FOLDER,
        ];
        folders.map(forget).into_iter().collect()
    }

    fn table_notes<T: TableNote>(&self, root: Uuid) -> Result<Notes<T>> {
        let text = read_optional(&self.notes_path(T::FOLDER, root))?;
        Ok(text.map(|text| serde_json::from_str(&text)).transpose()?.unwrap_or_default())
    }

    fn notes_path(&self, folder: &str, root: Uuid) -> PathBuf {
        self.root.join(folder).join(format!("{root}.json"))
    }
}
