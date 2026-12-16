//! The Database Explorer: data sources and everything inside them, as a tree.

use std::collections::{HashMap, HashSet};

use egui::{
    Align2, Color32, EventFilter, Id, Key, Rect, ScrollArea, Sense, TextEdit, Ui, WidgetInfo, accesskit::Role, pos2,
    vec2,
};
use rdg_db::{Catalog, Console, DataSource, Engine, Result, Schema, Table, TableKind};
use uuid::Uuid;

use crate::{
    action::Action,
    backend::Job,
    icons,
    theme::{self, Palette, ROW_HEIGHT, TOOLBAR_HEIGHT, palette},
    widgets::{hairline, icon_button, toolbar},
};

const INDENT: f32 = 16.0;

/// What is known about a data source besides its settings.
#[derive(Default)]
pub struct SourceState {
    pub catalog: Option<Catalog>,
    pub loading: Option<Job<Result<Catalog>>>,
    pub error: Option<String>,
    pub consoles: Vec<Console>,
}

#[derive(Default)]
pub struct Explorer {
    expanded: HashSet<Id>,
    selected: Option<Id>,
    filter: String,
    reveal: bool,
}

/// One visible line of the tree.
struct Node {
    id: Id,
    depth: usize,
    icon: &'static str,
    tint: Color32,
    label: String,
    detail: String,
    /// `None` for a leaf.
    open: Option<bool>,
    source: Uuid,
    target: Target,
}

#[derive(Clone, PartialEq, Eq)]
enum Target {
    Source,
    Console(Console),
    Table {
        schema: String,
        table: String,
    },
    /// A column, key or routine: only its name is useful.
    Name,
    Folder,
    Message,
}

/// Collects the visible nodes from top to bottom.
struct Tree<'a> {
    nodes: Vec<Node>,
    expanded: &'a HashSet<Id>,
    filter: String,
    colors: &'static Palette,
    source: Uuid,
}

