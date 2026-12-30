//! The Database Explorer: data sources and everything inside them, as a tree.

mod dragged;
mod find;
mod menu;
mod selection;
mod shown;
mod tree;

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    ops::Range,
    rc::Rc,
};

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable as _, MouseButton,
    MouseDownEvent, Role, ScrollStrategy, SharedString, Subscription, UniformListScrollHandle, Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        ActiveTheme as _, Sizable as _, Size,
        button::Button,
        input::{Copy, InputState, Paste, SelectAll},
        menu::{ContextMenuExt as _, ShowContextMenu},
        popover::Popover,
        scroll::{ScrollableElement as _, ScrollbarAxis},
        tooltip::Tooltip,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    uniform_list,
};
use ripgrip_db::{
    DataSource, DbObject, ObjectKind, Panel,
    source_folders::{Moved, folders, parent},
};
use uuid::Uuid;

use crate::{
    action::{Action, DdlPlace},
    app::{NewConsole, Reload},
    data_search_tab::SearchScope,
    keys::{Area, Command, bind},
    language::tr,
    panel::panel_bar,
    settings::{self, settings},
    theme::{SMALL_TEXT, TEXT, dp, palette, pixels},
    widgets::{
        MenuKey, TreeRow, dragged_label, icon_button, opens_menu, show_start, spoken, tall_menu, tree_list, tree_row,
    },
    workspace::{FirstLoaded, Part, Workspace},
};

use dragged::full_names;
use find::Find;
use menu::{context_menu, look_menu, new_menu};
use selection::Selection;
use shown::ShownList;
use tree::{Folder, Node, NodeId, Target, Tree, ddl_of, names, opening, removal, search_scope, usages_of};

pub use dragged::DraggedNames;
pub use menu::new_source_menu;
pub use tree::{column_look, foreign_key_detail, foreign_key_icon, index_detail, object_icon, open_object};

const CONTEXT: &str = "Explorer";

#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = explorer, no_json)]
enum Key {
    Previous,
    Next,
    First,
    Last,
    ExtendUp,
    ExtendDown,
    Unfold,
    Fold,
    Filter,
    Open,
    OpenBeside,
    ShowDdl,
    FindUsages,
    CopyFullName,
    CopyDdl,
    DdlToConsole,
    Modify,
    Rename,
    MoveUp,
    MoveDown,
    Disconnect,
    Drop,
}

pub fn bind_keys(cx: &mut App) {
    find::bind_keys(cx);
    shown::bind_keys(cx);
    bind("up", Key::Previous, Some(CONTEXT), cx);
    bind("down", Key::Next, Some(CONTEXT), cx);
    bind("home", Key::First, Some(CONTEXT), cx);
    bind("end", Key::Last, Some(CONTEXT), cx);
    bind("shift-up", Key::ExtendUp, Some(CONTEXT), cx);
    bind("shift-down", Key::ExtendDown, Some(CONTEXT), cx);
    bind("secondary-a", SelectAll, Some(CONTEXT), cx);
    bind("secondary-c", Copy, Some(CONTEXT), cx);
    bind("secondary-v", Paste, Some(CONTEXT), cx);
    bind("right", Key::Unfold, Some(CONTEXT), cx);
    bind("left", Key::Fold, Some(CONTEXT), cx);
    bind("enter", Key::Open, Some(CONTEXT), cx);
    bind("shift-enter", Key::OpenBeside, Some(CONTEXT), cx);
    bind("f4", Key::Open, Some(CONTEXT), cx);
    bind("delete", Key::Drop, Some(CONTEXT), cx);
}

pub fn commands() -> Vec<Command> {
    let command = |id, label, key, action: Key| Command::new(Area::Explorer, id, label, key, action);
    let disconnect = if cfg!(target_os = "macos") { "cmd-f2" } else { "ctrl-f2" };
    vec![
        command("explorer.filter", "Filter", "secondary-f", Key::Filter),
        command("explorer.ddl", "Show DDL", "secondary-b", Key::ShowDdl),
        command("explorer.usages", "Find Usages", "secondary-shift-f7", Key::FindUsages),
        command("explorer.copy-full-name", "Copy Full Name", "secondary-alt-shift-c", Key::CopyFullName),
        command("explorer.copy-ddl", "Copy DDL", "secondary-alt-shift-g", Key::CopyDdl),
        command("explorer.ddl-to-console", "DDL to Console", "secondary-alt-shift-b", Key::DdlToConsole),
        command("explorer.modify", "Modify", "secondary-f6", Key::Modify),
        command("explorer.rename", "Rename", "shift-f6", Key::Rename),
        command("explorer.move-up", "Move Up", "alt-shift-up", Key::MoveUp),
        command("explorer.move-down", "Move Down", "alt-shift-down", Key::MoveDown),
        command("explorer.disconnect", "Disconnect", disconnect, Key::Disconnect),
        command("explorer.drop", "Drop", "secondary-backspace", Key::Drop),
    ]
}

