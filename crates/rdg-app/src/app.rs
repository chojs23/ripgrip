//! The main window: title bar, tool window stripe, islands and status bar.

use std::{collections::BTreeSet, path::PathBuf, rc::Rc, sync::Arc, time::Duration};

use gpui_kit::{
    AnyElement, AnyWindowHandle, App, Bounds, ClipboardItem, Context, Div, Entity, FocusHandle, Focusable as _,
    FontWeight, Menu, MenuItem, OsAction, Pixels, QuitMode, Subscription, Task, TitlebarOptions, WeakEntity, Window,
    WindowBounds, WindowDecorations, WindowOptions, actions,
    assets::IconName,
    component::{
        ActiveTheme as _, ThemeMode, TitleBar, WindowExt as _,
        button::Button,
        dialog::DialogId,
        h_flex,
        input::{Copy, Cut, Paste, Redo, SelectAll, Undo},
        resizable::{h_resizable, resizable_panel, v_resizable},
        v_flex,
    },
    div, point,
    prelude::*,
    px, size,
};
use rdg_db::{
    Console, DataSource, DbError, DbObject, Engine, ObjectKind, Outcome, SecretStore, Settings, Store, TableKind,
    WindowState, change::Item, diagram::Scope,
};
use uuid::Uuid;

use crate::{
    action::{Action, Status, counted},
    backend::{Backend, Work},
    compare_rows_tab::CompareRowsTab,
    compare_tab::CompareTab,
    console::{ConsoleTab, Document},
    copy_dialog::CopyForm,
    ddl_tab::DdlTab,
    diagram_tab::DiagramTab,
    dump_dialog::{DumpForm, ScriptForm, file_name},
    editor::{
        self, ExtendSelection, FoldAll, Format, Rename, SaveTemplate, ShowChanges, ShowDescription, ShowStatements,
        ShrinkSelection, ToggleComment, UnfoldAll,
    },
    explorer::{self, Explorer, emit_from, new_source_menu},
    files::{SqlFile, choose_file, choose_new_file},
    go_to::GoTo,
    grid,
    import_dialog::ImportForm,
    import_new_dialog::ImportNewForm,
    key_folders,
    keys::{self, Area, Command, bind},
    object_dialogs::{MigrationForm, NameForm, Removal, RemoveForm},
    redis_tab::RedisTab,
    schema_dialog::SchemaDialog,
    search_list, settings,
    settings_dialog::SettingsDialog,
    source_dialog::{Confirmed, OnConfirm, PasswordPrompt, SourceDialog},
    status_tab::StatusTab,
    table_dialog::TableForm,
    table_tab::TableTab,
    templates_dialog::TemplatesDialog,
    theme::{self, ISLAND_GAP, SMALL_TEXT, TEXT, TITLE_BAR_HEIGHT, palette},
    widgets::{
        Question, ask, closable_tab, icon_button, island, opens_menu, small_text, tab, tell, text_button,
        toggle_button, toolbar,
    },
    work_dialog::Done,
    workspace::Workspace,
};

const NAME: &str = "ripgrip";
const STATUS_TIME: Duration = Duration::from_secs(8);
const CONTEXT: &str = "MainWindow";
const STATUS_BAR_HEIGHT: Pixels = px(28.);
const STRIPE_WIDTH: Pixels = px(40.);
const TAB_BAR_HEIGHT: Pixels = px(38.);

actions!(
    app,
    [
        NewConsole,
        CloseTab,
        ToggleExplorer,
        GoToName,
        OpenSettings,
        OpenTemplates,
        Run,
        Explain,
        ShowHistory,
        Reload,
        OpenFile,
        Save,
        SaveAs,
        Quit,
        Hide,
        HideOthers,
        Minimize
    ]
);

/// Sets up everything that is shared by all windows. Call this once.
pub fn init(cx: &mut App) {
    theme::add_fonts(cx);
    gpui_kit::init(cx);
    theme::install(cx);
    grid::bind_keys(cx);
    editor::bind_keys(cx);
    explorer::bind_keys(cx);
    key_folders::bind_keys(cx);
    search_list::bind_keys(cx);
    bind("secondary-q", Quit, None, cx);
    if cfg!(target_os = "macos") {
        bind("cmd-h", Hide, None, cx);
        bind("cmd-alt-h", HideOthers, None, cx);
        bind("cmd-m", Minimize, Some(CONTEXT), cx);
        cx.on_action(|_: &Hide, cx| cx.hide());
        cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    }
    let commands = [commands(), explorer::commands(), editor::commands(), grid::commands()];
    keys::install(commands.into_iter().flatten().collect(), cx);
    // The menus show the shortcuts, as they are at that time.
    settings::on_change(cx, |cx| cx.set_menus(menus()));
    settings::apply(Settings::default(), cx);
}

fn commands() -> Vec<Command> {
    let area = Area::Window;
    vec![
        Command::new(area, "console.new", "New Query Console", "secondary-shift-l", NewConsole),
        Command::new(area, "file.open", "Open SQL File", "secondary-o", OpenFile),
        Command::new(area, "file.save", "Save", "secondary-s", Save),
        Command::new(area, "file.save-as", "Save As", "secondary-shift-s", SaveAs),
        Command::new(area, "tab.close", "Close Tab", "secondary-w", CloseTab),
        Command::new(area, "go-to", "Go to", "secondary-p", GoToName),
        Command::new(area, "explorer", "Database Explorer", "secondary-1", ToggleExplorer),
        Command::new(area, "run", "Execute or Submit", "secondary-enter", Run),
        Command::new(area, "explain", "Explain Plan", "secondary-shift-e", Explain),
        Command::new(area, "history", "Query History", "secondary-alt-e", ShowHistory),
        Command::new(area, "reload", "Reload Page", "secondary-r", Reload),
        Command::new(area, "settings", "Settings", "secondary-,", OpenSettings),
    ]
}

/// Only macOS shows these menus, so they may hold its own items.
fn menus() -> [Menu; 7] {
    [
        Menu::new(NAME).items([
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::separator(),
            MenuItem::action("Hide ripgrip", Hide),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::separator(),
            MenuItem::action("Quit ripgrip", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("New Query Console", NewConsole),
            MenuItem::action("Open SQL File…", OpenFile),
            MenuItem::separator(),
            MenuItem::action("Save", Save),
            MenuItem::action("Save As…", SaveAs),
            MenuItem::separator(),
            MenuItem::action("Close Tab", CloseTab),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("Code").items([
            MenuItem::action("Comment with Line Comment", ToggleComment),
            MenuItem::action("Format SQL", Format),
            MenuItem::separator(),
            MenuItem::action("Show Quick Changes", ShowChanges),
            MenuItem::action("Show Description", ShowDescription),
            MenuItem::action("Rename", Rename),
            MenuItem::action("Extend Selection", ExtendSelection),
            MenuItem::action("Shrink Selection", ShrinkSelection),
            MenuItem::separator(),
            MenuItem::action("Go to Statement", ShowStatements),
            MenuItem::action("Fold All", FoldAll),
            MenuItem::action("Unfold All", UnfoldAll),
            MenuItem::separator(),
            MenuItem::action("Save as Template…", SaveTemplate),
            MenuItem::action("Statement Templates…", OpenTemplates),
        ]),
        Menu::new("View")
            .items([MenuItem::action("Go to…", GoToName), MenuItem::action("Database Explorer", ToggleExplorer)]),
        Menu::new("Run").items([
            MenuItem::action("Execute or Submit", Run),
            MenuItem::action("Explain Plan", Explain),
            MenuItem::action("Query History", ShowHistory),
            MenuItem::action("Reload Page", Reload),
        ]),
        Menu::new("Window").items([MenuItem::action("Minimize", Minimize)]),
    ]
}

/// The window, once the system has made it.
pub type Opened = Task<gpui_kit::Result<(AnyWindowHandle, Entity<MainWindow>)>>;

/// Opens the main window. The app ends when it is closed.
pub fn open_window(store: Store, secrets: Arc<dyn SecretStore>, cx: &mut App) -> std::io::Result<Opened> {
    let backend = Backend::new(secrets)?;
    let saved = store.load_window();
    if let Some(dark) = saved.dark {
        theme::set_mode(if dark { ThemeMode::Dark } else { ThemeMode::Light }, cx);
    }
    let saved_bounds = saved
        .bounds
        .map(|[x, y, width, height]| Bounds { origin: point(px(x), px(y)), size: size(px(width), px(height)) });
    // The display it was on may be gone.
    let visible = saved_bounds.filter(|bounds| cx.displays().iter().any(|d| d.bounds().intersects(bounds)));
    let bounds = visible.unwrap_or_else(|| Bounds::centered(None, size(px(1280.), px(820.)), cx));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(800.), px(500.))),
        app_id: Some(NAME.into()),
        // On Linux the window manager would draw a second title bar above ours.
        window_decorations: Some(WindowDecorations::Client),
        titlebar: Some(TitlebarOptions {
            title: Some(NAME.into()),
            traffic_light_position: Some(point(px(13.), px(13.))),
            ..TitleBar::title_bar_options()
        }),
        ..TitleBar::window_options()
    };
    cx.set_quit_mode(QuitMode::LastWindowClosed);
    Ok(gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| MainWindow::new(store, backend, saved.dark, window, cx))
    }))
}