impl Tree<'_> {
    fn push(
        &mut self,
        id: Id,
        depth: usize,
        icon: &'static str,
        tint: Color32,
        label: &str,
        target: Target,
    ) -> &mut Node {
        self.nodes.push(Node {
            id,
            depth,
            icon,
            tint,
            label: label.to_owned(),
            detail: String::new(),
            open: None,
            source: self.source,
            target,
        });
        self.nodes.last_mut().expect("just added")
    }

    /// A folder with the number of its children. Returns its id if it is open.
    fn folder(&mut self, parent: Id, depth: usize, name: &str, count: usize) -> Option<Id> {
        if count == 0 {
            return None;
        }
        let id = parent.with(name);
        // While filtering, folders open by themselves to show what matches.
        let open = !self.filter.is_empty() || self.expanded.contains(&id);
        let tint = self.colors.text_muted;
        let node = self.push(id, depth, icons::FOLDER, tint, name, Target::Folder);
        node.detail = count.to_string();
        node.open = Some(open);
        open.then_some(id)
    }

    fn matches(&self, name: &str) -> bool {
        self.filter.is_empty() || name.to_lowercase().contains(&self.filter)
    }

    fn source(&mut self, source: &DataSource, state: Option<&SourceState>) {
        self.source = source.id;
        let id = source_id(source.id);
        let open = self.expanded.contains(&id);
        let tint = source.color.map_or(self.colors.link, theme::source_color);
        let node = self.push(id, 0, icons::DATABASE, tint, &source.name, Target::Source);
        node.open = Some(open);
        node.detail = match state {
            Some(SourceState { loading: Some(_), .. }) => "loading…".into(),
            _ => source.engine.label().into(),
        };
        let Some(state) = state.filter(|_| open) else { return };

        if let Some(error) = &state.error {
            self.push(id.with("error"), 1, icons::WARNING_CIRCLE, self.colors.danger, error, Target::Message);
        }
        if self.filter.is_empty()
            && let Some(folder) = self.folder(id, 1, "consoles", state.consoles.len())
        {
            for console in &state.consoles {
                let target = Target::Console(console.clone());
                let tint = self.colors.text_muted;
                self.push(folder.with(&console.name), 2, icons::FILE_SQL, tint, &console.name, target);
            }
        }
        for schema in state.catalog.iter().flat_map(|c| &c.schemas) {
            self.schema(id, schema);
        }
    }

    fn schema(&mut self, source: Id, schema: &Schema) {
        let tables: Vec<&Table> = schema.tables.iter().filter(|t| self.matches(&t.name)).collect();
        let routines: Vec<_> = schema.routines.iter().filter(|r| self.matches(&r.name)).collect();
        if !self.filter.is_empty() && tables.is_empty() && routines.is_empty() {
            return;
        }
        let id = schema_id(source, &schema.name);
        let open = !self.filter.is_empty() || self.expanded.contains(&id);
        let tint = self.colors.warning;
        self.push(id, 1, icons::STACK, tint, &schema.name, Target::Folder).open = Some(open);
        if !open {
            return;
        }
        let (views, tables): (Vec<&Table>, Vec<&Table>) = tables.into_iter().partition(|t| t.kind.is_view());
        for (name, group) in [("tables", tables), ("views", views)] {
            if let Some(folder) = self.folder(id, 2, name, group.len()) {
                for table in group {
                    self.table(folder, schema, table);
                }
            }
        }
        if let Some(folder) = self.folder(id, 2, "routines", routines.len()) {
            for (index, routine) in routines.into_iter().enumerate() {
                // Routines can share a name and differ only in their arguments.
                let id = folder.with((&routine.name, index));
                let node = self.push(id, 3, icons::FUNCTION, self.colors.danger, &routine.name, Target::Name);
                node.detail = format!("({})", routine.arguments);
            }
        }
    }

    fn table(&mut self, folder: Id, schema: &Schema, table: &Table) {
        let colors = self.colors;
        let id = folder.with(&table.name);
        let open = self.expanded.contains(&id);
        let (icon, tint) = match table.kind {
            TableKind::Table => (icons::TABLE, colors.link),
            TableKind::ForeignTable => (icons::LINK, colors.link),
            TableKind::View | TableKind::MaterializedView => (icons::EYE, colors.property),
        };
        let target = Target::Table { schema: schema.name.clone(), table: table.name.clone() };
        let node = self.push(id, 3, icon, tint, &table.name, target);
        node.open = Some(open);
        node.detail = table.comment.clone().unwrap_or_default();
        if !open {
            return;
        }
        // The filter is for table names. Inside a table everything stays visible,
        // and its folders open and close as usual.
        let filter = std::mem::take(&mut self.filter);
        if let Some(folder) = self.folder(id, 4, "columns", table.columns.len()) {
            for column in &table.columns {
                let (icon, tint) =
                    if column.primary_key { (icons::KEY, colors.warning) } else { (icons::COLUMNS, colors.text_muted) };
                let node = self.push(folder.with(&column.name), 5, icon, tint, &column.name, Target::Name);
                node.detail = column.type_name.clone();
                if column.not_null {
                    node.detail += " not null";
                }
                if let Some(default) = &column.default {
                    node.detail += &format!(" = {default}");
                }
            }
        }
        if let Some(folder) = self.folder(id, 4, "foreign keys", table.foreign_keys.len()) {
            for key in &table.foreign_keys {
                let node = self.push(folder.with(&key.name), 5, icons::LINK, colors.link, &key.name, Target::Name);
                let (from, to) = (key.columns.join(", "), key.target_columns.join(", "));
                node.detail = format!("({from}) → {} ({to})", key.target_table);
            }
        }
        if let Some(folder) = self.folder(id, 4, "indexes", table.indexes.len()) {
            for index in &table.indexes {
                let tint = colors.text_muted;
                let node = self.push(folder.with(&index.name), 5, icons::LIST_BULLETS, tint, &index.name, Target::Name);
                let unique = if index.unique { " UNIQUE" } else { "" };
                node.detail = format!("({}){unique}", index.columns.join(", "));
            }
        }
        self.filter = filter;
    }
}

fn source_id(source: Uuid) -> Id {
    Id::unique(("source", source))
}

fn schema_id(source: Id, schema: &str) -> Id {
    source.with(("schema", schema))
}

impl Explorer {
    /// Opens a data source down to the tables of its default schema.
    pub fn reveal_tables(&mut self, source: Uuid, catalog: &Catalog) {
        let id = source_id(source);
        self.expanded.insert(id);
        let default = catalog.default_schema.as_deref().and_then(|name| catalog.schema(name));
        if let Some(schema) = default.or(catalog.schemas.first()) {
            let schema = schema_id(id, &schema.name);
            self.expanded.extend([schema, schema.with("tables"), schema.with("views")]);
        }
    }

    pub fn select_source(&mut self, source: Uuid) {
        self.selected = Some(source_id(source));
        self.expanded.insert(source_id(source));
    }

