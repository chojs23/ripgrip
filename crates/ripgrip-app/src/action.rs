use std::{collections::BTreeSet, path::PathBuf, sync::Arc};

use gpui_kit::EntityId;
use ripgrip_db::{
    Bookmark, Console, DbError, DbObject, Engine, ForeignKey, Panel, ResultSet, SavedTab, Secret, SourceColor, Target,
    VirtualColumn, change::Item, ddl_files::FileChange, export_options::ExportOptions, grants::Securable,
    key_commands::span_text, keys::KeyKind, related::ChosenRows, source_folders::Moved, undo::Change,
};
use uuid::Uuid;

use crate::{
    app::Subject,
    data_search_tab::SearchScope,
    language::{number_signs, tenths},
    place::{ObjectPlace, ObjectType, Place},
    tasks::Origin,
    workspace::{Part, TableName},
};

/// Something that only the user knows, and not the database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VirtualObject {
    Key(DbObject, ForeignKey),
    Column(DbObject, VirtualColumn),
    View { schema: String, name: String },
}

/// Something a panel asks the app to do.
///
/// Panels only see their own state. Whatever reaches beyond it goes through one of
/// these, which a panel emits as an event and the main window handles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    NewSource(Engine),
    /// One that joins the tables of the others.
    NewJoiningSource,
    /// One for what SQL files create.
    NewFilesSource,
    /// Looks for more in an AWS account: that of this data source, or one that the user names.
    FindInCloud(Option<Uuid>),
    /// Takes over those of other tools.
    ImportConnections,
    EditSource(Uuid),
    DuplicateSource(Uuid),
    RemoveSources(Vec<Uuid>),
    /// Puts their settings on the clipboard, without passwords.
    CopySources(Vec<Uuid>),
    /// Adds those from the clipboard to the folder that is selected in the explorer.
    PasteSources,
    ColorSources {
        sources: Vec<Uuid>,
        color: Option<SourceColor>,
    },
    /// Takes data sources to a folder: in front of another one, or to its end.
    MoveSources {
        moved: Moved,
        folder: String,
        before: Option<Uuid>,
    },
    ShiftSources {
        moved: Moved,
        up: bool,
    },
    /// Asks for the name of a new folder, next to what is selected in the explorer.
    NewSourceFolder,
    /// Asks for the name of a new folder, and moves them there.
    MoveToNewFolder(Moved),
    RenameSourceFolder(String),
    /// Brings everything in the folder one level up.
    DissolveSourceFolder(String),
    /// Goes to the tab or window where something has come from.
    GoTo(Origin),
    /// Goes to it in the explorer, and loads its structure if that is not there yet.
    ShowSource(Uuid),
    /// Connects and loads the structure again.
    Refresh(Uuid),
    RefreshSchema {
        source: Uuid,
        schema: String,
    },
    /// Loads what is known of these tables again, and nothing else of their schemas.
    RefreshTables {
        source: Uuid,
        /// With their schemas.
        tables: BTreeSet<(String, String)>,
    },
    /// Ends the sessions of these. A tab connects again when it needs to.
    Disconnect(Vec<Uuid>),
    NewConsole(Uuid),
    /// Opens a new console with this text, and leaves it to the user to run it.
    NewQuery {
        source: Uuid,
        sql: String,
    },
    OpenConsole(Console),
    /// Opens what another action asks for, in a tab that the next one of these takes over. The
    /// focus stays where it is.
    Preview(Box<Action>),
    /// Opens what another action asks for in the split on the right.
    OpenBeside(Box<Action>),
    /// Goes to the statement in an SQL file that creates the object.
    ShowInFile {
        source: Uuid,
        object: DbObject,
    },
    /// Writes these SQL files of the data source, after the user has seen which ones.
    WriteFiles {
        source: Uuid,
        changes: Vec<FileChange>,
    },
    /// Writes a schema into SQL files, and adds a data source for them.
    DumpToFiles {
        source: Uuid,
        schema: String,
    },
    /// Opens a tab that was open before.
    OpenAgain(SavedTab),
    OpenBookmark(Bookmark),
    OpenFile(PathBuf),
    /// Opens a console that reads data files, such as those of Parquet, like tables.
    QueryFiles(Vec<PathBuf>),
    /// Shows a file with separated values as a table, or as the text that it is.
    EditFile {
        path: PathBuf,
        as_table: bool,
    },
    FindInFolder(PathBuf),
    /// Lists the places in consoles and files that use something of the database.
    FindUsages(Subject),
    CompareFile(PathBuf),
    /// Shows the earlier versions of a file.
    ShowVersions(PathBuf),
    /// The user has renamed a file, or a folder with files.
    FileMoved {
        from: PathBuf,
        to: PathBuf,
    },
    /// The user has chosen where a file runs, or all files of a folder.
    SetFileSource {
        path: PathBuf,
        target: Option<Target>,
    },
    /// Does what the command with this id is for.
    Command(&'static str),
    /// Shows the setting with this id.
    ShowSetting(&'static str),
    /// The caret has gone far from this place in the text of the tab.
    Jumped(usize),
    RenameConsole(Console),
    DeleteConsoles(Vec<Console>),
    OpenTable {
        source: Uuid,
        schema: String,
        table: String,
        /// Shows only these rows, as SQL for `WHERE`.
        filter: Option<String>,
    },
    /// Shows the keys of this Redis database.
    OpenKeys(Uuid),
    /// Shows the keys of Redis that match.
    FindKeys {
        source: Uuid,
        pattern: String,
        kind: Option<KeyKind>,
    },
    /// Finds out which keys of Redis take the memory.
    MeasureKeys(Uuid),
    /// Shows how the server is doing.
    ShowStatus(Uuid),
    /// Looks for missing and needless indexes.
    CheckUp(Uuid),
    /// Shows the messages that go through channels of Redis.
    ShowChannels(Uuid),
    ShowDdl {
        source: Uuid,
        object: DbObject,
        /// Selects the line of this column.
        column: Option<String>,
    },
    /// Puts the SQL that creates these objects somewhere else.
    TakeDdl {
        source: Uuid,
        objects: Vec<DbObject>,
        to: DdlPlace,
    },
    /// Shows a schema, or a table with its neighbours, as a picture.
    ShowDiagram {
        source: Uuid,
        schema: String,
        table: Option<String>,
    },
    /// These ask first, and show the SQL. Without a name, the table is a new one.
    EditTable {
        source: Uuid,
        schema: String,
        table: Option<String>,
    },
    /// Asks where these columns of a table lead to. Only the app knows it then, and not the database.
    AddVirtualKey {
        source: Uuid,
        table: DbObject,
        columns: Vec<String>,
    },
    /// Asks for the name and the expression of a virtual column. Without one, it is a new one.
    EditVirtualColumn {
        source: Uuid,
        table: DbObject,
        column: Option<VirtualColumn>,
    },
    /// Asks for the name and the query of a virtual view. Without a name, it is a new one.
    EditVirtualView {
        source: Uuid,
        schema: String,
        name: Option<String>,
    },
    /// Opens a tab with what the query of a virtual view finds.
    OpenVirtualView {
        source: Uuid,
        schema: String,
        name: String,
    },
    /// Forgets these.
    RemoveVirtual {
        source: Uuid,
        objects: Vec<VirtualObject>,
    },
    NewSchema(Uuid),
    /// Opens a tab that shows what differs between two schemas or objects.
    CompareStructure(Box<Compared>),
    /// Opens a tab that runs a routine step by step.
    Debug {
        source: Uuid,
        object: DbObject,
    },
    /// Opens a tab that shows which rows differ between this table and another one.
    CompareRows {
        source: Uuid,
        table: DbObject,
    },
    /// Opens a tab that shows which rows differ between this result of a query and another one.
    CompareResult(EntityId),
    /// Takes this result of a query out of its console, into a tab of its own.
    OpenResult(EntityId),
    /// Lists what can be undone in this data source.
    ShowChanges(Uuid),
    /// Opens a tab that puts the rows of a statement back.
    UndoChange {
        source: Uuid,
        change: Box<Change>,
    },
    /// Opens a tab that looks for a text in many tables.
    FindInData {
        source: Uuid,
        scope: SearchScope,
    },
    /// The tab has changed its data in the database.
    DataSaved,
    /// An object has another definition now.
    Redefined {
        source: Uuid,
        object: DbObject,
        /// What the user should know about it.
        note: Option<String>,
    },
    /// Tabs that show the table have to load it again.
    RowsChanged {
        source: Uuid,
        table: DbObject,
    },
    /// Runs SQL that was made for this schema, after it was shown.
    Migrate {
        source: Uuid,
        schema: String,
        statements: Vec<String>,
        /// What the user should know before that.
        warning: Option<String>,
    },
    Rename {
        source: Uuid,
        item: Item,
    },
    /// Shows the name and the comments of a view or a routine.
    Modify {
        source: Uuid,
        object: DbObject,
    },
    Drop {
        source: Uuid,
        items: Vec<Item>,
    },
    Truncate {
        source: Uuid,
        tables: Vec<DbObject>,
    },
    /// Asks for a new file, and writes a schema or some of its tables into it.
    Dump {
        source: Uuid,
        schema: String,
        /// None of them stands for all.
        tables: Vec<String>,
    },
    /// Asks for a folder, and writes the rows of each table into a file of its own.
    ExportTables {
        source: Uuid,
        schema: String,
        /// None of them stands for all.
        tables: Vec<String>,
    },
    /// Asks which of the rows that belong to these to write into a file with them.
    ExportRelated {
        source: Uuid,
        rows: ChosenRows,
    },
    /// Asks for a new file, and lets `pg_dump` or `mysqldump` fill it. Without a schema, that is a
    /// whole database of PostgreSQL.
    BackUp {
        source: Uuid,
        schema: Option<String>,
        table: Option<String>,
    },
    /// Asks for a file of these programs, and puts back what is in it.
    Restore {
        source: Uuid,
        schema: Option<String>,
    },
    /// Asks for an SQL file, and runs it in the schema.
    RunFile {
        source: Uuid,
        schema: Option<String>,
    },
    /// Asks for another schema or data source, and for the name of a single table.
    CopyTables {
        source: Uuid,
        tables: Vec<DbObject>,
        /// Chosen already, though it can still be changed.
        to: Option<Place>,
    },
    /// Sets what exports and copies of rows contain from now on.
    ChangeExport(ExportOptions),
    /// Asks for a table, which can be a new one in another data source.
    CopyResult {
        source: Uuid,
        result: CopiedResult,
    },
    /// Asks for a file, and puts its records into the table.
    Import {
        source: Uuid,
        table: DbObject,
    },
    /// Asks how to fill the columns of a table with made-up rows.
    GenerateData {
        source: Uuid,
        table: DbObject,
    },
    /// Asks for a file, and makes a table of its records.
    ImportNew {
        source: Uuid,
        schema: String,
    },
    /// Shows who may do what with this, and lets the user change it.
    ShowGrants {
        source: Uuid,
        on: Securable,
    },
    /// Shows the users and roles of a server, and lets the user change them.
    ShowRoles(Uuid),
    /// Asks which databases or schemas the explorer shows.
    ChooseShown(Uuid, Part),
    /// Loads the columns of all tables of a large schema.
    LoadWholeSchema {
        source: Uuid,
        schema: String,
    },
    HideSchema {
        source: Uuid,
        schema: String,
    },
    AskPassword(Uuid, Secret),
    /// Asks whether the SSH server with this key is the right one. The question has the fingerprint in it.
    AskAboutKey {
        source: Uuid,
        question: String,
        fingerprint: String,
    },
    Copy(String),
    HidePanel(Panel),
    /// Something runs in the tab, and the user wants to see what comes of it.
    ShowOutput,
    Status(Status),
}

/// Two schemas or objects whose structure is compared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compared {
    /// `None` for whole schemas.
    pub subject: Option<ObjectType>,
    /// What can change.
    pub target: ObjectPlace,
    /// What it should be like. The user can also choose that later.
    pub model: Option<ObjectPlace>,
}

