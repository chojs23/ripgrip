//! The Database Explorer: data sources and everything inside them, as a tree.

use std::{
    collections::HashSet,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
    rc::Rc,
};

use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable as _, Hsla, MouseButton, Role,
    ScrollStrategy, SharedString, Subscription, UniformListScrollHandle, Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        Sizable as _, Size,
        button::Button,
        input::{Input, InputEvent, InputState},
        menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem, ShowContextMenu},
        scroll::ScrollableElement as _,
        tooltip::Tooltip,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    px, uniform_list,
};
use rdg_db::{
    ColumnInfo, Console, DataSource, DbObject, Engine, ForeignKey, Index, ObjectKind, Panel, Routine, Schema, Table,
    TableKind,
    change::{self, Item, PartKind},
    template,
};
use uuid::Uuid;

use crate::{
    action::{Action, grouped},
    app::NewConsole,
    keys::{Area, Command, bind},
    language::{counted, tr},
    panel::panel_bar,
    settings::{self, settings},
    theme::{self, Palette, TEXT, dp, palette},
    widgets::{MenuKey, TreeRow, icon_button, opens_menu, spoken, tree_row},
    workspace::{FirstLoaded, SourceState, Workspace},
};

const CONTEXT: &str = "Explorer";

#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = explorer, no_json)]
enum Key {
    Previous,
    Next,
    Unfold,
    Fold,
    Open,
    OpenBeside,
    ShowDdl,
    Modify,
    Rename,
    Drop,
}

pub fn bind_keys(cx: &mut App) {
    bind("up", Key::Previous, Some(CONTEXT), cx);
    bind("down", Key::Next, Some(CONTEXT), cx);
    bind("right", Key::Unfold, Some(CONTEXT), cx);
    bind("left", Key::Fold, Some(CONTEXT), cx);
    bind("enter", Key::Open, Some(CONTEXT), cx);
    bind("shift-enter", Key::OpenBeside, Some(CONTEXT), cx);
    bind("f4", Key::Open, Some(CONTEXT), cx);
    bind("delete", Key::Drop, Some(CONTEXT), cx);
}

pub fn commands() -> Vec<Command> {
    let command = |id, label, key, action: Key| Command::new(Area::Explorer, id, label, key, action);
    vec![
        command("explorer.ddl", "Show DDL", "secondary-b", Key::ShowDdl),
        command("explorer.modify", "Modify Table", "secondary-f6", Key::Modify),
        command("explorer.rename", "Rename", "shift-f6", Key::Rename),
        command("explorer.drop", "Drop", "secondary-backspace", Key::Drop),
    ]
}

pub struct Explorer {
    workspace: Entity<Workspace>,
    expanded: HashSet<NodeId>,
    selected: Option<NodeId>,
    filter: Entity<InputState>,
    /// The visible lines, as drawn last.
    nodes: Rc<Vec<Node>>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    menu_key: MenuKey,
    _subscriptions: [Subscription; 3],
}

/// The path to a node, as a hash. It stays the same when the tree is loaded again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct NodeId(u64);

#[derive(Clone, Copy, PartialEq, Hash)]
enum Folder {
    Consoles,
    Tables,
    Views,
    Routines,
    Columns,
    ForeignKeys,
    Indexes,
}

impl Folder {
    fn name(self) -> &'static str {
        match self {
            Self::Consoles => tr!("consoles"),
            Self::Tables => tr!("tables"),
            Self::Views => tr!("views"),
            Self::Routines => tr!("routines"),
            Self::Columns => tr!("columns"),
            Self::ForeignKeys => tr!("foreign keys"),
            Self::Indexes => tr!("indexes"),
        }
    }
}

impl NodeId {
    fn source(source: Uuid) -> Self {
        Self(0).with(source)
    }

    /// The database that the data source itself connects to.
    fn database(source: Uuid) -> Self {
        Self::source(source).with("database")
    }

    fn schema(source: Uuid, schema: &str) -> Self {
        Self::source(source).with(("schema", schema))
    }

    fn with(self, part: impl Hash) -> Self {
        let mut hasher = DefaultHasher::new();
        (self.0, part).hash(&mut hasher);
        Self(hasher.finish())
    }
}

/// One visible line of the tree.
#[derive(Clone)]
struct Node {
    id: NodeId,
    depth: usize,
    icon: IconName,
    tint: Hsla,
    label: SharedString,
    detail: String,
    /// `None` for a leaf.
    open: Option<bool>,
    source: Uuid,
    target: Target,
}

#[derive(Clone, PartialEq, Eq)]
enum Target {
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
    Folder,
    Message,
}

impl Target {
    /// What can be renamed or dropped.
    fn item(&self) -> Option<Item> {
        match self {
            Target::Object(object) => Some(Item::Object(object.clone())),
            Target::Schema(name) => Some(Item::Schema(name.clone())),
            Target::Part(item) => Some(item.clone()),
            _ => None,
        }
    }