pub struct MainWindow {
    workspace: Entity<Workspace>,
    explorer: Entity<Explorer>,
    explorer_visible: bool,
    tabs: Vec<Tab>,
    active: usize,
    status: Status,
    /// Clears the status later. Dropping it cancels that.
    status_timer: Option<Task<()>>,
    /// Opens as soon as the structure of its data source has it.
    new_table: Option<(Uuid, DbObject)>,
    /// Has the focus while there is no tab, so that shortcuts still work.
    focus: FocusHandle,
    password_prompt: WeakEntity<PasswordPrompt>,
    quit_question: Option<DialogId>,
    /// The user agreed to lose what is not saved.
    quitting: bool,
    /// The theme the user has chosen. `None` follows the operating system.
    dark: Option<bool>,
    _subscriptions: Vec<Subscription>,
}

#[derive(Clone)]
enum Tab {
    Console(Entity<ConsoleTab>),
    Table(Entity<TableTab>),
    Ddl(Entity<DdlTab>),
    Compare(Entity<CompareTab>),
    CompareRows(Entity<CompareRowsTab>),
    Diagram(Entity<DiagramTab>),
    Redis(Entity<RedisTab>),
    Status(Entity<StatusTab>),
}

impl Tab {
    fn source<'a>(&self, cx: &'a App) -> &'a DataSource {
        match self {
            Tab::Console(tab) => tab.read(cx).source(),
            Tab::Table(tab) => &tab.read(cx).source,
            Tab::Ddl(tab) => &tab.read(cx).source,
            Tab::Compare(tab) => &tab.read(cx).source,
            Tab::CompareRows(tab) => &tab.read(cx).source,
            Tab::Diagram(tab) => &tab.read(cx).source,
            Tab::Redis(tab) => &tab.read(cx).source,
            Tab::Status(tab) => &tab.read(cx).source,
        }
    }

    fn title(&self, cx: &App) -> String {
        match self {
            Tab::Console(tab) => tab.read(cx).title(),
            Tab::Table(tab) => tab.read(cx).table.clone(),
            Tab::Ddl(tab) => format!("{} DDL", tab.read(cx).object.name),
            Tab::Compare(tab) => tab.read(cx).title(),
            Tab::CompareRows(tab) => tab.read(cx).title(),
            Tab::Diagram(tab) => tab.read(cx).title(),
            Tab::Redis(tab) => format!("db{}", tab.read(cx).source.database_number()),
            Tab::Status(tab) => tab.read(cx).title(),
        }
    }

    fn icon(&self, cx: &App) -> IconName {
        match self {
            Tab::Console(tab) if tab.read(cx).path().is_some() => IconName::FileText,
            Tab::Console(_) => IconName::SquareTerminal,
            Tab::Table(_) => IconName::Table,
            Tab::Ddl(_) => IconName::FileCode,
            Tab::Compare(_) | Tab::CompareRows(_) => IconName::GitCompare,
            Tab::Diagram(_) => IconName::Workflow,
            Tab::Redis(_) => IconName::KeyRound,
            Tab::Status(_) => IconName::Activity,
        }
    }

    fn unsaved(&self, cx: &App) -> Option<String> {
        match self {
            Tab::Console(tab) => tab.read(cx).unsaved(cx),
            Tab::Table(tab) => tab.read(cx).unsaved(cx),
            Tab::Redis(tab) => tab.read(cx).unsaved(cx),
            // The differences can be found again at any time.
            Tab::Ddl(_) | Tab::Compare(_) | Tab::CompareRows(_) | Tab::Diagram(_) | Tab::Status(_) => None,
        }
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        let handle = match self {
            Tab::Console(tab) => tab.focus_handle(cx),
            Tab::Table(tab) => tab.focus_handle(cx),
            Tab::Ddl(tab) => tab.focus_handle(cx),
            Tab::Compare(tab) => tab.focus_handle(cx),
            Tab::CompareRows(tab) => tab.focus_handle(cx),
            Tab::Diagram(tab) => tab.focus_handle(cx),
            Tab::Redis(tab) => tab.focus_handle(cx),
            Tab::Status(tab) => tab.focus_handle(cx),
        };
        handle.focus(window, cx);
    }
}

