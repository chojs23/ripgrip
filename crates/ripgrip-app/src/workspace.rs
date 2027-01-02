//! The data sources and everything known about them, shared by all panels.

use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui_kit::{App, AppContext as _, Context, Entity, EventEmitter, Task};
use ripgrip_db::{
    Affected, Catalog, Console, Credentials, DATABASES, DataSource, DbError, DbObject, Engine, FileSources, ForeignKey,
    NamePattern, ObjectKind, Result, RowColors, SavedTab, Schema, SchemaNames, Secret, Settings, ShownSchemas,
    SourceColor, Store, TabContent, Table, TableNotes, Target, VirtualColumn, VirtualKeys, VirtualViews, Wanted,
    change::Item,
    complete::object_name,
    ddl_files::{Stamp, stamp},
    joined,
    portable::{Imported, Portable},
    rename_notes,
    source_folders::{self, Line, Moved, Place},
    undo::Keeper,
};
use ripgrip_sql::Dialect;
use tokio::sync::mpsc;
use uuid::Uuid;

mod details;

pub use details::TableName;

use crate::{
    action::Action,
    backend::Backend,
    language::tr,
    settings::settings,
    tasks::{LongTask, Origin},
};

/// Panels observe this. It notifies them when a source, its structure or its list
/// of consoles changes.
pub struct Workspace {
    pub store: Store,
    pub backend: Backend,
    sources: Vec<DataSource>,
    /// Where the folders are among them.
    folders: Vec<Place>,
    states: HashMap<Uuid, SourceState>,
    shown: ShownSchemas,
    /// The data sources with a server that is MariaDB, not MySQL.
    mariadb: BTreeSet<Uuid>,
    files: FileSources,
    views: RefCell<Views>,
    /// See [`Self::look_closer`].
    looks: mpsc::UnboundedSender<(Uuid, BTreeSet<TableName>)>,
    looks_to_follow: Option<mpsc::UnboundedReceiver<(Uuid, BTreeSet<TableName>)>>,
}

/// Structures with another default schema, each behind the one that it was made from.
type Views = HashMap<(Uuid, String), (Arc<Catalog>, Arc<Catalog>)>;

/// What is known about a data source besides its settings.
#[derive(Default)]
pub struct SourceState {
    pub catalog: Option<Arc<Catalog>>,
    pub error: Option<String>,
    pub consoles: Vec<Console>,
    /// The other databases on the server.
    pub databases: Vec<DataSource>,
    pub row_colors: TableNotes<RowColors>,
    pub virtual_columns: TableNotes<Vec<VirtualColumn>>,
    pub virtual_views: VirtualViews,
    /// Dropping this stops waiting, so a newer refresh replaces an older one.
    loading: Option<(Task<()>, Entity<LongTask>)>,
    /// Those that are on their way, if the rest stays as it is.
    loading_only: Option<BTreeSet<String>>,
    /// What somebody works with, so it is loaded even if the explorer hides it.
    needed: BTreeSet<String>,
    /// The large schemas that the user wants with everything.
    whole: BTreeSet<String>,
    details: details::Details,
    /// How the SQL files were when they were read.
    stamp: Stamp,
}

impl SourceState {
    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
    }
}

/// What the user can choose from to have less in the explorer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// Those of the server.
    Databases,
    /// Those of one database.
    Schemas,
}

/// The structure of this data source is there for the first time.
pub struct FirstLoaded(pub Uuid);

impl EventEmitter<Action> for Workspace {}
impl EventEmitter<FirstLoaded> for Workspace {}

