use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use rusqlite::Connection;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use uuid::Uuid;

use crate::{DataSource, DbError, ErrorKind, PanelLayout, Result, source_folders::Place};

/// The files the app keeps between runs:
///
/// ```text
/// data_sources.json
/// window.json
/// settings.json
/// source_folders.json
/// hidden_schemas.json
/// added_schemas.json
/// mariadb.json
/// tabs.json
/// consoles/<data source id>/console.sql
/// consoles/<data source id>/databases.json
/// history/<data source id>.jsonl
/// columns/<data source id>.json
/// filters/<data source id>.json
/// keys/<data source id>.json
/// colors/<data source id>.json
/// versions.db
/// changes.db
/// handover
/// handover.lock
/// ```
///
/// `settings.unreadable.json` is a copy of settings that could not be read.
///
/// Consoles are plain `.sql` files, so they can be searched, backed up or opened
/// in another editor.
#[derive(Clone)]
pub struct Store {
    pub(crate) root: PathBuf,
}

/// A saved query console.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Console {
    pub source: Uuid,
    /// File name without the `.sql` extension, also shown as the tab title.
    pub name: String,
    /// Where it runs, unless that is the database of the data source itself.
    pub database: Option<String>,
    /// The one that the user has chosen for names without a schema.
    pub schema: Option<String>,
}

/// Names of schemas, by the id of the data source and then of the database. Those of the
/// databases of a server are under [`DATABASES`].
pub type SchemaNames = BTreeMap<Uuid, BTreeMap<Uuid, BTreeSet<String>>>;

/// What the user has chosen to see in the explorer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShownSchemas {
    /// Keeping the hidden ones means that a new schema shows up by itself.
    pub hidden: SchemaNames,
    /// Those that nobody would see otherwise, such as `information_schema`.
    pub added: SchemaNames,
}

const HIDDEN_FILE: &str = "hidden_schemas.json";
const ADDED_FILE: &str = "added_schemas.json";

const DATABASES_FILE: &str = "databases.json";
const SCHEMAS_FILE: &str = "schemas.json";

/// Stands in [`SchemaNames`] where the id of a database would be.
pub const DATABASES: Uuid = Uuid::nil();

