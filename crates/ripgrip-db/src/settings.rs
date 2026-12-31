//! What the user has set for the whole app.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::RangeInclusive,
    path::PathBuf,
};

use ripgrip_sql::{ParameterStyles, Style};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    CsvStyle, Display, McpAccess, Proxy, Result, Store, complete::Template, export_options::ExportOptions,
    store::write_atomic,
};

/// The text sizes of SQL and data, in pixels.
pub const CODE_SIZES: RangeInclusive<u32> = 8..=40;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub language: Language,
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
    /// Whether Save also formats the SQL. Consoles that save themselves stay as they are.
    pub format_on_save: bool,
    /// Whether the editor takes the keys of Vim.
    pub vim_mode: bool,
    pub editor: EditorLook,
    pub completing: Completing,
    pub run_scope: RunScope,
    /// What comes of a statement is shown right below it, instead of in a panel.
    pub results_in_editor: bool,
    /// Whether the rows that a statement changes are kept on this computer, to undo it.
    pub keeps_old_rows: bool,
    /// Whether a console asks before a change of the structure that loses data or makes others wait.
    pub asks_before_risks: bool,
    pub parameters: Parameters,
    /// How the editor formats SQL.
    pub format: Style,
    /// The ids of the checks that the editor leaves out, from [`crate::code::Check`].
    pub ignored_checks: BTreeSet<String>,
    /// Made by the user. One with the name of a built-in template replaces it.
    pub templates: Vec<Template>,
    pub macros: Vec<Macro>,
    pub csv_styles: Vec<CsvStyle>,
    pub export: ExportOptions,
    pub scripts: Vec<SavedScript>,
    /// Where the user has found programs such as `pg_dump`, by their names.
    pub programs: BTreeMap<String, PathBuf>,
    pub mcp: McpAccess,
    /// Whether one click on a table in the explorer shows it, in a tab that the next one takes
    /// over. Each click runs a query, so this is off at first.
    pub preview_tabs: bool,
    /// How many tabs a group has at most. The one that was not used for the longest time then
    /// makes room, unless it is pinned or has something to lose.
    pub tab_limit: Option<usize>,
    pub after_closing: AfterClosing,
    pub tabs_place: TabsPlace,
    pub new_versions: NewVersions,
    /// The way to servers that cannot be reached directly.
    pub proxy: Option<Proxy>,
    /// The system tells about the end of work that took this many seconds, while the user is in
    /// another app. `None` for never.
    pub tell_after: Option<u32>,
    /// The user hears about a transaction of a console that nobody has used for this many seconds.
    /// `None` for never.
    pub tell_transaction_after: Option<u32>,
    pub explorer: ExplorerLook,
    /// Whether the folders of the keys are shown next to them, for Redis.
    pub key_folders: bool,
    pub keymap: Keymap,
    /// The keys of the commands that the user has changed, by the id of the command. One without
    /// keys has lost those of the keymap.
    pub shortcuts: BTreeMap<String, Keys>,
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

/// The language of the menus and messages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Language {
    /// That of the operating system, if the app knows it.
    #[default]
    System,
    English,
    Korean,
    Japanese,
    SimplifiedChinese,
    Spanish,
    German,
    French,
}

/// What of the text runs while nothing is selected.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunScope {
    /// The statement at the caret. In a query that is only a part of it, the user picks one of the two.
    // An older version has saved the name of its default, which was the next one.
    #[default]
    #[serde(alias = "statement")]
    StatementOrQuery,
    #[serde(rename = "whole-statement")]
    Statement,
    /// The innermost query around the caret.
    Query,
    /// The statement at the caret and all that follow.
    Rest,
    Everything,
    /// The user picks one of the others each time.
    Ask,
}

/// What happens to the parameters of a query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Parameters {
    /// Whether the app asks for their values. The database gets them as they are otherwise.
    pub ask: bool,
    /// Examples of other ways to write them, for [`ParameterStyles::new`].
    pub styles: String,
}

impl Default for Parameters {
    fn default() -> Self {
        Self { ask: true, styles: String::new() }
    }
}

impl Parameters {
    pub fn styles(&self) -> ParameterStyles {
        if self.ask { ParameterStyles::new(&self.styles) } else { ParameterStyles::default() }
    }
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

/// Where the open tabs are listed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TabsPlace {
    #[default]
    Top,
    /// One below the other, above the panel on the left.
    Left,
}

/// What the app does about newer versions of itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NewVersions {
    /// Tells the user, who decides when it is a good time.
    #[default]
    Tell,
    /// Downloads them, and installs them when the user quits.
    Install,
    /// Never asks whether there are any.
    Ignore,
}

/// Whose keys the commands have, as far as the user has not changed them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Keymap {
    #[default]
    Usual,
    #[serde(rename = "datagrip")]
    DataGrip,
    #[serde(rename = "vscode")]
    VsCode,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SavedKeys")]
pub struct Keys(pub Vec<String>);

/// A command could only have a single key at first, or `null` for none.
#[derive(Deserialize)]
#[serde(untagged)]
enum SavedKeys {
    All(Vec<String>),
    Single(Option<String>),
}

impl From<SavedKeys> for Keys {
    fn from(saved: SavedKeys) -> Self {
        Keys(match saved {
            SavedKeys::All(keys) => keys,
            SavedKeys::Single(key) => key.into_iter().collect(),
        })
    }
}

