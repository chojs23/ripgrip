//! The Database Explorer: data sources and everything inside them, as a tree.

mod find;
mod menu;
mod selection;
mod tree;

use std::{collections::HashSet, ops::Range, rc::Rc};

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable as _, MouseButton,
    MouseDownEvent, Role, ScrollStrategy, Subscription, UniformListScrollHandle, Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        Sizable as _, Size,
        button::Button,
        input::{Copy, Input, InputEvent, InputState, SelectAll},
        menu::{ContextMenuExt as _, ShowContextMenu},
        scroll::ScrollableElement as _,
        tooltip::Tooltip,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    uniform_list,
};
use rdg_db::{DataSource, DbObject, Engine, ObjectKind, Panel, Routine};
use uuid::Uuid;

use crate::{
    action::{Action, DdlPlace},
    app::NewConsole,
    keys::{Area, Command, bind},
    language::tr,
    panel::panel_bar,
    settings::{self, settings},
    theme::{TEXT, dp, palette},
    widgets::{MenuKey, TreeRow, icon_button, opens_menu, spoken, tree_row},
    workspace::{FirstLoaded, Workspace},
};

use find::Find;
use menu::{change_menu, context_menu, several_menu};
use selection::Selection;
use tree::{Folder, Node, NodeId, Target, Tree, ddl_of, names, opening, removal};

pub use menu::new_source_menu;
pub use tree::{column_look, foreign_key_detail, index_detail, object_icon, open_object};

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
    Open,
    OpenBeside,
    ShowDdl,
    CopyDdl,
    DdlToConsole,
    Modify,
    Rename,
    Drop,
}

pub fn bind_keys(cx: &mut App) {
    find::bind_keys(cx);
    bind("up", Key::Previous, Some(CONTEXT), cx);
    bind("down", Key::Next, Some(CONTEXT), cx);
    bind("home", Key::First, Some(CONTEXT), cx);
    bind("end", Key::Last, Some(CONTEXT), cx);
    bind("shift-up", Key::ExtendUp, Some(CONTEXT), cx);
    bind("shift-down", Key::ExtendDown, Some(CONTEXT), cx);
    bind("secondary-a", SelectAll, Some(CONTEXT), cx);
    bind("secondary-c", Copy, Some(CONTEXT), cx);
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
        command("explorer.copy-ddl", "Copy DDL", "secondary-alt-shift-g", Key::CopyDdl),
        command("explorer.ddl-to-console", "DDL to Console", "secondary-alt-shift-b", Key::DdlToConsole),
        command("explorer.modify", "Modify Table", "secondary-f6", Key::Modify),
        command("explorer.rename", "Rename", "shift-f6", Key::Rename),
        command("explorer.drop", "Drop", "secondary-backspace", Key::Drop),
    ]
}

pub struct Explorer {
    workspace: Entity<Workspace>,
    expanded: HashSet<NodeId>,
    selection: Selection,
    filter: Entity<InputState>,
    /// While the user types to go to a line.
    find: Option<Find>,
    /// The visible lines, as drawn last.
    nodes: Rc<Vec<Node>>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    menu_key: MenuKey,
    _subscriptions: [Subscription; 3],
}

/// Something that the explorer can go to.
#[derive(Clone)]
pub enum Spot {
    Source,
    Console(String),
    Schema(String),
    Object(DbObject),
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
            selection: Selection::default(),
            filter,
            find: None,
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
        self.selection.only(NodeId::source(source));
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

    /// The line that the keys go on from.
    fn selected_index(&self) -> Option<usize> {
        self.selection.last_index(&self.nodes)
    }

    /// The selected lines from top to bottom. A closed folder can hide some, which then do not
    /// count.
    fn chosen(&self) -> Vec<Node> {
        self.nodes.iter().filter(|node| self.selection.contains(node.id)).cloned().collect()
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
        self.selection.only(self.nodes[index].id);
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
            (Key::First, _) => self.select(0, cx),
            (Key::Last, _) => self.select(last, cx),
            (Key::ExtendUp, _) => self.extend_to(index.saturating_sub(1), cx),
            (Key::ExtendDown, _) => self.extend_to((index + 1).min(last), cx),
            (Key::Next, _) | (Key::Unfold, Some(true)) => self.select((index + 1).min(last), cx),
            (Key::Unfold, Some(false)) | (Key::Fold, Some(true)) => self.toggle(node, cx),
            (Key::Unfold, None) => {}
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
            (Key::CopyDdl | Key::DdlToConsole, _) => {
                let to = if *key == Key::CopyDdl { DdlPlace::Clipboard } else { DdlPlace::Console };
                ddl_of(&self.chosen(), to).into_iter().for_each(|action| cx.emit(action));
            }
            (Key::ShowDdl, _) => {
                if let Target::Object(object) = &node.target {
                    cx.emit(Action::ShowDdl { source: node.source, object: object.clone(), column: None });
                }
            }
            (Key::Modify, _) => node.target.table_to_edit(node.source).into_iter().for_each(|action| cx.emit(action)),
            (Key::Rename, _) => match node.target.item() {
                Some(item) => cx.emit(Action::Rename { source: node.source, item }),
                None if node.target == Target::Source => cx.emit(Action::EditSource(node.source)),
                None => {}
            },
            (Key::Drop, _) => removal(&self.chosen()).into_iter().for_each(|action| cx.emit(action)),
        }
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
        } else {
            self.select(index, cx);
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
                } else if event.click_count() == 2 {
                    explorer.activate(&nodes[index], cx);
                } else if settings(cx).preview_tabs
                    && !matches!(nodes[index].target, Target::Console(_))
                    && let Some(action) = opening(&nodes[index])
                {
                    cx.emit(Action::Preview(Box::new(action)));
                }
            }))
            .when(is_message, |row| row.tooltip(move |window, cx| Tooltip::new(full_text.clone()).build(window, cx)))
            .when(is_last, |row| row.child(self.menu_key.target()))
            .context_menu(move |menu, _, cx| {
                let emit = emit_from(explorer.clone());
                if let Some(explorer) = explorer.upgrade().map(|explorer| explorer.read(cx))
                    && let chosen = explorer.chosen()
                    && chosen.len() > 1
                    && chosen.iter().any(|node| node.id == menu_node.id)
                {
                    return several_menu(menu, &chosen, explorer.workspace.read(cx), emit);
                }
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
        let field = match self.find_field(cx) {
            Some(field) => field.into_any_element(),
            None => Input::new(&self.filter).aria_label(tr!("Filter tables")).with_size(Size::Small).into_any_element(),
        };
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
            .on_key_down(cx.listener(Self::on_letter))
            .on_action(cx.listener(|explorer, _: &ShowContextMenu, _, cx| {
                if let Some(index) = explorer.selected_index() {
                    explorer.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
                    explorer.menu_key.press();
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|explorer, _: &Copy, _, cx| {
                if let Some(names) = names(&explorer.chosen()) {
                    cx.emit(Action::Copy(names));
                }
            }))
            .on_action(cx.listener(|explorer, _: &SelectAll, _, cx| {
                explorer.selection.neighbours(&explorer.nodes);
                cx.notify();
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

/// Sends what a menu item does through the panel that shows the menu.
pub fn emit_from<T: EventEmitter<Action>>(
    panel: gpui_kit::WeakEntity<T>,
) -> impl Fn(Action, &mut App) + Clone + 'static {
    move |action, cx| {
        let _ = panel.update(cx, |_, cx| cx.emit(action));
    }
}
