//! The main window: title bar, tool window stripe, islands and status bar.

use std::{collections::HashMap, sync::Arc};

use eframe::CreationContext;
use egui::{
    Align, Align2, Color32, Frame, Key, KeyboardShortcut, Layout, Margin, Modifiers, Panel, Rect, RichText, Sense,
    Stroke, Theme, Ui, UiBuilder, ViewportCommand, pos2, vec2,
};
use rdg_db::{Catalog, Console, DataSource, ErrorKind, SecretStore, Store, Table};
use uuid::Uuid;

use crate::{
    action::{Action, Status},
    backend::Backend,
    console::ConsoleTab,
    explorer::{Explorer, SourceState, new_source_menu},
    icons,
    source_dialog::{DialogResult, PasswordPrompt, SourceDialog},
    table_tab::TableTab,
    theme::{self, ISLAND_GAP, TITLE_BAR_HEIGHT, palette},
    widgets::{
        dialog, dialog_buttons, hairline, icon_button, island, primary_button, secondary_button, tab, toggle_button,
        toolbar,
    },
};

const STATUS_BAR_HEIGHT: f32 = 28.0;
const STRIPE_WIDTH: f32 = 40.0;
const TAB_BAR_HEIGHT: f32 = 38.0;

const NEW_CONSOLE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::L);
const CLOSE_TAB: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::W);
const TOGGLE_EXPLORER: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Num1);
const QUIT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Q);

pub struct App {
    store: Store,
    backend: Backend,
    sources: Vec<DataSource>,
    states: HashMap<Uuid, SourceState>,
    explorer: Explorer,
    explorer_visible: bool,
    tabs: Vec<Tab>,
    active: usize,
    status: Status,
    source_dialog: Option<SourceDialog>,
    password_prompt: Option<PasswordPrompt>,
    confirm: Option<Confirm>,
    /// The user agreed to lose what is not saved.
    quitting: bool,
}

enum Tab {
    Console(Box<ConsoleTab>),
    Table(Box<TableTab>),
}

/// A question to answer before something is lost.
struct Confirm {
    title: &'static str,
    message: String,
    button: &'static str,
    then: Confirmed,
}

enum Confirmed {
    CloseTab(usize),
    Quit,
    RemoveSource(Uuid),
    DeleteConsole(Console),
}

impl Tab {
    fn source(&self) -> Uuid {
        match self {
            Tab::Console(tab) => tab.console.source,
            Tab::Table(tab) => tab.source.id,
        }
    }

    fn title(&self) -> &str {
        match self {
            Tab::Console(tab) => &tab.console.name,
            Tab::Table(tab) => &tab.table,
        }
    }

    fn icon(&self) -> &'static str {
        match self {
            Tab::Console(_) => icons::TERMINAL_WINDOW,
            Tab::Table(_) => icons::TABLE,
        }
    }

    fn unsaved(&self) -> Option<String> {
        match self {
            Tab::Console(tab) => tab.unsaved(),
            Tab::Table(tab) => tab.unsaved(),
        }
    }
}

impl App {
    pub fn new(cc: &CreationContext<'_>, store: Store, secrets: Arc<dyn SecretStore>) -> std::io::Result<Self> {
        theme::install(&cc.egui_ctx);
        let backend = Backend::new(cc.egui_ctx.clone(), secrets)?;
        let mut status = Status::default();
        let sources = store.load_sources().unwrap_or_else(|error| {
            let text = format!("Data sources could not be loaded: {}", error.message);
            status = Status { text, is_error: true };
            Vec::new()
        });
        let mut app = Self {
            store,
            backend,
            sources,
            states: HashMap::new(),
            explorer: Explorer::default(),
            explorer_visible: true,
            tabs: Vec::new(),
            active: 0,
            status,
            source_dialog: None,
            password_prompt: None,
            confirm: None,
            quitting: false,
        };
        for id in app.sources.iter().map(|s| s.id).collect::<Vec<_>>() {
            app.load_consoles(id);
        }
        Ok(app)
    }