    /// Opens the dialog for the table that this is, or is a part of.
    fn table_to_edit(&self, source: Uuid) -> Option<Action> {
        match self {
            Target::Object(table) | Target::Part(Item::Part { table, .. })
                if table.kind == ObjectKind::Table(TableKind::Table) =>
            {
                Some(Action::EditTable { source, schema: table.schema.clone(), table: Some(table.name.clone()) })
            }
            _ => None,
        }
    }
}

/// Something that the explorer can go to.
#[derive(Clone)]
pub enum Spot {
    Source,
    Console(String),
    Schema(String),
    Object(DbObject),
}

/// Collects the visible nodes from top to bottom.
struct Tree<'a> {
    nodes: Vec<Node>,
    expanded: &'a HashSet<NodeId>,
    filter: String,
    colors: Rc<Palette>,
    source: Uuid,
}

impl Tree<'_> {
    fn push(&mut self, id: NodeId, depth: usize, icon: IconName, tint: Hsla, label: &str, target: Target) -> &mut Node {
        self.nodes.push(Node {
            id,
            depth,
            icon,
            tint,
            label: label.to_owned().into(),
            detail: String::new(),
            open: None,
            source: self.source,
            target,
        });
        self.nodes.last_mut().expect("just added")
    }

    /// A folder with the number of its children. Returns its id if it is open.
    fn folder(&mut self, parent: NodeId, depth: usize, folder: Folder, count: usize) -> Option<NodeId> {
        if count == 0 {
            return None;
        }
        let id = parent.with(folder);
        // While filtering, folders open by themselves to show what matches.
        let open = !self.filter.is_empty() || self.expanded.contains(&id);
        let tint = self.colors.text_muted;
        let node = self.push(id, depth, IconName::Folder, tint, folder.name(), Target::Folder);
        node.detail = count.to_string();
        node.open = Some(open);
        open.then_some(id)
    }

    fn matches(&self, name: &str) -> bool {
        self.filter.is_empty() || name.to_lowercase().contains(&self.filter)
    }

    fn source(&mut self, source: &DataSource, workspace: &Workspace) {
        self.source = source.id;
        let id = NodeId::source(source.id);
        let open = self.expanded.contains(&id);
        let tint = source.color.map_or(self.colors.link, theme::source_color);
        let state = workspace.state(source.id);
        let has_databases = workspace.catalog(source.id).is_some_and(|catalog| !catalog.databases.is_empty());
        let node = self.push(id, 0, IconName::Database, tint, &source.name, Target::Source);
        node.open = Some(open);
        node.detail = match state {
            Some(state) if state.is_loading() => tr!("loading…").into(),
            _ => source.engine.label().into(),
        };
        if !has_databases {
            self.count_schemas(workspace);
        }
        let Some(state) = state.filter(|_| open) else { return };

        self.error(id, 1, state);
        if self.filter.is_empty()
            && let Some(folder) = self.folder(id, 1, Folder::Consoles, state.consoles.len())
        {
            for console in &state.consoles {
                let target = Target::Console(console.clone());
                let tint = self.colors.text_muted;
                let node = self.push(folder.with(&console.name), 2, IconName::FileCode, tint, &console.name, target);
                node.detail = console.database.clone().unwrap_or_default();
            }
        }
        if !source.engine.has_tables() {
            return self.key_databases(source, state);
        }
        if let Some(catalog) = &state.catalog {
            match catalog.databases.first() {
                Some(name) => self.database(NodeId::database(source.id), name, workspace),
                None => workspace.shown_schemas(source.id).for_each(|schema| self.schema(1, schema)),
            }
        }
        for database in &state.databases {
            self.source = database.id;
            self.database(NodeId::source(database.id), &database.database, workspace);
        }
    }

    /// Keys can be millions, so they are not in the tree. A tab shows them page by page.
    fn key_databases(&mut self, source: &DataSource, state: &SourceState) {
        let Some(catalog) = state.catalog.as_ref().filter(|_| self.filter.is_empty()) else { return };
        for database in std::iter::once(source).chain(&state.databases) {
            self.source = database.id;
            let is_own = database.id == source.id;
            let id = if is_own { NodeId::database(source.id) } else { NodeId::source(database.id) };
            let (number, tint) = (database.database_number(), self.colors.text_muted);
            let count = catalog.key_counts.get(number).copied().unwrap_or_default();
            let node = self.push(id, 1, IconName::Database, tint, &format!("db{number}"), Target::Keys);
            node.detail = counted(grouped(count), "key");
        }
    }

    fn error(&mut self, parent: NodeId, depth: usize, state: &SourceState) {
        if let Some(error) = &state.error {
            let (icon, tint) = (IconName::CircleAlert, self.colors.danger);
            self.push(parent.with("error"), depth, icon, tint, error, Target::Message);
        }
    }

    /// Says next to the last node how many of its schemas are left, if some are hidden.
    fn count_schemas(&mut self, workspace: &Workspace) {
        let all = workspace.catalog(self.source).map_or(0, |catalog| catalog.schemas.len());
        let shown = workspace.shown_schemas(self.source).count();
        if let Some(node) = self.nodes.last_mut().filter(|_| shown < all) {
            let gap = if node.detail.is_empty() { "" } else { "  " };
            node.detail += gap;
            node.detail += &tr!("{count} of {all} schemas", count = shown, all);
        }
    }

    /// One of the databases on a server. Its state is there once it has been opened.
    fn database(&mut self, id: NodeId, name: &str, workspace: &Workspace) {
        let state = workspace.state(self.source);
        let (position, filtering) = (self.nodes.len(), !self.filter.is_empty());
        let open = filtering || self.expanded.contains(&id);
        // The data source itself already shows the state of its own database.
        let has_state = id != NodeId::database(self.source);
        let node = self.push(id, 1, IconName::Database, self.colors.text_muted, name, Target::Database);
        node.open = Some(open);
        if has_state && state.is_some_and(SourceState::is_loading) {
            node.detail = tr!("loading…").into();
        }
        self.count_schemas(workspace);
        if let Some(state) = state.filter(|_| open) {
            if has_state {
                self.error(id, 2, state);
            }
            workspace.shown_schemas(self.source).for_each(|schema| self.schema(2, schema));
        }
        if filtering && self.nodes.len() == position + 1 {
            self.nodes.pop();
        }
    }

    fn schema(&mut self, depth: usize, schema: &Schema) {
        let tables: Vec<&Table> = schema.tables.iter().filter(|t| self.matches(&t.name)).collect();
        let routines: Vec<_> = schema.routines.iter().filter(|r| self.matches(&r.name)).collect();
        if !self.filter.is_empty() && tables.is_empty() && routines.is_empty() {
            return;
        }
        let id = NodeId::schema(self.source, &schema.name);
        let open = !self.filter.is_empty() || self.expanded.contains(&id);
        let tint = self.colors.warning;
        let target = Target::Schema(schema.name.clone());
        self.push(id, depth, IconName::Layers, tint, &schema.name, target).open = Some(open);
        if !open {
            return;
        }
        let (views, tables): (Vec<&Table>, Vec<&Table>) = tables.into_iter().partition(|t| t.kind.is_view());
        for (kind, group) in [(Folder::Tables, tables), (Folder::Views, views)] {
            let folder = self.folder(id, depth + 1, kind, group.len());
            if let Some(node) = self.nodes.last_mut().filter(|_| kind == Folder::Tables && !group.is_empty()) {
                node.target = Target::Tables(schema.name.clone());
            }
            if let Some(folder) = folder {
                for table in group {
                    self.table(folder, depth + 2, schema, table);
                }
            }
        }
        if let Some(folder) = self.folder(id, depth + 1, Folder::Routines, routines.len()) {
            for (index, routine) in routines.into_iter().enumerate() {
                // Routines can share a name and differ only in their arguments.
                let id = folder.with((&routine.name, index));
                let kind = ObjectKind::Routine { kind: routine.kind, arguments: routine.arguments.clone() };
                let (icon, tint) = object_icon(&kind, &self.colors);
                let object = DbObject { schema: schema.name.clone(), name: routine.name.clone(), kind };
                let node = self.push(id, depth + 2, icon, tint, &routine.name, Target::Object(object));
                node.detail = format!("({})", routine.arguments);
            }
        }
    }

    fn table(&mut self, folder: NodeId, depth: usize, schema: &Schema, table: &Table) {
        let colors = self.colors.clone();
        let id = folder.with(&table.name);
        let open = self.expanded.contains(&id);
        let kind = ObjectKind::Table(table.kind);
        let (icon, tint) = object_icon(&kind, &colors);
        let object = DbObject { schema: schema.name.clone(), name: table.name.clone(), kind };
        let part = |name: &str, kind| Target::Part(Item::Part { table: object.clone(), name: name.to_owned(), kind });
        let node = self.push(id, depth, icon, tint, &table.name, Target::Object(object.clone()));
        node.open = Some(open);
        node.detail = table.comment.clone().unwrap_or_default();
        if !open {
            return;
        }
        // The filter is for table names. Inside a table everything stays visible,
        // and its folders open and close as usual.
        let filter = std::mem::take(&mut self.filter);
        if let Some(folder) = self.folder(id, depth + 1, Folder::Columns, table.columns.len()) {
            for column in &table.columns {
                let (icon, tint, detail) = column_look(column, &colors);
                let target = part(&column.name, PartKind::Column);
                self.push(folder.with(&column.name), depth + 2, icon, tint, &column.name, target).detail = detail;
            }
        }
        if let Some(folder) = self.folder(id, depth + 1, Folder::ForeignKeys, table.foreign_keys.len()) {
            for key in &table.foreign_keys {
                let target = part(&key.name, PartKind::ForeignKey);
                let node = self.push(folder.with(&key.name), depth + 2, IconName::Link, colors.link, &key.name, target);
                node.detail = foreign_key_detail(key);
            }
        }
        if let Some(folder) = self.folder(id, depth + 1, Folder::Indexes, table.indexes.len()) {
            for index in &table.indexes {
                let tint = colors.text_muted;
                let target = part(&index.name, if index.constraint { PartKind::Constraint } else { PartKind::Index });
                let node = self.push(folder.with(&index.name), depth + 2, IconName::List, tint, &index.name, target);
                node.detail = index_detail(index);
            }
        }
        self.filter = filter;
    }
}