/// The colours that the user has changed, by the id of the colour, such as `"#cf8e6d"`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Colors {
    pub light: BTreeMap<String, String>,
    pub dark: BTreeMap<String, String>,
}

/// What the explorer shows of a database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExplorerLook {
    /// Tables, views and routines have a folder each.
    pub object_folders: bool,
    /// So have the columns, keys and indexes of a table.
    pub part_folders: bool,
    /// Also folders with nothing in them.
    pub empty_folders: bool,
    /// Columns are sorted by name, not as the table has them.
    pub sort_columns: bool,
    /// Types, arguments and the columns of keys stand next to the names.
    pub details: bool,
    pub comments: bool,
}

impl Default for ExplorerLook {
    fn default() -> Self {
        Self {
            object_folders: true,
            part_folders: true,
            empty_folders: false,
            sort_columns: false,
            details: true,
            comments: true,
        }
    }
}

/// Keys that the user has recorded in an editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Macro {
    pub name: String,
    pub keys: Vec<KeyPress>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyPress {
    /// With its modifiers, such as `cmd-shift-left`.
    pub key: String,
    /// The text that it types. That depends on the keyboard.
    pub typed: Option<String>,
}

/// What the editor shows next to the text itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorLook {
    /// Lines that are too long go on below, instead of beyond the edge.
    pub wrap_lines: bool,
    /// Dots for spaces and arrows for tabs.
    pub spaces: bool,
    pub indent_guides: bool,
    /// The first line of a statement stays at the top while the user scrolls through the rest.
    pub pinned_lines: bool,
    /// Turning the wheel with Ctrl or Cmd changes the text size of SQL and data.
    pub wheel_zoom: bool,
}

impl Default for EditorLook {
    fn default() -> Self {
        Self { wrap_lines: false, spaces: false, indent_guides: true, pinned_lines: true, wheel_zoom: true }
    }
}

/// How the editor completes what the user types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Completing {
    /// Otherwise the names only come with the key for them.
    pub while_typing: bool,
    /// `or` does not find `Orders`. Keywords and functions are the same in any case.
    pub match_case: bool,
    pub qualify: Qualify,
    /// Otherwise only the tables and routines of the current schema come up.
    pub all_schemas: bool,
    /// A table comes with a short name behind it, such as `customers c`.
    pub table_aliases: bool,
    /// Otherwise the most likely one is the first.
    pub by_name: bool,
    /// A function comes with parentheses behind it.
    pub parentheses: bool,
}

impl Default for Completing {
    fn default() -> Self {
        Self {
            while_typing: true,
            match_case: false,
            qualify: Qualify::default(),
            all_schemas: true,
            table_aliases: false,
            by_name: false,
            parentheses: true,
        }
    }
}

/// When a completed name has its schema in front of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Qualify {
    /// Outside of the current schema.
    #[default]
    WhereNeeded,
    Always,
    Never,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Language::System,
            look: Look::System,
            zoom: 100,
            text_font: None,
            code_font: None,
            colors: Colors::default(),
            code_size: 13,
            page_size: 500,
            display: Display::default(),
            column_names: true,
            format_on_save: false,
            vim_mode: false,
            editor: EditorLook::default(),
            completing: Completing::default(),
            run_scope: RunScope::default(),
            results_in_editor: false,
            keeps_old_rows: true,
            asks_before_risks: true,
            parameters: Parameters::default(),
            preview_tabs: false,
            tab_limit: None,
            after_closing: AfterClosing::default(),
            tabs_place: TabsPlace::default(),
            new_versions: NewVersions::default(),
            format: Style::default(),
            ignored_checks: BTreeSet::new(),
            templates: Vec::new(),
            macros: Vec::new(),
            csv_styles: Vec::new(),
            export: ExportOptions::default(),
            scripts: Vec::new(),
            programs: BTreeMap::new(),
            mcp: McpAccess::default(),
            proxy: None,
            tell_after: Some(10),
            tell_transaction_after: Some(300),
            explorer: ExplorerLook::default(),
            key_folders: false,
            keymap: Keymap::default(),
            shortcuts: BTreeMap::new(),
        }
    }
}

/// SQL files that the user runs together, and where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedScript {
    pub name: String,
    pub paths: Vec<PathBuf>,
    pub targets: Vec<ScriptTarget>,
    #[serde(default)]
    pub keep_going: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptTarget {
    /// The data source that the user has set up.
    pub source: Uuid,
    /// The database on its server, unless that is the one of the data source itself.
    pub database: Option<String>,
    /// Where names without a schema belong. Without it, the connection decides.
    pub schema: Option<String>,
}

impl Settings {
    /// Someone may have edited the file by hand.
    pub(crate) fn checked(mut self) -> Self {
        self.csv_styles.retain(CsvStyle::is_valid);
        Self {
            zoom: self.zoom.clamp(50, 300),
            code_size: self.code_size.clamp(*CODE_SIZES.start(), *CODE_SIZES.end()),
            page_size: self.page_size.max(1),
            tab_limit: self.tab_limit.map(|limit| limit.max(1)),
            format: self.format.checked(),
            ..self
        }
    }
}

impl Store {
    pub fn load_settings(&self) -> Result<Settings> {
        Ok(self.load_or_keep::<Settings>("settings.json")?.checked())
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        write_atomic(&self.root.join("settings.json"), &serde_json::to_string_pretty(settings)?)
    }
}