    fn source(&self, id: Uuid) -> Option<&DataSource> {
        self.sources.iter().find(|s| s.id == id)
    }

    fn catalog(&self, source: Uuid) -> Option<&Catalog> {
        self.states.get(&source)?.catalog.as_ref()
    }

    fn table(&self, source: Uuid, schema: &str, table: &str) -> Option<&Table> {
        self.catalog(source)?.schemas.iter().find(|s| s.name == schema)?.tables.iter().find(|t| t.name == table)
    }

    fn load_consoles(&mut self, source: Uuid) {
        match self.store.consoles(source) {
            Ok(consoles) => self.states.entry(source).or_default().consoles = consoles,
            Err(error) => self.status = Status { text: error.message, is_error: true },
        }
    }

    /// The data source of the open tab, or the only sensible other choice.
    fn current_source(&self) -> Option<Uuid> {
        self.tabs.get(self.active).map(Tab::source).or_else(|| self.sources.first().map(|s| s.id))
    }

    // ------------------------------------------------------------------------
    // Actions
    // ------------------------------------------------------------------------

    fn handle(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::NewSource(engine) => self.source_dialog = Some(SourceDialog::create(engine)),
            Action::EditSource(id) => self.source_dialog = self.source(id).cloned().map(SourceDialog::edit),
            Action::DuplicateSource(id) => self.source_dialog = self.source(id).map(SourceDialog::duplicate),
            Action::RemoveSource(id) => {
                if let Some(source) = self.source(id) {
                    self.confirm = Some(Confirm {
                        title: "Remove Data Source?",
                        message: format!(
                            "{} and its password are removed from this app, and its tabs are closed. \
                             The database does not change. Its consoles stay on disk.",
                            source.name
                        ),
                        button: "Remove",
                        then: Confirmed::RemoveSource(id),
                    });
                }
            }
            Action::Refresh(id) => {
                if let Some(source) = self.source(id) {
                    let job = self.backend.introspect(source);
                    let state = self.states.entry(id).or_default();
                    (state.loading, state.error) = (Some(job), None);
                }
            }
            Action::NewConsole(id) => match self.store.new_console(id) {
                Ok(console) => {
                    self.load_consoles(id);
                    self.open_console(console);
                }
                Err(error) => self.status = Status { text: error.message, is_error: true },
            },
            Action::OpenConsole(console) => self.open_console(console),
            Action::DeleteConsole(console) => {
                self.confirm = Some(Confirm {
                    title: "Delete Console?",
                    message: format!("The file {}.sql is deleted for good.", console.name),
                    button: "Delete",
                    then: Confirmed::DeleteConsole(console),
                });
            }
            Action::OpenTable { source, schema, table } => self.open_table(source, &schema, &table),
            Action::AskPassword(id) => {
                if self.password_prompt.is_none()
                    && let Some(source) = self.source(id)
                {
                    self.password_prompt = Some(PasswordPrompt::new(source.clone()));
                }
            }
            Action::Copy(text) => ctx.copy_text(text),
            Action::Status(status) => self.status = status,
        }
    }

    fn open_console(&mut self, console: Console) {
        let open = self.tabs.iter().position(|t| matches!(t, Tab::Console(tab) if tab.console == console));
        if let Some(index) = open {
            self.active = index;
            return;
        }
        let Some(source) = self.source(console.source) else { return };
        match self.store.load_console(&console) {
            Ok(text) => {
                let tab = ConsoleTab::open(&self.backend, source, console, text);
                let id = source.id;
                self.add_tab(Tab::Console(Box::new(tab)));
                // Completion needs the structure, so load it along with the console.
                if self.states.get(&id).is_none_or(|s| s.catalog.is_none() && s.loading.is_none()) {
                    let source = self.source(id).expect("found above");
                    let job = self.backend.introspect(source);
                    self.states.entry(id).or_default().loading = Some(job);
                }
            }
            Err(error) => self.status = Status { text: error.message, is_error: true },
        }
    }

    fn open_table(&mut self, source: Uuid, schema: &str, table: &str) {
        let open = self.tabs.iter().position(
            |t| matches!(t, Tab::Table(tab) if (tab.source.id, &*tab.schema, &*tab.table) == (source, schema, table)),
        );
        if let Some(index) = open {
            self.active = index;
        } else if let (Some(source), Some(table)) = (self.source(source), self.table(source, schema, table)) {
            let tab = TableTab::open(&self.backend, source, schema, table);
            self.add_tab(Tab::Table(Box::new(tab)));
        }
    }

    /// New tabs open next to the active one, as in IntelliJ.
    fn add_tab(&mut self, tab: Tab) {
        let index = (self.active + 1).min(self.tabs.len());
        self.tabs.insert(index, tab);
        self.active = index;
    }

    fn request_close(&mut self, index: usize) {
        match self.tabs[index].unsaved() {
            Some(message) => {
                let then = Confirmed::CloseTab(index);
                self.confirm = Some(Confirm { title: "Close Tab?", message, button: "Close", then });
            }
            None => self.close(index),
        }
    }

    fn close(&mut self, index: usize) {
        if let Tab::Console(tab) = &mut self.tabs[index]
            && let Some(Action::Status(status)) = tab.save(&self.store)
        {
            // The text is only in this tab, so a failed save has to keep it open.
            self.status = status;
            return;
        }
        self.tabs.remove(index);
        if self.active > index || self.active == self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
    }

    fn save_consoles(&mut self) {
        for tab in &mut self.tabs {
            if let Tab::Console(tab) = tab
                && let Some(Action::Status(status)) = tab.save(&self.store)
            {
                self.status = status;
            }
        }
    }

    fn save_sources(&mut self) {
        if let Err(error) = self.store.save_sources(&self.sources) {
            self.status = Status { text: error.message, is_error: true };
        }
    }

    fn save_source(&mut self, ctx: &egui::Context, source: DataSource, password: Option<String>) {
        let id = source.id;
        let old = self.sources.iter_mut().find(|s| s.id == id);
        let moved = old.as_ref().is_some_and(|old| old.save_password != source.save_password);
        match old {
            Some(old) => *old = source.clone(),
            None => self.sources.push(source.clone()),
        }
        self.save_sources();

        if !source.engine.is_file() {
            let result = match password {
                Some(password) => self.backend.set_password(&source, &password),
                None if moved => self.backend.move_password(&source),
                None => Ok(()),
            };
            if let Err(error) = result {
                self.status = Status { text: error.message, is_error: true };
            }
        }
        for tab in self.tabs.iter_mut().filter(|t| t.source() == id) {
            match tab {
                Tab::Console(tab) => tab.update_source(&source),
                Tab::Table(tab) => tab.update_source(&source),
            }
        }
        self.explorer.select_source(id);
        self.handle(ctx, Action::Refresh(id));
    }

    fn confirmed(&mut self, ctx: &egui::Context, confirmed: Confirmed) {
        match confirmed {
            Confirmed::CloseTab(index) => self.close(index),
            Confirmed::Quit => {
                self.quitting = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Confirmed::RemoveSource(id) => {
                self.save_consoles();
                self.tabs.retain(|t| t.source() != id);
                self.active = self.active.min(self.tabs.len().saturating_sub(1));
                if let Some(source) = self.source(id).filter(|s| !s.engine.is_file())
                    && let Err(error) = self.backend.forget_password(source)
                {
                    self.status = Status { text: error.message, is_error: true };
                }
                self.sources.retain(|s| s.id != id);
                self.states.remove(&id);
                self.save_sources();
            }
            Confirmed::DeleteConsole(console) => {
                self.tabs.retain(|t| !matches!(t, Tab::Console(tab) if tab.console == console));
                self.active = self.active.min(self.tabs.len().saturating_sub(1));
                if let Err(error) = self.store.delete_console(&console) {
                    self.status = Status { text: error.message, is_error: true };
                }
                self.load_consoles(console.source);
            }
        }
    }

    // ------------------------------------------------------------------------
    // Background work
    // ------------------------------------------------------------------------

    fn poll(&mut self, ctx: &egui::Context) {
        let mut actions = Vec::new();
        for (&id, state) in &mut self.states {
            let Some(result) = state.loading.as_ref().and_then(|job| job.poll()) else { continue };
            state.loading = None;
            match result {
                Ok(catalog) => {
                    if state.catalog.is_none() {
                        self.explorer.reveal_tables(id, &catalog);
                    }
                    state.catalog = Some(catalog);
                }
                Err(error) => {
                    if error.kind == ErrorKind::Auth {
                        actions.push(Action::AskPassword(id));
                    }
                    state.error = Some(error.message);
                }
            }
        }
        for tab in &mut self.tabs {
            match tab {
                Tab::Console(tab) => {
                    tab.poll(&self.backend, &mut actions);
                    actions.extend(tab.autosave(ctx, &self.store));
                }
                Tab::Table(tab) => {
                    let catalog = self.states.get(&tab.source.id).and_then(|s| s.catalog.as_ref());
                    let schema = catalog.and_then(|c| c.schemas.iter().find(|s| s.name == tab.schema));
                    let table = schema.and_then(|s| s.tables.iter().find(|t| t.name == tab.table));
                    tab.poll(&self.backend, table, &mut actions);
                }
            }
        }
        for action in actions {
            self.handle(ctx, action);
        }
    }

    fn guard_quit(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.quitting {
            return;
        }
        let unsaved: Vec<String> = self.tabs.iter().filter_map(Tab::unsaved).collect();
        if !unsaved.is_empty() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            let message = unsaved.join("\n");
            self.confirm = Some(Confirm { title: "Quit?", message, button: "Quit", then: Confirmed::Quit });
        }
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn shortcuts(&mut self, ui: &Ui, actions: &mut Vec<Action>) {
        let pressed = |shortcut| ui.input_mut(|i| i.consume_shortcut(&shortcut));
        if pressed(QUIT) {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
        // A dialog has to be answered first.
        if self.source_dialog.is_some() || self.password_prompt.is_some() || self.confirm.is_some() {
            return;
        }
        if pressed(NEW_CONSOLE) {
            actions.extend(self.current_source().map(Action::NewConsole));
        }
        if pressed(CLOSE_TAB) && !self.tabs.is_empty() {
            self.request_close(self.active);
        }
        if pressed(TOGGLE_EXPLORER) {
            self.explorer_visible = !self.explorer_visible;
        }
    }

    fn title_bar(&mut self, ui: &mut Ui, frame: &eframe::Frame) {
        let colors = palette(ui);
        let rect = ui.max_rect();
        let bar = ui.interact(rect, ui.scope_id().with("drag"), Sense::click_and_drag());
        if bar.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if bar.double_clicked() {
            let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        }
        // On macOS the window buttons sit inside our own title bar.
        let left = if cfg!(target_os = "macos") { 84.0 } else { 12.0 };
        frame.set_traffic_lights_position(ui.ctx(), rect.y_range(), 14.0);

        let inner = Rect::from_min_max(rect.min + vec2(left, 0.0), rect.max - vec2(10.0, 0.0));
        let mut ui = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)));
        let source = self.current_source().and_then(|id| self.source(id));
        match source {
            Some(source) => {
                let tint = source.color.map_or(colors.accent, theme::source_color);
                let (badge, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                ui.painter().rect_filled(badge, 5.0, tint);
                let initial = source.name.chars().next().unwrap_or('?').to_uppercase().to_string();
                let white = Color32::WHITE;
                ui.painter().text(badge.center(), Align2::CENTER_CENTER, initial, theme::title(), white);
                ui.label(RichText::new(&source.name).font(theme::title()));
            }
            None => _ = ui.label(RichText::new("ripdatagrip").font(theme::title())),
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let dark = ui.visuals().dark_mode;
            let (icon, label, other) =
                if dark { (icons::SUN, "Light Theme", Theme::Light) } else { (icons::MOON, "Dark Theme", Theme::Dark) };
            if icon_button(ui, icon, label, true).clicked() {
                ui.ctx().set_theme(other);
            }
        });
    }

    fn status_bar(&self, ui: &mut Ui) {
        let colors = palette(ui);
        toolbar(ui, STATUS_BAR_HEIGHT, |ui| {
            ui.add_space(6.0);
            let color = if self.status.is_error { colors.danger } else { colors.text_muted };
            ui.add(egui::Label::new(RichText::new(&self.status.text).font(theme::small()).color(color)).truncate());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(6.0);
                let Some(source) = self.tabs.get(self.active).and_then(|t| self.source(t.source())) else { return };
                let place = if source.engine.is_file() {
                    source.database.clone()
                } else {
                    format!("{}@{}:{}", source.user, source.host, source.port)
                };
                let text = format!("{}  {place}", source.engine.label());
                ui.label(RichText::new(text).font(theme::small()).color(colors.text_muted));
            });
        });
    }

    fn editor_area(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        if self.tabs.is_empty() {
            island(ui, |ui| welcome(ui, self.current_source(), actions));
            return;
        }
        // The result area is an island of its own below the editor.
        if let Tab::Console(tab) = &mut self.tabs[self.active]
            && tab.has_results()
        {
            let height = ui.available_height();
            Panel::bottom("results")
                .resizable(true)
                .show_separator_line(false)
                .default_size(height * 0.45)
                .size_range(120.0..=(height - 160.0).max(120.0))
                .frame(Frame::new().inner_margin(Margin { top: ISLAND_GAP as i8, ..Margin::ZERO }))
                .show(ui, |ui| island(ui, |ui| tab.show_results(ui, actions)));
        }
        island(ui, |ui| {
            self.tab_bar(ui);
            hairline(ui);
            let Some(tab) = self.tabs.get_mut(self.active) else { return };
            match tab {
                Tab::Console(tab) => {
                    let catalog = self.states.get(&tab.console.source).and_then(|s| s.catalog.as_ref());
                    ui.push_id(tab.console.name.clone(), |ui| tab.show_editor(ui, catalog));
                }
                Tab::Table(tab) => tab.show(ui, actions),
            }
        });
    }

    fn tab_bar(&mut self, ui: &mut Ui) {
        let (mut select, mut close) = (None, None);
        toolbar(ui, TAB_BAR_HEIGHT, |ui| {
            egui::ScrollArea::horizontal()
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    let colors = palette(ui);
                    for (index, item) in self.tabs.iter().enumerate() {
                        let color = self.source(item.source()).and_then(|s| s.color);
                        let tint = color.map_or(colors.text_muted, theme::source_color);
                        let response = tab(ui, item.icon(), tint, item.title(), index == self.active, true);
                        if response.closed {
                            close = Some(index);
                        } else if response.clicked {
                            select = Some(index);
                        }
                    }
                });
        });
        self.active = select.unwrap_or(self.active);
        if let Some(index) = close {
            self.request_close(index);
        }
    }

    fn dialogs(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if let Some(form) = &mut self.source_dialog {
            match form.show(ui, &self.backend) {
                DialogResult::Open => {}
                DialogResult::Cancelled => self.source_dialog = None,
                DialogResult::Saved { source, password } => {
                    self.source_dialog = None;
                    self.save_source(&ctx, source, password);
                }
            }
        }
        if let Some(prompt) = &mut self.password_prompt
            && let Some(answer) = prompt.show(ui)
        {
            let source = prompt.source.clone();
            self.password_prompt = None;
            if answer.is_some() {
                self.save_source(&ctx, source, answer);
            }
        }
        if let Some(confirm) = &self.confirm {
            let (choice, dismissed) = dialog(ui, "confirm", confirm.title, 380.0, |ui| {
                ui.label(&confirm.message);
                dialog_buttons(ui, |ui| {
                    let yes = primary_button(ui, confirm.button, true).clicked();
                    let no = secondary_button(ui, "Cancel", true).clicked();
                    if yes { Some(true) } else { no.then_some(false) }
                })
            });
            if choice.is_some() || dismissed {
                let confirm = self.confirm.take().expect("shown above");
                if choice == Some(true) {
                    self.confirmed(&ctx, confirm.then);
                }
            }
        }
    }
}