impl Workspace {
    /// Reads the saved data sources. An error is returned next to the workspace, as
    /// the app still has to start.
    pub fn open(store: Store, backend: Backend) -> (Self, Option<DbError>) {
        let (sources, error) = match store.load_sources() {
            Ok(sources) => (sources, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        let mut errors = error.into_iter().collect::<Vec<_>>();
        let (shown, error) = store.load_shown_schemas();
        errors.extend(error);
        let folders = store.load_source_folders().unwrap_or_else(|error| {
            errors.push(error);
            Vec::new()
        });
        // It only decides about a logo, and comes back with the next connection.
        let mariadb = store.load_mariadb().unwrap_or_default();
        let files = store.load_file_sources().unwrap_or_else(|error| {
            errors.push(error);
            FileSources::default()
        });
        errors.extend(store.forget_old_changes().err());
        let (looks, looks_to_follow) = mpsc::unbounded_channel();
        let mut workspace = Self {
            store,
            backend,
            sources,
            folders,
            states: HashMap::new(),
            shown,
            mariadb,
            files,
            views: RefCell::default(),
            looks,
            looks_to_follow: Some(looks_to_follow),
        };
        for id in workspace.sources.iter().map(|s| s.id).collect::<Vec<_>>() {
            errors.extend(workspace.load_consoles(id).err());
        }
        workspace.sources_changed();
        (workspace, errors.into_iter().next())
    }

    pub fn sources(&self) -> &[DataSource] {
        &self.sources
    }

    /// The data sources and their folders, in the order of the explorer.
    pub fn lines(&self) -> Vec<Line> {
        source_folders::lines(&self.sources, &self.folders)
    }

    /// Also finds the other databases on the servers.
    pub fn source(&self, id: Uuid) -> Option<&DataSource> {
        let others = self.states.values().flat_map(|state| &state.databases);
        self.sources.iter().chain(others).find(|s| s.id == id)
    }

    /// A data source with the other databases on its server.
    pub fn with_databases(&self, id: Uuid) -> impl Iterator<Item = &DataSource> {
        let others = self.states.get(&id).into_iter().flat_map(|state| &state.databases);
        self.source(id).into_iter().chain(others)
    }

    /// All data sources, with their databases and what is known of their structure.
    fn structures(&self) -> impl Iterator<Item = (&DataSource, Option<&Catalog>)> {
        let all = self.sources.iter().flat_map(|source| self.with_databases(source.id));
        all.map(|source| (source, self.catalog(source.id)))
    }

    /// Tells the data sources that join the others what there is now.
    fn sources_changed(&mut self) {
        let lines = self.lines();
        self.folders = source_folders::arrange(&mut self.sources, lines);
        self.backend.use_sources(&self.sources);
        let joining: Vec<Uuid> = self.sources.iter().filter(|source| source.joins).map(|source| source.id).collect();
        if !joining.is_empty() {
            let catalog = Arc::new(joined::catalog(self.structures()));
            for id in joining {
                self.states.entry(id).or_default().catalog = Some(catalog.clone());
            }
        }
    }

    /// Loads the structures of the data sources that a query over several of them names.
    pub fn ensure_named_loaded(&mut self, sql: &str, cx: &mut Context<Self>) {
        for source in joined::named(&self.sources, sql) {
            let id = match source.parent {
                None => source.id,
                // The name of a table can look like that of a database.
                Some(server) => {
                    let has = |catalog: &Catalog| catalog.databases.contains(&source.database);
                    if !self.catalog(server).is_some_and(has) {
                        continue;
                    }
                    self.database_source(server, Some(&source.database));
                    source.id
                }
            };
            // Each letter that the user types would try again.
            if self.state(id).is_none_or(|state| state.error.is_none()) {
                self.ensure_loaded(id, cx);
            }
        }
    }

    /// The same action for the data source that a table really is in, if this one only joins it. An object of SQL files
    /// is in one of them.
    pub fn at_origin(&self, action: &Action) -> Option<Action> {
        if let Action::Preview(action) = action {
            return self.at_origin(action).map(|action| Action::Preview(Box::new(action)));
        }
        if let Some(action) = self.in_files(action) {
            return Some(action);
        }
        let origin = |source: &Uuid, schema: &str| {
            self.source(*source).filter(|source| source.joins)?;
            joined::origin(self.structures(), schema).map(|(source, schema)| (source.id, schema))
        };
        match action {
            Action::OpenTable { source, schema, table, filter } => {
                let (source, schema) = origin(source, schema)?;
                Some(Action::OpenTable { source, schema, table: table.clone(), filter: filter.clone() })
            }
            Action::ShowDdl { source, object, column } => {
                let (source, schema) = origin(source, &object.schema)?;
                let object = DbObject { schema, ..object.clone() };
                Some(Action::ShowDdl { source, object, column: column.clone() })
            }
            _ => None,
        }
    }

    fn in_files(&self, action: &Action) -> Option<Action> {
        let (source, object) = match action {
            Action::OpenTable { source, schema, table, .. } => {
                let kind = ObjectKind::Table(self.table(*source, schema, table)?.kind);
                (*source, DbObject { schema: schema.clone(), name: table.clone(), kind })
            }
            Action::ShowDdl { source, object, .. } => (*source, object.clone()),
            _ => return None,
        };
        self.source(source)?.is_written().then_some(Action::ShowInFile { source, object })
    }

    /// Reads SQL files again if somebody has changed them.
    pub fn follow_files(&mut self, cx: &mut Context<Self>) {
        for source in self.sources.iter().filter(|source| source.is_written()) {
            let Some(state) = self.states.get(&source.id) else { continue };
            let (id, files, known) = (source.id, source.files.clone(), state.stamp.clone());
            let now = cx.background_spawn(async move { stamp(&files) });
            cx.spawn(async move |workspace, cx| {
                if now.await != known {
                    let _ = workspace.update(cx, |workspace, cx| workspace.refresh(id, cx));
                }
            })
            .detach();
        }
    }

    /// What a statement in the data source `into` calls an object of another one, or of its own. `schema` is the one
    /// that its session has chosen.
    pub fn name_in(&self, into: Uuid, schema: Option<&str>, source: Uuid, object: &DbObject) -> String {
        let Some(DataSource { engine, joins, .. }) = self.source(into) else { return object.name.clone() };
        let is_origin = |schema: &&Schema| {
            joined::origin(self.structures(), &schema.name)
                .is_some_and(|(origin, name)| origin.id == source && name == object.schema)
        };
        let joined = self.catalog(into).filter(|_| *joins && into != source);
        match joined.and_then(|catalog| catalog.schemas.iter().find(is_origin)) {
            Some(schema) => object_name(None, *engine, &schema.name, &object.name),
            None => {
                // SQL Server only finds its own functions without a schema.
                let is_short = *engine != Engine::SqlServer || matches!(object.kind, ObjectKind::Table(_));
                let catalog = self.catalog_in(source, schema.filter(|_| into == source)).filter(|_| is_short);
                object_name(catalog.as_deref(), *engine, &object.schema, &object.name)
            }
        }
    }

    pub fn state(&self, id: Uuid) -> Option<&SourceState> {
        self.states.get(&id)
    }

    pub fn is_mariadb(&self, source: Uuid) -> bool {
        self.mariadb.contains(&source)
    }

    pub fn catalog(&self, source: Uuid) -> Option<&Catalog> {
        self.states.get(&source)?.catalog.as_deref()
    }

    /// For those who keep it, as a copy can be large.
    pub fn shared_catalog(&self, source: Uuid) -> Option<Arc<Catalog>> {
        self.states.get(&source)?.catalog.clone()
    }

    /// The same as a session sees it that has chosen this schema for names without one.
    pub fn catalog_in(&self, source: Uuid, schema: Option<&str>) -> Option<Arc<Catalog>> {
        let catalog = self.shared_catalog(source)?;
        let Some(schema) = schema.filter(|schema| catalog.default_schema.as_deref() != Some(schema)) else {
            return Some(catalog);
        };
        let mut views = self.views.borrow_mut();
        // Those of a structure that was loaded again are of no more use.
        views.retain(|(id, _), (of, _)| {
            self.states.get(id).and_then(|state| state.catalog.as_ref()).is_some_and(|now| Arc::ptr_eq(now, of))
        });
        let (_, view) = views.entry((source, schema.to_owned())).or_insert_with(|| {
            let view = Catalog { default_schema: Some(schema.to_owned()), ..(*catalog).clone() };
            (catalog, Arc::new(view))
        });
        Some(view.clone())
    }

    /// Keeps the rows that statements change, unless the user does not want that.
    pub fn keeper(&self, source: &DataSource, schema: Option<&str>, cx: &App) -> Option<Keeper> {
        let keeper = || Keeper::new(self.store.clone(), source.clone(), self.catalog_in(source.id, schema));
        settings(cx).keeps_old_rows.then(keeper)
    }

    /// The schemas that the user wants to see in the explorer. Completion and links
    /// between tables still know all of them.
    pub fn shown_schemas(&self, source: Uuid) -> impl Iterator<Item = &Schema> {
        let hidden = self.names_in(&self.shown.hidden, source);
        // The tables that are joined are shown where they are.
        let catalog = self.catalog(source).filter(|_| self.source(source).is_some_and(|source| !source.joins));
        let schemas = catalog.into_iter().flat_map(|catalog| &catalog.schemas);
        let is_ticked = move |name| hidden.is_none_or(|hidden: &BTreeSet<String>| !hidden.contains(name));
        schemas.filter(move |schema| is_ticked(&schema.name) && self.is_wanted(source, &schema.name))
    }

    /// Whether the pattern of the data source leaves a schema in, unless it is one that the user has added.
    fn is_wanted(&self, source: Uuid, name: &str) -> bool {
        let is_added = || self.names_in(&self.shown.added, source).is_some_and(|added| added.contains(name));
        self.source(source).is_none_or(|source| source.schemas.matches(name)) || is_added()
    }

    fn names_in<'a>(&self, names: &'a SchemaNames, source: Uuid) -> Option<&'a BTreeSet<String>> {
        names.get(&self.source(source)?.root())?.get(&source)
    }