/// How the window looked when the app was closed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    /// Left, top, width and height.
    pub bounds: Option<[f32; 4]>,
    #[serde(default)]
    pub panels: PanelLayout,
    /// The theme was kept here before it became a setting.
    #[serde(skip_serializing)]
    pub dark: Option<bool>,
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The per-user settings directory of the operating system.
    pub fn default_location() -> Option<Self> {
        directories::ProjectDirs::from("", "", "ripgrip").map(|dirs| Self::new(dirs.config_dir()))
    }

    /// The folder with all files of the app.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// A newer version of the app can have saved something that this one does not know, such as
    /// another engine. The next save would then replace the whole file, so a copy of it stays.
    pub(crate) fn load_or_keep<T: DeserializeOwned + Default>(&self, file: &str) -> Result<T> {
        let path = self.root.join(file);
        let read = read_optional(&path).and_then(|text| match text {
            Some(text) => Ok(serde_json::from_str(&text)?),
            None => Ok(T::default()),
        });
        read.or_else(|error| {
            let copy = path.with_extension("unreadable.json");
            fs::copy(&path, &copy)?;
            let (copy, error) = (copy.display(), error.message);
            Err(DbError::new(ErrorKind::Io, format!("{file} cannot be read. A copy is in {copy}: {error}")))
        })
    }

    pub fn load_sources(&self) -> Result<Vec<DataSource>> {
        self.load_or_keep("data_sources.json")
    }

    pub fn save_sources(&self, sources: &[DataSource]) -> Result<()> {
        write_atomic(&self.root.join("data_sources.json"), &serde_json::to_string_pretty(sources)?)
    }

    /// The folders of the data sources. Older versions only knew those with a data source.
    pub fn load_source_folders(&self) -> Result<Vec<Place>> {
        self.load_or_keep("source_folders.json")
    }

    pub fn save_source_folders(&self, folders: &[Place]) -> Result<()> {
        write_atomic(&self.root.join("source_folders.json"), &serde_json::to_string_pretty(folders)?)
    }

    /// A window file that cannot be read is worth nothing, so it counts as missing.
    pub fn load_window(&self) -> WindowState {
        let text = read_optional(&self.root.join("window.json")).ok().flatten();
        text.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    pub fn save_window(&self, state: &WindowState) -> Result<()> {
        write_quickly(&self.root.join("window.json"), &serde_json::to_string_pretty(state)?)
    }

    /// An error is returned next to them, as one of the files can still be fine.
    pub fn load_shown_schemas(&self) -> (ShownSchemas, Option<DbError>) {
        let (hidden, added) = (self.load_or_keep(HIDDEN_FILE), self.load_or_keep(ADDED_FILE));
        let error = hidden.as_ref().err().or(added.as_ref().err()).cloned();
        (ShownSchemas { hidden: hidden.unwrap_or_default(), added: added.unwrap_or_default() }, error)
    }

    pub fn save_shown_schemas(&self, shown: &ShownSchemas) -> Result<()> {
        write_atomic(&self.root.join(HIDDEN_FILE), &serde_json::to_string_pretty(&shown.hidden)?)?;
        write_atomic(&self.root.join(ADDED_FILE), &serde_json::to_string_pretty(&shown.added)?)
    }

    /// The data sources whose server has said that it is MariaDB, so that they look like that
    /// before they are connected again. This is not a part of a data source, as nobody sets it.
    pub fn load_mariadb(&self) -> Result<BTreeSet<Uuid>> {
        match read_optional(&self.root.join("mariadb.json"))? {
            Some(text) => Ok(serde_json::from_str(&text)?),
            None => Ok(BTreeSet::new()),
        }
    }

    pub fn save_mariadb(&self, sources: &BTreeSet<Uuid>) -> Result<()> {
        write_atomic(&self.root.join("mariadb.json"), &serde_json::to_string_pretty(sources)?)
    }

    pub fn consoles(&self, source: Uuid) -> Result<Vec<Console>> {
        let entries = match fs::read_dir(self.console_dir(source)) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let (mut databases, mut schemas) =
            (self.console_places(source, DATABASES_FILE)?, self.console_places(source, SCHEMAS_FILE)?);
        let mut consoles = Vec::new();
        for entry in entries {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "sql")
                && let Some(name) = path.file_stem()
            {
                let name = name.to_string_lossy().into_owned();
                let (database, schema) = (databases.remove(&name), schemas.remove(&name));
                consoles.push(Console { source, name, database, schema });
            }
        }
        consoles.sort_by(|a, b| (a.name.len(), &a.name).cmp(&(b.name.len(), &b.name)));
        Ok(consoles)
    }

    /// The first free name: `console`, `console_1`, `console_2`...
    pub fn new_console(&self, source: Uuid, database: Option<String>) -> Result<Console> {
        let taken = self.consoles(source)?;
        let name = std::iter::once("console".to_owned())
            .chain((1..).map(|n| format!("console_{n}")))
            .find(|name| taken.iter().all(|c| &c.name != name))
            .expect("the name sequence is endless");
        let console = Console { source, name, database, schema: None };
        self.save_console(&console, "")?;
        self.save_console_place(&console)?;
        Ok(console)
    }

    pub fn load_console(&self, console: &Console) -> Result<String> {
        Ok(read_optional(&self.console_path(console))?.unwrap_or_default())
    }

    pub fn save_console(&self, console: &Console, text: &str) -> Result<()> {
        self.write_console(console, text)?.accept()
    }

    /// The slow half of saving a console, which can run while the user types.
    pub fn write_console(&self, console: &Console, text: &str) -> Result<Written> {
        write_beside(&self.console_path(console), text, |file| file.sync_all())
    }

    /// Changes that are not saved yet would go to the old file.
    pub fn rename_console(&self, console: &Console, name: &str) -> Result<Console> {
        let renamed = Console { name: name.to_owned(), ..console.clone() };
        fs::rename(self.console_path(console), self.console_path(&renamed))?;
        self.save_console_place(&Console { database: None, schema: None, ..console.clone() })?;
        self.save_console_place(&renamed)?;
        Ok(renamed)
    }

    pub fn delete_console(&self, console: &Console) -> Result<()> {
        fs::remove_file(self.console_path(console))?;
        self.save_console_place(&Console { database: None, schema: None, ..console.clone() })
    }

    /// Remembers the database and the schema of a console, so that its statements never run in others
    /// after a restart.
    pub fn save_console_place(&self, console: &Console) -> Result<()> {
        for (file, place) in [(DATABASES_FILE, &console.database), (SCHEMAS_FILE, &console.schema)] {
            let mut places = self.console_places(console.source, file)?;
            let old = match place {
                Some(place) => places.insert(console.name.clone(), place.clone()),
                None => places.remove(&console.name),
            };
            if old != *place {
                let path = self.console_dir(console.source).join(file);
                write_atomic(&path, &serde_json::to_string_pretty(&places)?)?;
            }
        }
        Ok(())
    }

    /// The database or the schema by the name of the console.
    fn console_places(&self, source: Uuid, file: &str) -> Result<BTreeMap<String, String>> {
        match read_optional(&self.console_dir(source).join(file))? {
            Some(text) => Ok(serde_json::from_str(&text)?),
            None => Ok(BTreeMap::new()),
        }
    }

    fn console_dir(&self, source: Uuid) -> PathBuf {
        self.root.join("consoles").join(source.to_string())
    }

    pub fn console_path(&self, console: &Console) -> PathBuf {
        self.console_dir(console.source).join(format!("{}.sql", console.name))
    }

    /// Makes sure that nobody else on this computer can read the file. SQLite gives those that belong to it
    /// the same rights.
    pub(crate) fn private_file(&self, name: &str) -> Result<PathBuf> {
        let path = self.root.join(name);
        create_private(&path)?;
        Ok(path)
    }

    /// Opens a database of the app, which `start` prepares. One that cannot be read is put aside,
    /// as it would keep its feature from working for good.
    pub(crate) fn private_database(&self, name: &str, start: &str) -> rusqlite::Result<Connection> {
        let open = || {
            let path = self.private_file(name).map_err(|_| rusqlite::Error::InvalidPath(self.root.join(name)))?;
            let database = Connection::open(path)?;
            database.execute_batch(start)?;
            Ok(database)
        };
        open().or_else(|error: rusqlite::Error| {
            let is_broken = matches!(
                error.sqlite_error_code(),
                Some(rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt)
            );
            let path = self.root.join(name);
            if !is_broken || fs::rename(&path, path.with_extension("unreadable.db")).is_err() {
                return Err(error);
            }
            // What was not yet moved into the old file must not get into the new one.
            for rest in ["-wal", "-shm"] {
                let _ = fs::remove_file(self.root.join(format!("{name}{rest}")));
            }
            open()
        })
    }
}