impl EventEmitter<Action> for Explorer {}

impl Explorer {
    pub fn new(workspace: &Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).clean_on_escape());
        settings::hint(&filter, || tr!("Filter tables"), window, cx);
        let subscriptions = [
            cx.observe(workspace, |_, _, cx| cx.notify()),
            cx.subscribe(workspace, |explorer, workspace, FirstLoaded(source), cx| {
                explorer.reveal_tables(*source, workspace.read(cx));
                cx.notify();
            }),
            cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        Self {
            workspace: workspace.clone(),
            expanded: HashSet::new(),
            selected: None,
            filter,
            nodes: Rc::default(),
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            menu_key: MenuKey::default(),
            _subscriptions: subscriptions,
        }
    }

    /// Opens a data source down to the tables of its default schema.
    fn reveal_tables(&mut self, source: Uuid, workspace: &Workspace) {
        self.expanded.extend([NodeId::source(source), NodeId::database(source)]);
        let default = workspace.catalog(source).and_then(|catalog| catalog.default_schema.as_ref());
        let mut schemas = workspace.shown_schemas(source);
        let default = schemas.find(|schema| Some(&schema.name) == default);
        if let Some(schema) = default.or_else(|| workspace.shown_schemas(source).next()) {
            let schema = NodeId::schema(source, &schema.name);
            self.expanded.extend([schema, schema.with(Folder::Tables), schema.with(Folder::Views)]);
        }
    }

    pub fn select_source(&mut self, source: Uuid, cx: &mut Context<Self>) {
        self.selected = Some(NodeId::source(source));
        self.expanded.insert(NodeId::source(source));
        cx.notify();
    }

    /// Opens the tree down to something, and selects it. If it is not there, such as a table of
    /// a hidden schema, this selects the closest thing above it.
    pub fn reveal(&mut self, source: &DataSource, spot: &Spot, window: &mut Window, cx: &mut Context<Self>) {
        if !self.filter.read(cx).value().is_empty() {
            self.filter.update(cx, |filter, cx| filter.set_value("", window, cx));
        }
        self.workspace.update(cx, |workspace, cx| workspace.ensure_loaded(source.id, cx));
        let root = NodeId::source(source.root());
        // The database of the data source itself has another place than others on the server.
        let database = if source.parent.is_some() { NodeId::source(source.id) } else { NodeId::database(source.id) };
        let schema = |name: &str| NodeId::schema(source.id, name);
        let catalog = self.workspace.read(cx).catalog(source.id);
        let path = match spot {
            Spot::Source => vec![root],
            Spot::Console(name) => {
                let folder = root.with(Folder::Consoles);
                vec![root, folder, folder.with(name)]
            }
            Spot::Schema(name) => vec![root, database, schema(name)],
            Spot::Object(DbObject { schema: name, name: object, kind }) => {
                let schema = schema(name);
                let (folder, node) = match kind {
                    ObjectKind::Table(kind) => {
                        let folder = schema.with(if kind.is_view() { Folder::Views } else { Folder::Tables });
                        (folder, folder.with(object))
                    }
                    ObjectKind::Routine { arguments, .. } => {
                        let schemas = catalog.map(|catalog| &*catalog.schemas).unwrap_or_default();
                        let routines = schemas.iter().filter(|schema| schema.name == *name).flat_map(|s| &s.routines);
                        let same = |routine: &Routine| (&routine.name, &routine.arguments) == (object, arguments);
                        let index = routines.into_iter().position(same).unwrap_or_default();
                        let folder = schema.with(Folder::Routines);
                        (folder, folder.with((object, index)))
                    }
                };
                vec![root, database, schema, folder, node]
            }
        };
        let is_known = catalog.is_some();
        let (target, above) = path.split_last().expect("starts with the data source");
        self.expanded.extend(above);
        self.selected = Some(*target);
        self.rebuild(cx);
        let mut visible = path.iter().rev().filter_map(|id| self.nodes.iter().position(|node| node.id == *id));
        if let Some(index) = visible.next() {
            // Without its structure, the rest can still come.
            if is_known {
                self.selected = Some(self.nodes[index].id);
            }
            self.scroll.scroll_to_item(index, ScrollStrategy::Center);
        }
        cx.notify();
    }

    /// The data source of the selected node, or else the only one that there is. Toolbar
    /// buttons act on it.
    pub fn current_source(&self) -> Option<Uuid> {
        if let Some(index) = self.selected_index() {
            return Some(self.nodes[index].source);
        }
        let first = self.nodes.first()?.source;
        self.nodes.iter().all(|node| node.source == first).then_some(first)
    }

    fn selected_index(&self) -> Option<usize> {
        self.nodes.iter().position(|node| Some(node.id) == self.selected)
    }

    fn rebuild(&mut self, cx: &App) {
        let workspace = self.workspace.read(cx);
        let mut tree = Tree {
            nodes: Vec::new(),
            expanded: &self.expanded,
            filter: self.filter.read(cx).value().trim().to_lowercase(),
            colors: palette(cx),
            source: Uuid::nil(),
        };
        for source in workspace.sources() {
            tree.source(source, workspace);
        }
        self.nodes = Rc::new(tree.nodes);
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected = Some(self.nodes[index].id);
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn toggle(&mut self, node: &Node, cx: &mut Context<Self>) {
        if !self.expanded.remove(&node.id) {
            self.expanded.insert(node.id);
            if matches!(node.target, Target::Source | Target::Database) {
                self.workspace.update(cx, |workspace, cx| workspace.ensure_loaded(node.source, cx));
            }
        }
        cx.notify();
    }

    /// Double click or Enter: opens what can be opened, and unfolds the rest.
    fn activate(&mut self, node: &Node, cx: &mut Context<Self>) {
        match opening(node) {
            Some(action) => cx.emit(action),
            None if node.open.is_some() => self.toggle(node, cx),
            None => {}
        }
    }

    pub fn contains_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.is_focused(window) || self.filter.focus_handle(cx).is_focused(window)
    }

    /// Goes on with the keyboard in the tree.
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Without a data source, there is no tree to go to.
        match self.workspace.read(cx).sources().is_empty() {
            true => self.filter.focus_handle(cx).focus(window, cx),
            false => self.focus.focus(window, cx),
        }
        self.select_any(cx);
    }

    fn select_any(&mut self, cx: &mut Context<Self>) {
        if self.selected_index().is_none() && !self.nodes.is_empty() {
            self.select(0, cx);
        }
    }

    fn on_key(&mut self, key: &Key, _: &mut Window, cx: &mut Context<Self>) {
        // The filter can hide the selected node.
        let Some(index) = self.selected_index() else { return self.select_any(cx) };
        let nodes = self.nodes.clone();
        let (node, last) = (&nodes[index], nodes.len() - 1);
        match (key, node.open) {
            (Key::Previous, _) => self.select(index.saturating_sub(1), cx),
            (Key::Next, _) | (Key::Unfold, Some(true)) => self.select((index + 1).min(last), cx),
            (Key::Unfold, Some(false)) | (Key::Fold, Some(true)) => self.toggle(node, cx),
            (Key::Unfold, None) => {}
            (Key::Fold, _) => {
                if let Some(parent) = nodes[..index].iter().rposition(|n| n.depth < node.depth) {
                    self.select(parent, cx);
                }
            }
            (Key::Open, _) => self.activate(node, cx),
            (Key::OpenBeside, _) => {
                if let Some(action) = opening(node) {
                    cx.emit(Action::OpenBeside(Box::new(action)));
                }
            }
            (Key::ShowDdl, _) => {
                if let Target::Object(object) = &node.target {
                    cx.emit(Action::ShowDdl { source: node.source, object: object.clone(), column: None });
                }
            }
            (Key::Modify, _) => node.target.table_to_edit(node.source).into_iter().for_each(|action| cx.emit(action)),
            (Key::Rename | Key::Drop, _) => {
                if let (Some(item), source) = (node.target.item(), node.source) {
                    let rename = *key == Key::Rename;
                    cx.emit(if rename { Action::Rename { source, item } } else { Action::Drop { source, item } });
                }
            }
        }
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = self.current_source();
        let with_source = |icon, label, action: fn(Uuid) -> Action| {
            icon_button(icon, label, current.is_some(), cx).on_click(cx.listener(move |_, _, _, cx| {
                if let Some(source) = current {
                    cx.emit(action(source));
                }
            }))
        };
        let refresh = with_source(IconName::RefreshCw, tr!("Refresh"), Action::Refresh);
        let console = with_source(IconName::SquareTerminal, tr!("New Query Console"), Action::NewConsole);
        let explorer = cx.weak_entity();
        let add = icon_button(IconName::Plus, tr!("New Data Source"), true, cx);
        let add = opens_menu(add, move |menu, _, _| new_source_menu(menu, emit_from(explorer.clone())));
        let buttons = [add.into_any_element(), refresh.into_any_element(), console.into_any_element()];
        panel_bar(Panel::Explorer, buttons, cx).border_b_0()
    }

    fn rows(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let focused = self.focus.is_focused(window);
        let row = |index| div().w_full().px(dp(6.)).child(self.row(index, focused, cx)).into_any_element();
        range.map(row).collect()
    }

    fn row(&self, index: usize, focused: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let node = &self.nodes[index];
        let selected = self.selected == Some(node.id);
        let is_message = node.target == Target::Message;
        let press = cx.listener(move |explorer, _: &gpui_kit::MouseDownEvent, window, cx| {
            window.prevent_default();
            explorer.focus.focus(window, cx);
            explorer.select(index, cx);
        });
        let right_press = cx.listener(move |explorer, _: &gpui_kit::MouseDownEvent, window, cx| {
            explorer.focus.focus(window, cx);
            explorer.select(index, cx);
        });
        let (explorer, menu_node) = (cx.weak_entity(), node.clone());
        // With several databases, the schemas are under one of them.
        let has_schemas = self.workspace.read(cx).catalog(node.source).is_some_and(|catalog| {
            catalog.schemas.len() > 1 && (node.target == Target::Database || catalog.databases.is_empty())
        });
        let source = self.workspace.read(cx).source(node.source);
        let engine = source.map_or(Engine::Sqlite, |source| source.engine);
        let source = source.filter(|source| !source.read_only);
        let changeable = source.cloned();
        let nodes = self.nodes.clone();
        let full_text = node.label.clone();
        let row = TreeRow {
            index,
            depth: node.depth,
            open: node.open,
            icon: node.icon,
            tint: node.tint,
            label: node.label.clone(),
            detail: node.detail.clone().into(),
            is_message,
            selected,
            focused,
        };
        let toggle = {
            let nodes = nodes.clone();
            cx.listener(move |explorer, _: &gpui_kit::ClickEvent, _, cx| {
                cx.stop_propagation();
                explorer.toggle(&nodes[index], cx);
            })
        };
        tree_row(row, Box::new(toggle), cx)
            .on_mouse_down(MouseButton::Left, press)
            .on_mouse_down(MouseButton::Right, right_press)
            .on_click(cx.listener(move |explorer, event: &gpui_kit::ClickEvent, _, cx| {
                if event.click_count() == 2 {
                    explorer.activate(&nodes[index], cx);
                } else if settings(cx).preview_tabs
                    && !matches!(nodes[index].target, Target::Console(_))
                    && let Some(action) = opening(&nodes[index])
                {
                    cx.emit(Action::Preview(Box::new(action)));
                }
            }))
            .when(is_message, |row| row.tooltip(move |window, cx| Tooltip::new(full_text.clone()).build(window, cx)))
            .when(selected, |row| row.child(self.menu_key.target()))
            .context_menu(move |menu, _, _| {
                let emit = emit_from(explorer.clone());
                let menu = context_menu(menu, &menu_node, engine, has_schemas, emit.clone());
                match &changeable {
                    Some(source) => change_menu(menu, &menu_node, source, emit),
                    None => menu,
                }
            })
    }
}