    /// Whether the user wants to see a database of this server in the explorer.
    pub fn shows_database(&self, server: Uuid, name: &str) -> bool {
        let is_in = |names: &SchemaNames| {
            names.get(&server).and_then(|names| names.get(&DATABASES)).is_some_and(|names| names.contains(name))
        };
        match self.catalog(server).is_some_and(|catalog| catalog.server_databases.contains(name)) {
            true => is_in(&self.shown.added),
            false => {
                let is_wanted = self.source(server).is_none_or(|server| server.databases.matches(name));
                is_wanted && !is_in(&self.shown.hidden)
            }
        }
    }

    /// The names of everything that the user can choose from, and whether it is shown. What is only shown to somebody
    /// who asks for it comes last.
    pub fn choices(&self, source: Uuid, part: Part) -> Vec<(&str, bool)> {
        let Some(catalog) = self.catalog(source) else { return Vec::new() };
        match part {
            Part::Databases => {
                catalog.databases.iter().map(|name| (&**name, self.shows_database(source, name))).collect()
            }
            Part::Schemas => {
                let is_in = |names, name: &str| self.names_in(names, source).is_some_and(|names| names.contains(name));
                let is_added = |name: &str| is_in(&self.shown.added, name);
                let schemas = catalog.schemas.iter().map(|schema| &*schema.name);
                // One that is loaded now stays where it was, as it can be the first of several that the user ticks.
                let (mut others, mut own): (Vec<_>, Vec<_>) = schemas.partition(|name| is_added(name));
                for name in &catalog.hidden {
                    let place = own.iter().position(|other| *other > name.as_str());
                    own.insert(place.unwrap_or(own.len()), name);
                }
                others.extend(catalog.left_out.iter().map(String::as_str));
                others.sort_unstable();
                let is_shown = |name| self.is_wanted(source, name) && !is_in(&self.shown.hidden, name);
                let own = own.into_iter().map(|name| (name, is_shown(name)));
                own.chain(others.into_iter().map(|name| (name, is_added(name)))).collect()
            }
        }
    }