impl MainWindow {
    pub fn new(
        store: Store,
        backend: Backend,
        dark: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = store.load_settings();
        let (workspace, error) = Workspace::open(store, backend);
        let error = error.or(settings.as_ref().err().cloned());
        settings::apply(settings.unwrap_or_default(), cx);
        let status = error.map_or_else(Status::default, |error| Status {
            text: format!("Saved data could not be loaded: {}", error.message),
            is_error: true,
        });
        let workspace = cx.new(|_| workspace);
        let explorer = cx.new(|cx| Explorer::new(&workspace, window, cx));
        let subscriptions = vec![
            // The control that had the focus may go away, such as a menu that opened a
            // dialog. Shortcuts only work while something in the window has the focus.
            cx.on_focus_lost(window, |app, window, cx| {
                if !window.has_active_dialog(cx) {
                    app.activate(app.active, window, cx);
                }
            }),
            cx.observe_in(&workspace, window, |app, _, window, cx| {
                app.open_new_table(window, cx);
                cx.notify();
            }),
            cx.subscribe_in(&workspace, window, |app, _, action: &Action, window, cx| app.handle(action, window, cx)),
            cx.subscribe_in(&explorer, window, |app, _, action: &Action, window, cx| app.handle(action, window, cx)),
            cx.observe_window_activation(window, |app, window, cx| {
                if window.is_window_active() {
                    app.follow_files(window, cx);
                }
            }),
            cx.observe_window_appearance(window, |app, window, cx| {
                if app.dark.is_none() {
                    theme::set_mode(window.appearance().into(), cx);
                }
            }),
            cx.on_app_quit(|app, cx| {
                let _ = app.save_consoles(cx);
                async {}
            }),
        ];

        let (app, handle) = (cx.weak_entity(), window.window_handle());
        App::on_action(cx, move |_: &Quit, cx| {
            let app = app.clone();
            // While an action is handled, its window cannot be updated.
            cx.defer(move |cx| {
                let quit = handle.update(cx, |_, window, cx| app.update(cx, |app, cx| app.may_close(window, cx)));
                if let Ok(Ok(true)) = quit {
                    cx.quit();
                }
            });
        });
        let app = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            app.update(cx, |app, cx| app.may_close(window, cx)).unwrap_or(true)
        });

        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            workspace,
            explorer,
            explorer_visible: true,
            tabs: Vec::new(),
            active: 0,
            status,
            status_timer: None,
            new_table: None,
            focus,
            password_prompt: WeakEntity::new_invalid(),
            quit_question: None,
            quitting: false,
            dark,
            _subscriptions: subscriptions,
        }
    }

    /// The table in the active tab.
    #[cfg(test)]
    pub fn open_table_tab(&self) -> Option<&Entity<TableTab>> {
        match self.tabs.get(self.active)? {
            Tab::Table(tab) => Some(tab),
            _ => None,
        }
    }

    /// The data source of the open tab, or else the one that is selected in the tree.
    fn current_source(&self, cx: &App) -> Option<Uuid> {
        let open = self.tabs.get(self.active).map(|tab| tab.source(cx).id);
        let selected = || self.explorer.read(cx).current_source();
        open.or_else(selected).or_else(|| self.workspace.read(cx).sources().first().map(|s| s.id))
    }

    fn show(&mut self, result: rdg_db::Result<()>, cx: &mut Context<Self>) {
        if let Err(DbError { message, .. }) = result {
            self.say(Status { text: message, is_error: true }, cx);
        }
    }

    fn say(&mut self, status: Status, cx: &mut Context<Self>) {
        // An old "Saved" would look as if it were about the newest changes. Errors stay, so
        // that nobody misses them.
        self.status_timer = (!status.is_error).then(|| {
            cx.spawn(async move |app, cx| {
                cx.background_executor().timer(STATUS_TIME).await;
                let _ = app.update(cx, |app, cx| {
                    app.status = Status::default();
                    cx.notify();
                });
            })
        });
        self.status = status;
        cx.notify();
    }

    // ------------------------------------------------------------------------
    // Actions
    // ------------------------------------------------------------------------

    fn handle(&mut self, action: &Action, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.workspace.read(cx).backend.clone();
        let source = |id: &Uuid| self.workspace.read(cx).source(*id).cloned();
        match action {
            Action::NewSource(engine) => {
                SourceDialog::create(*engine, backend, self.on_confirm(cx), window, cx);
            }
            Action::EditSource(id) => {
                if let Some(source) = source(id) {
                    SourceDialog::edit(source, backend, self.on_confirm(cx), window, cx);
                }
            }
            Action::DuplicateSource(id) => {
                if let Some(source) = source(id) {
                    SourceDialog::duplicate(&source, backend, self.on_confirm(cx), window, cx);
                }
            }
            Action::RemoveSource(id) => {
                let (Some(source), id) = (source(id), *id) else { return };
                let tabs = self.tabs.iter().filter(|tab| tab.source(cx).root() == id);
                let unsaved: String = tabs.filter_map(|tab| tab.unsaved(cx)).map(|text| format!("\n{text}")).collect();
                let question = Question {
                    title: "Remove Data Source?",
                    message: format!(
                        "{}, its passwords and its query history are removed from this app, and its tabs are closed. \
                         The database does not change. Its consoles stay on disk.{unsaved}",
                        source.name
                    ),
                    button: "Remove",
                };
                self.confirm(question, window, cx, move |app, window, cx| app.remove_source(id, window, cx));
            }
            Action::ShowSource(id) => {
                self.workspace.update(cx, |workspace, cx| workspace.ensure_loaded(*id, cx));
                self.show_explorer(true, window, cx);
                self.explorer.update(cx, |explorer, cx| {
                    explorer.select_source(*id, cx);
                    explorer.focus(window, cx);
                });
            }
            Action::Refresh(id) => self.workspace.update(cx, |workspace, cx| workspace.refresh_all(*id, cx)),
            Action::NewConsole(id) => {
                let Some(source) = source(id) else { return };
                match self.workspace.update(cx, |workspace, cx| workspace.new_console(&source, cx)) {
                    Ok(console) => self.open_console(&console, window, cx),
                    Err(error) => self.show(Err(error), cx),
                }
            }
            Action::NewQuery { source: id, sql } => {
                let Some(source) = source(id) else { return };
                let console = self.workspace.update(cx, |workspace, cx| {
                    let console = workspace.new_console(&source, cx)?;
                    workspace.store.save_console(&console, sql)?;
                    Ok(console)
                });
                match console {
                    Ok(console) => self.open_console(&console, window, cx),
                    Err(error) => self.show(Err(error), cx),
                }
            }
            Action::OpenConsole(console) => self.open_console(console, window, cx),
            Action::DeleteConsole(console) => {
                let question = Question {
                    title: "Delete Console?",
                    message: format!("The file {}.sql is deleted for good.", console.name),
                    button: "Delete",
                };
                let console = console.clone();
                self.confirm(question, window, cx, move |app, window, cx| app.delete_console(&console, window, cx));
            }
            Action::OpenTable { source, schema, table, filter } => {
                self.open_table(*source, schema, table, filter.clone(), window, cx);
            }
            Action::OpenKeys(source) => self.open_keys(*source, window, cx),
            Action::ShowStatus(source) => self.show_status(*source, window, cx),
            Action::ShowDdl { source, object, column } => {
                self.show_ddl(*source, object, column.clone(), window, cx);
            }
            Action::EditTable { source: id, schema, table } => {
                let Some(source) = self.writable(*id, cx) else { return };
                let (workspace, id) = (self.workspace.clone(), *id);
                let find = |name: &String| workspace.read(cx).table(id, schema, name).cloned();
                let old = table.as_ref().and_then(find);
                let before = old.as_ref().map(|table| DbObject {
                    schema: schema.clone(),
                    name: table.name.clone(),
                    kind: ObjectKind::Table(table.kind),
                });
                let (app, new_schema) = (cx.weak_entity(), schema.clone());
                let on_done = move |name: String, window: &mut Window, cx: &mut App| {
                    let _ = app.update(cx, |app, cx| match &before {
                        Some(before) => app.renamed(id, &Item::Object(before.clone()), &name, window, cx),
                        None => app.created(id, new_schema.clone(), name, window, cx),
                    });
                };
                TableForm::open(schema.clone(), old, source, &workspace, on_done, window, cx);
            }
            Action::NewSchema(id) => {
                let Some(source) = self.writable(*id, cx) else { return };
                let (app, id, workspace) = (cx.weak_entity(), *id, self.workspace.clone());
                let on_done = move |name: String, window: &mut Window, cx: &mut App| {
                    let _ = app.update(cx, |app, cx| {
                        app.say(Status { text: format!("{name} created"), is_error: false }, cx);
                        app.structure_changed(id, None, window, cx);
                    });
                };
                NameForm::open(None, source, &workspace, on_done, window, cx);
            }
            Action::CompareStructure { source: id, schema } => {
                let Some(source) = source(id) else { return };
                let (workspace, schema) = (self.workspace.clone(), schema.clone());
                let tab = cx.new(|cx| CompareTab::new(&workspace, source, schema, window, cx));
                cx.subscribe_in(&tab, window, |app, _, action: &Action, window, cx| app.handle(action, window, cx))
                    .detach();
                self.add_tab(Tab::Compare(tab), window, cx);
            }
            Action::CompareRows { source: id, table } => {
                let Some(source) = source(id) else { return };
                let workspace = self.workspace.clone();
                let tab = cx.new(|cx| CompareRowsTab::new(&workspace, source, table, window, cx));
                cx.subscribe_in(&tab, window, |app, _, action: &Action, window, cx| app.handle(action, window, cx))
                    .detach();
                self.add_tab(Tab::CompareRows(tab), window, cx);
            }
            Action::ShowDiagram { source, schema, table } => {
                self.show_diagram(*source, schema.clone(), table.clone(), window, cx);
            }
            Action::RowsChanged { source, table } => self.rows_changed(*source, table, window, cx),
            Action::Migrate { source: id, schema, statements, warning } => {
                let Some(source) = self.writable(*id, cx) else { return };
                let (app, id, name, workspace) = (cx.weak_entity(), *id, schema.clone(), self.workspace.clone());
                let on_done = move |window: &mut Window, cx: &mut App| {
                    let _ = app.update(cx, |app, cx| app.migrated(id, &name, window, cx));
                };
                let (schema, statements, warning) = (schema.clone(), statements.clone(), warning.clone());
                MigrationForm { schema, statements, warning }.open(source, &workspace, on_done, window, cx);
            }
            Action::Rename { source: id, item } => {
                let Some(source) = self.writable(*id, cx) else { return };
                let (app, old, id, workspace) = (cx.weak_entity(), item.clone(), *id, self.workspace.clone());
                let on_done = move |name: String, window: &mut Window, cx: &mut App| {
                    let _ = app.update(cx, |app, cx| app.renamed(id, &old, &name, window, cx));
                };
                NameForm::open(Some(item.clone()), source, &workspace, on_done, window, cx);
            }
            Action::Drop { source: id, item } => {
                let Some(source) = self.writable(*id, cx) else { return };
                let (app, old, id, workspace) = (cx.weak_entity(), item.clone(), *id, self.workspace.clone());
                let on_done = move |window: &mut Window, cx: &mut App| {
                    let _ = app.update(cx, |app, cx| app.dropped(id, &old, window, cx));
                };
                RemoveForm::open(Removal::Drop(item.clone()), source, &workspace, on_done, window, cx);
            }
            Action::Truncate { source: id, table } => {
                let Some(source) = self.writable(*id, cx) else { return };
                let (app, old, id, workspace) = (cx.weak_entity(), table.clone(), *id, self.workspace.clone());
                let on_done = move |window: &mut Window, cx: &mut App| {
                    let _ = app.update(cx, |app, cx| {
                        app.say(Status { text: format!("{} is empty now", old.name), is_error: false }, cx);
                        app.rows_changed(id, &old, window, cx);
                    });
                };
                RemoveForm::open(Removal::Truncate(table.clone()), source, &workspace, on_done, window, cx);
            }
            Action::Import { source, table } => {
                let (source, table) = (*source, table.clone());
                if self.writable(source, cx).is_some() {
                    choose_file(window, cx, move |app, path, window, cx| {
                        app.import_file(path, source, &table, window, cx);
                    });
                }
            }
            Action::ImportNew { source, schema } => {
                let (source, schema) = (*source, schema.clone());
                if self.writable(source, cx).is_some() {
                    choose_file(window, cx, move |app, path, window, cx| {
                        app.import_new(path, source, schema, window, cx);
                    });
                }
            }
            Action::Dump { source, schema, table } => {
                let (source, schema, table) = (*source, schema.clone(), table.clone());
                let name = format!("{}.sql", table.as_ref().unwrap_or(&schema));
                choose_new_file(&name, window, cx, move |app, path, window, cx| {
                    app.dump(path, source, (schema, table), window, cx);
                });
            }
            Action::RunFile { source, schema } => {
                let (source, schema) = (*source, schema.clone());
                if self.writable(source, cx).is_some() {
                    choose_file(window, cx, move |app, path, window, cx| {
                        app.run_file(path, source, schema, window, cx);
                    });
                }
            }
            Action::CopyTable { source, table } => self.copy_table(*source, table, window, cx),
            Action::ChooseSchemas(id) => {
                let workspace = self.workspace.read(cx);
                let (Some(source), Some(catalog)) = (source(id), workspace.catalog(*id)) else { return };
                let schemas = catalog.schemas.iter().map(|schema| schema.name.clone().into()).collect();
                let hidden = workspace.hidden_schemas(*id).cloned().unwrap_or_default();
                let (app, id) = (cx.weak_entity(), *id);
                let on_chosen = move |hidden, cx: &mut App| {
                    let _ = app.update(cx, |app, cx| app.hide_schemas(id, hidden, cx));
                };
                SchemaDialog::open(source.title(), schemas, hidden, on_chosen, window, cx);
            }
            Action::HideSchema { source, schema } => {
                let mut hidden = self.workspace.read(cx).hidden_schemas(*source).cloned().unwrap_or_default();
                hidden.insert(schema.clone());
                self.hide_schemas(*source, hidden, cx);
                self.explorer.update(cx, |explorer, cx| explorer.select_source(*source, cx));
            }
            Action::AskPassword(id, secret) => {
                // Several tabs can miss the same password.
                if self.password_prompt.upgrade().is_none()
                    && let Some(source) = source(id).and_then(|database| source(&database.root()))
                {
                    self.password_prompt = PasswordPrompt::open(source, *secret, self.on_confirm(cx), window, cx);
                }
            }
            Action::Copy(text) => cx.write_to_clipboard(ClipboardItem::new_string(text.clone())),
            Action::Status(status) => {
                self.say(status.clone(), cx);
            }
        }
    }

    // ------------------------------------------------------------------------
    // Changes of the structure
    // ------------------------------------------------------------------------

    /// The data source, unless it must not be changed.
    fn writable(&mut self, id: Uuid, cx: &mut Context<Self>) -> Option<DataSource> {
        let source = self.workspace.read(cx).source(id).cloned()?;
        if source.read_only {
            self.show(Err(DbError::query(format!("{} is read-only", source.title()))), cx);
            return None;
        }
        Some(source)
    }

    fn created(&mut self, source: Uuid, schema: String, name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.say(Status { text: format!("{name} created"), is_error: false }, cx);
        let table = DbObject { schema, name, kind: ObjectKind::Table(TableKind::Table) };
        self.structure_changed(source, Some(&table), window, cx);
    }

    fn migrated(&mut self, source: Uuid, schema: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.say(Status { text: format!("{schema} changed"), is_error: false }, cx);
        self.structure_changed(source, None, window, cx);
        for tab in &self.tabs {
            if let Tab::Compare(tab) = tab
                && tab.read(cx).is_about(source)
            {
                tab.update(cx, |tab, cx| tab.load(window, cx));
            }
        }
    }

    fn renamed(&mut self, source: Uuid, item: &Item, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Where an object is now, if this has moved it.
        let moved = |schema: &str, object: &str, is_routine: bool| match item {
            Item::Schema(old) if old == schema => Some((name.to_owned(), object.to_owned())),
            Item::Object(old) if (&*old.schema, &*old.name) == (schema, object) => {
                let same_kind = matches!(old.kind, ObjectKind::Routine { .. }) == is_routine;
                same_kind.then(|| (schema.to_owned(), name.to_owned()))
            }
            _ => None,
        };
        for tab in self.tabs_of(source, cx) {
            match tab {
                Tab::Table(tab) => tab.update(cx, |tab, cx| {
                    if let Some((schema, table)) = moved(&tab.schema, &tab.table, false) {
                        tab.move_to(schema, table, cx);
                    }
                }),
                Tab::Ddl(tab) => tab.update(cx, |tab, _| {
                    let is_routine = matches!(tab.object.kind, ObjectKind::Routine { .. });
                    if let Some(moved) = moved(&tab.object.schema, &tab.object.name, is_routine) {
                        (tab.object.schema, tab.object.name) = moved;
                    }
                }),
                Tab::Console(_)
                | Tab::Compare(_)
                | Tab::CompareRows(_)
                | Tab::Diagram(_)
                | Tab::Redis(_)
                | Tab::Status(_) => {}
            }
        }
        let text = if item.name() == name { format!("{name} changed") } else { format!("Renamed to {name}") };
        self.say(Status { text, is_error: false }, cx);
        let object = match item {
            Item::Object(object) => Some(DbObject { name: name.to_owned(), ..object.clone() }),
            Item::Part { table, .. } => Some(table.clone()),
            Item::Schema(_) => None,
        };
        self.structure_changed(source, object.as_ref(), window, cx);
    }

    fn dropped(&mut self, source: Uuid, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        let is_gone = |schema: &str, object: &str, kind: &ObjectKind| match item {
            Item::Schema(name) => name == schema,
            Item::Object(gone) => (&*gone.schema, &*gone.name, &gone.kind) == (schema, object, kind),
            Item::Part { .. } => false,
        };
        self.close_tabs(window, cx, |tab, cx| {
            let gone = match tab {
                Tab::Table(tab) => {
                    let tab = tab.read(cx);
                    is_gone(&tab.schema, &tab.table, &ObjectKind::Table(tab.kind()))
                }
                Tab::Ddl(tab) => {
                    let object = &tab.read(cx).object;
                    is_gone(&object.schema, &object.name, &object.kind)
                }
                Tab::Console(_)
                | Tab::Compare(_)
                | Tab::CompareRows(_)
                | Tab::Diagram(_)
                | Tab::Redis(_)
                | Tab::Status(_) => false,
            };
            gone && tab.source(cx).id == source
        });
        self.say(Status { text: format!("{} dropped", item.name()), is_error: false }, cx);
        let table = if let Item::Part { table, .. } = item { Some(table) } else { None };
        self.structure_changed(source, table, window, cx);
    }

    pub fn import_file(
        &mut self,
        path: PathBuf,
        id: Uuid,
        object: &DbObject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self.writable(id, cx) else { return };
        let workspace = self.workspace.clone();
        let Some(table) = workspace.read(cx).table(id, &object.schema, &object.name).cloned() else { return };
        let (app, object) = (cx.weak_entity(), object.clone());
        let to = (object.schema.clone(), &table);
        let on_done = move |done: Done, window: &mut Window, cx: &mut App| {
            let _ = app.update(cx, |app, cx| {
                let text = format!("{} imported into {}", counted(done.outcome.count, "row"), object.name);
                app.say_outcome(text, done.outcome, cx);
                app.rows_changed(id, &object, window, cx);
            });
        };
        ImportForm::open(path, to, source, &workspace, on_done, window, cx);
    }

    /// Makes a table of the records of a file, and shows it.
    pub fn import_new(&mut self, path: PathBuf, id: Uuid, schema: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.writable(id, cx) else { return };
        let app = cx.weak_entity();
        let on_done = move |Done { source, work, outcome }: Done, window: &mut Window, cx: &mut App| {
            let Work::Import(import) = &*work else { return };
            let (schema, name) = (import.schema.clone(), import.table.clone());
            let _ = app.update(cx, |app, cx| {
                app.say_outcome(format!("{} imported into {name}", counted(outcome.count, "row")), outcome, cx);
                let table = DbObject { schema, name, kind: ObjectKind::Table(TableKind::Table) };
                app.structure_changed(source.id, Some(&table), window, cx);
                app.new_table = Some((source.id, table));
            });
        };
        ImportNewForm::open(path, schema, source, &self.workspace, on_done, window, cx);
    }

    /// Writes a schema, or only one of its tables.
    pub fn dump(
        &mut self,
        path: PathBuf,
        id: Uuid,
        what: (String, Option<String>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = self.workspace.clone();
        let Some(source) = workspace.read(cx).source(id).cloned() else { return };
        let app = cx.weak_entity();
        let on_done = move |Done { work, outcome, .. }: Done, _: &mut Window, cx: &mut App| {
            let Work::Dump(dump) = &*work else { return };
            let what = if dump.with_rows { counted(outcome.count, "row") } else { "Structure".into() };
            let text = format!("{what} written to {}", file_name(&dump.path));
            let _ = app.update(cx, |app, cx| app.say_outcome(text, outcome, cx));
        };
        DumpForm::open(source, what, path, &workspace, on_done, window, cx);
    }

    pub fn run_file(
        &mut self,
        path: PathBuf,
        id: Uuid,
        schema: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self.writable(id, cx) else { return };
        let workspace = self.workspace.clone();
        let app = cx.weak_entity();
        let name = file_name(&path);
        let on_done = move |Done { outcome, .. }: Done, window: &mut Window, cx: &mut App| {
            let text = format!("{} of {name} run", counted(outcome.count, "statement"));
            let _ = app.update(cx, |app, cx| {
                app.say(Status { text, is_error: false }, cx);
                app.structure_changed(id, None, window, cx);
                for tab in app.tabs_of(id, cx) {
                    if let Tab::Table(tab) = tab {
                        tab.update(cx, |tab, cx| tab.rows_changed(window, cx));
                    }
                }
            });
            if let Some(warning) = outcome.warning {
                tell("Not Everything Has Worked", warning, window, cx);
            }
        };
        let opened = ScriptForm::open(source, schema, path, &workspace, on_done, window, cx);
        if opened.is_err() {
            self.show(opened, cx);
        }
    }

    fn copy_table(&mut self, id: Uuid, object: &DbObject, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.workspace.clone();
        let known = workspace.read(cx);
        let table = known.table(id, &object.schema, &object.name).cloned();
        let Some((source, table)) = known.source(id).cloned().zip(table) else { return };
        let app = cx.weak_entity();
        let on_done = move |Done { source, work, outcome }: Done, window: &mut Window, cx: &mut App| {
            let Work::Copy { copy, .. } = &*work else { return };
            let (schema, name) = (copy.to.schema.clone(), copy.to.table.clone());
            let _ = app.update(cx, |app, cx| {
                let text = match copy.with_rows {
                    true => format!("{} copied into {name}", counted(outcome.count, "row")),
                    false => format!("{name} was created without rows"),
                };
                app.say_outcome(text, outcome, cx);
                let table = DbObject { schema, name, kind: ObjectKind::Table(TableKind::Table) };
                match copy.create.is_empty() {
                    true => app.rows_changed(source.id, &table, window, cx),
                    false => app.structure_changed(source.id, Some(&table), window, cx),
                }
            });
        };
        CopyForm::open(source, object, table, &workspace, on_done, window, cx);
    }

    fn open_new_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_loading = |id| self.workspace.read(cx).state(id).is_some_and(|state| state.is_loading());
        if let Some((source, table)) = self.new_table.take_if(|(source, _)| !is_loading(*source)) {
            self.handle(&explorer::open_object(source, &table), window, cx);
        }
    }

    fn say_outcome(&mut self, mut text: String, outcome: Outcome, cx: &mut Context<Self>) {
        let is_error = outcome.warning.is_some();
        if let Some(warning) = outcome.warning {
            text += &format!(". {warning}");
        }
        self.say(Status { text, is_error }, cx);
    }

    fn rows_changed(&mut self, source: Uuid, table: &DbObject, window: &mut Window, cx: &mut Context<Self>) {
        for tab in self.tabs_of(source, cx) {
            if let Tab::Table(tab) = tab
                && (&tab.read(cx).schema, &tab.read(cx).table) == (&table.schema, &table.name)
            {
                tab.update(cx, |tab, cx| tab.rows_changed(window, cx));
            }
        }
        cx.notify();
    }

    /// Loads the structure again, which table tabs follow, and the SQL of the object.
    fn structure_changed(
        &mut self,
        source: Uuid,
        object: Option<&DbObject>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.workspace.update(cx, |workspace, cx| workspace.refresh(source, cx));
        for tab in self.tabs_of(source, cx) {
            if let Tab::Ddl(tab) = tab
                && Some(&tab.read(cx).object) == object
            {
                tab.update(cx, |tab, cx| tab.load(None, window, cx));
            }
        }
        cx.notify();
    }

    fn hide_schemas(&mut self, source: Uuid, hidden: BTreeSet<String>, cx: &mut Context<Self>) {
        if let Err(error) = self.workspace.update(cx, |workspace, cx| workspace.hide_schemas(source, hidden, cx)) {
            self.show(Err(error), cx);
        }
    }

    fn confirm(
        &mut self,
        question: Question,
        window: &mut Window,
        cx: &mut Context<Self>,
        on_yes: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> DialogId {
        let app = cx.weak_entity();
        ask(question, window, cx, move |window, cx| {
            let _ = app.update(cx, |app, cx| on_yes(app, window, cx));
        })
    }

    /// What the dialogs do with their settings.
    fn on_confirm(&self, cx: &mut Context<Self>) -> OnConfirm {
        Rc::new(cx.listener(|app, Confirmed { source, passwords }: &Confirmed, _, cx| {
            let id = source.id;
            let saved = app.workspace.update(cx, |workspace, cx| workspace.put(source.clone(), passwords, cx));
            app.show(saved, cx);
            app.explorer.update(cx, |explorer, cx| explorer.select_source(id, cx));
            app.workspace.update(cx, |workspace, cx| workspace.refresh_all(id, cx));
        }))
    }

    fn remove_source(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        for error in self.save_consoles(cx) {
            self.show(Err(error), cx);
        }
        self.close_tabs(window, cx, |tab, cx| tab.source(cx).root() == id);
        let removed = self.workspace.update(cx, |workspace, cx| workspace.remove(id, cx));
        self.show(removed, cx);
    }

    fn delete_console(&mut self, console: &Console, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tabs(window, cx, |tab, cx| matches!(tab, Tab::Console(tab) if tab.read(cx).is_console(console)));
        let deleted = self.workspace.update(cx, |workspace, cx| workspace.delete_console(console, cx));
        self.show(deleted, cx);
    }

    // ------------------------------------------------------------------------
    // Tabs
    // ------------------------------------------------------------------------

    fn open_console(&mut self, console: &Console, window: &mut Window, cx: &mut Context<Self>) {
        let is_open = |tab: &Tab| matches!(tab, Tab::Console(tab) if tab.read(cx).is_console(console));
        if let Some(index) = self.tabs.iter().position(is_open) {
            return self.activate(index, window, cx);
        }
        let Some(source) = self.workspace.update(cx, |workspace, _| workspace.console_source(console)) else { return };
        match self.workspace.read(cx).store.load_console(console) {
            Ok(text) => self.open_document(source, Document::Console(console.clone()), text, window, cx),
            Err(error) => self.show(Err(error), cx),
        }
    }

    pub fn open_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let is_open = |tab: &Tab| matches!(tab, Tab::Console(tab) if tab.read(cx).path() == Some(&path));
        if let Some(index) = self.tabs.iter().position(is_open) {
            self.follow_files(window, cx);
            return self.activate(index, window, cx);
        }
        let source = self.current_source(cx).and_then(|id| self.workspace.read(cx).source(id)).cloned();
        let Some(source) = source else {
            return self.show(Err(DbError::query("Add a data source first, so that the file can run on it")), cx);
        };
        match SqlFile::open(path) {
            Ok((file, text)) => self.open_document(source, Document::File(file), text, window, cx),
            Err(error) => self.show(Err(error), cx),
        }
    }

    fn open_document(
        &mut self,
        source: DataSource,
        document: Document,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (workspace, id) = (self.workspace.clone(), source.id);
        let tab = cx.new(|cx| ConsoleTab::new(&workspace, source, document, text, window, cx));
        cx.subscribe_in(&tab, window, |app, _, action: &Action, window, cx| app.handle(action, window, cx)).detach();
        // The island for results appears with the first output.
        cx.observe(&tab, |_, _, cx| cx.notify()).detach();
        // Completion needs the structure, so load it along with the text.
        workspace.update(cx, |workspace, cx| workspace.ensure_loaded(id, cx));
        self.add_tab(Tab::Console(tab), window, cx);
    }

    /// Shows what other programs have written to the open files.
    fn follow_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for tab in &self.tabs {
            if let Tab::Console(tab) = tab {
                tab.update(cx, |tab, cx| tab.follow_file(window, cx));
            }
        }
    }

    fn open_table(
        &mut self,
        source: Uuid,
        schema: &str,
        table: &str,
        filter: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_open = |tab: &Tab| {
            let Tab::Table(tab) = tab else { return false };
            let tab = tab.read(cx);
            (tab.source.id, &*tab.schema, &*tab.table) == (source, schema, table)
        };
        if let Some(index) = self.tabs.iter().position(is_open) {
            if let (Tab::Table(tab), Some(filter)) = (&self.tabs[index], filter) {
                tab.update(cx, |tab, cx| tab.filter(filter, window, cx));
            }
            return self.activate(index, window, cx);
        }
        let workspace = self.workspace.read(cx);
        let Some((source, info)) = workspace.source(source).zip(workspace.table(source, schema, table)) else { return };
        let (source, info, schema) = (source.clone(), info.clone(), schema.to_owned());
        let workspace = self.workspace.clone();
        let tab = cx.new(|cx| TableTab::new(&workspace, source, schema, info, filter, window, cx));
        cx.subscribe_in(&tab, window, |app, _, action: &Action, window, cx| app.handle(action, window, cx)).detach();
        self.add_tab(Tab::Table(tab), window, cx);
    }

    fn open_keys(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let is_open = |tab: &Tab| matches!(tab, Tab::Redis(tab) if tab.read(cx).source.id == id);
        if let Some(index) = self.tabs.iter().position(is_open) {
            return self.activate(index, window, cx);
        }
        let Some(source) = self.workspace.read(cx).source(id).cloned() else { return };
        let workspace = self.workspace.clone();
        let tab = cx.new(|cx| RedisTab::new(&workspace, source, window, cx));
        cx.subscribe_in(&tab, window, |app, _, action: &Action, window, cx| app.handle(action, window, cx)).detach();
        self.add_tab(Tab::Redis(tab), window, cx);
    }

    fn show_status(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let is_open = |tab: &Tab| matches!(tab, Tab::Status(tab) if tab.read(cx).source.id == id);
        if let Some(index) = self.tabs.iter().position(is_open) {
            return self.activate(index, window, cx);
        }
        let Some(source) = self.workspace.read(cx).source(id).cloned() else { return };
        let workspace = self.workspace.clone();
        let tab = cx.new(|cx| StatusTab::new(&workspace, source, window, cx));
        cx.subscribe_in(&tab, window, |app, _, action: &Action, window, cx| app.handle(action, window, cx)).detach();
        self.add_tab(Tab::Status(tab), window, cx);
    }

    fn show_ddl(
        &mut self,
        source: Uuid,
        object: &DbObject,
        column: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self.tabs.iter().enumerate().find_map(|(index, tab)| match tab {
            Tab::Ddl(tab) => {
                let same = (tab.read(cx).source.id, &tab.read(cx).object) == (source, object);
                same.then(|| (index, tab.clone()))
            }
            _ => None,
        });
        if let Some((index, tab)) = open {
            // The object may have changed since then.
            tab.update(cx, |tab, cx| tab.load(column, window, cx));
            return self.activate(index, window, cx);
        }
        let Some(source) = self.workspace.read(cx).source(source).cloned() else { return };
        let (workspace, object) = (self.workspace.clone(), object.clone());
        let tab = cx.new(|cx| DdlTab::new(&workspace, source, object, column, window, cx));
        cx.subscribe_in(&tab, window, |app, _, action: &Action, window, cx| app.handle(action, window, cx)).detach();
        self.add_tab(Tab::Ddl(tab), window, cx);
    }

    fn show_diagram(
        &mut self,
        source: Uuid,
        schema: String,
        table: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scope = match table {
            Some(table) => Scope::Table { schema, table },
            None => Scope::Schema(schema),
        };
        let is_same = |tab: &Tab| match tab {
            Tab::Diagram(tab) => (tab.read(cx).source.id, &tab.read(cx).scope) == (source, &scope),
            _ => false,
        };
        if let Some(index) = self.tabs.iter().position(is_same) {
            return self.activate(index, window, cx);
        }
        let Some(source) = self.workspace.read(cx).source(source).cloned() else { return };
        let workspace = self.workspace.clone();
        let tab = cx.new(|cx| DiagramTab::new(&workspace, source, scope, cx));
        cx.subscribe_in(&tab, window, |app, _, action: &Action, window, cx| app.handle(action, window, cx)).detach();
        self.add_tab(Tab::Diagram(tab), window, cx);
    }

    /// New tabs open next to the active one, as in IntelliJ.
    fn add_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        let index = (self.active + 1).min(self.tabs.len());
        self.tabs.insert(index, tab);
        self.activate(index, window, cx);
    }

    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.active = index;
        match self.tabs.get(index) {
            Some(tab) => tab.focus(window, cx),
            None => self.focus.focus(window, cx),
        }
        cx.notify();
    }

    fn request_close(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(index) else { return };
        let Some(message) = tab.unsaved(cx) else { return self.close(index, window, cx) };
        let tab = tab.clone();
        self.confirm(Question { title: "Close Tab?", message, button: "Close" }, window, cx, move |app, window, cx| {
            let same = |other: &Tab| match (other, &tab) {
                (Tab::Console(a), Tab::Console(b)) => a == b,
                (Tab::Table(a), Tab::Table(b)) => a == b,
                (Tab::Ddl(a), Tab::Ddl(b)) => a == b,
                (Tab::Compare(a), Tab::Compare(b)) => a == b,
                (Tab::CompareRows(a), Tab::CompareRows(b)) => a == b,
                (Tab::Diagram(a), Tab::Diagram(b)) => a == b,
                (Tab::Redis(a), Tab::Redis(b)) => a == b,
                (Tab::Status(a), Tab::Status(b)) => a == b,
                _ => false,
            };
            if let Some(index) = app.tabs.iter().position(same) {
                app.close(index, window, cx);
            }
        });
    }

    fn close(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Tab::Console(tab) = &self.tabs[index]
            && let Err(error) = tab.update(cx, |tab, cx| tab.save_console(cx))
        {
            // The text is only in this tab, so a failed save has to keep it open.
            return self.show(Err(error), cx);
        }
        self.tabs.remove(index);
        if self.active > index || self.active == self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.activate(self.active, window, cx);
    }

    fn tabs_of(&self, source: Uuid, cx: &App) -> Vec<Tab> {
        self.tabs.iter().filter(|tab| tab.source(cx).id == source).cloned().collect()
    }

    fn close_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>, which: impl Fn(&Tab, &App) -> bool) {
        self.tabs.retain(|tab| !which(tab, cx));
        self.activate(self.active.min(self.tabs.len().saturating_sub(1)), window, cx);
    }

    // ------------------------------------------------------------------------
    // Closing the window
    // ------------------------------------------------------------------------

    fn save_consoles(&mut self, cx: &mut Context<Self>) -> Vec<DbError> {
        let consoles = self.tabs.iter().filter_map(|tab| match tab {
            Tab::Console(tab) => Some(tab.clone()),
            _ => None,
        });
        consoles.filter_map(|tab| tab.update(cx, |tab, cx| tab.save_console(cx)).err()).collect()
    }

    /// Saves what can be saved, and asks about the rest.
    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Bounds { origin, size } = window.window_bounds().get_bounds();
        let bounds = [origin.x, origin.y, size.width, size.height].map(f32::from);
        // Losing the window position is not worth a question.
        let _ = self.workspace.read(cx).store.save_window(&WindowState { bounds: Some(bounds), dark: self.dark });

        let failed = self.save_consoles(cx).into_iter().map(|e| format!("A console could not be saved: {}", e.message));
        let reasons: Vec<String> = failed.chain(self.tabs.iter().filter_map(|tab| tab.unsaved(cx))).collect();
        if self.quitting || reasons.is_empty() {
            return true;
        }
        if let Some(open) = self.quit_question.take() {
            window.close_dialog_by_id(open, cx);
        }
        let question = Question { title: "Quit?", message: reasons.join("\n"), button: "Quit" };
        self.quit_question = Some(self.confirm(question, window, cx, |app, _, cx| {
            app.quitting = true;
            cx.quit();
        }));
        false
    }

    // ------------------------------------------------------------------------
    // Shortcuts
    // ------------------------------------------------------------------------

    fn on_new_console(&mut self, _: &NewConsole, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(source) = self.current_source(cx) {
            self.handle(&Action::NewConsole(source), window, cx);
        }
    }

    fn on_close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        self.request_close(self.active, window, cx);
    }

    fn on_open_file(&mut self, _: &OpenFile, window: &mut Window, cx: &mut Context<Self>) {
        choose_file(window, cx, Self::open_file);
    }

    fn on_save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Tab::Console(tab)) = self.tabs.get(self.active) {
            tab.update(cx, |tab, cx| tab.save(window, cx));
        }
    }

    fn on_save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Tab::Console(tab)) = self.tabs.get(self.active).cloned() else { return };
        let name = match tab.read(cx).path().and_then(|path| path.file_name()) {
            Some(name) => name.to_string_lossy().into_owned(),
            None => format!("{}.sql", tab.read(cx).title()),
        };
        choose_new_file(&name, window, cx, move |app, path, window, cx| {
            match SqlFile::create(path.clone(), &tab.read(cx).text(cx)) {
                Ok(file) if tab.read(cx).path().is_some() => tab.update(cx, |tab, cx| tab.move_to(file, cx)),
                // A console stays what it is, and the file opens next to it.
                Ok(_) => app.open_file(path, window, cx),
                Err(error) => app.show(Err(error), cx),
            }
        });
    }

    /// Goes to the explorer, or hides it if the user is already there.
    fn on_toggle_explorer(&mut self, _: &ToggleExplorer, window: &mut Window, cx: &mut Context<Self>) {
        // Without a data source there is no tree to go to.
        let is_empty = self.workspace.read(cx).sources().is_empty();
        let show = !self.explorer_visible || !(is_empty || self.explorer.read(cx).has_focus(window));
        self.show_explorer(show, window, cx);
        if show && !is_empty {
            self.explorer.update(cx, |explorer, cx| explorer.focus(window, cx));
        }
    }

    fn show_explorer(&mut self, show: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.explorer_visible = show;
        // A hidden panel cannot keep the focus.
        if !show {
            self.activate(self.active, window, cx);
        }
        cx.notify();
    }

    fn on_go_to_name(&mut self, _: &GoToName, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let on_choose = Rc::new(cx.listener(|app, action: &Action, window, cx| app.handle(action, window, cx)));
        GoTo::open(&self.workspace.clone(), self.current_source(cx), on_choose, window, cx);
    }

    fn on_settings(&mut self, _: &OpenSettings, window: &mut Window, cx: &mut Context<Self>) {
        if !window.has_active_dialog(cx) {
            SettingsDialog::open(&self.workspace, self.current_source(cx), window, cx);
        }
    }

    fn on_templates(&mut self, _: &OpenTemplates, window: &mut Window, cx: &mut Context<Self>) {
        if !window.has_active_dialog(cx) {
            TemplatesDialog::open(&self.workspace, self.current_source(cx), None, window, cx);
        }
    }

    fn on_run(&mut self, _: &Run, window: &mut Window, cx: &mut Context<Self>) {
        match self.tabs.get(self.active) {
            Some(Tab::Console(tab)) => tab.update(cx, |tab, cx| tab.execute_or_submit(window, cx)),
            Some(Tab::Table(tab)) => tab.update(cx, |tab, cx| tab.submit(window, cx)),
            Some(Tab::CompareRows(tab)) => tab.update(cx, |tab, cx| tab.submit(window, cx)),
            Some(Tab::Redis(tab)) => tab.update(cx, |tab, cx| tab.submit(window, cx)),
            Some(Tab::Ddl(_) | Tab::Compare(_) | Tab::Diagram(_) | Tab::Status(_)) | None => {}
        }
    }

    fn on_explain(&mut self, _: &Explain, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Tab::Console(tab)) = self.tabs.get(self.active) {
            tab.update(cx, |tab, cx| tab.explain(false, window, cx));
        }
    }

    fn on_show_history(&mut self, _: &ShowHistory, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Tab::Console(tab)) = self.tabs.get(self.active) {
            tab.update(cx, |tab, cx| tab.show_history(window, cx));
        }
    }

    fn on_reload(&mut self, _: &Reload, window: &mut Window, cx: &mut Context<Self>) {
        match self.tabs.get(self.active) {
            Some(Tab::Table(tab)) => tab.update(cx, |tab, cx| tab.reload(window, cx)),
            Some(Tab::Ddl(tab)) => tab.update(cx, |tab, cx| tab.load(None, window, cx)),
            Some(Tab::Compare(tab)) => tab.update(cx, |tab, cx| tab.load(window, cx)),
            Some(Tab::CompareRows(tab)) => tab.update(cx, |tab, cx| tab.compare(window, cx)),
            Some(Tab::Diagram(tab)) => tab.update(cx, |tab, cx| tab.reload(cx)),
            Some(Tab::Redis(tab)) => tab.update(cx, |tab, cx| tab.reload(window, cx)),
            Some(Tab::Status(tab)) => tab.update(cx, |tab, cx| tab.reload(cx)),
            Some(Tab::Console(_)) | None => {}
        }
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let source = self.current_source(cx).and_then(|id| self.workspace.read(cx).source(id));
        let badge = source.map(|source| {
            h_flex()
                .justify_center()
                .size(px(20.))
                .rounded(px(5.))
                .bg(source.color.map_or(colors.accent, theme::source_color))
                .text_color(gpui_kit::white())
                .child(source.name.chars().next().unwrap_or('?').to_uppercase().to_string())
        });
        let title = source.map_or_else(|| NAME.to_owned(), |source| source.title());
        let dark = cx.theme().is_dark();
        let (icon, label) = if dark { (IconName::Sun, "Light Theme") } else { (IconName::Moon, "Dark Theme") };
        let theme = icon_button(icon, label, true, cx).on_click(cx.listener(move |app, _, _, cx| {
            app.dark = Some(!dark);
            theme::set_mode(if dark { ThemeMode::Light } else { ThemeMode::Dark }, cx);
        }));
        let name = h_flex().gap(px(8.)).font_weight(FontWeight::SEMIBOLD).children(badge).child(title);
        // On Linux the button of the title bar closes the window without asking.
        let close = cx.listener(|app, _, window, cx| {
            if app.may_close(window, cx) {
                window.remove_window();
            }
        });
        // Windows moves the window by itself where the title bar can be dragged, and keeps the
        // end of a click there. So this place must not count as a part of the bar.
        let settings = icon_button(IconName::Settings, "Settings", true, cx)
            .on_click(cx.listener(|app, _, window, cx| app.on_settings(&OpenSettings, window, cx)));
        let buttons = h_flex().mr(px(8.)).gap(px(4.)).occlude().child(theme).child(settings);
        TitleBar::new().h(TITLE_BAR_HEIGHT).on_close_window(close).child(name).child(buttons)
    }

    fn stripe(&self, cx: &mut Context<Self>) -> Div {
        let toggle = toggle_button(IconName::Database, "Database Explorer", self.explorer_visible, cx)
            .on_click(cx.listener(|app, _, window, cx| app.show_explorer(!app.explorer_visible, window, cx)));
        v_flex().w(STRIPE_WIDTH).flex_none().h_full().items_center().pt(px(4.)).child(toggle)
    }

    fn status_bar(&self, cx: &App) -> Div {
        let colors = palette(cx);
        let color = if self.status.is_error { colors.danger } else { colors.text_muted };
        let text = small_text(self.status.text.clone(), color).flex_1().min_w_0().truncate();
        let connection = self.tabs.get(self.active).map(|tab| tab.source(cx)).map(|source| {
            let place = match source.engine.is_file() {
                true => source.database.clone(),
                false if source.engine == Engine::DynamoDb => source.aws_place(),
                false if source.user.is_empty() => format!("{}:{}", source.host, source.port),
                false => format!("{}@{}:{}", source.user, source.host, source.port),
            };
            small_text(format!("{}  {place}", source.engine.label()), colors.text_muted)
        });
        h_flex().h(STATUS_BAR_HEIGHT).flex_none().px(px(14.)).gap(px(16.)).child(text).children(connection)
    }

    fn tab_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let tabs = self.tabs.iter().enumerate().map(|(index, item)| {
            let tint = item.source(cx).color.map_or(colors.text_muted, theme::source_color);
            let (title, selected) = (item.title(cx), index == self.active);
            let app = cx.weak_entity();
            let select = cx.listener(move |app, _, window, cx| app.activate(index, window, cx));
            let tab =
                tab(("tab", index).into(), item.icon(cx), tint, title.clone().into(), selected, cx).on_click(select);
            closable_tab(tab, &title, selected, cx, move |window, cx| {
                let _ = app.update(cx, |app, cx| app.request_close(index, window, cx));
            })
        });
        let tabs = tabs.collect::<Vec<_>>();
        toolbar(cx).id("tabs").h(TAB_BAR_HEIGHT).overflow_x_scroll().children(tabs)
    }

    fn editor_area(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let Some(tab) = self.tabs.get(self.active) else {
            return div().size_full().child(island(self.welcome(cx), cx)).into_any_element();
        };
        // The result area is an island of its own below the editor.
        let (content, output) = match tab {
            Tab::Console(tab) => {
                let output = tab.read(cx).output.clone();
                let has_output = !output.read(cx).is_empty();
                (tab.clone().into_any_element(), has_output.then_some(output))
            }
            Tab::Table(tab) => (tab.clone().into_any_element(), None),
            Tab::Ddl(tab) => (tab.clone().into_any_element(), None),
            Tab::Compare(tab) => (tab.clone().into_any_element(), None),
            Tab::CompareRows(tab) => (tab.clone().into_any_element(), None),
            Tab::Diagram(tab) => (tab.clone().into_any_element(), None),
            Tab::Redis(tab) => (tab.clone().into_any_element(), None),
            Tab::Status(tab) => (tab.clone().into_any_element(), None),
        };
        let content = v_flex().size_full().child(self.tab_bar(cx)).child(div().flex_1().min_h_0().child(content));
        let Some(output) = output else {
            return div().size_full().child(island(content, cx)).into_any_element();
        };
        let output = div().size_full().pt(ISLAND_GAP).child(island(output, cx));
        v_resizable("editor-split")
            .child(resizable_panel().size_range(px(160.)..px(4000.)).child(island(content, cx)))
            .child(resizable_panel().size(px(340.)).size_range(px(120.)..px(2000.)).child(output))
            .into_any_element()
    }

    /// What to do next, shown while no tab is open.
    fn welcome(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let lines = v_flex().size_full().items_center().justify_center().gap(px(10.)).text_color(colors.text_muted);
        if self.current_source(cx).is_none() {
            let explorer = self.explorer.downgrade();
            let add = Button::new("welcome-source").label("New Data Source");
            let add = opens_menu(add, move |menu, _, _| new_source_menu(menu, emit_from(explorer.clone())));
            return lines.child("Add a data source to start").child(add);
        }
        let with_key = |link: AnyElement, command| {
            let key = settings::shortcut(command, cx).map(|key| div().text_size(SMALL_TEXT).child(key));
            h_flex().gap(px(8.)).child(link).children(key)
        };
        let console = text_button("welcome-console", "New Query Console", colors.link)
            .on_click(cx.listener(|app, _, window, cx| app.on_new_console(&NewConsole, window, cx)));
        let go_to = text_button("welcome-go-to", "Go to a Table by Name", colors.link)
            .on_click(cx.listener(|app, _, window, cx| app.on_go_to_name(&GoToName, window, cx)));
        let open = text_button("welcome-open", "Open SQL File", colors.link)
            .on_click(cx.listener(|app, _, window, cx| app.on_open_file(&OpenFile, window, cx)));
        lines
            .child(with_key(console.into_any_element(), "console.new"))
            .child(with_key(go_to.into_any_element(), "go-to"))
            .child(with_key(open.into_any_element(), "file.open"))
            .child("Double-click a table to see its data")
    }
}