impl Render for Explorer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.rebuild(cx);
        let colors = palette(cx);
        let field = Input::new(&self.filter).aria_label(tr!("Filter tables")).with_size(Size::Small);
        let panel = v_flex()
            .size_full()
            .text_size(TEXT)
            .child(self.header(cx))
            .child(div().px(dp(10.)).pb(dp(8.)).border_b_1().border_color(colors.border).child(field));
        if self.workspace.read(cx).sources().is_empty() {
            let explorer = cx.weak_entity();
            let add = Button::new("first-source").label(tr!("New Data Source"));
            let add = opens_menu(add, move |menu, _, _| new_source_menu(menu, emit_from(explorer.clone())));
            let hint = spoken(tr!("No data sources yet")).text_color(colors.text_faint);
            return panel.child(v_flex().items_center().pt(dp(28.)).gap(dp(10.)).child(hint).child(add));
        }
        let list =
            uniform_list("tree", self.nodes.len(), cx.processor(Self::rows)).track_scroll(&self.scroll).size_full();
        let tree = div()
            .id("explorer")
            .role(Role::Tree)
            .aria_label(tr!("Database Explorer"))
            .test_support()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::on_key))
            .on_action(cx.listener(|explorer, _: &ShowContextMenu, _, cx| {
                if let Some(index) = explorer.selected_index() {
                    explorer.select(index, cx);
                    explorer.menu_key.press();
                }
            }))
            .on_action(cx.listener(|explorer, _: &NewConsole, _, cx| match explorer.current_source() {
                Some(source) => cx.emit(Action::NewConsole(source)),
                None => cx.propagate(),
            }))
            .flex_1()
            .min_h_0()
            .pt(dp(4.))
            .child(list)
            .vertical_scrollbar(&self.scroll);
        panel.child(tree)
    }
}