fn create_private(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut options = fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?;
    Ok(())
}

pub(crate) fn read_optional(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Writes to a temporary file and renames it, so a crash cannot leave half a file.
pub(crate) fn write_atomic(path: &Path, text: &str) -> Result<()> {
    // The new name can reach the disk before the text does, and a power cut in between would leave an empty file.
    replace(path, text, |file| file.sync_all())
}

/// The same without waiting for the disk, for what is saved with each click and is no loss after a power cut.
pub(crate) fn write_quickly(path: &Path, text: &str) -> Result<()> {
    replace(path, text, |_| Ok(()))
}

fn replace(path: &Path, text: &str, finish: impl FnOnce(&fs::File) -> io::Result<()>) -> Result<()> {
    write_beside(path, text, finish)?.accept()
}

fn write_beside(path: &Path, text: &str, finish: impl FnOnce(&fs::File) -> io::Result<()>) -> Result<Written> {
    // Some keep their settings in another folder, and only a link to them here.
    let real = if path.is_symlink() { fs::canonicalize(path).ok() } else { None };
    let path = real.as_deref().unwrap_or(path);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    write_into(beside(path), path, text, finish)
}

/// A name that nobody else has, as the user chooses the folder and the name of an export. It is short, because the
/// file itself can have the longest name that is allowed.
fn beside(path: &Path) -> PathBuf {
    path.with_file_name(format!("{}.tmp", &Uuid::new_v4().simple().to_string()[..8]))
}

fn write_into(
    temporary: PathBuf,
    path: &Path,
    text: &str,
    finish: impl FnOnce(&fs::File) -> io::Result<()>,
) -> Result<Written> {
    let written = Written { temporary, path: path.to_owned() };
    let mut file = fs::File::create(&written.temporary)?;
    file.write_all(text.as_bytes())?;
    finish(&file)?;
    Ok(written)
}

/// A new text beside the file that it is for. Without [`Self::accept`], it goes away again.
#[must_use]
pub struct Written {
    temporary: PathBuf,
    path: PathBuf,
}

impl Written {
    pub fn accept(self) -> Result<()> {
        Ok(fs::rename(&self.temporary, &self.path)?)
    }
}

impl Drop for Written {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.temporary);
    }
}

/// The same for a file that nobody else on this computer can read. It gets the rights of the
/// temporary one.
pub(crate) fn write_private(path: &Path, text: &str) -> Result<()> {
    let temporary = beside(path);
    create_private(&temporary)?;
    write_into(temporary, path, text, |file| file.sync_all())?.accept()
}