impl Render for MainWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let explorer = div().size_full().pr(ISLAND_GAP).child(island(self.explorer.clone(), cx));
        let panels = h_resizable("window-split")
            .child(
                resizable_panel()
                    .visible(self.explorer_visible)
                    .size(px(300.))
                    .size_range(px(180.)..px(600.))
                    .fixed()
                    .child(explorer),
            )
            .child(resizable_panel().child(self.editor_area(cx)));
        let center = h_flex()
            .items_stretch()
            .flex_1()
            .min_h_0()
            .pr(ISLAND_GAP)
            .child(self.stripe(cx))
            .child(div().flex_1().min_w_0().h_full().child(panels));
        v_flex()
            .id("main-window")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(cx.listener(Self::on_new_console))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_open_file))
            .on_action(cx.listener(Self::on_save))
            .on_action(cx.listener(Self::on_save_as))
            .on_action(cx.listener(Self::on_toggle_explorer))
            .on_action(cx.listener(Self::on_go_to_name))
            .on_action(cx.listener(Self::on_settings))
            .on_action(cx.listener(Self::on_templates))
            .on_action(cx.listener(Self::on_run))
            .on_action(cx.listener(Self::on_explain))
            .on_action(cx.listener(Self::on_show_history))
            .on_action(cx.listener(Self::on_reload))
            .size_full()
            .bg(colors.frame)
            .text_color(colors.text)
            .text_size(TEXT)
            .child(self.title_bar(cx))
            .child(center)
            .child(self.status_bar(cx))
    }
}