pub fn object_icon(kind: &ObjectKind, colors: &Palette) -> (IconName, Hsla) {
    match kind {
        ObjectKind::Table(TableKind::Table) => (IconName::Table, colors.link),
        ObjectKind::Table(TableKind::ForeignTable) => (IconName::Link, colors.link),
        ObjectKind::Table(TableKind::View | TableKind::MaterializedView) => (IconName::Eye, colors.property),
        ObjectKind::Routine { .. } => (IconName::SquareFunction, colors.danger),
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

pub fn foreign_key_detail(key: &ForeignKey) -> String {
    format!("({}) → {} ({})", key.columns.join(", "), key.target_table, key.target_columns.join(", "))
}

pub fn index_detail(index: &Index) -> String {
    format!("({}){}", index.columns.join(", "), if index.unique { " UNIQUE" } else { "" })
}

/// Opens what the node stands for, if a tab can show it.
fn opening(node: &Node) -> Option<Action> {
    match &node.target {
        Target::Object(object) => Some(open_object(node.source, object)),
        Target::Console(console) => Some(Action::OpenConsole(console.clone())),
        Target::Keys => Some(Action::OpenKeys(node.source)),
        _ => None,
    }
}

/// A table opens with its rows, and a routine with its code.
pub fn open_object(source: Uuid, object: &DbObject) -> Action {
    match object.kind {
        ObjectKind::Table(_) => {
            let (schema, table) = (object.schema.clone(), object.name.clone());
            Action::OpenTable { source, schema, table, filter: None }
        }
        ObjectKind::Routine { .. } => Action::ShowDdl { source, object: object.clone(), column: None },
    }
}

/// Sends what a menu item does through the panel that shows the menu.
pub fn emit_from<T: EventEmitter<Action>>(
    panel: gpui_kit::WeakEntity<T>,
) -> impl Fn(Action, &mut App) + Clone + 'static {
    move |action, cx| {
        let _ = panel.update(cx, |_, cx| cx.emit(action));
    }
}

pub fn new_source_menu(menu: PopupMenu, emit: impl Fn(Action, &mut App) + Clone + 'static) -> PopupMenu {
    Engine::ALL.into_iter().fold(menu.min_w(px(160.)), |menu, engine| {
        let emit = emit.clone();
        menu.item(PopupMenuItem::new(engine.label()).on_click(move |_, _, cx| emit(Action::NewSource(engine), cx)))
    })
}

fn context_menu(
    menu: PopupMenu,
    node: &Node,
    engine: Engine,
    has_schemas: bool,
    emit: impl Fn(Action, &mut App) + Clone + 'static,
) -> PopupMenu {
    let item = |label: &'static str, action: Action| {
        let emit = emit.clone();
        PopupMenuItem::new(label).on_click(move |_, _, cx| emit(action.clone(), cx))
    };
    let beside = opening(node).map(|action| item(tr!("Open in Right Split"), Action::OpenBeside(Box::new(action))));
    let source = node.source;
    let menu = menu.min_w(px(180.));
    match &node.target {
        Target::Source => menu
            .item(item(tr!("New Query Console"), Action::NewConsole(source)))
            .item(item(tr!("Refresh"), Action::Refresh(source)))
            .when(has_schemas, |menu| menu.item(item(tr!("Choose Schemas…"), Action::ChooseSchemas(source))))
            .when(engine.has_status(), |menu| menu.item(item(tr!("Show Status"), Action::ShowStatus(source))))
            .separator()
            .item(item(tr!("Properties…"), Action::EditSource(source)))
            .item(item(tr!("Duplicate"), Action::DuplicateSource(source)))
            .item(item(tr!("Remove…"), Action::RemoveSource(source))),
        Target::Database => menu
            .item(item(tr!("New Query Console"), Action::NewConsole(source)))
            .item(item(tr!("Refresh"), Action::Refresh(source)))
            .when(has_schemas, |menu| menu.item(item(tr!("Choose Schemas…"), Action::ChooseSchemas(source))))
            .when(engine.has_status(), |menu| menu.item(item(tr!("Show Status"), Action::ShowStatus(source))))
            .separator()
            .item(item(tr!("Copy Name"), Action::Copy(node.label.to_string()))),
        Target::Keys => menu
            .item(item(tr!("Show Keys"), Action::OpenKeys(source)))
            .when_some(beside, PopupMenu::item)
            .item(item(tr!("New Query Console"), Action::NewConsole(source)))
            .item(item(tr!("Refresh"), Action::Refresh(source))),
        Target::Schema(name) => menu
            .item(item(tr!("New Query Console"), Action::NewConsole(source)))
            .item(item(tr!("Refresh"), Action::Refresh(source)))
            .when(engine.is_relational(), |menu| {
                let schema = name.clone();
                menu.item(item(
                    tr!("Show Diagram"),
                    Action::ShowDiagram { source, schema: schema.clone(), table: None },
                ))
                .item(item(tr!("Compare Structure…"), Action::CompareStructure { source, schema: schema.clone() }))
                .item(item(tr!("Dump to SQL File…"), Action::Dump { source, schema, table: None }))
            })
            .item(item(tr!("Hide Schema"), Action::HideSchema { source, schema: name.clone() }))
            .separator()
            .item(item(tr!("Copy Name"), Action::Copy(name.clone()))),
        Target::Console(console) => menu
            .item(item(tr!("Open"), Action::OpenConsole(console.clone())))
            .when_some(beside, PopupMenu::item)
            .item(item(tr!("Delete…"), Action::DeleteConsole(console.clone()))),
        Target::Object(object) => {
            let is_table = matches!(object.kind, ObjectKind::Table(_));
            menu.when(is_table, |menu| menu.item(item(tr!("Open Data"), open_object(source, object))))
                .when_some(beside, PopupMenu::item)
                .when_some(template::call(engine, object), |menu, sql| {
                    menu.item(item(tr!("Call in Console"), Action::NewQuery { source, sql }))
                })
                .item(item(tr!("Show DDL"), Action::ShowDdl { source, object: object.clone(), column: None }))
                .item(item(tr!("New Query Console"), Action::NewConsole(source)))
                .when(is_table && engine.is_relational(), |menu| {
                    menu.item(item(tr!("Copy Table to…"), Action::CopyTable { source, table: object.clone() }))
                })
                .when(object.kind == ObjectKind::Table(TableKind::Table) && engine.is_relational(), |menu| {
                    let (schema, table) = (object.schema.clone(), Some(object.name.clone()));
                    let diagram = Action::ShowDiagram { source, schema: schema.clone(), table: table.clone() };
                    menu.item(item(tr!("Show Diagram"), diagram))
                        .item(item(tr!("Compare Data…"), Action::CompareRows { source, table: object.clone() }))
                        .item(item(tr!("Dump to SQL File…"), Action::Dump { source, schema, table }))
                })
                .separator()
                .item(item(tr!("Copy Name"), Action::Copy(object.name.clone())))
        }
        Target::Part(_) | Target::Message => menu.item(item(tr!("Copy"), Action::Copy(node.label.to_string()))),
        Target::Folder | Target::Tables(_) => menu.item(item(tr!("Refresh"), Action::Refresh(source))),
    }
}

