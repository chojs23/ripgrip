//! The lines of the tree, from top to bottom.

use std::{
    borrow::Cow,
    collections::{BTreeSet, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

use gpui_kit::{Hsla, SharedString, assets::IconName, component::Icon};
use ripgrip_db::{
    ColumnInfo, Console, DataSource, DbObject, Engine, ExplorerLook, ForeignKey, Index, ObjectKind, Other, OtherKind,
    RoutineKind, Schema, Table, TableKind,
    change::{Item, PartKind},
    comments::can_comment,
    find::fuzzy,
    source_folders::{self, Entry, Line, folder_name},
};
use uuid::Uuid;

use crate::{
    action::{Action, DdlPlace, VirtualObject, grouped},
    app::Subject,
    data_search_tab::SearchScope,
    language::{counted, tr},
    source_dialog::{kind_name, source_icon},
    theme::{self, Palette},
    workspace::{Part, SourceState, Workspace},
};

/// The path to a node, as a hash. It stays the same when the tree is loaded again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct NodeId(pub(super) u64);

#[derive(Clone, Copy, PartialEq, Hash)]
pub(super) enum Folder {
    Consoles,
    Tables,
    Views,
    Routines,
    Columns,
    ForeignKeys,
    Indexes,
    Others(OtherKind),
}

impl Folder {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Consoles => tr!("consoles"),
            Self::Tables => tr!("tables"),
            Self::Views => tr!("views"),
            Self::Routines => tr!("routines"),
            Self::Columns => tr!("columns"),
            Self::ForeignKeys => tr!("foreign keys"),
            Self::Indexes => tr!("indexes"),
            Self::Others(OtherKind::Check) => tr!("checks"),
            Self::Others(OtherKind::Trigger) => tr!("triggers"),
            Self::Others(OtherKind::Rule) => tr!("rules"),
            Self::Others(OtherKind::Policy) => tr!("policies"),
            Self::Others(OtherKind::Sequence) => tr!("sequences"),
            Self::Others(OtherKind::Type) => tr!("types"),
            Self::Others(OtherKind::Synonym) => tr!("synonyms"),
            Self::Others(OtherKind::Event) => tr!("events"),
            Self::Others(OtherKind::Extension) => tr!("extensions"),
            Self::Others(OtherKind::Package) => tr!("packages"),
        }
    }
}

impl NodeId {
    pub(super) fn source(source: Uuid) -> Self {
        Self(0).with(source)
    }

    /// A folder with data sources, by its path.
    pub(super) fn source_folder(path: &str) -> Self {
        Self(1).with(path)
    }

    /// The database that the data source itself connects to.
    pub(super) fn database(source: Uuid) -> Self {
        Self::source(source).with("database")
    }

    pub(super) fn schema(source: Uuid, schema: &str) -> Self {
        Self::source(source).with(("schema", schema))
    }

    /// Routines can share a name and differ only in their arguments, or in what they are.
    pub(super) fn routine(self, kind: RoutineKind, name: &str, arguments: &str) -> Self {
        self.with((kind == RoutineKind::Procedure, name, arguments))
    }

    /// It can have the name of something in the database.
    pub(super) fn virtual_object(self, name: &str) -> Self {
        self.with(("virtual", name))
    }

    pub(super) fn with(self, part: impl Hash) -> Self {
        let mut hasher = DefaultHasher::new();
        (self.0, part).hash(&mut hasher);
        Self(hasher.finish())
    }
}

/// One visible line of the tree.
#[derive(Clone)]
pub(super) struct Node {
    pub(super) id: NodeId,
    pub(super) depth: usize,
    pub(super) icon: Icon,
    pub(super) tint: Hsla,
    pub(super) mark: Option<Hsla>,
    pub(super) is_connected: bool,
    /// What a logo stands for, for those who do not know it or cannot see it.
    pub(super) kind: Option<&'static str>,
    /// What the user has written down about a data source.
    pub(super) comment: String,
    pub(super) label: SharedString,
    pub(super) detail: String,
    /// How much of it the tree shows, if the user can choose that.
    pub(super) shown: Option<Shown>,
    /// A schema with tables of which only the names are known.
    pub(super) is_brief: bool,
    /// `None` for a leaf.
    pub(super) open: Option<bool>,
    /// Nil for a folder of data sources.
    pub(super) source: Uuid,
    /// The one that this is, or is in.
    pub(super) schema: Option<SharedString>,
    pub(super) target: Target,
}