    /// Draws the panel. `current` is the data source that toolbar buttons act on.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        sources: &[DataSource],
        states: &HashMap<Uuid, SourceState>,
        actions: &mut Vec<Action>,
    ) {
        let colors = palette(ui);
        let mut tree = Tree {
            nodes: Vec::new(),
            expanded: &self.expanded,
            filter: self.filter.trim().to_lowercase(),
            colors,
            source: Uuid::nil(),
        };
        for source in sources {
            tree.source(source, states.get(&source.id));
        }
        let nodes = tree.nodes;

        let current = self.selected.and_then(|id| nodes.iter().find(|n| n.id == id)).map(|n| n.source);
        toolbar(ui, TOOLBAR_HEIGHT, |ui| {
            ui.label(egui::RichText::new("Database Explorer").font(theme::title()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut with_source = |ui: &mut Ui, icon, label, action: fn(Uuid) -> Action| {
                    if icon_button(ui, icon, label, current.is_some()).clicked() {
                        actions.extend(current.map(action));
                    }
                };
                with_source(ui, icons::TERMINAL_WINDOW, "New Query Console", Action::NewConsole);
                with_source(ui, icons::ARROWS_CLOCKWISE, "Refresh", Action::Refresh);
                let add = icon_button(ui, icons::PLUS, "New Data Source", true);
                egui::Popup::menu(&add).show(|ui| new_source_menu(ui, actions));
            });
        });
        let field = TextEdit::singleline(&mut self.filter).hint_text("Filter tables").desired_width(f32::INFINITY);
        egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| ui.add(field));
        hairline(ui);

        if sources.is_empty() {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.weak("No data sources yet");
                ui.add_space(6.0);
                ui.menu_button("New Data Source", |ui| new_source_menu(ui, actions));
            });
            return;
        }
        self.show_nodes(ui, &nodes, states, actions);
    }

    fn show_nodes(
        &mut self,
        ui: &mut Ui,
        nodes: &[Node],
        states: &HashMap<Uuid, SourceState>,
        actions: &mut Vec<Action>,
    ) {
        let id = Id::unique("explorer tree");
        let focus = ui.interact(ui.available_rect_before_wrap(), id, Sense::click());
        focus.widget_info(|| WidgetInfo::labeled(Role::Tree, true, "Database Explorer"));
        let focused = focus.has_focus();
        if focused {
            let filter = EventFilter { tab: false, horizontal_arrows: true, vertical_arrows: true, escape: true };
            ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
            self.keyboard(ui, nodes, states, actions);
        }

        ui.spacing_mut().item_spacing.y = 0.0;
        let reveal = std::mem::take(&mut self.reveal);
        let selected = self.selected.and_then(|id| nodes.iter().position(|n| n.id == id));
        ScrollArea::vertical().auto_shrink(false).show_viewport(ui, |ui, viewport| {
            ui.set_height(nodes.len() as f32 * ROW_HEIGHT);
            let origin = ui.min_rect().min;
            let row_rect = |index: usize| {
                let min = origin + vec2(0.0, index as f32 * ROW_HEIGHT);
                Rect::from_min_size(min, vec2(ui.max_rect().width(), ROW_HEIGHT))
            };
            if let Some(index) = selected.filter(|_| reveal) {
                ui.scroll_to_rect(row_rect(index), None);
            }
            let first = (viewport.top() / ROW_HEIGHT).max(0.0) as usize;
            let last = ((viewport.bottom() / ROW_HEIGHT).ceil() as usize).min(nodes.len());
            for (index, node) in nodes.iter().enumerate().take(last).skip(first) {
                let rect = row_rect(index);
                let response = ui.interact(rect, node.id, Sense::click());
                paint_node(ui, rect, node, (Some(index) == selected).then_some(focused), response.hovered());
                response
                    .widget_info(|| WidgetInfo::selected(Role::TreeItem, true, Some(index) == selected, &node.label));

                let on_arrow = response.interact_pointer_pos().is_some_and(|p| p.x < arrow_x(rect, node) + 10.0);
                if response.clicked() || response.secondary_clicked() {
                    self.selected = Some(node.id);
                    ui.memory_mut(|m| m.request_focus(id));
                }
                if response.clicked() && on_arrow && node.open.is_some() {
                    self.toggle(node, states, actions);
                } else if response.double_clicked() && !on_arrow {
                    self.activate(node, states, actions);
                }
                response.context_menu(|ui| context_menu(ui, node, actions));
            }
        });
    }

    fn toggle(&mut self, node: &Node, states: &HashMap<Uuid, SourceState>, actions: &mut Vec<Action>) {
        if self.expanded.remove(&node.id) {
            return;
        }
        self.expanded.insert(node.id);
        let untouched = states.get(&node.source).is_none_or(|s| s.catalog.is_none() && s.loading.is_none());
        if node.target == Target::Source && untouched {
            actions.push(Action::Refresh(node.source));
        }
    }

    /// Double click or Enter: opens what can be opened, and unfolds the rest.
    fn activate(&mut self, node: &Node, states: &HashMap<Uuid, SourceState>, actions: &mut Vec<Action>) {
        match &node.target {
            Target::Table { schema, table } => {
                actions.push(Action::OpenTable { source: node.source, schema: schema.clone(), table: table.clone() });
            }
            Target::Console(console) => actions.push(Action::OpenConsole(console.clone())),
            _ if node.open.is_some() => self.toggle(node, states, actions),
            _ => {}
        }
    }

    fn keyboard(&mut self, ui: &Ui, nodes: &[Node], states: &HashMap<Uuid, SourceState>, actions: &mut Vec<Action>) {
        let Some(index) = self.selected.and_then(|id| nodes.iter().position(|n| n.id == id)) else { return };
        let pressed = |key| ui.input(|i| i.key_pressed(key));
        let node = &nodes[index];
        let mut target = index;
        if pressed(Key::ArrowDown) {
            target = (index + 1).min(nodes.len() - 1);
        } else if pressed(Key::ArrowUp) {
            target = index.saturating_sub(1);
        } else if pressed(Key::ArrowRight) {
            match node.open {
                Some(false) => self.toggle(node, states, actions),
                Some(true) => target = (index + 1).min(nodes.len() - 1),
                None => {}
            }
        } else if pressed(Key::ArrowLeft) {
            if node.open == Some(true) {
                self.toggle(node, states, actions);
            } else if let Some(parent) = nodes[..index].iter().rposition(|n| n.depth < node.depth) {
                target = parent;
            }
        } else if pressed(Key::Enter) {
            self.activate(node, states, actions);
        }
        if target != index {
            self.selected = Some(nodes[target].id);
            self.reveal = true;
        }
    }
}