/// Offers the changes that the engine has statements for.
fn change_menu(
    menu: PopupMenu,
    node: &Node,
    DataSource { engine, database, .. }: &DataSource,
    emit: impl Fn(Action, &mut App) + Clone + 'static,
) -> PopupMenu {
    let (source, engine) = (node.source, *engine);
    if !engine.is_relational() {
        return menu;
    }
    let mut entries = Vec::new();
    let can_have_schemas = match node.target {
        Target::Database => engine == Engine::Postgres,
        // With a database in its settings, the explorer would not show another one.
        Target::Source => engine == Engine::Mysql && database.is_empty(),
        _ => false,
    };
    if can_have_schemas {
        entries.push((tr!("New Schema…"), Action::NewSchema(source)));
    }
    if let Target::Schema(schema) | Target::Tables(schema) = &node.target {
        entries.push((tr!("New Table…"), Action::EditTable { source, schema: schema.clone(), table: None }));
        entries.push((tr!("Import CSV as New Table…"), Action::ImportNew { source, schema: schema.clone() }));
    }
    if let Target::Schema(schema) = &node.target {
        entries.push((tr!("New View in Console"), Action::NewQuery { source, sql: template::view(engine, schema) }));
    }
    let schema_to_run_in = match &node.target {
        Target::Source | Target::Database => Some(None),
        Target::Schema(schema) => Some(Some(schema.clone())),
        _ => None,
    };
    entries.extend(schema_to_run_in.map(|schema| (tr!("Run SQL File…"), Action::RunFile { source, schema })));
    entries.extend(node.target.table_to_edit(source).map(|action| (tr!("Modify Table…"), action)));
    if let Some(item) = node.target.item() {
        if change::rename(engine, &item, "name").is_some() {
            entries.push((tr!("Rename…"), Action::Rename { source, item: item.clone() }));
        }
        if let Item::Object(table) = &item
            && table.kind == ObjectKind::Table(TableKind::Table)
        {
            entries.push((tr!("Import CSV…"), Action::Import { source, table: table.clone() }));
            entries.push((tr!("Truncate…"), Action::Truncate { source, table: table.clone() }));
        }
        if change::drop(engine, &item, false).is_some() {
            entries.push((tr!("Drop…"), Action::Drop { source, item }));
        }
    }
    let menu = menu.when(!entries.is_empty(), PopupMenu::separator);
    entries.into_iter().fold(menu, |menu, (label, action)| {
        let emit = emit.clone();
        menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| emit(action.clone(), cx)))
    })
}