    /// Shows some databases or schemas in the explorer, or hides them. Loads those that are not there yet.
    pub fn show(
        &mut self,
        source: Uuid,
        part: Part,
        names: impl IntoIterator<Item = String>,
        show: bool,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let Some(root) = self.source(source).map(DataSource::root) else { return Ok(()) };
        let id = if part == Part::Databases { DATABASES } else { source };
        let hidden = self.shown.hidden.entry(root).or_default().entry(id).or_default();
        let added = self.shown.added.entry(root).or_default().entry(id).or_default();
        let Some(state) = self.states.get_mut(&source) else { return Ok(()) };
        let is_loading = state.is_loading();
        let Some(catalog) = &mut state.catalog else { return Ok(()) };
        let mut missing = BTreeSet::new();
        let server = self.sources.iter_mut().find(|source| source.id == root);
        let mut pattern = server.map(|server| match part {
            Part::Databases => &mut server.databases,
            Part::Schemas => &mut server.schemas,
        });
        let old_pattern = pattern.as_deref().cloned();
        let names: Vec<String> = names.into_iter().collect();
        if let Some(pattern) = pattern.as_mut().filter(|_| show) {
            let all = if part == Part::Databases { catalog.databases.len() } else { catalog.schema_names().count() };
            if names.len() == all {
                **pattern = NamePattern::default();
            }
            let is_own = |name: &&String| {
                !catalog.left_out.contains(name) && !catalog.server_databases.contains(*name) && !added.contains(*name)
            };
            names.iter().filter(is_own).for_each(|name| pattern.add(name));
        }
        for name in names {
            match (part, show) {
                (Part::Schemas, true) if catalog.left_out.contains(&name) => {
                    added.insert(name.clone());
                    missing.insert(name.clone());
                }
                (Part::Schemas, true) if catalog.hidden.contains(&name) => _ = missing.insert(name.clone()),
                (Part::Databases, true) if catalog.server_databases.contains(&name) => _ = added.insert(name.clone()),
                (Part::Schemas, false) => {
                    let is_own = !added.remove(&name);
                    if !is_own || !state.needed.contains(&name) {
                        Arc::make_mut(catalog).leave_out(&name, is_own);
                    }
                }
                (Part::Databases, false) => _ = added.remove(&name),
                _ => {}
            }
            match show {
                true => hidden.remove(&name),
                false => hidden.insert(name),
            };
        }
        let has_new_pattern = pattern.map(|pattern| &*pattern) != old_pattern.as_ref();
        cx.notify();
        let mut saved = self.store.save_shown_schemas(&self.shown);
        if has_new_pattern {
            saved = saved.and(self.looks_changed(cx));
        }
        if part == Part::Schemas && !show && is_loading {
            // What is on its way still has it.
            self.refresh(source, cx);
        } else if !missing.is_empty() {
            self.refresh_schemas(source, missing, cx);
        }
        saved
    }

    /// If only its name is known, the rest is there soon after this.
    pub fn table(&self, source: Uuid, schema: &str, table: &str) -> Option<&Table> {
        let schema = self.catalog(source)?.schemas.iter().find(|s| s.name == schema)?;
        let table = schema.tables.iter().find(|t| t.name == table)?;
        if table.is_brief {
            self.look_closer(source, BTreeSet::from([(schema.name.clone(), table.name.clone())]));
        }
        Some(table)
    }

    /// Changes the foreign keys of a table that only the user knows. Every panel then follows, as if the database had
    /// them.
    pub fn change_virtual_keys(
        &mut self,
        source: Uuid,
        table: &DbObject,
        change: impl FnOnce(&mut Vec<ForeignKey>),
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let Some(source) = self.source(source).cloned() else { return Ok(()) };
        let all = self.store.change_notes(&source, |all: &mut VirtualKeys| {
            change(all.entry(table.schema.clone()).or_default().entry(table.name.clone()).or_default());
        })?;
        if let Some(catalog) = self.states.get_mut(&source.id).and_then(|state| state.catalog.as_mut()) {
            Arc::make_mut(catalog).set_virtual_keys(&all);
        }
        self.sources_changed();
        cx.notify();
        Ok(())
    }

    pub fn virtual_columns(&self, source: Uuid, schema: &str, table: &str) -> &[VirtualColumn] {
        let state = self.states.get(&source);
        let columns = state.and_then(|state| state.virtual_columns.get(schema)?.get(table));
        columns.map_or(&[], Vec::as_slice)
    }

    pub fn change_virtual_columns(
        &mut self,
        source: Uuid,
        table: &DbObject,
        change: impl FnOnce(&mut Vec<VirtualColumn>),
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let Some(known) = self.source(source) else { return Ok(()) };
        let all = self.store.change_notes(known, |all: &mut TableNotes<Vec<VirtualColumn>>| {
            change(all.entry(table.schema.clone()).or_default().entry(table.name.clone()).or_default());
        })?;
        self.states.entry(source).or_default().virtual_columns = all;
        cx.notify();
        Ok(())
    }

