//! What the user has set for the whole app.

use std::collections::BTreeMap;

use rdg_sql::{Letters, Style};
use serde::{Deserialize, Serialize};

use crate::{
    Display, Result, Store,
    complete::Template,
    store::{read_optional, write_atomic},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub look: Look,
    /// How large everything is, in percent.
    pub zoom: u32,
    /// The font of everything but SQL and data. `None` for the one that comes with the app.
    pub text_font: Option<String>,
    /// The font of SQL and data.
    pub code_font: Option<String>,
    pub colors: Colors,
    /// The text size of SQL and data, in pixels.
    pub code_size: u32,
    /// How many rows a query or a table loads at once.
    pub page_size: usize,
    pub display: Display,
    /// Whether the editor shows the name of the column in front of each inserted value.
    pub column_names: bool,
    pub format: Format,
    /// Made by the user. One with the name of a built-in template replaces it.
    pub templates: Vec<Template>,
    /// Whether one click on a table in the explorer shows it, in a tab that the next one takes
    /// over. Each click runs a query, so this is off at first.
    pub preview_tabs: bool,
    /// How many tabs a group has at most. The one that was not used for the longest time then
    /// makes room, unless it is pinned or has something to lose.
    pub tab_limit: Option<usize>,
    pub after_closing: AfterClosing,
    /// Whether the folders of the keys are shown next to them, for Redis.
    pub key_folders: bool,
    /// The keys of the commands that the user has changed, by the id of the command. `None`
    /// takes the key away.
    pub shortcuts: BTreeMap<String, Option<String>>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Look {
    /// As the operating system wants it.
    #[default]
    System,
    Light,
    Dark,
}

/// Which tab to show when the one in front closes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AfterClosing {
    #[default]
    Right,
    Left,
    UsedLast,
}

/// The colours that the user has changed, by the id of the colour, such as `"#cf8e6d"`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Colors {
    pub light: BTreeMap<String, String>,
    pub dark: BTreeMap<String, String>,
}

/// How the editor formats SQL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Format {
    pub keywords: Keywords,
    pub indent: usize,
    /// Lines break when they would get longer.
    pub width: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Keywords {
    Upper,
    Lower,
    AsWritten,
}

impl Default for Format {
    fn default() -> Self {
        Self { keywords: Keywords::Upper, indent: 4, width: 100 }
    }
}

impl Format {
    pub fn style(&self) -> Style {
        let keywords = match self.keywords {
            Keywords::Upper => Letters::Upper,
            Keywords::Lower => Letters::Lower,
            Keywords::AsWritten => Letters::AsWritten,
        };
        // Someone may have edited the file by hand.
        Style { keywords, indent: self.indent.min(16), width: self.width.max(20) }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            look: Look::System,
            zoom: 100,
            text_font: None,
            code_font: None,
            colors: Colors::default(),
            code_size: 13,
            page_size: 500,
            display: Display::default(),
            column_names: true,
            preview_tabs: false,
            tab_limit: None,
            after_closing: AfterClosing::default(),
            format: Format::default(),
            templates: Vec::new(),
            key_folders: false,
            shortcuts: BTreeMap::new(),
        }
    }
}

impl Store {
    pub fn load_settings(&self) -> Result<Settings> {
        let text = read_optional(&self.root.join("settings.json"))?;
        let settings: Settings = text.map(|text| serde_json::from_str(&text)).transpose()?.unwrap_or_default();
        // Someone may have edited the file by hand.
        Ok(Settings {
            zoom: settings.zoom.clamp(50, 300),
            code_size: settings.code_size.clamp(8, 40),
            page_size: settings.page_size.max(1),
            tab_limit: settings.tab_limit.map(|limit| limit.max(1)),
            ..settings
        })
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        write_atomic(&self.root.join("settings.json"), &serde_json::to_string_pretty(settings)?)
    }
}