pub struct Explorer {
    workspace: Entity<Workspace>,
    expanded: HashSet<NodeId>,
    /// What the user has folded or unfolded while the filter decides about that.
    flipped: HashSet<NodeId>,
    /// The folders of data sources that were there before. New ones open by themselves.
    source_folders: HashSet<String>,
    selection: Selection,
    filter: Entity<InputState>,
    /// While the user types to go to a line.
    find: Option<Find>,
    /// While the user chooses which schemas are here.
    shown: Option<Entity<ShownList>>,
    /// The visible lines, as drawn last.
    nodes: Rc<Vec<Node>>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    menu_key: MenuKey,
    _subscriptions: [Subscription; 4],
}

/// Something that the explorer can go to.
#[derive(Clone)]
pub enum Spot {
    Source,
    Console(String),
    Schema(String),
    Object(DbObject),
    VirtualView { schema: String, name: String },
}

impl EventEmitter<Action> for Explorer {}

impl Explorer {
    pub fn new(workspace: &Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx));
        settings::hint(&filter, || tr!("Filter"), window, cx);
        let subscriptions = [
            cx.observe(workspace, |_, _, cx| cx.notify()),
            settings::observe(cx, |_, cx| cx.notify()),
            cx.subscribe(workspace, |explorer, _, FirstLoaded(source), cx| {
                explorer.reveal_tables(*source, cx);
                cx.notify();
            }),
            cx.subscribe(&filter, Self::on_filter),
        ];
        Self {
            workspace: workspace.clone(),
            expanded: HashSet::new(),
            flipped: HashSet::new(),
            source_folders: HashSet::new(),
            selection: Selection::default(),
            filter,
            find: None,
            shown: None,
            nodes: Rc::default(),
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            menu_key: MenuKey::default(),
            _subscriptions: subscriptions,
        }
    }

    /// Opens a data source down to the tables of its default schema.
    fn reveal_tables(&mut self, source: Uuid, cx: &App) {
        let workspace = self.workspace.read(cx);
        self.expanded.extend([NodeId::source(source), NodeId::database(source)]);
        let default = workspace.catalog(source).and_then(|catalog| catalog.default_schema.as_ref());
        let mut schemas = workspace.shown_schemas(source);
        let default = schemas.find(|schema| Some(&schema.name) == default);
        if let Some(schema) = default.or_else(|| workspace.shown_schemas(source).next()) {
            let schema = NodeId::schema(source, &schema.name);
            self.expanded.extend([schema, schema.with(Folder::Tables), schema.with(Folder::Views)]);
        }
        // The user has opened it by its name. Now that its tables are known, the filter can open it by itself.
        let id = NodeId::source(source);
        if self.flipped.remove(&id) {
            self.rebuild(cx);
            if self.nodes.iter().any(|node| node.id == id && node.open == Some(false)) {
                self.flipped.insert(id);
            }
        }
    }

    pub fn select_source(&mut self, source: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        self.select_sources(&[source], window, cx);
        self.expanded.insert(NodeId::source(source));
    }

    pub fn select_sources(&mut self, sources: &[Uuid], window: &mut Window, cx: &mut Context<Self>) {
        self.clear_filter(window, cx);
        self.selection.set(sources.iter().map(|source| NodeId::source(*source)));
        for source in sources {
            self.open_folders_of(*source, cx);
        }
        self.rebuild(cx);
        if let Some(index) = self.selected_index() {
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        }
        self.show_start(cx);
        cx.notify();
    }

    fn open_folders_of(&mut self, source: Uuid, cx: &App) {
        let Some(source) = self.workspace.read(cx).source(source) else { return };
        let mut folder = &*source.folder;
        while !folder.is_empty() {
            self.expanded.insert(NodeId::source_folder(folder));
            folder = parent(folder);
        }
    }

    pub fn select_folder(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_filter(window, cx);
        self.expanded.insert(NodeId::source_folder(parent(path)));
        self.selection.only(NodeId::source_folder(path));
        self.rebuild(cx);
        if let Some(index) = self.selected_index() {
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    /// Opens the list where the user ticks which databases or schemas are in the tree.
    pub fn choose_shown(&mut self, source: Uuid, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        let list = cx.new(|cx| ShownList::new(self.workspace.clone(), source, part, window, cx));
        cx.subscribe(&list, |_, _, action: &Action, cx| cx.emit(action.clone())).detach();
        cx.subscribe(&list, |explorer, _, _: &DismissEvent, cx| {
            explorer.shown = None;
            cx.notify();
        })
        .detach();
        self.shown = Some(list);
        cx.notify();
    }

    /// Where the user is among the folders of data sources. New ones go there.
    pub fn current_folder(&self, cx: &App) -> String {
        match self.selected_index().map(|index| &self.nodes[index]) {
            Some(Node { target: Target::SourceFolder(path), .. }) => path.clone(),
            Some(node) => self.workspace.read(cx).source(node.source).map(|s| s.folder.clone()).unwrap_or_default(),
            None => String::new(),
        }
    }

    /// Opens the tree down to something, and selects it. If it is not there, such as a table of
    /// a hidden schema, this selects the closest thing above it.
    pub fn reveal(&mut self, source: &DataSource, spot: &Spot, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_filter(window, cx);
        self.workspace.update(cx, |workspace, cx| workspace.ensure_loaded(source.id, cx));
        self.open_folders_of(source.id, cx);
        let root = NodeId::source(source.root());
        // The database of the data source itself has another place than others on the server.
        let database = if source.parent.is_some() { NodeId::source(source.id) } else { NodeId::database(source.id) };
        let schema = |name: &str| NodeId::schema(source.id, name);
        let path = match spot {
            Spot::Source => vec![root],
            Spot::Console(name) => {
                let folder = root.with(Folder::Consoles);
                vec![root, folder, folder.with(name)]
            }
            Spot::Schema(name) => vec![root, database, schema(name)],
            Spot::VirtualView { schema: name, name: view } => {
                let folder = schema(name).with(Folder::Views);
                vec![root, database, schema(name), folder, folder.virtual_object(view)]
            }
            Spot::Object(DbObject { schema: name, name: object, kind }) => {
                let schema = schema(name);
                let mut path = Vec::new();
                let (folder, node) = match kind {
                    ObjectKind::Table(kind) => {
                        let folder = schema.with(if kind.is_view() { Folder::Views } else { Folder::Tables });
                        (folder, folder.with(object))
                    }
                    ObjectKind::Routine { kind, arguments } => {
                        let folder = schema.with(Folder::Routines);
                        (folder, folder.routine(*kind, object, arguments))
                    }
                    ObjectKind::Other { kind, table } => {
                        let known = self.workspace.read(cx).table(source.id, name, table);
                        let is_view = known.is_some_and(|table| table.kind.is_view());
                        let tables = schema.with(if is_view { Folder::Views } else { Folder::Tables });
                        let owner = tables.with(table);
                        path.extend(kind.belongs_to_table().then_some([tables, owner]).into_iter().flatten());
                        let folder = path.last().unwrap_or(&schema).with(Folder::Others(*kind));
                        (folder, folder.with(object))
                    }
                };
                path.splice(0..0, [root, database, schema]);
                path.extend([folder, node]);
                path
            }
        };
        let is_known = self.workspace.read(cx).catalog(source.id).is_some();
        let (target, above) = path.split_last().expect("starts with the data source");
        self.expanded.extend(above);
        self.selection.only(*target);
        self.rebuild(cx);
        let mut visible = path.iter().rev().filter_map(|id| self.nodes.iter().position(|node| node.id == *id));
        if let Some(index) = visible.next() {
            // Without its structure, the rest can still come.
            if is_known {
                self.selection.only(self.nodes[index].id);
            }
            self.scroll.scroll_to_item(index, ScrollStrategy::Center);
        }
        self.show_start(cx);
        cx.notify();
    }

    /// Scrolls sideways to the selected line, if that is necessary.
    fn show_start(&self, cx: &App) {
        if let Some(index) = self.selected_index() {
            show_start(&self.scroll, self.nodes[index].depth, cx);
        }
    }

    /// The data source of the selected node, or else the only one that there is. Toolbar
    /// buttons act on it.
    pub fn current_source(&self) -> Option<Uuid> {
        if let Some(index) = self.selected_index() {
            return Some(self.nodes[index].source).filter(|source| !source.is_nil());
        }
        let mut sources = self.nodes.iter().map(|node| node.source).filter(|source| !source.is_nil());
        let first = sources.next()?;
        sources.all(|source| source == first).then_some(first)
    }

    /// The line that the keys go on from.
    fn selected_index(&self) -> Option<usize> {
        self.selection.last_index(&self.nodes)
    }

    /// The selected lines from top to bottom. A closed folder can hide some, which then do not
    /// count.
    fn chosen(&self) -> Vec<Node> {
        self.nodes.iter().filter(|node| self.selection.contains(node.id)).cloned().collect()
    }

    pub fn search_scope(&self) -> Option<(Uuid, SearchScope)> {
        search_scope(&self.chosen())
    }

    fn rebuild(&mut self, cx: &App) {
        let workspace = self.workspace.read(cx);
        let lines = workspace.lines();
        for folder in folders(&lines) {
            if !self.source_folders.contains(&folder) {
                self.expanded.insert(NodeId::source_folder(&folder));
                self.source_folders.insert(folder);
            }
        }
        let filter = self.filter_text(cx);
        let mut tree = Tree {
            lines: &lines,
            nodes: Vec::new(),
            expanded: &self.expanded,
            flipped: (!filter.is_empty()).then_some(&self.flipped),
            filter,
            look: settings(cx).explorer,
            colors: palette(cx),
            is_dark: cx.theme().is_dark(),
            source: Uuid::nil(),
            schema: None,
            kinds: &[],
            base: 0,
        };
        tree.sources("", workspace);
        self.nodes = Rc::new(tree.nodes);
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        let node = &self.nodes[index];
        self.selection.only(node.id);
        if let Target::Object(DbObject { schema, name, kind: ObjectKind::Table(_) }) = &node.target {
            // Its menu writes statements with the columns.
            let _ = self.workspace.read(cx).table(node.source, schema, name);
        }
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        cx.notify();
    }

    /// Selects everything up to this line.
    fn extend_to(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selection.extend_to(index, &self.nodes);
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn toggle(&mut self, node: &Node, cx: &mut Context<Self>) {
        let folds = if self.filter_text(cx).is_empty() { &mut self.expanded } else { &mut self.flipped };
        if !folds.remove(&node.id) {
            folds.insert(node.id);
        }
        if node.open == Some(false) && matches!(node.target, Target::Source | Target::Database) {
            self.workspace.update(cx, |workspace, cx| workspace.ensure_loaded(node.source, cx));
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
        // Without a data source or a folder, there is no tree to go to.
        match self.workspace.read(cx).lines().is_empty() {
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

    fn on_key(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        if *key == Key::Filter {
            return self.enter_filter(window, cx);
        }
        // The filter can hide the selected node.
        let Some(index) = self.selected_index() else { return self.select_any(cx) };
        let nodes = self.nodes.clone();
        let (node, last) = (&nodes[index], nodes.len() - 1);
        match (key, node.open) {
            (Key::Previous, _) => self.select(index.saturating_sub(1), cx),
            (Key::First, _) => self.select(0, cx),
            (Key::Last, _) => self.select(last, cx),
            (Key::ExtendUp, _) => self.extend_to(index.saturating_sub(1), cx),
            (Key::ExtendDown, _) => self.extend_to((index + 1).min(last), cx),
            (Key::Next, _) | (Key::Unfold, Some(true)) => self.select((index + 1).min(last), cx),
            (Key::Unfold, Some(false)) | (Key::Fold, Some(true)) => self.toggle(node, cx),
            (Key::Unfold, None) | (Key::Filter, _) => {}
            (Key::Fold, _) => {
                if let Some(parent) = nodes[..index].iter().rposition(|n| n.depth < node.depth) {
                    self.select(parent, cx);
                }
            }
            (Key::Open, _) => match &self.chosen()[..] {
                [_] => self.activate(node, cx),
                several => several.iter().filter_map(opening).for_each(|action| cx.emit(action)),
            },
            (Key::OpenBeside, _) => {
                if let Some(action) = opening(node) {
                    cx.emit(Action::OpenBeside(Box::new(action)));
                }
            }
            (Key::CopyFullName, _) => {
                let names = full_names(&self.chosen(), self.workspace.read(cx));
                names.into_iter().for_each(|names| cx.emit(Action::Copy(names)));
            }
            (Key::CopyDdl | Key::DdlToConsole, _) => {
                let to = if *key == Key::CopyDdl { DdlPlace::Clipboard } else { DdlPlace::Console };
                ddl_of(&self.chosen(), to).into_iter().for_each(|action| cx.emit(action));
            }
            (Key::ShowDdl, _) => {
                if let Target::Object(object) = &node.target {
                    cx.emit(Action::ShowDdl { source: node.source, object: object.clone(), column: None });
                }
            }
            (Key::FindUsages, _) => {
                let engine = self.workspace.read(cx).source(node.source).map(|source| source.engine);
                engine.and_then(|engine| usages_of(node, engine)).into_iter().for_each(|action| cx.emit(action));
            }
            (Key::Modify, _) => {
                let engine = self.workspace.read(cx).source(node.source).map(|source| source.engine);
                let action = engine.and_then(|engine| node.target.to_modify(node.source, engine));
                action.into_iter().for_each(|action| cx.emit(action));
            }
            (Key::Rename, _) => match (&node.target, node.target.item()) {
                (_, Some(item)) => cx.emit(Action::Rename { source: node.source, item }),
                (Target::Source, _) => cx.emit(Action::EditSource(node.source)),
                (Target::SourceFolder(path), _) => cx.emit(Action::RenameSourceFolder(path.clone())),
                (Target::Console(console), _) => cx.emit(Action::RenameConsole(console.clone())),
                _ => {}
            },
            (Key::MoveUp | Key::MoveDown, _) => {
                if let Some(moved) = moved(node) {
                    cx.emit(Action::ShiftSources { moved, up: *key == Key::MoveUp });
                }
            }
            (Key::Disconnect, _) => {
                let disconnect = menu::disconnection(&self.chosen(), self.workspace.read(cx));
                disconnect.into_iter().for_each(|action| cx.emit(action));
            }
            (Key::Drop, _) => removal(&self.chosen()).into_iter().for_each(|action| cx.emit(action)),
        }
        self.show_start(cx);
    }

    fn press(&mut self, index: usize, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        let id = self.nodes[index].id;
        if event.button == MouseButton::Right {
            // The menu is for everything that is selected.
            if !self.selection.contains(id) {
                self.select(index, cx);
            }
        } else if event.modifiers.shift {
            self.extend_to(index, cx);
        } else if event.modifiers.secondary(cx) {
            self.selection.toggle(id);
            cx.notify();
        } else if !self.selection.contains(id) {
            self.select(index, cx);
        }
        // One of several stays selected until the click is over, as it can also start to drag them.
    }

    /// Everything that comes along when the user drags one of the lines.
    fn taken(&self, dragged: &DraggedLine) -> Moved {
        let ids = |nodes: Vec<Node>| -> Option<Vec<Uuid>> {
            nodes.iter().map(|node| (node.target == Target::Source).then_some(node.source)).collect()
        };
        match &dragged.moved {
            Moved::Sources(one) if one.iter().all(|id| self.selection.contains(NodeId::source(*id))) => {
                Moved::Sources(ids(self.chosen()).unwrap_or_else(|| one.clone()))
            }
            moved => moved.clone(),
        }
    }

    /// Takes the dragged lines in front of a data source, or into a folder.
    fn drop_on(&mut self, dragged: &DraggedLine, node: Option<&Node>, cx: &mut Context<Self>) {
        let (folder, before) = match node.map(|node| (&node.target, node.source)) {
            Some((Target::SourceFolder(path), _)) => (path.clone(), None),
            Some((Target::Source, id)) => match self.workspace.read(cx).source(id) {
                Some(source) => (source.folder.clone(), Some(source.id)),
                None => return,
            },
            Some(_) => return,
            None => (String::new(), None),
        };
        cx.emit(Action::MoveSources { moved: self.taken(dragged), folder, before });
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    /// Loads what is selected again. Returns whether there is anything.
    fn refresh(&self, cx: &mut Context<Self>) -> bool {
        let mut whole = BTreeSet::new();
        let (mut schemas, mut tables) = (BTreeSet::new(), BTreeMap::<Uuid, BTreeSet<_>>::new());
        for node in self.chosen().iter().filter(|node| !node.source.is_nil()) {
            match node.refresh() {
                Action::RefreshTables { source, tables: more } => tables.entry(source).or_default().extend(more),
                Action::RefreshSchema { source, schema } => _ = schemas.insert((source, schema)),
                _ => _ = whole.insert(node.source),
            }
        }
        // The whole data source also has its schemas, and those have their tables.
        schemas.retain(|(source, _)| !whole.contains(source));
        tables.retain(|source, _| !whole.contains(source));
        for (source, tables) in &mut tables {
            tables.retain(|(schema, _)| !schemas.contains(&(*source, schema.clone())));
        }
        let is_any = !whole.is_empty() || !schemas.is_empty() || !tables.is_empty();
        whole.into_iter().for_each(|source| cx.emit(Action::Refresh(source)));
        schemas.into_iter().for_each(|(source, schema)| cx.emit(Action::RefreshSchema { source, schema }));
        tables.into_iter().for_each(|(source, tables)| cx.emit(Action::RefreshTables { source, tables }));
        is_any
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = self.current_source();
        let with_source = |icon, label, action: fn(Uuid) -> Action| {
            icon_button(icon, label, current.is_some(), cx).on_click(cx.listener(move |_, _, _, cx| {
                if let Some(source) = current {
                    cx.emit(action(source));
                }
            }))
        };
        let refresh = icon_button(IconName::RefreshCw, tr!("Refresh"), current.is_some(), cx).on_click(cx.listener(
            move |explorer, _, _, cx| {
                if let (false, Some(source)) = (explorer.refresh(cx), current) {
                    cx.emit(Action::Refresh(source));
                }
            },
        ));
        let console = with_source(IconName::SquareTerminal, tr!("New Query Console"), Action::NewConsole);
        let explorer = cx.weak_entity();
        let add = icon_button(IconName::Plus, tr!("New Data Source or Folder"), true, cx);
        let add = opens_menu(add, move |menu, _, cx| new_menu(menu, emit_from(explorer.clone()), cx));
        let (explorer, workspace) = (cx.weak_entity(), self.workspace.clone());
        let look = icon_button(IconName::Eye, tr!("View Options"), true, cx);
        let look = opens_menu(look, move |menu, _, cx| {
            look_menu(menu, workspace.clone(), emit_from(explorer.clone()), settings(cx))
        });
        let buttons =
            [add.into_any_element(), refresh.into_any_element(), console.into_any_element(), look.into_any_element()];
        panel_bar(Panel::Explorer, buttons, cx).border_b_0()
    }

    fn rows(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        // The keys of these fields move the selection.
        let focused = self.contains_focus(window, cx) || self.find.is_some();
        let wanted = self.wanted(cx);
        let row = |index| {
            let found = wanted.as_ref().and_then(|wanted| wanted.found_in(&self.nodes[index]));
            let found = found.map(|found| found.places).unwrap_or_default();
            div().w_full().px(dp(6.)).child(self.row(index, found, focused, cx)).into_any_element()
        };
        range.map(row).collect()
    }

    /// Says how much of a data source or database is in the tree. A click lets the user choose.
    fn shown_button(&self, node: &Node, cx: &mut Context<Self>) -> Option<Popover> {
        let (source, shown) = (node.source, node.shown?);
        let list = self.shown.clone().filter(|list| {
            let list = list.read(cx);
            (list.source, list.part) == (source, shown.part)
        });
        let hint = match shown.part {
            Part::Databases => tr!("Choose Databases"),
            Part::Schemas => tr!("Choose Schemas"),
        };
        // The size of a button also decides about its text, which should be smaller than the name.
        let text = shown.text();
        let label = div().text_size(SMALL_TEXT).text_color(palette(cx).text_muted).child(text.clone());
        let button = Button::new("shown").outline().accessibility_label(text).tooltip(hint).tab_stop(false);
        let button = button.with_size(Size::Size(pixels(dp(18.), cx))).px(dp(5.)).child(label);
        let popover = Popover::new(("shown", node.id.0))
            .trigger(button)
            .open(list.is_some())
            .on_open_change(cx.listener(move |explorer, open: &bool, window, cx| match open {
                true => {
                    explorer.choose_shown(source, shown.part, window, cx);
                    // The click has already moved the focus, and did not know the list yet.
                    if let Some(list) = &explorer.shown {
                        list.focus_handle(cx).focus(window, cx);
                    }
                }
                false => {
                    explorer.shown = None;
                    cx.notify();
                }
            }))
            .p(dp(8.));
        Some(match list {
            Some(list) => popover.track_focus(&list.focus_handle(cx)).content(move |_, _, _| list.clone()),
            None => popover,
        })
    }

    fn row(
        &self,
        index: usize,
        found: Vec<Range<usize>>,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let node = &self.nodes[index];
        let selected = self.selection.contains(node.id);
        let is_last = self.selected_index() == Some(index);
        let is_message = node.target == Target::Message;
        let press = cx.listener(move |explorer, event: &MouseDownEvent, window, cx| {
            window.prevent_default();
            explorer.press(index, event, window, cx);
        });
        let right_press = cx.listener(move |explorer, event: &MouseDownEvent, window, cx| {
            explorer.press(index, event, window, cx);
        });
        let (explorer, workspace, menu_node) = (cx.weak_entity(), self.workspace.clone(), node.clone());
        let focus = self.focus.clone();
        let (nodes, all) = (self.nodes.clone(), self.nodes.clone());
        let hint = match (node.kind, &*node.comment) {
            _ if is_message => Some(node.label.clone()),
            (Some(kind), "") => Some(kind.into()),
            (Some(kind), comment) => Some(format!("{kind}\n{comment}").into()),
            (None, _) => None,
        };
        let kind = node.kind;
        let row = TreeRow {
            index,
            depth: node.depth,
            open: node.open,
            icon: node.icon.clone(),
            tint: node.tint,
            mark: node.mark,
            is_connected: node.is_connected,
            label: node.label.clone(),
            found,
            badge: self.shown_button(node, cx).map(IntoElement::into_any_element),
            detail: node.detail.clone().into(),
            is_message,
            selected,
            focused,
        };
        let dragged = moved(node).map(|moved| DraggedLine { moved, label: node.label.clone() });
        let (edge, is_folder) = (palette(cx).accent, matches!(node.target, Target::SourceFolder(_)));
        let (names, target) = (DraggedNames::new(node, cx), node.clone());
        let toggle = {
            let nodes = nodes.clone();
            cx.listener(move |explorer, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                explorer.toggle(&nodes[index], cx);
            })
        };
        tree_row(row, Box::new(toggle), cx)
            .on_mouse_down(MouseButton::Left, press)
            .on_mouse_down(MouseButton::Right, right_press)
            .on_click(cx.listener(move |explorer, event: &ClickEvent, _, cx| {
                if event.modifiers().modified() {
                    // This has only changed what is selected.
                    return;
                }
                explorer.select(index, cx);
                if event.click_count() == 2 {
                    explorer.activate(&nodes[index], cx);
                } else if settings(cx).preview_tabs
                    && !matches!(nodes[index].target, Target::Console(_))
                    && let Some(action) = opening(&nodes[index])
                {
                    cx.emit(Action::Preview(Box::new(action)));
                }
            }))
            .when_some(dragged, |row, dragged| {
                row.on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone())).drag_over::<DraggedLine>(
                    move |style, _, _, _| match is_folder {
                        true => style.bg(edge.opacity(0.2)),
                        false => style.border_t_2().border_color(edge),
                    },
                )
            })
            .on_drop(cx.listener(move |explorer, dragged: &DraggedLine, _, cx| {
                explorer.drop_on(dragged, Some(&all[index]), cx);
            }))
            .when_some(names, |row, names| row.on_drag(names, |names, _, _, cx| cx.new(|_| names.clone())))
            .drag_over::<DraggedNames>(move |style, dragged, _, cx| match dragged.place(&target, cx) {
                Some(_) => style.bg(edge.opacity(0.2)),
                None => style,
            })
            .on_drop({
                let (explorer, target) = (cx.weak_entity(), node.clone());
                move |dragged: &DraggedNames, _, cx| {
                    let Some((tables, to)) = dragged.tables(cx).zip(dragged.place(&target, cx)) else { return };
                    let copy = Action::CopyTables { source: dragged.source(), tables, to: Some(to) };
                    let _ = explorer.update(cx, |_, cx| cx.emit(copy));
                }
            })
            .when_some(kind, |row, kind| row.aria_description(kind))
            .when_some(hint, |row, hint| row.tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx)))
            .when(is_last, |row| row.child(self.menu_key.target()))
            // The keys in the menu are those of the tree, wherever the focus was before.
            .context_menu(move |menu, window, cx| {
                let emit = emit_from(explorer.clone());
                // The one that was clicked may not be among them yet.
                let chosen = explorer.upgrade().map(|explorer| explorer.read(cx).chosen()).unwrap_or_default();
                let nodes = match chosen.iter().any(|node| node.id == menu_node.id) {
                    true => &chosen[..],
                    false => std::slice::from_ref(&menu_node),
                };
                let menu = tall_menu(menu.action_context(focus.clone()), window);
                context_menu(menu, nodes, &workspace, emit, window, cx)
            })
    }
}

impl Render for Explorer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.rebuild(cx);
        let colors = palette(cx);
        let field = self.search_field(cx);
        let panel = v_flex()
            .size_full()
            .text_size(TEXT)
            .child(self.header(cx))
            .child(div().px(dp(10.)).pb(dp(8.)).border_b_1().border_color(colors.border).child(field));
        if self.workspace.read(cx).lines().is_empty() {
            let explorer = cx.weak_entity();
            let add = Button::new("first-source").label(tr!("New Data Source"));
            let add = opens_menu(add, move |menu, _, cx| new_source_menu(menu, emit_from(explorer.clone()), cx));
            let hint = spoken(tr!("No data sources yet")).text_color(colors.text_faint);
            return panel.child(v_flex().items_center().pt(dp(28.)).gap(dp(10.)).child(hint).child(add));
        }
        let list = uniform_list("tree", self.nodes.len(), cx.processor(Self::rows));
        let lines = self.nodes.iter().map(|node| (node.depth, &node.label, node.more()));
        let list = tree_list(list, lines, &self.scroll, window, cx);
        let tree = div()
            .id("explorer")
            .role(Role::Tree)
            .aria_label(tr!("Database Explorer"))
            .test_support()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::on_key))
            .on_key_down(cx.listener(Self::on_letter))
            .on_action(cx.listener(|explorer, _: &ShowContextMenu, _, cx| {
                if let Some(index) = explorer.selected_index() {
                    explorer.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
                    explorer.menu_key.press();
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|explorer, _: &Copy, _, cx| {
                let chosen = explorer.chosen();
                let sources = chosen.iter().map(|node| (node.target == Target::Source).then_some(node.source));
                match sources.collect::<Option<Vec<_>>>().filter(|sources| !sources.is_empty()) {
                    Some(sources) => cx.emit(Action::CopySources(sources)),
                    None => names(&chosen).into_iter().for_each(|names| cx.emit(Action::Copy(names))),
                }
            }))
            .on_action(cx.listener(|_, _: &Paste, _, cx| cx.emit(Action::PasteSources)))
            .on_drop(cx.listener(|explorer, dragged: &DraggedLine, _, cx| explorer.drop_on(dragged, None, cx)))
            .on_action(cx.listener(|explorer, _: &SelectAll, _, cx| {
                explorer.selection.neighbours(&explorer.nodes);
                cx.notify();
            }))
            .on_action(cx.listener(|explorer, _: &NewConsole, _, cx| match explorer.current_source() {
                Some(source) => cx.emit(Action::NewConsole(source)),
                None => cx.propagate(),
            }))
            .on_action(cx.listener(|explorer, _: &Reload, _, cx| {
                if !explorer.refresh(cx) {
                    // The window reloads the tab in front.
                    cx.propagate();
                }
            }))
            .flex_1()
            .min_h_0()
            .pt(dp(4.))
            .child(list)
            .scrollbar(&self.scroll, ScrollbarAxis::Both);
        panel.child(tree)
    }
}

/// What moves with this line, if the user can arrange it.
fn moved(node: &Node) -> Option<Moved> {
    match &node.target {
        Target::Source => Some(Moved::Sources(vec![node.source])),
        Target::SourceFolder(path) => Some(Moved::Folder(path.clone())),
        _ => None,
    }
}

/// A data source or a folder of them on its way to another place, which follows the pointer.
#[derive(Clone)]
struct DraggedLine {
    moved: Moved,
    label: SharedString,
}

impl Render for DraggedLine {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        dragged_label(self.label.clone(), cx)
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