    /// The statement behind a virtual view.
    pub fn virtual_view(&self, source: Uuid, schema: &str, name: &str) -> Option<&str> {
        let view = self.states.get(&source)?.virtual_views.get(schema)?.get(name)?;
        Some(&view.0)
    }

    pub fn change_virtual_views(
        &mut self,
        source: Uuid,
        change: impl FnOnce(&mut VirtualViews),
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let Some(known) = self.source(source) else { return Ok(()) };
        let all = self.store.change_notes(known, change)?;
        self.states.entry(source).or_default().virtual_views = all;
        cx.notify();
        Ok(())
    }

    /// Changes the colors that rows have because of their values. All grids with such rows follow.
    pub fn change_row_colors(
        &mut self,
        source: Uuid,
        change: impl FnOnce(&mut TableNotes<RowColors>),
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let Some(known) = self.source(source) else { return Ok(()) };
        let row_colors = self.store.change_notes(known, change)?;
        self.states.entry(source).or_default().row_colors = row_colors;
        cx.notify();
        Ok(())
    }

    /// Lets what is kept about a table or a schema go along to its new name.
    pub fn rename_notes(&mut self, source: Uuid, item: &Item, name: &str, cx: &mut Context<Self>) -> Result<()> {
        self.change_row_colors(source, |colors| rename_notes(colors, item, name), cx)?;
        // A virtual view is no table, even if it has the name of one.
        if matches!(item, Item::Schema(_)) {
            self.change_virtual_views(source, |views| rename_notes(views, item, name), cx)?;
        }
        let Some(known) = self.source(source).cloned() else { return Ok(()) };
        // The structure is about to be loaded again, and takes the keys from here.
        self.store.change_notes(&known, |keys: &mut VirtualKeys| {
            rename_notes(keys, item, name);
            for key in keys.values_mut().flat_map(|tables| tables.values_mut()).flatten() {
                match item {
                    Item::Schema(old) if *old == key.target_schema => key.target_schema = name.to_owned(),
                    Item::Object(old) if (&old.schema, &old.name) == (&key.target_schema, &key.target_table) => {
                        key.target_table = name.to_owned();
                    }
                    _ => {}
                }
            }
        })?;
        let columns = self.store.change_notes(&known, |columns| rename_notes(columns, item, name))?;
        self.states.entry(source).or_default().virtual_columns = columns;
        cx.notify();
        Ok(())
    }

    /// Many can be changed at once. So only those that are in use connect again, and not because of another name or
    /// colour.
    pub fn connects_anew(&self, changed: &DataSource) -> bool {
        let is_used = |state: &SourceState| state.catalog.is_some() || state.error.is_some() || state.is_loading();
        let old = self.source(changed.id).filter(|_| self.state(changed.id).is_some_and(is_used));
        old.is_some_and(|old| {
            !old.connects_like(changed) || old.depth != changed.depth || old.schemas != changed.schemas
        })
    }

    /// Adds the source, or replaces the one with the same id.
    pub fn put(&mut self, source: DataSource, passwords: &Credentials, cx: &mut Context<Self>) -> Result<()> {
        let old = self.sources.iter_mut().find(|s| s.id == source.id);
        let moved = old.as_ref().is_some_and(|old| old.save_password != source.save_password);
        let had = |secret: &Secret| old.as_ref().is_some_and(|old| takes(old, *secret));
        let unused: Vec<Secret> =
            Secret::ALL.into_iter().filter(|secret| had(secret) && !takes(&source, *secret)).collect();
        let loads_less = old.as_ref().is_some_and(|old| old.depth != source.depth);
        match old {
            Some(old) => *old = source.clone(),
            None => self.sources.push(source.clone()),
        }
        for database in self.states.entry(source.id).or_default().databases.iter_mut() {
            *database = source.for_database(&database.database);
        }
        if loads_less {
            // Otherwise, a refresh keeps the columns that are there.
            for id in self.with_databases(source.id).map(|source| source.id).collect::<Vec<_>>() {
                self.states.entry(id).and_modify(|state| state.catalog = None);
            }
        }
        self.sources_changed();
        cx.notify();
        if let Err(error) = self.save_sources() {
            // It works in this run, and the user is not asked again.
            let _ = self.backend.set_passwords(&source, passwords);
            return Err(error);
        }
        // Otherwise, the next SSH server of this data source would get what was for the old one.
        let forgotten = self.backend.forget_passwords(&source, unused);
        if source.engine.is_file() {
            return forgotten;
        }
        let moved = if moved { self.backend.move_passwords(&source) } else { Ok(()) };
        // What the user has typed works in this run, whatever the keychain has refused before.
        self.backend.set_passwords(&source, passwords).and(moved).and(forgotten)
    }

    /// Moves data sources and folders.
    pub fn arrange(&mut self, change: impl FnOnce(&mut Vec<Line>), cx: &mut Context<Self>) -> Result<()> {
        let mut lines = self.lines();
        change(&mut lines);
        self.folders = source_folders::arrange(&mut self.sources, lines);
        self.looks_changed(cx)
    }