/// What to do next, shown while no tab is open.
fn welcome(ui: &mut Ui, source: Option<Uuid>, actions: &mut Vec<Action>) {
    let colors = palette(ui);
    ui.add_space(ui.available_height() * 0.36);
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = 10.0;
        match source {
            Some(source) => {
                let shortcut = ui.ctx().format_shortcut(&NEW_CONSOLE);
                let text = RichText::new(format!("New Query Console   {shortcut}")).color(colors.link);
                if ui.add(egui::Button::new(text).frame(false)).clicked() {
                    actions.push(Action::NewConsole(source));
                }
                ui.label(RichText::new("Double-click a table to see its data").color(colors.text_muted));
            }
            None => {
                ui.label(RichText::new("Add a data source to start").color(colors.text_muted));
                let text = RichText::new("New Data Source").color(colors.link);
                ui.menu_button(text, |ui| new_source_menu(ui, actions));
            }
        }
    });
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
        self.guard_quit(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let mut actions = Vec::new();
        self.shortcuts(ui, &mut actions);
        let colors = palette(ui);
        let plain = Frame::new().fill(colors.frame);
        ui.painter().rect_filled(ui.max_rect(), 0.0, colors.frame);

        Panel::top("title bar")
            .exact_size(TITLE_BAR_HEIGHT)
            .show_separator_line(false)
            .frame(plain)
            .show(ui, |ui| self.title_bar(ui, frame));
        Panel::bottom("status bar")
            .exact_size(STATUS_BAR_HEIGHT)
            .show_separator_line(false)
            .frame(plain)
            .show(ui, |ui| self.status_bar(ui));
        Panel::left("stripe").exact_size(STRIPE_WIDTH).show_separator_line(false).resizable(false).frame(plain).show(
            ui,
            |ui| {
                ui.vertical_centered(|ui| {
                    let label = "Database Explorer";
                    if toggle_button(ui, icons::DATABASE, label, self.explorer_visible).clicked() {
                        self.explorer_visible = !self.explorer_visible;
                    }
                });
            },
        );
        if self.explorer_visible {
            Panel::left("explorer")
                .resizable(true)
                .show_separator_line(false)
                .default_size(300.0)
                .size_range(180.0..=600.0)
                .frame(plain.inner_margin(Margin { right: ISLAND_GAP as i8, ..Margin::ZERO }))
                .show(ui, |ui| {
                    island(ui, |ui| self.explorer.show(ui, &self.sources, &self.states, &mut actions));
                });
        }
        egui::CentralPanel::no_frame()
            .frame(plain.inner_margin(Margin { right: ISLAND_GAP as i8, ..Margin::ZERO }))
            .show(ui, |ui| self.editor_area(ui, &mut actions));

        self.dialogs(ui);
        for action in actions {
            self.handle(ui.ctx(), action);
        }
        // Without a title bar, the window needs an edge against other dark windows.
        let window = ui.max_rect();
        let edge = Stroke::new(1.0, colors.border);
        ui.painter().line_segment([pos2(window.left(), window.top()), pos2(window.right(), window.top())], edge);
    }

    fn on_exit(&mut self) {
        self.save_consoles();
    }
}
