//! What a user can take along to another computer, in one file. Passwords stay where they are.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Console, CsvStyle, DataSource, DbError, ErrorKind, McpAccess, OwnTheme, Result, SchemaNames, Settings,
    ShownSchemas, Store, complete::Template, store::write_atomic,
};

/// Goes up when an older app would misunderstand the file.
const FORMAT: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// Everything but the templates.
    Settings,
    Templates,
    Sources,
    Consoles,
}

impl Part {
    pub const ALL: [Part; 4] = [Part::Settings, Part::Templates, Part::Sources, Part::Consoles];
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Portable {
    /// Its name tells this file from others.
    ripgrip: u32,
    settings: Option<Settings>,
    #[serde(default)]
    templates: Vec<Template>,
    #[serde(default)]
    sources: Vec<DataSource>,
    #[serde(default)]
    hidden_schemas: SchemaNames,
    #[serde(default)]
    added_schemas: SchemaNames,
    #[serde(default)]
    consoles: Vec<PortableConsole>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PortableConsole {
    source: Uuid,
    name: String,
    database: Option<String>,
    #[serde(default)]
    schema: Option<String>,
    text: String,
}

/// What an import has added.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Imported {
    pub settings: bool,
    pub templates: usize,
    pub sources: usize,
    pub consoles: usize,
}

impl Portable {
    pub fn collect(store: &Store, settings: &Settings, sources: &[DataSource], shown: &ShownSchemas) -> Result<Self> {
        let mut consoles = Vec::new();
        for source in sources {
            for console in store.consoles(source.id)? {
                let text = store.load_console(&console)?;
                consoles.push(PortableConsole {
                    source: source.id,
                    name: console.name,
                    database: console.database,
                    schema: console.schema,
                    text,
                });
            }
        }
        Ok(Self {
            ripgrip: FORMAT,
            // Another computer has its programs in other places. What AI tools may read there is a new decision.
            settings: Some(Settings {
                templates: Vec::new(),
                programs: BTreeMap::new(),
                mcp: McpAccess::default(),
                ..settings.clone()
            }),
            templates: settings.templates.clone(),
            sources: sources.to_vec(),
            hidden_schemas: shown.hidden.clone(),
            added_schemas: shown.added.clone(),
            consoles,
        })
    }

    pub fn count(&self, part: Part) -> usize {
        match part {
            Part::Settings => self.settings.iter().count(),
            Part::Templates => self.templates.len(),
            Part::Sources => self.sources.len(),
            Part::Consoles => self.consoles.len(),
        }
    }

    /// Leaves out all other parts.
    pub fn keep(&mut self, parts: &BTreeSet<Part>) {
        if !parts.contains(&Part::Settings) {
            self.settings = None;
        }
        if !parts.contains(&Part::Templates) {
            self.templates.clear();
        }
        if !parts.contains(&Part::Sources) {
            self.sources.clear();
            self.hidden_schemas.clear();
            self.added_schemas.clear();
        }
        if !parts.contains(&Part::Consoles) {
            self.consoles.clear();
        }
    }

    /// Only data sources, for the clipboard.
    pub fn of_sources(sources: Vec<DataSource>) -> Self {
        Self {
            ripgrip: FORMAT,
            settings: None,
            templates: Vec::new(),
            sources,
            hidden_schemas: SchemaNames::new(),
            added_schemas: SchemaNames::new(),
            consoles: Vec::new(),
        }
    }

    pub fn into_sources(self) -> Vec<DataSource> {
        self.sources
    }

    pub fn write(&self, path: &Path) -> Result<()> {
        write_atomic(path, &self.to_text()?)
    }

    pub fn to_text(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    pub fn read(path: &Path) -> Result<Self> {
        Self::from_text(&fs::read_to_string(path)?)
    }

    pub fn from_text(text: &str) -> Result<Self> {
        let no_export = || DbError::new(ErrorKind::Io, "This is not a file with exported settings");
        // The format comes first, as the rest of a newer one can look different.
        let json: serde_json::Value = serde_json::from_str(text).map_err(|_| no_export())?;
        match json.get("ripgrip").and_then(serde_json::Value::as_u64) {
            Some(format) if format <= u64::from(FORMAT) => Ok(serde_json::from_value(json)?),
            Some(_) => Err(DbError::new(ErrorKind::Io, "A newer version of the app has made this file")),
            None => Err(no_export()),
        }
    }

    /// Adds what is not here yet to `settings`, `sources` and `shown`, and writes the
    /// consoles. The caller has to save the others.
    ///
    /// A data source that is here already stays as it is, and so do its consoles: one with another
    /// text under the same name gets a new name.
    pub fn add_to(
        self,
        store: &Store,
        settings: &mut Settings,
        sources: &mut Vec<DataSource>,
        shown: &mut ShownSchemas,
    ) -> Result<Imported> {
        let mut added = Imported { settings: self.settings.is_some(), ..Imported::default() };
        if let Some(new) = self.settings {
            let old = std::mem::replace(settings, new.checked());
            settings.templates = old.templates;
            let is_new = |style: &CsvStyle| settings.csv_styles.iter().all(|new| new.name != style.name);
            let kept: Vec<CsvStyle> = old.csv_styles.into_iter().filter(is_new).collect();
            settings.csv_styles.extend(kept);
            let is_new = |theme: &OwnTheme| settings.themes.own.iter().all(|new| new.id != theme.id);
            let kept: Vec<_> = old.themes.own.into_iter().filter(is_new).collect();
            settings.themes.own.extend(kept);
            settings.programs = old.programs;
            settings.mcp = old.mcp;
        }
        added.templates = self.templates.len();
        for template in self.templates {
            settings.templates.retain(|old| old.name != template.name);
            settings.templates.push(template);
        }
        for source in self.sources {
            if sources.iter().all(|old| old.id != source.id) {
                let new = [(&self.hidden_schemas, &mut shown.hidden), (&self.added_schemas, &mut shown.added)];
                for (names, all) in new {
                    if let Some(names) = names.get(&source.id) {
                        all.insert(source.id, names.clone());
                    }
                }
                sources.push(source);
                added.sources += 1;
            }
        }
        for console in self.consoles {
            if sources.iter().any(|source| source.id == console.source) && console.add_to(store)? {
                added.consoles += 1;
            }
        }
        Ok(added)
    }
}

impl PortableConsole {
    /// `false` if it is here already.
    fn add_to(self, store: &Store) -> Result<bool> {
        // It becomes the name of a file. Someone else may have written this one, and `../` would
        // lead to another folder.
        let is_allowed = |letter: char| !letter.is_control() && !r#"/\:*?"<>|"#.contains(letter);
        let name: String = self.name.chars().filter(|letter| is_allowed(*letter)).collect();
        let name = match name.trim_matches(['.', ' ']) {
            "" => "console",
            name => name,
        };
        for name in std::iter::once(name.to_owned()).chain((1..).map(|number| format!("{name}_{number}"))) {
            let console =
                Console { source: self.source, name, database: self.database.clone(), schema: self.schema.clone() };
            // Only the file system knows whether `Report` is the same file as `report`.
            if store.console_path(&console).try_exists()? {
                if store.load_console(&console)? == self.text {
                    return Ok(false);
                }
                continue;
            }
            store.save_console(&console, &self.text)?;
            store.save_console_place(&console)?;
            return Ok(true);
        }
        unreachable!("the names never end")
    }
}