    pub fn color(&mut self, ids: &[Uuid], color: Option<SourceColor>, cx: &mut Context<Self>) -> Result<()> {
        self.sources.iter_mut().filter(|source| ids.contains(&source.id)).for_each(|source| source.color = color);
        self.looks_changed(cx)
    }

    /// Connections stay as they are.
    fn looks_changed(&mut self, cx: &mut Context<Self>) -> Result<()> {
        for source in &self.sources {
            let state = self.states.entry(source.id).or_default();
            state.databases.iter_mut().for_each(|database| *database = source.for_database(&database.database));
        }
        self.sources_changed();
        cx.notify();
        self.save_sources()
    }

    /// Adds copies to a folder. One that is here already gets another id and name, and so has no
    /// password at first. Returns the ids.
    pub fn paste(&mut self, new: Vec<DataSource>, folder: &str, cx: &mut Context<Self>) -> Result<Vec<Uuid>> {
        let mut ids = Vec::new();
        for mut source in new {
            if self.source(source.id).is_some() {
                source.id = Uuid::new_v4();
            }
            let is_free = |name: &String| self.sources.iter().all(|other| other.name != *name);
            let mut names = std::iter::once(source.name.clone()).chain((2..).map(|n| format!("{} [{n}]", source.name)));
            source.name = names.find(is_free).expect("the names never end");
            source.folder = folder.to_owned();
            ids.push(source.id);
            self.sources.push(source);
        }
        let moved = Moved::Sources(ids.clone());
        self.arrange(|lines| source_folders::move_to(lines, &moved, folder, None), cx)?;
        Ok(ids)
    }

    /// What can go to another computer.
    pub fn portable(&self, settings: &Settings) -> Result<Portable> {
        Portable::collect(&self.store, settings, &self.sources, &self.shown)
    }

    /// Adds what has come from another computer. The caller saves the settings.
    pub fn import(&mut self, new: Portable, settings: &mut Settings, cx: &mut Context<Self>) -> Result<Imported> {
        let added = new.add_to(&self.store, settings, &mut self.sources, &mut self.shown);
        self.sources_changed();
        cx.notify();
        // Also after an error, as a part of it may be there.
        self.save_sources()?;
        self.store.save_shown_schemas(&self.shown)?;
        for id in self.sources.iter().map(|source| source.id).collect::<Vec<_>>() {
            self.load_consoles(id)?;
        }
        added
    }

    pub fn remove(&mut self, id: Uuid, cx: &mut Context<Self>) -> Result<()> {
        let forgotten = match self.source(id).filter(|s| !s.engine.is_file()) {
            Some(source) => self.backend.forget_passwords(source, Secret::ALL),
            None => Ok(()),
        };
        let forgotten = self.store.forget_source(id).and(forgotten);
        let mut lines = self.lines();
        lines.retain(|line| line.source != Some(id));
        self.sources.retain(|s| s.id != id);
        self.folders = source_folders::arrange(&mut self.sources, lines);
        for database in self.states.remove(&id).into_iter().flat_map(|state| state.databases) {
            self.states.remove(&database.id);
        }
        self.sources_changed();
        cx.notify();
        self.mariadb.remove(&id);
        self.shown.hidden.remove(&id);
        self.shown.added.remove(&id);
        self.files.forget(id);
        self.save_sources().and(self.store.save_file_sources(&self.files)).and(forgotten)
    }

    /// The data source that the user has chosen for a file or for a folder around it.
    pub fn target_of(&self, path: &Path) -> Option<&Target> {
        self.files.of(path, |target| self.source(target.source).is_some())
    }

    /// Says for the path of any file in which language it is, if the user has chosen a data source for it.
    pub fn languages_of_files(&self) -> impl Fn(&Path) -> Option<Dialect> + Send + Sync + use<> {
        let dialects: HashMap<_, _> =
            self.sources().iter().map(|source| (source.id, source.engine.dialect())).collect();
        let files = self.files.clone();
        move |path| {
            let target = files.of(path, |target| dialects.contains_key(&target.source))?;
            dialects.get(&target.source).copied()
        }
    }

    /// The same, but not if it comes from a folder around it.
    pub fn own_target_of(&self, path: &Path) -> Option<&Target> {
        self.files.own(path).filter(|target| self.source(target.source).is_some())
    }

    pub fn set_target(&mut self, path: &Path, target: Option<Target>, cx: &mut Context<Self>) -> Result<()> {
        self.files.set(path, None);
        // A file that does what its folder says follows it later as well.
        if target.is_some() && self.target_of(path) != target.as_ref() {
            self.files.set(path, target);
        }
        cx.notify();
        self.store.save_file_sources(&self.files)
    }

    pub fn files_moved(&mut self, moved: impl Fn(&Path) -> Option<PathBuf>, cx: &mut Context<Self>) -> Result<()> {
        self.files.follow(moved);
        cx.notify();
        self.store.save_file_sources(&self.files)
    }

    /// Where a tab runs. What the user has chosen for a file counts more than where it ran last.
    pub fn source_of(&mut self, tab: &SavedTab) -> Option<DataSource> {
        let chosen = match &tab.content {
            TabContent::File(path) | TabContent::Csv { path, .. } => self.target_of(path).cloned(),
            _ => None,
        };
        let Target { source, database } =
            chosen.unwrap_or_else(|| Target { source: tab.source, database: tab.database.clone() });
        self.database_source(source, database.as_deref())
    }