/// The rows of a result that become those of a table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopiedResult {
    /// For the new table.
    pub name: String,
    pub loaded: Arc<ResultSet>,
    /// Returns every row, if it can run again.
    pub query: Option<String>,
}

impl CopiedResult {
    pub fn new(name: String, loaded: &ResultSet, query: Option<String>, engine: Engine) -> Self {
        // In the others every item can have columns of its own, so another run may not fit.
        let query = query.filter(|_| engine.is_relational());
        Self { name, loaded: Arc::new(loaded.clone()), query }
    }

    /// Whether the query has rows that are not loaded.
    pub fn has_more(&self) -> bool {
        self.query.is_some() && self.loaded.is_part()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DdlPlace {
    /// A new console.
    Console,
    Clipboard,
}

/// The message in the status bar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub text: String,
    pub is_error: bool,
}

impl Action {
    /// The tables whose columns this has to know from the start.
    pub fn tables(&self) -> Option<(Uuid, BTreeSet<TableName>)> {
        let name = |table: &DbObject| (table.schema.clone(), table.name.clone());
        let (source, tables) = match self {
            Self::EditTable { source, schema, table: Some(table) } => {
                (source, BTreeSet::from([(schema.clone(), table.clone())]))
            }
            Self::CopyTables { source, tables, .. } => (source, tables.iter().map(name).collect()),
            Self::AddVirtualKey { source, table, .. }
            | Self::EditVirtualColumn { source, table, .. }
            | Self::CompareRows { source, table }
            | Self::Import { source, table }
            | Self::GenerateData { source, table } => (source, BTreeSet::from([name(table)])),
            _ => return None,
        };
        Some((*source, tables))
    }

