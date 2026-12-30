//! The tabs that are open, so that they are there again after a restart.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    CsvStyle, DataSource, DbObject, Result, Store,
    diagram::Scope,
    store::{read_optional, write_quickly},
};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTabs {
    /// Those of the main window.
    pub layout: SavedLayout,
    pub others: Vec<SavedWindow>,
    /// What the user has opened lately, the last one first. Some of it is closed.
    pub recent: Vec<SavedTab>,
}

/// A window next to the main one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedWindow {
    /// Left, top, width and height.
    pub bounds: [f32; 4],
    pub layout: SavedLayout,
}

/// How groups of tabs share the window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SavedLayout {
    Group(SavedGroup),
    Split(Box<SavedSplit>),
}

impl Default for SavedLayout {
    fn default() -> Self {
        SavedLayout::Group(SavedGroup::default())
    }
}

impl SavedLayout {
    pub fn tabs(&self) -> Vec<&SavedTab> {
        match self {
            SavedLayout::Group(group) => group.tabs.iter().collect(),
            SavedLayout::Split(split) => split.parts.iter().flat_map(SavedLayout::tabs).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedSplit {
    /// Whether the second part is below the first one, and not on its right.
    pub below: bool,
    /// How much of the space the first part takes, from 0 to 1.
    pub share: f32,
    pub parts: [SavedLayout; 2],
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedGroup {
    pub tabs: Vec<SavedTab>,
    /// The position of the one that was in front.
    pub active: usize,
    /// Whether the user worked in this group.
    pub focused: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTab {
    /// The data source that the user has set up.
    pub source: Uuid,
    /// The database on its server, unless that is the one of the data source itself.
    pub database: Option<String>,
    pub content: TabContent,
    #[serde(default)]
    pub pinned: bool,
    /// Gives way to the next one that is only looked at.
    #[serde(default)]
    pub preview: bool,
}

/// What a tab shows.
///
/// Comparisons are not here: they are about two places, and take a choice of the user each time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TabContent {
    /// The name of a console.
    Console(String),
    File(PathBuf),
    /// A file with separated values, as a table.
    Csv {
        path: PathBuf,
        /// How to read it, if the user has chosen that.
        #[serde(default)]
        style: Option<CsvStyle>,
    },
    Table {
        schema: String,
        table: String,
        /// SQL for `WHERE` and `ORDER BY`.
        #[serde(default)]
        filter: String,
        #[serde(default)]
        order: String,
    },
    /// The rows of a virtual view.
    VirtualView {
        schema: String,
        name: String,
    },
    Ddl(DbObject),
    Diagram(Scope),
    /// The keys of a Redis database.
    Keys,
    /// The channels of a Redis server.
    Channels,
    Status,
    Checkup,
}

impl SavedTab {
    pub fn new(source: &DataSource, content: TabContent) -> Self {
        let database = source.parent.map(|_| source.database.clone());
        Self { source: source.root(), database, content, pinned: false, preview: false }
    }

    /// Whether one tab is enough for both. The rows of a table can be filtered in it.
    pub fn is_same_as(&self, other: &SavedTab) -> bool {
        let same_content = match (&self.content, &other.content) {
            (TabContent::Table { schema, table, .. }, TabContent::Table { schema: s, table: t, .. }) => {
                (schema, table) == (s, t)
            }
            // The user can let a file run on another data source, and it is still the same file.
            (TabContent::File(path), TabContent::File(other)) => return path == other,
            (TabContent::Csv { path, .. }, TabContent::Csv { path: other, .. }) => return path == other,
            // A console can move to another database of its server.
            (TabContent::Console(name), TabContent::Console(other_name)) => {
                return (self.source, name) == (other.source, other_name);
            }
            (one, other) => one == other,
        };
        same_content && (self.source, &self.database) == (other.source, &other.database)
    }
}

impl Store {
    /// A file that cannot be read is worth less than a start without errors.
    pub fn load_tabs(&self) -> SavedTabs {
        let text = read_optional(&self.root.join("tabs.json")).ok().flatten();
        text.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    pub fn save_tabs(&self, tabs: &SavedTabs) -> Result<()> {
        write_quickly(&self.root.join("tabs.json"), &serde_json::to_string_pretty(tabs)?)
    }
}