    fn save_sources(&self) -> Result<()> {
        self.store.save_sources(&self.sources).and(self.store.save_source_folders(&self.folders))
    }

    /// Shows which data sources are connected, and loads what somebody looks at.
    pub fn follow_connections(&mut self, cx: &mut Context<Self>) {
        self.follow_looks(cx);
        let mut connections = self.backend.connections();
        cx.spawn(
            async move |workspace, cx| {
                while connections.changed().await.is_ok() && workspace.update(cx, |_, cx| cx.notify()).is_ok() {}
            },
        )
        .detach();
    }

    pub fn disconnect(&mut self, id: Uuid, cx: &mut Context<Self>) {
        for id in self.with_databases(id).map(|source| source.id).collect::<Vec<_>>() {
            self.stop_loading(id, cx);
        }
        self.backend.disconnect(id);
    }

    /// Connects and loads the structure in the background.
    pub fn refresh(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.load(id, None, cx);
    }

    /// Loads some schemas again, which is faster than all of them.
    pub fn refresh_schemas(&mut self, id: Uuid, mut schemas: BTreeSet<String>, cx: &mut Context<Self>) {
        let state = self.states.get(&id).filter(|state| state.catalog.is_some());
        let only = match state.map(|state| (state.is_loading(), &state.loading_only)) {
            // It would replace a load that has more in it.
            None | Some((true, None)) => None,
            Some((_, waiting)) => {
                schemas.extend(waiting.iter().flatten().cloned());
                Some(schemas)
            }
        };
        self.load(id, only, cx);
    }

    /// Loads what a statement or a dialog has changed.
    pub fn follow_change(&mut self, id: Uuid, changed: Affected, cx: &mut Context<Self>) {
        match changed {
            Affected::Nothing => {}
            Affected::Schemas(schemas) => self.refresh_schemas(id, schemas, cx),
            Affected::Everything => self.refresh(id, cx),
        }
    }

    /// Loads a schema although the explorer hides it.
    pub fn need_schema(&mut self, id: Uuid, name: &str, cx: &mut Context<Self>) {
        let state = self.states.entry(id).or_default();
        state.needed.insert(name.to_owned());
        if state.catalog.as_ref().is_some_and(|catalog| catalog.hidden.iter().any(|hidden| hidden == name)) {
            self.refresh_schemas(id, BTreeSet::from([name.to_owned()]), cx);
        }
    }

    fn load(&mut self, id: Uuid, only: Option<BTreeSet<String>>, cx: &mut Context<Self>) {
        let Some(source) = self.source(id) else { return };
        if source.joins {
            self.sources_changed();
            return cx.notify();
        }
        let names = |names| self.names_in(names, id).cloned().unwrap_or_default();
        let (more, mut hidden) = (names(&self.shown.added), names(&self.shown.hidden));
        let used = self.states.get(&id).map(|state| state.needed.clone()).unwrap_or_default();
        hidden.retain(|name| !used.contains(name));
        let (backend, own) = (self.backend.clone(), source.clone());
        let full = self.states.get(&id).map(|state| state.whole.clone()).unwrap_or_default();
        let (shown, only_these, depth) = (source.schemas.clone(), only.clone(), source.depth);
        let wanted = Wanted { more, hidden, shown, used, only: only_these, depth, full, ..Wanted::default() };
        let row_colors = self.store.notes_of(source).unwrap_or_default();
        let virtual_columns = self.store.notes_of(source).unwrap_or_default();
        let virtual_views = self.store.notes_of(source).unwrap_or_default();
        let workspace = cx.weak_entity();
        let stop = move |cx: &mut App| {
            let _ = workspace.update(cx, |workspace, cx| workspace.stop_loading(id, cx));
        };
        let path = std::iter::once(source.title()).chain(only.iter().flatten().cloned()).collect::<Vec<_>>();
        let title = tr!("Loading the structure of {name}", name = path.join(" / "));
        let task = LongTask::start(title, Origin::App, stop, cx);
        let state = self.states.entry(id).or_default();
        (state.error, state.row_colors, state.loading_only) = (None, row_colors, only);
        state.details.forget_errors();
        (state.virtual_columns, state.virtual_views) = (virtual_columns, virtual_views);
        let loading = cx.spawn(async move |workspace, cx| {
            if own.is_written() {
                // In front of the reading, so that no change gets lost.
                let files = own.files.clone();
                let now = cx.background_spawn(async move { stamp(&files) }).await;
                let _ = workspace.update(cx, |workspace, _| workspace.states.entry(id).or_default().stamp = now);
            }
            if let Ok(result) = backend.introspect(&own, wanted).await {
                let _ = workspace.update(cx, |workspace, cx| workspace.loaded(id, result, cx));
            }
        });
        state.loading = Some((loading, task));
        cx.notify();
    }

    fn stop_loading(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(state) = self.states.get_mut(&id) else { return };
        state.loading_only = None;
        if let Some((_, task)) = state.loading.take() {
            LongTask::end(&task, None, cx);
            cx.notify();
        }
    }