pub fn new_source_menu(ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.set_min_width(160.0);
    for engine in Engine::ALL {
        if ui.button(engine.label()).clicked() {
            actions.push(Action::NewSource(engine));
        }
    }
}

fn context_menu(ui: &mut Ui, node: &Node, actions: &mut Vec<Action>) {
    ui.set_min_width(180.0);
    let mut item = |ui: &mut Ui, label: &str, action: Action| {
        if ui.button(label).clicked() {
            actions.push(action);
        }
    };
    match &node.target {
        Target::Source => {
            item(ui, "New Query Console", Action::NewConsole(node.source));
            item(ui, "Refresh", Action::Refresh(node.source));
            ui.separator();
            item(ui, "Properties…", Action::EditSource(node.source));
            item(ui, "Duplicate", Action::DuplicateSource(node.source));
            item(ui, "Remove…", Action::RemoveSource(node.source));
        }
        Target::Console(console) => {
            item(ui, "Open", Action::OpenConsole(console.clone()));
            item(ui, "Delete…", Action::DeleteConsole(console.clone()));
        }
        Target::Table { schema, table } => {
            let (schema, table) = (schema.clone(), table.clone());
            item(ui, "Open Data", Action::OpenTable { source: node.source, schema, table: table.clone() });
            item(ui, "New Query Console", Action::NewConsole(node.source));
            ui.separator();
            item(ui, "Copy Name", Action::Copy(table));
        }
        Target::Name | Target::Message => item(ui, "Copy", Action::Copy(node.label.clone())),
        Target::Folder => item(ui, "Refresh", Action::Refresh(node.source)),
    }
}

fn arrow_x(rect: Rect, node: &Node) -> f32 {
    rect.left() + 16.0 + node.depth as f32 * INDENT
}

/// `selected` says whether the tree has the focus, if this node is selected.
fn paint_node(ui: &Ui, rect: Rect, node: &Node, selected: Option<bool>, hovered: bool) {
    let colors = palette(ui);
    let background = rect.shrink2(vec2(6.0, 0.0));
    if let Some(focused) = selected {
        let color = if focused { colors.selected } else { colors.selected_inactive };
        ui.painter().rect_filled(background, 5.0, color);
    } else if hovered {
        ui.painter().rect_filled(background, 5.0, colors.hover);
    }
    let (x, y) = (arrow_x(rect, node), rect.center().y);
    if let Some(open) = node.open {
        let arrow = if open { icons::CARET_DOWN } else { icons::CARET_RIGHT };
        ui.painter().text(pos2(x, y), Align2::CENTER_CENTER, arrow, theme::icon(11.0), colors.text_muted);
    }
    ui.painter().text(pos2(x + 10.0, y), Align2::LEFT_CENTER, node.icon, theme::icon(15.0), node.tint);

    let painter = ui.painter().with_clip_rect(background.shrink2(vec2(4.0, 0.0)).intersect(ui.clip_rect()));
    let color = if node.target == Target::Message { colors.danger } else { colors.text };
    let label = painter.text(pos2(x + 31.0, y), Align2::LEFT_CENTER, &node.label, theme::body(), color);
    let at = pos2(label.right() + 8.0, y);
    painter.text(at, Align2::LEFT_CENTER, &node.detail, theme::small(), colors.text_faint);
}