impl Node {
    /// Loads what the line stands for. Only tables and views can come without the rest of their schema.
    pub(super) fn refresh(&self) -> Action {
        let source = self.source;
        match (&self.target, &self.schema) {
            (Target::Object(table) | Target::Part(Item::Part { table, .. }), _)
                if matches!(table.kind, ObjectKind::Table(_)) =>
            {
                let table = (table.schema.clone(), table.name.clone());
                Action::RefreshTables { source, tables: BTreeSet::from([table]) }
            }
            (_, Some(schema)) => Action::RefreshSchema { source, schema: schema.to_string() },
            (_, None) => Action::Refresh(source),
        }
    }

    /// What stands behind the label. The list needs it to know how wide the line is.
    pub(super) fn more(&self) -> Cow<'_, str> {
        match self.shown {
            Some(shown) => format!("{}   {}", shown.text(), self.detail).into(),
            None => Cow::Borrowed(&self.detail),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Shown {
    pub(super) part: Part,
    count: usize,
    all: usize,
}

impl Shown {
    pub(super) fn text(self) -> String {
        tr!("{count} of {all}", count = self.count, all = self.all)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Target {
    /// The path of a folder with data sources.
    SourceFolder(String),
    Source,
    Database,
    /// A database of Redis, which has nothing below it.
    Keys,
    Console(Console),
    Object(DbObject),
    Schema(String),
    /// The folder with the tables of this schema.
    Tables(String),
    /// A column, index or key of a table.
    Part(Item),
    Virtual(VirtualObject),
    Folder,
    Message,
}

impl Target {
    /// What can be renamed or dropped.
    pub(super) fn item(&self) -> Option<Item> {
        match self {
            Target::Object(object) => Some(Item::Object(object.clone())),
            Target::Schema(name) => Some(Item::Schema(name.clone())),
            Target::Part(item) => Some(item.clone()),
            _ => None,
        }
    }

    /// Opens the dialog for the table that this is, or is a part of.
    /// The dialog that changes it.
    pub(super) fn to_modify(&self, source: Uuid, engine: Engine) -> Option<Action> {
        match self {
            Target::Object(object) if can_comment(engine, &object.kind) => {
                Some(Action::Modify { source, object: object.clone() })
            }
            Target::Object(table) | Target::Part(Item::Part { table, .. })
                if table.kind == ObjectKind::Table(TableKind::Table) =>
            {
                Some(Action::EditTable { source, schema: table.schema.clone(), table: Some(table.name.clone()) })
            }
            Target::Object(DbObject { schema, kind: ObjectKind::Other { kind: OtherKind::Check, table }, .. }) => {
                Some(Action::EditTable { source, schema: schema.clone(), table: Some(table.clone()) })
            }
            Target::Virtual(VirtualObject::Column(table, column)) => {
                Some(Action::EditVirtualColumn { source, table: table.clone(), column: Some(column.clone()) })
            }
            Target::Virtual(VirtualObject::View { schema, name }) => {
                Some(Action::EditVirtualView { source, schema: schema.clone(), name: Some(name.clone()) })
            }
            _ => None,
        }
    }
}

/// Collects the visible nodes from top to bottom.
pub(super) struct Tree<'a> {
    /// The data sources and their folders.
    pub(super) lines: &'a [Line],
    pub(super) nodes: Vec<Node>,
    pub(super) expanded: &'a HashSet<NodeId>,
    /// While the user filters, `expanded` has to wait. What leads to a match is open then, and the rest is closed,
    /// apart from these lines, where it is the other way round.
    pub(super) flipped: Option<&'a HashSet<NodeId>>,
    /// Empty where everything is shown, such as inside of a table that matches.
    pub(super) filter: String,
    pub(super) look: ExplorerLook,
    pub(super) colors: Rc<Palette>,
    pub(super) is_dark: bool,
    pub(super) source: Uuid,
    pub(super) schema: Option<SharedString>,
    /// What the server of the data source has besides tables, views and routines.
    pub(super) kinds: &'static [OtherKind],
    /// How deep the data source is in folders.
    pub(super) base: usize,
}

impl Tree<'_> {
    fn push(
        &mut self,
        id: NodeId,
        depth: usize,
        icon: impl Into<Icon>,
        tint: Hsla,
        label: &str,
        target: Target,
    ) -> &mut Node {
        self.nodes.push(Node {
            id,
            depth: self.base + depth,
            icon: icon.into(),
            tint,
            mark: None,
            is_connected: false,
            kind: None,
            comment: String::new(),
            label: label.to_owned().into(),
            detail: String::new(),
            shown: None,
            is_brief: false,
            open: None,
            source: self.source,
            schema: self.schema.clone(),
            target,
        });
        self.nodes.last_mut().expect("just added")
    }

    /// A folder with the number of its children. If it is open, this returns its id and how deep
    /// they are. Without the folder, they take its place.
    fn folder(
        &mut self,
        parent: NodeId,
        depth: usize,
        folder: Folder,
        count: usize,
        target: Target,
    ) -> Option<(NodeId, usize)> {
        let id = parent.with(folder);
        let is_there = match folder {
            Folder::Consoles => true,
            Folder::Tables | Folder::Views | Folder::Routines => self.look.object_folders,
            Folder::Columns | Folder::ForeignKeys | Folder::Indexes => self.look.part_folders,
            Folder::Others(kind) if kind.belongs_to_table() => self.look.part_folders,
            Folder::Others(_) => self.look.object_folders,
        };
        if !is_there {
            return Some((id, depth));
        }
        if count == 0 && !(self.look.empty_folders && self.filter.is_empty() && folder != Folder::Consoles) {
            return None;
        }
        let open = self.is_open(id);
        let tint = self.colors.text_muted;
        let node = self.push(id, depth, IconName::Folder, tint, folder.name(), target);
        node.detail = count.to_string();
        node.open = Some(open);
        open.then_some((id, depth + 1))
    }

    fn is_open(&self, id: NodeId) -> bool {
        match self.flipped {
            Some(flipped) => self.filter.is_empty() == flipped.contains(&id),
            None => self.expanded.contains(&id),
        }
    }

    /// Adds a line, and what is below it. While the user filters, it is only there if it leads to a match. If only its
    /// own name matches, it has everything below it.
    fn branch(&mut self, id: NodeId, name: &str, line: impl Fn(&mut Self), below: impl Fn(&mut Self)) {
        let place = self.nodes.len();
        if !self.filter.is_empty() {
            line(self);
            below(self);
            if self.nodes.len() > place + 1 {
                let open = self.is_open(id);
                self.nodes[place].open = Some(open);
                if !open {
                    self.nodes.truncate(place + 1);
                }
                return;
            }
            self.nodes.truncate(place);
            if !self.matches(name) {
                return;
            }
        }
        let filter = std::mem::take(&mut self.filter);
        line(self);
        let open = self.is_open(id);
        self.nodes[place].open = Some(open);
        if open {
            below(self);
        }
        self.filter = filter;
    }

    fn matches(&self, name: &str) -> bool {
        self.filter.is_empty() || fuzzy(name, &self.filter).is_some()
    }

    /// The data sources and folders in a folder.
    pub(super) fn sources(&mut self, folder: &str, workspace: &Workspace) {
        for entry in source_folders::entries(self.lines, folder) {
            let path = match entry {
                Entry::Source(id) => {
                    if let Some(source) = workspace.source(id) {
                        self.source(source, workspace);
                    }
                    continue;
                }
                Entry::Folder(path) => path,
            };
            let (id, place) = (NodeId::source_folder(path), self.nodes.len());
            let line = |tree: &mut Self| {
                tree.source = Uuid::nil();
                let (tint, target) = (tree.colors.text_muted, Target::SourceFolder(path.to_owned()));
                tree.push(id, 0, IconName::Folder, tint, folder_name(path), target);
            };
            self.branch(id, folder_name(path), line, |tree| {
                tree.base += 1;
                tree.sources(path, workspace);
                tree.base -= 1;
            });
            let Some(node) = self.nodes.get_mut(place) else { continue };
            if source_folders::entries(self.lines, path).is_empty() {
                node.open = None;
            } else if node.open == Some(true) {
                node.icon = IconName::FolderOpen.into();
            }
        }
    }

    fn source(&mut self, source: &DataSource, workspace: &Workspace) {
        let line = |tree: &mut Self| tree.source_line(source, workspace);
        self.branch(NodeId::source(source.id), &source.name, line, |tree| tree.inside_source(source, workspace));
    }

    fn source_line(&mut self, source: &DataSource, workspace: &Workspace) {
        self.source = source.id;
        let state = workspace.state(source.id);
        let (icon, tint) = source_icon(source, workspace, self.is_dark, &self.colors);
        let has_databases = workspace.catalog(source.id).is_some_and(|catalog| !catalog.databases.is_empty());
        let comments = self.look.comments;
        let node = self.push(NodeId::source(source.id), 0, icon, tint, &source.name, Target::Source);
        node.mark = source.color.map(theme::source_color);
        node.is_connected = workspace.backend.is_connected(source.id) && !source.is_written();
        node.kind = Some(kind_name(source));
        node.comment.clone_from(&source.comment);
        if comments {
            node.detail = source.comment.lines().next().unwrap_or_default().to_owned();
        }
        if state.is_some_and(SourceState::is_loading) {
            node.detail = tr!("loading…").into();
        }
        if source.engine.has_tables() && !source.joins {
            self.count_shown(if has_databases { Part::Databases } else { Part::Schemas }, workspace);
        }
    }

    fn inside_source(&mut self, source: &DataSource, workspace: &Workspace) {
        let Some(state) = workspace.state(source.id) else { return };
        let id = NodeId::source(source.id);
        self.error(id, 1, state);
        if self.filter.is_empty()
            && let Some((folder, depth)) = self.folder(id, 1, Folder::Consoles, state.consoles.len(), Target::Folder)
        {
            for console in &state.consoles {
                let target = Target::Console(console.clone());
                let tint = self.colors.text_muted;
                let node =
                    self.push(folder.with(&console.name), depth, IconName::FileCode, tint, &console.name, target);
                node.detail = console.database.clone().unwrap_or_default();
            }
        }
        if !source.engine.has_tables() {
            return self.key_databases(source, state);
        }
        self.kinds = match source.joins {
            true => &[],
            false => OtherKind::of(source.engine, workspace.is_mariadb(source.id)),
        };
        if let Some(catalog) = &state.catalog {
            match catalog.databases.first() {
                Some(name) if workspace.shows_database(source.id, name) => {
                    self.database(NodeId::database(source.id), name, workspace);
                }
                Some(_) => {}
                None => workspace.shown_schemas(source.id).for_each(|schema| self.schema(1, schema, workspace)),
            }
        }
        let shown = |database: &&DataSource| workspace.shows_database(source.id, &database.database);
        for database in state.databases.iter().filter(shown) {
            self.source = database.id;
            self.database(NodeId::source(database.id), &database.database, workspace);
        }
    }

    /// Keys can be millions, so they are not in the tree. A tab shows them page by page.
    fn key_databases(&mut self, source: &DataSource, state: &SourceState) {
        let Some(catalog) = &state.catalog else { return };
        for database in std::iter::once(source).chain(&state.databases) {
            self.source = database.id;
            let is_own = database.id == source.id;
            let id = if is_own { NodeId::database(source.id) } else { NodeId::source(database.id) };
            let (number, tint) = (database.database_number(), self.colors.text_muted);
            let count = catalog.key_counts.get(number).copied().unwrap_or_default();
            let name = format!("db{number}");
            if !self.matches(&name) {
                continue;
            }
            let node = self.push(id, 1, IconName::Database, tint, &name, Target::Keys);
            node.detail = counted(grouped(count), "key");
        }
    }

    fn error(&mut self, parent: NodeId, depth: usize, state: &SourceState) {
        if let Some(error) = state.error.as_ref().filter(|_| self.filter.is_empty()) {
            let (icon, tint) = (IconName::CircleAlert, self.colors.danger);
            self.push(parent.with("error"), depth, icon, tint, error, Target::Message);
        }
    }

    /// Offers at the last node to choose what is below it.
    fn count_shown(&mut self, part: Part, workspace: &Workspace) {
        let choices = workspace.choices(self.source, part);
        let (count, all) = (choices.iter().filter(|(_, shown)| *shown).count(), choices.len());
        // Also the only one can be hidden, and has to come back.
        if let Some(node) = self.nodes.last_mut().filter(|_| all > 1 || count < all) {
            node.shown = Some(Shown { part, count, all });
        }
    }

    /// One of the databases on a server. Its state is there once it has been opened.
    pub(super) fn database(&mut self, id: NodeId, name: &str, workspace: &Workspace) {
        // The data source itself already shows the state of its own database.
        let state = workspace.state(self.source);
        let own_state = state.filter(|_| id != NodeId::database(self.source));
        let line = |tree: &mut Self| {
            let node = tree.push(id, 1, IconName::Database, tree.colors.text_muted, name, Target::Database);
            if own_state.is_some_and(SourceState::is_loading) {
                node.detail = tr!("loading…").into();
            }
            tree.count_shown(Part::Schemas, workspace);
        };
        self.branch(id, name, line, |tree| {
            if let Some(state) = own_state {
                tree.error(id, 2, state);
            }
            workspace.shown_schemas(tree.source).for_each(|schema| tree.schema(2, schema, workspace));
        });
    }

    pub(super) fn schema(&mut self, depth: usize, schema: &Schema, workspace: &Workspace) {
        let id = NodeId::schema(self.source, &schema.name);
        let line = |tree: &mut Self| {
            let (tint, target) = (tree.colors.warning, Target::Schema(schema.name.clone()));
            let node = tree.push(id, depth, IconName::Layers, tint, &schema.name, target);
            node.is_brief = schema.tables.iter().any(|table| table.is_brief);
            if node.is_brief {
                node.detail = tr!("names only").into();
            }
        };
        self.schema = Some(schema.name.clone().into());
        self.branch(id, &schema.name, line, |tree| tree.inside_schema(id, depth, schema, workspace));
        self.schema = None;
    }

    fn inside_schema(&mut self, id: NodeId, depth: usize, schema: &Schema, workspace: &Workspace) {
        let tables: Vec<&Table> = schema.tables.iter().filter(|t| self.matches(&t.name)).collect();
        let routines: Vec<_> = schema.routines.iter().filter(|r| self.matches(&r.name)).collect();
        let (views, tables): (Vec<&Table>, Vec<&Table>) = tables.into_iter().partition(|t| t.kind.is_view());
        let for_tables = Target::Tables(schema.name.clone());
        let virtual_views = workspace.state(self.source).and_then(|state| state.virtual_views.get(&schema.name));
        let virtual_views = virtual_views.into_iter().flatten().map(|(name, _)| name);
        let virtual_views: Vec<_> = virtual_views.filter(|name| self.matches(name)).collect();
        let groups =
            [(Folder::Tables, tables, Vec::new(), for_tables), (Folder::Views, views, virtual_views, Target::Folder)];
        for (kind, group, virtual_views, target) in groups {
            let count = group.len() + virtual_views.len();
            if let Some((folder, depth)) = self.folder(id, depth + 1, kind, count, target) {
                for table in group {
                    self.table(folder, depth, schema, table, workspace);
                }
                for name in virtual_views {
                    let view = VirtualObject::View { schema: schema.name.clone(), name: name.clone() };
                    let (id, tint) = (folder.virtual_object(name), self.colors.property);
                    self.push(id, depth, IconName::ScanEye, tint, name, Target::Virtual(view));
                }
            }
        }
        if let Some((folder, depth)) = self.folder(id, depth + 1, Folder::Routines, routines.len(), Target::Folder) {
            let has_details = self.look.details;
            for routine in routines {
                let id = folder.routine(routine.kind, &routine.name, &routine.arguments);
                let kind = ObjectKind::Routine { kind: routine.kind, arguments: routine.arguments.clone() };
                let (icon, tint) = object_icon(&kind, &self.colors);
                let object = DbObject { schema: schema.name.clone(), name: routine.name.clone(), kind };
                let node = self.push(id, depth, icon, tint, &routine.name, Target::Object(object));
                if has_details {
                    node.detail = format!("({})", routine.arguments);
                }
            }
        }
        for kind in self.kinds.iter().filter(|kind| !kind.belongs_to_table()) {
            let others =
                schema.others.iter().filter(|other| other.kind == *kind && self.matches(&other.name)).collect();
            self.others(id, depth + 1, &schema.name, *kind, others);
        }
    }

    fn others(&mut self, parent: NodeId, depth: usize, schema: &str, kind: OtherKind, others: Vec<&Other>) {
        let folder = Folder::Others(kind);
        let Some((folder, depth)) = self.folder(parent, depth, folder, others.len(), Target::Folder) else { return };
        let has_details = self.look.details;
        for other in others {
            let object = other.object(schema);
            let (icon, tint) = object_icon(&object.kind, &self.colors);
            let node = self.push(folder.with(&other.name), depth, icon, tint, &other.name, Target::Object(object));
            let state = other.is_disabled.then_some(tr!("disabled"));
            let details = Some(&*other.detail).filter(|detail| has_details && !detail.is_empty());
            // A condition can have several lines.
            node.detail = details.into_iter().chain(state).collect::<Vec<_>>().join("  ").replace('\n', " ");
        }
    }

    fn table(&mut self, folder: NodeId, depth: usize, schema: &Schema, table: &Table, workspace: &Workspace) {
        let source = self.source;
        let virtual_columns = workspace.virtual_columns(source, &schema.name, &table.name);
        let (colors, look) = (self.colors.clone(), self.look);
        let id = folder.with(&table.name);
        // Inside a table everything stays visible.
        let filter = std::mem::take(&mut self.filter);
        let open = self.is_open(id);
        let kind = ObjectKind::Table(table.kind);
        let (icon, tint) = object_icon(&kind, &colors);
        let object = DbObject { schema: schema.name.clone(), name: table.name.clone(), kind };
        let part = |name: &str, kind| Target::Part(Item::Part { table: object.clone(), name: name.to_owned(), kind });
        let node = self.push(id, depth, icon, tint, &table.name, Target::Object(object.clone()));
        node.open = Some(open);
        node.detail = table.comment.clone().filter(|_| look.comments).unwrap_or_default();
        if open && table.is_brief {
            let name = (schema.name.clone(), table.name.clone());
            let error = workspace.missing_details(source, &schema.name, &table.name);
            node.detail = error.map_or(tr!("loading…").into(), |error| error.replace('\n', " "));
            workspace.look_closer(source, BTreeSet::from([name]));
        }
        if !open || table.is_brief {
            self.filter = filter;
            return;
        }
        let folder_for = |tree: &mut Self, folder, count| tree.folder(id, depth + 1, folder, count, Target::Folder);
        if let Some((folder, depth)) = folder_for(self, Folder::Columns, table.columns.len() + virtual_columns.len()) {
            let mut columns: Vec<&ColumnInfo> = table.columns.iter().collect();
            if look.sort_columns {
                columns.sort_by_key(|column| column.name.to_lowercase());
            }
            for column in columns {
                let (icon, tint, detail) = column_look(column, &colors);
                let details = [look.details.then_some(detail), column.comment.clone().filter(|_| look.comments)];
                let target = part(&column.name, PartKind::Column);
                self.push(folder.with(&column.name), depth, icon, tint, &column.name, target).detail =
                    details.into_iter().flatten().collect::<Vec<_>>().join("  ");
            }
            for column in virtual_columns {
                let target = Target::Virtual(VirtualObject::Column(object.clone(), column.clone()));
                let id = folder.virtual_object(&column.name);
                let node = self.push(id, depth, IconName::Variable, colors.link, &column.name, target);
                if look.details {
                    node.detail = format!("= {}", column.expression.replace('\n', " "));
                }
            }
        }
        if let Some((folder, depth)) = folder_for(self, Folder::ForeignKeys, table.relations().count()) {
            for key in table.relations() {
                let (id, target) = match table.virtual_keys.contains(key) {
                    true => (folder.with(key), Target::Virtual(VirtualObject::Key(object.clone(), key.clone()))),
                    false => (folder.with(&key.name), part(&key.name, PartKind::ForeignKey)),
                };
                let node = self.push(id, depth, foreign_key_icon(table, key), colors.link, &key.name, target);
                if look.details {
                    node.detail = foreign_key_detail(key);
                }
            }
        }
        if let Some((folder, depth)) = folder_for(self, Folder::Indexes, table.indexes.len()) {
            for index in &table.indexes {
                let tint = colors.text_muted;
                let target = part(&index.name, if index.constraint { PartKind::Constraint } else { PartKind::Index });
                let node = self.push(folder.with(&index.name), depth, IconName::List, tint, &index.name, target);
                if look.details {
                    node.detail = index_detail(index);
                }
            }
        }
        for kind in self.kinds.iter().filter(|kind| kind.belongs_to_table()) {
            let others =
                schema.others.iter().filter(|other| other.kind == *kind && other.table == table.name).collect();
            self.others(id, depth + 1, &schema.name, *kind, others);
        }
        self.filter = filter;
    }
}

pub fn object_icon(kind: &ObjectKind, colors: &Palette) -> (IconName, Hsla) {
    match kind {
        ObjectKind::Table(TableKind::Table) => (IconName::Table, colors.link),
        ObjectKind::Table(TableKind::ForeignTable) => (IconName::Link, colors.link),
        ObjectKind::Table(TableKind::View | TableKind::MaterializedView) => (IconName::Eye, colors.property),
        ObjectKind::Routine { .. } => (IconName::SquareFunction, colors.danger),
        ObjectKind::Other { kind, .. } => match kind {
            OtherKind::Check => (IconName::CircleCheck, colors.text_muted),
            OtherKind::Trigger => (IconName::Zap, colors.warning),
            OtherKind::Rule => (IconName::Replace, colors.text_muted),
            OtherKind::Policy => (IconName::Shield, colors.text_muted),
            OtherKind::Sequence => (IconName::ListOrdered, colors.link),
            OtherKind::Type => (IconName::Type, colors.property),
            OtherKind::Synonym => (IconName::CornerUpRight, colors.link),
            OtherKind::Event => (IconName::CalendarClock, colors.warning),
            OtherKind::Extension => (IconName::Puzzle, colors.text_muted),
            OtherKind::Package => (IconName::Package, colors.danger),
        },
    }
}

/// Its icon, and what there is to say about it.
pub fn column_look(column: &ColumnInfo, colors: &Palette) -> (IconName, Hsla, String) {
    let (icon, tint) = match column.primary_key {
        true => (IconName::KeyRound, colors.warning),
        false => (IconName::Columns3, colors.text_muted),
    };
    let mut detail = column.type_name.clone();
    let marks = [(column.not_null, tr!("not null")), (column.identity, tr!("auto increment"))];
    for (_, mark) in marks.into_iter().filter(|(is_so, _)| *is_so) {
        detail += &format!(" {mark}");
    }
    if let Some(default) = &column.default {
        detail += &format!(" = {default}");
    }
    (icon, tint, detail)
}

pub fn foreign_key_icon(table: &Table, key: &ForeignKey) -> IconName {
    if table.virtual_keys.contains(key) { IconName::Spline } else { IconName::Link }
}

pub fn foreign_key_detail(key: &ForeignKey) -> String {
    format!("({}) → {} ({})", key.columns.join(", "), key.target_table, key.target_columns.join(", "))
}

pub fn index_detail(index: &Index) -> String {
    format!("({}){}", index.columns.join(", "), if index.unique { " UNIQUE" } else { "" })
}

/// Opens what the node stands for, if a tab can show it.
pub(super) fn opening(node: &Node) -> Option<Action> {
    match &node.target {
        Target::Object(object) => Some(open_object(node.source, object)),
        Target::Console(console) => Some(Action::OpenConsole(console.clone())),
        Target::Virtual(VirtualObject::View { schema, name }) => {
            let (schema, name) = (schema.clone(), name.clone());
            Some(Action::OpenVirtualView { source: node.source, schema, name })
        }
        Target::Keys => Some(Action::OpenKeys(node.source)),
        _ => None,
    }
}

/// The names of the lines, one below the other.
pub(super) fn names(nodes: &[Node]) -> Option<String> {
    let names = nodes.iter().filter(|node| node.target != Target::Message).map(|node| &*node.label);
    let names = names.collect::<Vec<_>>().join("\n");
    (!names.is_empty()).then_some(names)
}

/// Gets the SQL of these, if all of them are objects of one database.
pub(super) fn ddl_of(nodes: &[Node], to: DdlPlace) -> Option<Action> {
    let source = nodes.first()?.source;
    let objects = nodes.iter().map(|node| match &node.target {
        Target::Object(object) if node.source == source => Some(object.clone()),
        _ => None,
    });
    Some(Action::TakeDdl { source, objects: objects.collect::<Option<_>>()?, to })
}

/// Lists the scripts that use a table, a routine or a column. Only those in SQL can be read.
pub(super) fn usages_of(node: &Node, engine: Engine) -> Option<Action> {
    let (object, column) = match &node.target {
        Target::Object(object) if !matches!(object.kind, ObjectKind::Other { .. }) => (object, None),
        Target::Part(Item::Part { table, name, kind: PartKind::Column }) => (table, Some(name.clone())),
        _ => return None,
    };
    let has_sql = !matches!(engine, Engine::Redis | Engine::MongoDb);
    has_sql.then(|| Action::FindUsages(Subject { source: node.source, object: object.clone(), column }))
}

/// Asks where a table leads to, or these columns of one.
pub(super) fn new_virtual_key(nodes: &[Node]) -> Option<Action> {
    let source = nodes.first()?.source;
    let (table, columns) = match &nodes[0].target {
        Target::Object(table) if nodes.len() == 1 && matches!(table.kind, ObjectKind::Table(_)) => (table, Vec::new()),
        Target::Part(Item::Part { table, .. }) => {
            let columns = nodes.iter().map(|node| match &node.target {
                Target::Part(Item::Part { table: own, name, kind: PartKind::Column })
                    if (node.source, own) == (source, table) =>
                {
                    Some(name.clone())
                }
                _ => None,
            });
            (table, columns.collect::<Option<_>>()?)
        }
        _ => return None,
    };
    Some(Action::AddVirtualKey { source, table: table.clone(), columns })
}

/// Where to look for a text, if all of these are in one database and have tables.
pub(super) fn search_scope(nodes: &[Node]) -> Option<(Uuid, SearchScope)> {
    let source = nodes.first()?.source;
    let mut scope = SearchScope::default();
    for node in nodes {
        match &node.target {
            _ if node.source != source => return None,
            Target::Schema(name) | Target::Tables(name) => {
                scope.schemas.insert(name.clone());
            }
            Target::Object(object) if matches!(object.kind, ObjectKind::Table(_)) => scope.tables.push(object.clone()),
            // All of it, so the others do not matter.
            Target::Source | Target::Database => return Some((source, SearchScope::default())),
            _ => return None,
        }
    }
    Some((source, scope))
}

/// Asks to remove all of these, if one question can be about them: they have to be of one kind,
/// and in one database.
pub(super) fn removal(nodes: &[Node]) -> Option<Action> {
    let first = nodes.first()?;
    match &first.target {
        // With something in it, nothing says what should happen to that.
        Target::SourceFolder(path) if nodes.len() == 1 && first.open.is_none() => {
            Some(Action::DissolveSourceFolder(path.clone()))
        }
        Target::Source => {
            let sources = nodes.iter().map(|node| (node.target == Target::Source).then_some(node.source));
            Some(Action::RemoveSources(sources.collect::<Option<_>>()?))
        }
        Target::Console(_) => {
            let consoles = nodes.iter().map(|node| match &node.target {
                Target::Console(console) => Some(console.clone()),
                _ => None,
            });
            Some(Action::DeleteConsoles(consoles.collect::<Option<_>>()?))
        }
        Target::Virtual(_) => {
            let objects = nodes.iter().map(|node| match &node.target {
                Target::Virtual(object) if node.source == first.source => Some(object.clone()),
                _ => None,
            });
            Some(Action::RemoveVirtual { source: first.source, objects: objects.collect::<Option<_>>()? })
        }
        _ => {
            let items = nodes.iter().map(|node| node.target.item().filter(|_| node.source == first.source));
            Some(Action::Drop { source: first.source, items: items.collect::<Option<_>>()? })
        }
    }
}

/// A table opens with its rows, and everything else with its code.
pub fn open_object(source: Uuid, object: &DbObject) -> Action {
    match object.kind {
        ObjectKind::Table(_) => {
            let (schema, table) = (object.schema.clone(), object.name.clone());
            Action::OpenTable { source, schema, table, filter: None }
        }
        _ => Action::ShowDdl { source, object: object.clone(), column: None },
    }
}