    /// What the user has to answer before the next try to connect.
    pub fn question(source: Uuid, error: &DbError) -> Option<Self> {
        let about_key = error.unknown_key().map(|fingerprint| Self::AskAboutKey {
            source,
            question: error.message.clone(),
            fingerprint: fingerprint.to_owned(),
        });
        about_key.or_else(|| Some(Self::AskPassword(source, error.missing_secret()?)))
    }

    pub fn info(text: impl Into<String>) -> Self {
        Action::Status(Status { text: text.into(), is_error: false })
    }

    pub fn error(text: impl Into<String>) -> Self {
        Action::Status(Status { text: text.into(), is_error: true })
    }
}

/// "1,234,567".
pub fn grouped(count: u64) -> String {
    let digits = count.to_string();
    let groups = digits.as_bytes().rchunks(3).rev().map(String::from_utf8_lossy);
    groups.collect::<Vec<_>>().join(number_signs()[0])
}

/// "9.7 MB".
pub fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let power = (bytes.ilog2() / 10).min(4);
    format!("{} {}", tenths(bytes as f64 / 1024_f64.powi(power as i32)), UNITS[power as usize - 1])
}

/// "3d 4h". Nobody needs the seconds of a time in days.
pub fn time_text(seconds: u64) -> String {
    span_text(seconds).split(' ').take(2).collect::<Vec<_>>().join(" ")
}