    /// Also refreshes the other databases on the server, if they are in use.
    pub fn refresh_all(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let used = self.with_databases(id).map(|source| source.id).filter(|id| self.states.contains_key(id));
        for id in used.collect::<Vec<_>>() {
            self.refresh(id, cx);
        }
    }

    /// Loads the structure unless it is there or on its way. The data source itself
    /// comes along with one of its databases, as it knows the list of them.
    pub fn ensure_loaded(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let parent = self.source(id).and_then(|source| source.parent);
        for id in [Some(id), parent].into_iter().flatten() {
            if self.states.get(&id).is_none_or(|s| s.catalog.is_none() && !s.is_loading()) {
                self.refresh(id, cx);
            }
        }
    }

    fn loaded(&mut self, id: Uuid, mut result: Result<Catalog>, cx: &mut Context<Self>) {
        if let Some(state) = self.states.get_mut(&id)
            && let (Some(only), Some(known)) = (state.loading_only.take(), &state.catalog)
        {
            result = result.map(|loaded| {
                let mut catalog = Catalog::clone(known);
                catalog.replace_schemas(&only, loaded);
                catalog
            });
        }
        if let (Ok(catalog), Some(source)) = (&mut result, self.source(id)) {
            catalog.set_virtual_keys(&self.store.notes_of(source).unwrap_or_default());
        }
        let Some(state) = self.states.get_mut(&id) else { return };
        if let Some((_, task)) = state.loading.take() {
            LongTask::end(&task, result.as_ref().err().map(|error| error.message.as_str()), cx);
        }
        match result {
            Ok(mut catalog) => {
                let again = state.catalog.as_ref().map(|known| catalog.keep_details(known)).unwrap_or_default();
                if let Some(source) = self.sources.iter().find(|s| s.id == id) {
                    let others = catalog.databases.iter().skip(1);
                    state.databases = others.map(|name| source.for_database(name)).collect();
                }
                let (is_mariadb, default) = (catalog.is_mariadb, catalog.default_schema.clone());
                if state.catalog.replace(Arc::new(catalog)).is_none() {
                    cx.emit(FirstLoaded(id));
                }
                let is_news = if is_mariadb { self.mariadb.insert(id) } else { self.mariadb.remove(&id) };
                if is_news && let Err(error) = self.store.save_mariadb(&self.mariadb) {
                    log::warn!("mariadb.json: {}", error.message);
                }
                self.sources_changed();
                self.load_tables(id, again, cx);
                if let Some(default) = default {
                    self.need_schema(id, &default, cx);
                }
            }
            Err(error) => {
                if let Some(question) = Action::question(id, &error) {
                    cx.emit(question);
                }
                state.error = Some(error.message);
            }
        }
        cx.notify();
    }

    fn load_consoles(&mut self, source: Uuid) -> Result<()> {
        self.states.entry(source).or_default().consoles = self.store.consoles(source)?;
        Ok(())
    }

    pub fn new_console(&mut self, source: &DataSource, cx: &mut Context<Self>) -> Result<Console> {
        let database = source.parent.map(|_| source.database.clone());
        let console = self.store.new_console(source.root(), database)?;
        cx.notify();
        self.load_consoles(console.source)?;
        Ok(console)
    }

    pub fn console(&self, source: Uuid, name: &str) -> Option<&Console> {
        self.states.get(&source)?.consoles.iter().find(|console| console.name == name)
    }

    /// A data source, or a database on its server. That one may not be in the list yet.
    pub fn database_source(&mut self, id: Uuid, database: Option<&str>) -> Option<DataSource> {
        let source = self.source(id)?;
        let Some(name) = database else { return Some(source.clone()) };
        let database = source.for_database(name);
        let known = &mut self.states.entry(id).or_default().databases;
        if !known.contains(&database) {
            known.push(database.clone());
        }
        Some(database)
    }

    pub fn console_moved(&mut self, console: &Console, cx: &mut Context<Self>) -> Result<()> {
        cx.notify();
        self.store.save_console_place(console)?;
        self.load_consoles(console.source)
    }

    pub fn rename_console(&mut self, console: &Console, name: &str, cx: &mut Context<Self>) -> Result<()> {
        // Some systems see no difference between capital and small letters.
        let is_same = |other: &Console, name: &str| other.name.to_lowercase() == name.to_lowercase();
        let state = self.states.entry(console.source).or_default();
        if state.consoles.iter().any(|other| other.name != console.name && is_same(other, name)) {
            return Err(DbError::query(tr!("{file} exists already", file = name)));
        }
        let renamed = self.store.rename_console(console, name);
        cx.notify();
        self.load_consoles(console.source)?;
        renamed.map(drop)
    }

    pub fn delete_console(&mut self, console: &Console, cx: &mut Context<Self>) -> Result<()> {
        let deleted = self.store.delete_console(console);
        cx.notify();
        self.load_consoles(console.source).and(deleted)
    }
}

/// Whether this password can be of use for a data source.
fn takes(source: &DataSource, secret: Secret) -> bool {
    match secret {
        Secret::Password => source.takes_password(),
        Secret::Ssh => !source.engine.is_file() && source.ssh.is_some(),
    }
}
