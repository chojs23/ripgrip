//! How the user has arranged the columns of each table.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::PathBuf,
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    DataSource, Result, Store,
    store::{read_optional, write_atomic},
};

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

/// By the id of the database, the schema and the table.
type Layouts = BTreeMap<Uuid, BTreeMap<String, BTreeMap<String, ColumnLayout>>>;

impl Store {
    /// A layout that cannot be read is worth nothing, so it counts as missing.
    pub fn column_layout(&self, source: &DataSource, schema: &str, table: &str) -> ColumnLayout {
        let layout = |layouts: Layouts| layouts.get(&source.id)?.get(schema)?.get(table).cloned();
        self.column_layouts(source.root()).ok().and_then(layout).unwrap_or_default()
    }

    pub fn save_column_layout(
        &self,
        source: &DataSource,
        schema: &str,
        table: &str,
        layout: &ColumnLayout,
    ) -> Result<()> {
        let mut layouts = self.column_layouts(source.root()).unwrap_or_default();
        let tables = layouts.entry(source.id).or_default().entry(schema.to_owned()).or_default();
        if *layout == ColumnLayout::default() {
            tables.remove(table);
        } else {
            tables.insert(table.to_owned(), layout.clone());
        }
        write_atomic(&self.layouts_path(source.root()), &serde_json::to_string_pretty(&layouts)?)
    }

    pub fn forget_column_layouts(&self, root: Uuid) -> Result<()> {
        match fs::remove_file(self.layouts_path(root)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    fn column_layouts(&self, root: Uuid) -> Result<Layouts> {
        let text = read_optional(&self.layouts_path(root))?;
        Ok(text.map(|text| serde_json::from_str(&text)).transpose()?.unwrap_or_default())
    }

    fn layouts_path(&self, root: Uuid) -> PathBuf {
        self.root.join("columns").join(format!("{root}.json"))
    }
}
