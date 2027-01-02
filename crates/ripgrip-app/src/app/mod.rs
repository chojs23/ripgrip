//! The main window: title bar, panels, tabs and status bar.

mod bookmarks;
mod commands;
mod compare_results;
mod compare_texts;
mod ddl;
mod ddl_files;
mod find_in_files;
mod groups;
mod help;
pub mod macros;
mod main_menu;
mod marks;
mod modes;
mod navigate;
mod open_result;
mod outline;
mod panels;
mod paths;
mod places;
mod portable;
mod sources;
mod status_bar;
mod tab;
mod tab_area;
mod tabs;
mod text_size;
mod virtual_objects;
mod waiting;
mod windows;

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use gpui_kit::{
    AnyElement, AnyWindowHandle, App, Axis, Bounds, Context, Div, Entity, EntityId, FocusHandle, FontWeight,
    MouseButton, NavigationDirection, Pixels, QuitMode, Rems, Subscription, SystemNotificationResponse, Task,
    TitlebarOptions, WeakEntity, WeakFocusHandle, Window, WindowBounds, WindowDecorations, WindowOptions,
    assets::IconName,
    component::{
        ActiveTheme as _, TitleBar, WindowExt as _, button::Button, dialog::DialogId, h_flex, input::Redo, v_flex,
    },
    div, point,
    prelude::*,
    px, size,
};
use ripgrip_db::{
    Affected, Console, Credentials, DataSource, DbError, DbObject, Ended, Engine, ErrorKind, ForeignKey, ListedSource,
    Look, ObjectKind, Outcome, Panel, PanelLayout, PasswordFile, RunScope, SavedTab, Secret, SecretStore, Settings,
    Side, SourceChange, SourceStep, Store, TabContent, Table, TableKind, WindowState,
    change::{self, Item},
    csv_table::is_csv,
    edit::EditTarget,
    export::{FileFormat, Format},
    export_options::ExportOptions,
    export_tables::TablesExport,
    related::ChosenRows,
    source_folders,
};
use uuid::Uuid;

pub use commands::{
    Back, CheckForUpdates, CloseTab, Explain, FindInData, NewConsole, OpenCsvFormats, OpenMcpServer, Reload,
    RestartToUpdate, Save, ShowProblems,
};
pub use find_in_files::Subject;
use paths::is_parquet;
pub use paths::{files_in_urls, grant_wishes};
pub use windows::Windows;

use crate::{
    action::{Action, CopiedResult, Status, grouped},
    app::bookmarks::{BookmarkList, Bookmarks},
    app::{
        commands::{
            ChangeWindow, ChooseRun, CloseAllTabs, CloseOtherTabs, CompareWith, FindCommand, Forward, GoToName, Hide,
            HideOthers, LastEdit, MENUS_IN_WINDOW, Minimize, MoveToNextSplit, NextSplit, NextTab, OpenFile,
            OpenSettings, OpenTemplates, PasteEarlier, PinTab, PreviousSplit, PreviousTab, Quit, ReopenTab,
            ResultsInEditor, Run, RunFiles, SaveAs, SelectInExplorer, ShowHistory, ShowRecent, ShowVersions,
            SplitAndMoveDown, SplitAndMoveRight, SplitDown, SplitRight, SwitchTab, TurnSplit, UndoChanges, Unsplit,
            UnsplitAll, Zoom, commands, menus,
        },
        find_in_files::Within,
        groups::{Tabs, Which},
        main_menu::MainMenu,
        modes::Focused,
        outline::Outline,
        places::Places,
        tab::Tab,
        tab_area::Held,
        text_size::Wheel,
    },
    backend::{Backend, Work},
    choice_list, clips,
    cloud_dialog::CloudDialog,
    columns_dialog,
    compare_rows_tab::CompareRowsTab,
    compare_tab::CompareTab,
    connections_dialog::ConnectionsDialog,
    console::ConsoleTab,
    console_session::Sessions,
    copy_dialog::CopyForm,
    csv_styles_dialog::CsvStylesDialog,
    csv_tab::CsvTab,
    data_search_tab::{DataSearchTab, SearchScope},
    data_view,
    debug_tab::{Debug, DebugTab},
    diff_dialog,
    dump_dialog::{DumpForm, file_name},
    editor,
    explorer::{self, Explorer, emit_from, new_source_menu},
    export_tables_dialog::ExportTablesForm,
    files::{SqlFile, choose_file, choose_files, choose_folder, choose_new_file},
    files_panel::{self, FilesPanel},
    generate_dialog::GenerateForm,
    go_to::{self, Scope},
    grants_dialog::GrantsForm,
    grid,
    import_dialog::ImportForm,
    import_documents_dialog::ImportDocumentsForm,
    import_new_dialog::ImportNewForm,
    key_folders,
    keys::{self, bind},
    language::{self, counted, tr},
    mcp_server::{McpDialog, McpServer},
    memory_tab::MemoryTab,
    notifications::Notifications,
    object_dialogs::{MigrationForm, NameForm, Removal, RemoveForm},
    output_panel::OutputPanel,
    peek,
    place::Place,
    related_dialog::RelatedDialog,
    roles_dialog::RolesForm,
    script_dialog::{ScriptForm, files_name},
    search_list,
    settings::{self, settings},
    settings_dialog::SettingsDialog,
    source_dialog::{self, Confirmed, OnConfirm, PasswordPrompt, SourcesDialog, ask_about_key, kind_name, source_icon},
    statement_list::{self, StatementList},
    table_dialog::TableForm,
    tasks::Tasks,
    templates_dialog::TemplatesDialog,
    theme::{self, SMALL_TEXT, TEXT, TITLE_BAR_HEIGHT, dp, palette},
    tool_dialog::ToolForm,
    undo_tab::UndoTab,
    updates::Updates,
    virtual_key_dialog::KeyForm,
    widgets::{Question, ask, icon_button, opens_menu, small_text, tell, text_button, toolbar_separator},
    work_dialog::Done,
    workspace::{Part, TableName, Workspace},
};

pub const NAME: &str = "ripgrip";
const STATUS_TIME: Duration = Duration::from_secs(8);
const CONTEXT: &str = "MainWindow";
/// In percent.
pub const ZOOMS: [u32; 11] = [70, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300];
const STATUS_BAR_HEIGHT: Rems = dp(30.);
const TAB_BAR_HEIGHT: Rems = dp(38.);

/// Sets up everything that is shared by all windows. Call this once.
pub fn init(cx: &mut App) {
    theme::add_fonts(cx);
    gpui_kit::init(cx);
    theme::install(cx);
    grid::bind_keys(cx);
    data_view::bind_keys(cx);
    editor::bind_keys(cx);
    explorer::bind_keys(cx);
    key_folders::bind_keys(cx);
    search_list::bind_keys(cx);
    statement_list::bind_keys(cx);
    choice_list::bind_keys(cx);
    columns_dialog::bind_keys(cx);
    peek::bind_keys(cx);
    diff_dialog::bind_keys(cx);
    go_to::bind_keys(cx);
    outline::bind_keys(cx);
    bookmarks::bind_keys(cx);
    files_panel::bind_keys(cx);
    panels::bind_keys(cx);
    macros::init(cx);
    bind("secondary-q", Quit, None, cx);
    // The library only has Ctrl+Y for this outside of macOS, and that deletes a line in the keymap
    // of DataGrip.
    bind("secondary-shift-z", Redo, Some("Input"), cx);
    if cfg!(target_os = "macos") {
        bind("cmd-h", Hide, None, cx);
        bind("cmd-alt-h", HideOthers, None, cx);
        bind("cmd-m", Minimize, Some(CONTEXT), cx);
        cx.on_action(|_: &Hide, cx| cx.hide());
        cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    }
    let commands = [commands(), explorer::commands(), editor::commands(), grid::commands()];
    keys::install(commands.into_iter().flatten().collect(), cx);
    cx.on_system_notification_response(|response, cx| answer(&response, cx));
    // The menus show the shortcuts and the language, as they are at that time.
    settings::on_change(cx, renew_menus);
    settings::apply(Settings::default(), cx);
}

/// The user has clicked a notification of the system.
pub fn answer(response: &SystemNotificationResponse, cx: &mut App) {
    if let Some(origin) = Tasks::told(response, cx) {
        cx.activate(true);
        MainWindow::go_to_origin(origin, cx);
    }
}

fn renew_menus(cx: &mut App) {
    cx.set_menus(menus());
}

/// The window, once the system has made it.
pub type Opened = Task<gpui_kit::Result<(AnyWindowHandle, Entity<MainWindow>)>>;

/// Opens the main window. The app ends when it is closed.
pub fn open_window(store: Store, secrets: Arc<dyn SecretStore>, cx: &mut App) -> std::io::Result<Opened> {
    let backend = Backend::new(secrets)?;
    backend.use_password_file(PasswordFile::usual());
    let saved = store.load_window();
    if let (Some(dark), Ok(settings)) = (saved.dark, store.load_settings()) {
        let look = if dark { Look::Dark } else { Look::Light };
        // Not worth more than an attempt. The user can choose it again.
        let _ = store.save_settings(&Settings { look, ..settings });
    }
    let saved_bounds = saved
        .bounds
        .map(|[x, y, width, height]| Bounds { origin: point(px(x), px(y)), size: size(px(width), px(height)) });
    // The display it was on may be gone.
    let visible = saved_bounds.filter(|bounds| cx.displays().iter().any(|d| d.bounds().intersects(bounds)));
    let bounds = visible.unwrap_or_else(|| Bounds::centered(None, size(px(1280.), px(820.)), cx));
    cx.set_quit_mode(QuitMode::LastWindowClosed);
    Ok(gpui_kit::open_window(window_options(bounds), cx, move |window, cx| {
        cx.new(|cx| MainWindow::new(store, backend, window, cx))
    }))
}

fn window_options(bounds: Bounds<Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(600.), px(400.))),
        app_id: Some(NAME.into()),
        // On Linux the window manager would draw a second title bar above ours.
        window_decorations: Some(WindowDecorations::Client),
        titlebar: Some(TitlebarOptions {
            title: Some(NAME.into()),
            traffic_light_position: Some(point(px(13.), px(13.))),
            ..TitleBar::title_bar_options()
        }),
        ..TitleBar::window_options()
    }
}

/// What all windows have in common. The panels among it are in the main window.
#[derive(Clone)]
struct Shared {
    workspace: Entity<Workspace>,
    explorer: Entity<Explorer>,
    files: Entity<FilesPanel>,
    notifications: Entity<Notifications>,
}

/// The window with the panels, or one next to it that has only tabs.
pub struct MainWindow {
    handle: AnyWindowHandle,
    is_main: bool,
    pub workspace: Entity<Workspace>,
    explorer: Entity<Explorer>,
    files: Entity<FilesPanel>,
    bookmarks: Entity<BookmarkList>,
    structure: Entity<Outline>,
    output: Entity<OutputPanel>,
    problems: Entity<Outline>,
    notifications: Entity<Notifications>,
    /// Whether the menus are in this window.
    pub(crate) has_menu: bool,
    main_menu: Option<MainMenu>,
    panels: PanelLayout,
    /// What was open before all panels were hidden at once.
    hidden_panels: Vec<Panel>,
    focused: Option<Focused>,
    wheel: Wheel,
    tabs: Tabs,
    held: Option<Held>,
    clicked_tab: Option<EntityId>,
    places: Places,
    status: Status,
    /// Clears the status later. Dropping it cancels that.
    status_timer: Option<Task<()>>,
    /// Has the focus while there is no tab, so that shortcuts still work.
    focus: FocusHandle,
    /// What had the focus before the dialogs that are open.
    last_focus: Option<WeakFocusHandle>,
    password_prompt: WeakEntity<PasswordPrompt>,
    /// Lives as long as the question about the key of an SSH server.
    key_question: std::rc::Weak<()>,
    sources_dialog: WeakEntity<SourcesDialog>,
    quit_question: Option<DialogId>,
    /// The user agreed to lose what is not saved.
    quitting: bool,
    /// Whether the new version starts when the user has agreed to quit.
    updates_at_end: bool,
    _subscriptions: Vec<Subscription>,
}

impl MainWindow {
    pub fn new(store: Store, backend: Backend, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = store.load_settings();
        let panels = store.load_window().panels;
        let bookmarks = Bookmarks::load(&store, cx);
        let (mut workspace, error) = Workspace::open(store, backend.clone());
        let error = error.or(settings.as_ref().err().cloned()).or(bookmarks.err());
        settings::apply(settings.unwrap_or_default(), cx);
        backend.use_proxy(settings::settings(cx).proxy.clone());
        settings::on_change(cx, move |cx| backend.use_proxy(settings::settings(cx).proxy.clone()));
        let workspace = cx.new(|cx| {
            workspace.follow_connections(cx);
            workspace
        });
        McpServer::follow(&workspace, cx);
        Updates::follow(&workspace, cx);
        let explorer = cx.new(|cx| Explorer::new(&workspace, window, cx));
        let files = cx.new(|cx| FilesPanel::new(&workspace, cx));
        let shared = Shared { workspace, explorer, files, notifications: cx.new(Notifications::new) };
        let mut app = Self::with(shared, true, window, cx);
        app.panels = panels;
        if let Some(error) = error {
            let text = tr!("Saved data could not be loaded: {error}", error = language::message(&error.message));
            app.say(Status { text, is_error: true }, cx);
        }
        app.has_menu = MENUS_IN_WINDOW;
        app._subscriptions.extend([
            cx.subscribe_in(&app.explorer, window, |app, _, action: &Action, window, cx| {
                app.handle(action, window, cx);
            }),
            cx.subscribe_in(&app.notifications, window, |app, _, action: &Action, window, cx| {
                app.handle(action, window, cx);
            }),
            cx.subscribe_in(&app.files, window, |app, _, action: &Action, window, cx| {
                app.handle(action, window, cx);
            }),
            cx.subscribe_in(&app.bookmarks, window, |app, _, action: &Action, window, cx| {
                app.handle(action, window, cx);
            }),
            cx.subscribe_in(&app.structure, window, |app, _, action: &Action, window, cx| {
                app.handle(action, window, cx);
            }),
            cx.subscribe_in(&app.output, window, |app, _, action: &Action, window, cx| {
                app.handle(action, window, cx);
            }),
            cx.subscribe_in(&app.problems, window, |app, _, action: &Action, window, cx| {
                app.handle(action, window, cx);
            }),
            cx.observe_window_appearance(window, |_, _, cx| theme::apply(&settings::settings(cx).clone(), cx)),
        ]);

        let (entity, handle) = (cx.weak_entity(), app.handle);
        let end = move |updates: bool, cx: &mut App| {
            let app = entity.clone();
            // While an action is handled, its window cannot be updated.
            cx.defer(move |cx| {
                let quit = handle.update(cx, |_, window, cx| {
                    app.update(cx, |app, cx| {
                        let may_close = app.may_close(window, cx);
                        // The question can still be open. This is what happens after a yes.
                        app.updates_at_end = updates;
                        may_close
                    })
                });
                if let Ok(Ok(true)) = quit {
                    Self::end(updates, cx);
                }
            });
        };
        let update = end.clone();
        App::on_action(cx, move |_: &Quit, cx| end(false, cx));
        App::on_action(cx, move |_: &RestartToUpdate, cx| update(true, cx));
        app.restore_tabs(window, cx);
        app
    }

    fn with(shared: Shared, is_main: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Shared { workspace, explorer, files, notifications } = shared;
        let subscriptions = vec![
            // The control that had the focus may go away, such as a menu that opened a
            // dialog. Shortcuts only work while something in the window has the focus.
            cx.on_focus_lost(window, |app, window, cx| {
                if !window.has_active_dialog(cx) {
                    let before = app.last_focus.as_ref().and_then(WeakFocusHandle::upgrade);
                    match before.filter(|focus| focus.is_rendered(window)) {
                        Some(focus) => focus.focus(window, cx),
                        None => app.focus_tab(window, cx),
                    }
                }
            }),
            cx.observe_in(&workspace, window, |app, _, window, cx| {
                app.wake(window, cx);
                cx.notify();
            }),
            cx.subscribe_in(&workspace, window, |app, _, action: &Action, window, cx| {
                if app.is_in_front(cx) {
                    app.handle(action, window, cx);
                }
            }),
            cx.observe_window_activation(window, |app, window, cx| {
                if window.is_window_active() {
                    if let Some(tab) = app.tabs.active().and_then(|tab| tab.saved(cx)) {
                        Windows::visited(&tab, cx);
                    }
                    app.follow_files(window, cx);
                    app.workspace.update(cx, |workspace, cx| workspace.follow_files(cx));
                    app.files.update(cx, |files, cx| files.refresh(cx));
                }
            }),
            cx.observe_window_bounds(window, |app, window, cx| {
                app.save_bounds(window.window_bounds().get_bounds(), cx);
            }),
            cx.observe_global::<Tasks>(|_, cx| cx.notify()),
            cx.observe_global::<Sessions>(|_, cx| cx.notify()),
            cx.observe_global::<McpServer>(|_, cx| cx.notify()),
            cx.observe_global::<Updates>(|_, cx| cx.notify()),
            cx.observe_global::<Bookmarks>(|app, cx| app.mark_lines(cx)),
            cx.on_app_quit(|app, cx| {
                let _ = app.save_consoles(cx);
                app.keep_unsaved_files(cx);
                app.save_tabs(cx);
                let _ = Bookmarks::save(cx);
                app.workspace.read(cx).backend.end_debugging();
                log::info!("the app ends");
                async {}
            }),
        ];
        let app = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            app.update(cx, |app, cx| app.may_close(window, cx)).unwrap_or(true)
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let app = Self {
            handle: window.window_handle(),
            is_main,
            bookmarks: cx.new(|cx| BookmarkList::new(&workspace, cx)),
            workspace,
            explorer,
            files,
            structure: cx.new(|cx| Outline::new(Panel::Structure, cx)),
            output: cx.new(OutputPanel::new),
            problems: cx.new(|cx| Outline::new(Panel::Problems, cx)),
            notifications,
            has_menu: false,
            main_menu: None,
            panels: PanelLayout::default(),
            hidden_panels: Vec::new(),
            focused: None,
            wheel: Wheel::default(),
            tabs: Tabs::default(),
            held: None,
            clicked_tab: None,
            places: Places::default(),
            status: Status::default(),
            status_timer: None,
            focus,
            last_focus: None,
            password_prompt: WeakEntity::new_invalid(),
            key_question: std::rc::Weak::new(),
            sources_dialog: WeakEntity::new_invalid(),
            quit_question: None,
            quitting: false,
            updates_at_end: false,
            _subscriptions: subscriptions,
        };
        Windows::add(&app, cx.weak_entity(), window.window_bounds().get_bounds(), cx);
        app
    }

    fn shared(&self) -> Shared {
        Shared {
            workspace: self.workspace.clone(),
            explorer: self.explorer.clone(),
            files: self.files.clone(),
            notifications: self.notifications.clone(),
        }
    }

    /// The table in the active tab.
    #[cfg(test)]
    pub fn open_table_tab(&self) -> Option<&Entity<crate::table_tab::TableTab>> {
        match self.tabs.active()? {
            Tab::Table(tab) => Some(tab),
            _ => None,
        }
    }

    /// The data source of the open tab, or else the one that is selected in the tree.
    fn current_source(&self, cx: &App) -> Option<Uuid> {
        let open = self.tabs.active().map(|tab| tab.source(cx).id);
        let selected = || self.explorer.read(cx).current_source();
        open.or_else(selected).or_else(|| self.workspace.read(cx).sources().first().map(|s| s.id))
    }

    fn show(&mut self, result: ripgrip_db::Result<()>, cx: &mut Context<Self>) {
        if let Err(DbError { message, kind, .. }) = result {
            if kind == ErrorKind::Io {
                log::warn!("{message}");
            }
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
        self.status = Status { text: language::message(&status.text).into_owned(), ..status };
        self.notifications.update(cx, |notifications, cx| notifications.add(self.status.clone(), cx));
        cx.notify();
    }

    // ------------------------------------------------------------------------
    // Actions
    // ------------------------------------------------------------------------

    /// Runs `then` once the columns of these tables are there. If they are already, it does not, and returns `false`.
    fn wait_for_tables(
        &mut self,
        source: Uuid,
        tables: BTreeSet<TableName>,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> bool {
        let waiting = self.workspace.update(cx, |workspace, cx| workspace.wait_for_tables(source, tables, cx));
        let Some(waiting) = waiting else { return false };
        cx.spawn_in(window, async move |app, cx| {
            // The workspace tells about an error.
            if let Ok(Ok(())) = waiting.await {
                let _ = app.update_in(cx, then);
            }
        })
        .detach();
        true
    }

    fn handle(&mut self, action: &Action, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(action) = self.workspace.read(cx).at_origin(action) {
            return self.handle(&action, window, cx);
        }
        if let Some((source, tables)) = action.tables() {
            let action = action.clone();
            let again = move |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                app.handle(&action, window, cx);
            };
            if self.wait_for_tables(source, tables, window, cx, again) {
                return;
            }
        }
        let source = |id: &Uuid| self.workspace.read(cx).source(*id).cloned();
        match action {
            Action::NewSource(engine) => {
                let folder = self.explorer.read(cx).current_folder(cx);
                let source = DataSource { folder, ..DataSource::new(*engine) };
                self.show_sources(vec![source], None, window, cx);
            }
            Action::NewJoiningSource => {
                let folder = self.explorer.read(cx).current_folder(cx);
                let source = DataSource { folder, ..DataSource::joining("") };
                self.show_sources(vec![source], None, window, cx);
            }
            Action::NewFilesSource => {
                let explorer = self.explorer.read(cx);
                let (folder, selected) = (explorer.current_folder(cx), explorer.current_source());
                let engine = selected.as_ref().and_then(source).map(|source| source.engine);
                let engine = engine.filter(|engine| engine.is_relational()).unwrap_or(Engine::Postgres);
                self.show_sources(vec![DataSource { folder, ..DataSource::of_files(engine) }], None, window, cx);
            }
            Action::FindInCloud(id) => {
                let account = id.as_ref().and_then(source).unwrap_or_else(|| DataSource::new(Engine::DynamoDb));
                let app = cx.weak_entity();
                let add = move |sources, window: &mut Window, cx: &mut App| {
                    let _ = app.update(cx, |app, cx| app.add_sources(sources, window, cx));
                };
                CloudDialog::open(account, &self.workspace, add, window, cx);
            }
            Action::ImportConnections => {
                let app = cx.weak_entity();
                let import = move |connections, window: &mut Window, cx: &mut App| {
                    let _ = app.update(cx, |app, cx| app.import_connections(connections, window, cx));
                };
                ConnectionsDialog::open(&self.workspace, import, window, cx);
            }
            Action::CopySources(ids) => self.copy_sources(ids, cx),
            Action::PasteSources => self.paste_sources(window, cx),
            Action::ColorSources { sources, color } => {
                let saved = self.workspace.update(cx, |workspace, cx| workspace.color(sources, *color, cx));
                self.show(saved, cx);
            }
            Action::MoveSources { moved, folder, before } => {
                self.arrange_sources(|lines| source_folders::move_to(lines, moved, folder, *before), cx);
            }
            Action::ShiftSources { moved, up } => {
                self.arrange_sources(|lines| source_folders::shift(lines, moved, *up), cx);
            }
            Action::NewSourceFolder => self.new_source_folder(window, cx),
            Action::MoveToNewFolder(moved) => self.move_to_new_folder(moved.clone(), window, cx),
            Action::RenameSourceFolder(folder) => self.rename_source_folder(folder, window, cx),
            Action::DissolveSourceFolder(folder) => {
                let to = source_folders::parent(folder);
                self.arrange_sources(|lines| source_folders::rename_folder(lines, folder, to), cx);
            }
            Action::EditSource(id) => self.show_sources(Vec::new(), Some(*id), window, cx),
            Action::DuplicateSource(id) => {
                if let Some(source) = source(id) {
                    let copy = source_dialog::copy_of(&source, &self.workspace.read(cx).backend);
                    self.show_sources(vec![copy], None, window, cx);
                }
            }
            Action::RemoveSources(ids) => {
                let tabs = self.tabs.iter().filter(|tab| ids.contains(&tab.source(cx).root()));
                let unsaved: String = tabs.filter_map(|tab| tab.unsaved(cx)).map(|text| format!("\n{text}")).collect();
                let names: Vec<String> = ids.iter().filter_map(source).map(|source| source.name).collect();
                let (title, message) = match &names[..] {
                    [] => return,
                    [name] => (
                        tr!("Remove Data Source?"),
                        tr!(
                            "{name} is removed with its passwords and query history. The database does not change.{unsaved}",
                            name,
                            unsaved
                        ),
                    ),
                    names => (
                        tr!("Remove Data Sources?"),
                        tr!(
                            "Their passwords and query history are removed too. The databases do not change.\n\n{names}{unsaved}",
                            names = names.join("\n"),
                            unsaved
                        ),
                    ),
                };
                let (question, ids) = (Question { title, message, button: tr!("Remove") }, ids.clone());
                self.confirm(question, window, cx, move |app, window, cx| {
                    ids.iter().for_each(|id| app.remove_source(*id, window, cx));
                });
            }
            Action::GoTo(origin) => Self::go_to_origin(*origin, cx),
            Action::ShowSource(id) => {
                self.workspace.update(cx, |workspace, cx| workspace.ensure_loaded(*id, cx));
                self.show_panel(Panel::Explorer, true, window, cx);
                self.explorer.update(cx, |explorer, cx| {
                    explorer.select_source(*id, window, cx);
                    explorer.focus(window, cx);
                });
            }
            Action::RefreshSchema { source, schema } => self.refresh_schema(*source, schema, cx),
            Action::RefreshTables { source, tables } => {
                self.workspace.update(cx, |workspace, cx| workspace.load_tables(*source, tables.clone(), cx));
            }
            Action::Redefined { source, object, note } => {
                let status = match note {
                    Some(note) => Status { text: language::message(note).into_owned(), is_error: true },
                    None => Status { text: tr!("{name} changed", name = object.name), is_error: false },
                };
                self.say(status, cx);
                self.refresh_schema(*source, &object.schema, cx);
                self.reload_ddl(*source, vec![object.clone()], window, cx);
            }
            Action::Refresh(id) => self.workspace.update(cx, |workspace, cx| workspace.refresh_all(*id, cx)),
            Action::Disconnect(ids) => self.disconnect(ids.clone(), window, cx),
            Action::NewConsole(id) => {
                let Some(source) = source(id) else { return };
                match self.workspace.update(cx, |workspace, cx| workspace.new_console(&source, cx)) {
                    Ok(console) => self.handle(&Action::OpenConsole(console), window, cx),
                    Err(error) => self.show(Err(error), cx),
                }
            }
            Action::NewQuery { source, sql } => _ = self.new_query(*source, sql, window, cx),
            Action::RenameConsole(console) => self.rename_console(console, window, cx),
            Action::DeleteConsoles(consoles) => {
                let (title, message) = match &consoles[..] {
                    [console] => {
                        (tr!("Delete Console?"), tr!("The file {name}.sql is deleted for good.", name = console.name))
                    }
                    all => (
                        tr!("Delete Consoles?"),
                        tr!("The files of {consoles} are deleted for good.", consoles = counted(all.len(), "console")),
                    ),
                };
                let (question, consoles) = (Question { title, message, button: tr!("Delete") }, consoles.clone());
                self.confirm(question, window, cx, move |app, window, cx| {
                    consoles.iter().for_each(|console| app.delete_console(console, window, cx));
                });
            }
            Action::OpenConsole(_)
            | Action::OpenTable { .. }
            | Action::OpenKeys(_)
            | Action::ShowStatus(_)
            | Action::CheckUp(_)
            | Action::ShowChannels(_)
            | Action::ShowDiagram { .. } => {
                if let Some(wanted) = self.wanted(action, cx) {
                    self.open(wanted, window, cx);
                }
            }
            Action::OpenFile(path) => self.open_file(path.clone(), window, cx),
            Action::QueryFiles(paths) => self.query_files(paths, window, cx),
            Action::EditFile { path, as_table } => self.edit_file(path, *as_table, window, cx),
            Action::FindInFolder(folder) => {
                self.find_in_files(Some(Within::Folder(folder.clone())), false, None, window, cx);
            }
            Action::FindUsages(subject) => {
                self.find_in_files(Some(Within::Everywhere), false, Some(subject.clone()), window, cx);
            }
            Action::CompareFile(path) => {
                self.with_file(path, window, cx, |app, window, cx| app.on_compare_with(&CompareWith, window, cx));
            }
            Action::ShowVersions(path) => {
                self.with_file(path, window, cx, |app, window, cx| app.on_show_versions(&ShowVersions, window, cx));
            }
            Action::FileMoved { from, to } => self.file_moved(from, to, window, cx),
            Action::SetFileSource { path, target } => self.set_file_source(path, target.clone(), window, cx),
            Action::OpenBookmark(bookmark) => self.go_to_bookmark(bookmark, window, cx),
            Action::OpenAgain(saved) => {
                self.open(saved.clone(), window, cx);
            }
            Action::Command(id) => {
                if let Some(command) = keys::commands(cx).iter().find(|command| command.id == *id) {
                    window.dispatch_action(command.action().boxed_clone(), cx);
                }
            }
            Action::ShowSetting(id) => self.show_settings(Some(id), window, cx),
            Action::Jumped(from) => self.jumped(*from, cx),
            Action::ShowInFile { source, object } => self.show_in_file(*source, object, true, window, cx),
            Action::WriteFiles { source, changes } => self.write_files(*source, changes.clone(), window, cx),
            Action::DumpToFiles { source, schema } => {
                let (source, schema) = (*source, schema.clone());
                choose_folder(window, cx, move |app, folder, window, cx| {
                    app.dump_to_files(source, schema, folder, window, cx);
                });
            }
            Action::Preview(action) => {
                if let Action::ShowInFile { source, object } = &**action {
                    return self.show_in_file(*source, object, false, window, cx);
                }
                if let Some(wanted) = self.wanted(action, cx) {
                    self.open(SavedTab { preview: true, ..wanted }, window, cx);
                }
            }
            Action::OpenBeside(action) => {
                if let Some(wanted) = self.wanted(action, cx) {
                    self.open_beside(wanted, window, cx);
                }
            }
            Action::ShowDdl { object, column, .. } => {
                let Some(wanted) = self.wanted(action, cx) else { return };
                let was_open = self.open(wanted, window, cx);
                if let Some(Tab::Ddl(tab)) = self.tabs.active()
                    && tab.read(cx).object == *object
                {
                    tab.update(cx, |tab, cx| match was_open {
                        // The object may have changed since then.
                        true => tab.follow(column.clone(), window, cx),
                        false => tab.column = column.clone(),
                    });
                }
            }
            Action::TakeDdl { source, objects, to } => self.take_ddl(*source, objects.clone(), *to, window, cx),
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
            Action::AddVirtualKey { source, table, columns } => {
                let (app, id, object) = (cx.weak_entity(), *source, table.clone());
                let on_ok = move |key: ForeignKey, cx: &mut App| {
                    let _ = app.update(cx, |app, cx| {
                        app.say(Status { text: tr!("{name} created", name = key.name), is_error: false }, cx);
                        app.change_virtual_keys(id, &object, |keys| keys.push(key), cx);
                    });
                };
                KeyForm::open(id, table.clone(), columns, &self.workspace, on_ok, window, cx);
            }
            Action::EditVirtualColumn { source: id, table, column } => {
                self.edit_virtual_column(*id, table.clone(), column.clone(), window, cx);
            }
            Action::EditVirtualView { source: id, schema, name } => {
                self.edit_virtual_view(*id, schema.clone(), name.clone(), window, cx);
            }
            Action::OpenVirtualView { .. } => {
                let Some(wanted) = self.wanted(action, cx) else { return };
                let was_open = self.open(wanted, window, cx);
                // The user has just asked for it, so this can go on with a question.
                if let Some(Tab::Result(tab)) = self.tabs.active().filter(|_| !was_open).cloned() {
                    tab.update(cx, |tab, cx| tab.reload(window, cx));
                }
            }
            Action::RemoveVirtual { source, objects } => self.remove_virtual(*source, objects.clone(), window, cx),
            Action::NewSchema(id) => {
                let Some(source) = self.writable(*id, cx) else { return };
                let (app, id, workspace) = (cx.weak_entity(), *id, self.workspace.clone());
                let on_done = move |name: String, window: &mut Window, cx: &mut App| {
                    let _ = app.update(cx, |app, cx| {
                        app.say(Status { text: tr!("{name} created", name), is_error: false }, cx);
                        app.structure_changed(id, &[], window, cx);
                    });
                };
                NameForm::open(None, source, &workspace, on_done, window, cx);
            }
            Action::CompareStructure(sides) => {
                let Some(source) = sides.target.place.source.as_ref().and_then(source) else { return };
                let (workspace, sides) = (self.workspace.clone(), (**sides).clone());
                let tab = cx.new(|cx| CompareTab::new(&workspace, source, sides, window, cx));
                let tab = Tab::Compare(self.follow(tab, window, cx));
                self.add_tab(tab, window, cx);
            }
            Action::Debug { source: id, object } => {
                let is_same = |tab: &Tab| match tab {
                    Tab::Debug(tab) => tab.read(cx).source.id == *id && tab.read(cx).object == *object,
                    _ => false,
                };
                let open = self.tabs.iter().find(|tab| is_same(tab)).map(Tab::id);
                if let Some(open) = open {
                    return self.show_tab(open, true, window, cx);
                }
                let Some(source) = self.writable(*id, cx) else { return };
                let (workspace, object) = (self.workspace.clone(), object.clone());
                let tab = cx.new(|cx| DebugTab::new(&workspace, source, object, window, cx));
                let tab = Tab::Debug(self.follow(tab, window, cx));
                self.add_tab(tab, window, cx);
            }
            Action::CompareRows { source: id, table } => {
                let Some(source) = source(id) else { return };
                let workspace = self.workspace.clone();
                let tab = cx.new(|cx| CompareRowsTab::new(&workspace, source, table, window, cx));
                let tab = Tab::CompareRows(self.follow(tab, window, cx));
                self.add_tab(tab, window, cx);
            }
            Action::CompareResult(result) => self.compare_result(*result, window, cx),
            Action::OpenResult(result) => self.open_result(*result, window, cx),
            Action::ShowChanges(root) => self.show_changes(*root, window, cx),
            Action::UndoChange { source: id, change } => {
                let database = (*id != change.source).then_some(change.database.as_str());
                let find =
                    |workspace: &mut Workspace, _: &mut Context<Workspace>| workspace.database_source(*id, database);
                let Some(source) = self.workspace.update(cx, find) else { return };
                let (workspace, change) = (self.workspace.clone(), (**change).clone());
                let tab = cx.new(|cx| UndoTab::new(&workspace, source, change, window, cx));
                let tab = Tab::Undo(self.follow(tab, window, cx));
                self.add_tab(tab, window, cx);
            }
            Action::FindInData { source: id, scope } => {
                let Some(source) = source(id) else { return };
                if !source.engine.is_relational() || source.joins {
                    return self.say(
                        Status { text: tr!("Only tables of an SQL database can be searched").into(), is_error: true },
                        cx,
                    );
                }
                let workspace = self.workspace.clone();
                let tab = cx.new(|cx| DataSearchTab::new(&workspace, source, scope.clone(), window, cx));
                let tab = Tab::Search(self.follow(tab, window, cx));
                self.add_tab(tab, window, cx);
            }
            Action::FindKeys { source, pattern, kind } => {
                let Some(wanted) = self.wanted(&Action::OpenKeys(*source), cx) else { return };
                self.open(wanted.clone(), window, cx);
                if let Some(Tab::Redis(tab)) = self.find_open(&wanted, cx) {
                    tab.update(cx, |tab, cx| tab.look_for(pattern, *kind, window, cx));
                }
            }
            Action::MeasureKeys(id) => {
                let is_same = |tab: &&Tab| matches!(tab, Tab::Memory(tab) if tab.read(cx).source.id == *id);
                let open = self.tabs.iter().find(is_same).map(Tab::id);
                if let Some(open) = open {
                    return self.activate(open, window, cx);
                }
                let Some(source) = source(id) else { return };
                let workspace = self.workspace.clone();
                let tab = cx.new(|cx| MemoryTab::new(&workspace, source, window, cx));
                let tab = Tab::Memory(self.follow(tab, window, cx));
                self.add_tab(tab, window, cx);
            }
            // Is about the tab that says it, so `follow` has to take care of it.
            Action::DataSaved => {}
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
            Action::Modify { source: id, object } => {
                let Some(source) = self.writable(*id, cx) else { return };
                let (app, id, workspace) = (cx.weak_entity(), *id, self.workspace.clone());
                let old = Item::Object(object.clone());
                let on_done = move |name: String, window: &mut Window, cx: &mut App| {
                    let _ = app.update(cx, |app, cx| app.renamed(id, &old, &name, window, cx));
                };
                NameForm::with_comments(object.clone(), source, &workspace, on_done, window, cx);
            }
            Action::Drop { source: id, items } => {
                let Some(source) = self.writable(*id, cx) else { return };
                let (app, old, id, workspace) = (cx.weak_entity(), items.clone(), *id, self.workspace.clone());
                let on_done = move |cascade: bool, window: &mut Window, cx: &mut App| {
                    let _ = app.update(cx, |app, cx| app.dropped(id, &old, cascade, window, cx));
                };
                RemoveForm::open(Removal::Drop(items.clone()), source, &workspace, on_done, window, cx);
            }
            Action::ShowGrants { source, on } => {
                let Some(source) = self.workspace.read(cx).source(*source).cloned() else { return };
                let (app, workspace) = (cx.weak_entity(), self.workspace.clone());
                let on_done = move |name: String, _: &mut Window, cx: &mut App| {
                    let status = Status { text: tr!("Permissions on {name} changed", name), is_error: false };
                    let _ = app.update(cx, |app, cx| app.say(status, cx));
                };
                GrantsForm::open(on.clone(), source, &workspace, on_done, window, cx);
            }
            Action::ShowRoles(source) => {
                let Some(source) = self.workspace.read(cx).source(*source).cloned() else { return };
                let (app, workspace) = (cx.weak_entity(), self.workspace.clone());
                let on_done = move |_: &mut Window, cx: &mut App| {
                    let status = Status { text: tr!("Users and roles changed").into(), is_error: false };
                    let _ = app.update(cx, |app, cx| app.say(status, cx));
                };
                RolesForm::open(source, &workspace, on_done, window, cx);
            }
            Action::Truncate { source: id, tables } => {
                let Some(source) = self.writable(*id, cx) else { return };
                let (app, old, id, workspace) = (cx.weak_entity(), tables.clone(), *id, self.workspace.clone());
                let on_done = move |_: bool, window: &mut Window, cx: &mut App| {
                    let _ = app.update(cx, |app, cx| {
                        let text = match &old[..] {
                            [table] => tr!("{name} is empty now", name = table.name),
                            tables => tr!("Truncated {tables}", tables = counted(tables.len(), "table")),
                        };
                        app.say(Status { text, is_error: false }, cx);
                        for table in &old {
                            app.rows_changed(id, table, window, cx);
                        }
                        // Rows that refer to them can be gone as well.
                        let Some(catalog) = app.workspace.read(cx).shared_catalog(id) else { return };
                        let known = old.iter().filter_map(|table| catalog.table(Some(&table.schema), &table.name));
                        let known: Vec<_> = known.collect();
                        let count = known.len();
                        for (schema, table) in catalog.with_referring(known).into_iter().skip(count) {
                            let (schema, name) = (schema.name.clone(), table.name.clone());
                            let table = DbObject { schema, name, kind: ObjectKind::Table(TableKind::Table) };
                            app.rows_changed(id, &table, window, cx);
                        }
                    });
                };
                RemoveForm::open(Removal::Truncate(tables.clone()), source, &workspace, on_done, window, cx);
            }
            Action::Import { source, table } => {
                let (source, table) = (*source, table.clone());
                if self.writable(source, cx).is_some() {
                    choose_file(window, cx, move |app, path, window, cx| {
                        app.import_file(path, source, &table, window, cx);
                    });
                }
            }
            Action::GenerateData { source, table } => self.generate_data(*source, table, window, cx),
            Action::ImportNew { source, schema } => {
                let (source, schema) = (*source, schema.clone());
                if self.writable(source, cx).is_some() {
                    choose_file(window, cx, move |app, path, window, cx| {
                        app.import_new(path, source, schema, window, cx);
                    });
                }
            }
            Action::Dump { source, schema, tables } => {
                let (source, what) = (*source, (schema.clone(), tables.clone()));
                let name = if let [table] = tables.as_slice() { table } else { schema };
                choose_new_file(&format!("{name}.sql"), window, cx, move |app, path, window, cx| {
                    app.dump(path, source, what, window, cx);
                });
            }
            Action::ExportTables { source, schema, tables } => {
                let (source, what) = (*source, (schema.clone(), tables.clone()));
                choose_folder(window, cx, move |app, path, window, cx| {
                    app.export_tables(path, source, what, window, cx);
                });
            }
            Action::ExportRelated { source: id, rows } => {
                self.export_related(*id, rows.clone(), window, cx);
            }
            Action::BackUp { source, schema, table } => {
                let (source, what) = (*source, (schema.clone(), table.clone()));
                let database = || {
                    let source = self.workspace.read(cx).source(source)?;
                    Some(if source.database.is_empty() { source.title() } else { source.database.clone() })
                };
                let name = table.clone().or_else(|| schema.clone()).or_else(database).unwrap_or_default();
                choose_new_file(&format!("{name}.sql"), window, cx, move |app, path, window, cx| {
                    app.back_up(path, source, what, window, cx);
                });
            }
            Action::Restore { source, schema } => {
                let (source, schema) = (*source, schema.clone());
                if self.writable(source, cx).is_some() {
                    choose_file(window, cx, move |app, path, window, cx| {
                        app.restore(path, source, schema, window, cx);
                    });
                }
            }
            Action::RunFile { source, schema } => {
                let (source, schema) = (*source, schema.clone());
                if self.writable(source, cx).is_some() {
                    choose_files(window, cx, move |app, paths, window, cx| {
                        app.run_files(paths, Some((source, schema)), window, cx);
                    });
                }
            }
            Action::CopyTables { source, tables, to } => self.copy_tables(*source, tables, to.clone(), window, cx),
            Action::ChangeExport(options) => self.change_export(*options, cx),
            Action::CopyResult { source, result } => self.copy_result(*source, result, window, cx),
            Action::ChooseShown(id, part) => {
                self.explorer.update(cx, |explorer, cx| explorer.choose_shown(*id, *part, window, cx));
            }
            Action::LoadWholeSchema { source, schema } => {
                self.workspace.update(cx, |workspace, cx| workspace.load_whole_schema(*source, schema, cx));
            }
            Action::HideSchema { source, schema } => {
                let hide = [schema.clone()];
                let saved =
                    self.workspace.update(cx, |workspace, cx| workspace.show(*source, Part::Schemas, hide, false, cx));
                self.show(saved, cx);
                self.explorer.update(cx, |explorer, cx| explorer.select_source(*source, window, cx));
            }
            Action::AskPassword(id, secret) => {
                // Several tabs can miss the same password.
                if self.password_prompt.upgrade().is_none()
                    && let Some(source) = source(id).and_then(|database| source(&database.root()))
                {
                    let backend = &self.workspace.read(cx).backend;
                    let note = backend.password_file_problem(&source).filter(|_| *secret == Secret::Password);
                    self.password_prompt = PasswordPrompt::open(source, *secret, note, self.on_confirm(cx), window, cx);
                }
            }
            Action::AskAboutKey { source: id, question, fingerprint } => {
                // Several tabs can want to go to the same server.
                if self.key_question.strong_count() > 0 {
                    return;
                }
                let open = Rc::new(());
                self.key_question = Rc::downgrade(&open);
                let (id, workspace) = (source(id).map_or(*id, |source| source.root()), self.workspace.clone());
                let fingerprint = fingerprint.clone();
                ask_about_key(question, window, cx, move |_, cx| {
                    // It is open for as long as this can be called.
                    let _ = &open;
                    workspace.update(cx, |workspace, cx| {
                        workspace.backend.accept_key(&fingerprint);
                        workspace.refresh_all(id, cx);
                    });
                });
            }
            Action::Copy(text) => clips::copy(text.clone(), cx),
            Action::HidePanel(panel) => self.show_panel(*panel, false, window, cx),
            Action::ShowOutput => {
                self.output.update(cx, |output, cx| output.follow_tabs(cx));
                self.show_panel(Panel::Output, true, window, cx);
            }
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
            self.show(Err(DbError::query(tr!("{name} is read-only", name = source.title()))), cx);
            return None;
        }
        Some(source)
    }

    fn created(&mut self, source: Uuid, schema: String, name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.say(Status { text: tr!("{name} created", name), is_error: false }, cx);
        let table = DbObject { schema, name, kind: ObjectKind::Table(TableKind::Table) };
        self.structure_changed(source, &[&table], window, cx);
    }

    fn migrated(&mut self, source: Uuid, schema: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.say(Status { text: tr!("{name} changed", name = schema), is_error: false }, cx);
        self.structure_changed(source, &[], window, cx);
        self.in_all_windows(window, cx, move |app, window, cx| {
            for tab in app.tabs.iter() {
                if let Tab::Compare(tab) = tab
                    && tab.read(cx).is_about(source)
                {
                    tab.update(cx, |tab, cx| tab.load(window, cx));
                }
            }
        });
    }

    fn renamed(&mut self, source: Uuid, item: &Item, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (renamed, new_name) = (item.clone(), name.to_owned());
        self.in_all_windows(window, cx, move |app, _, cx| app.follow_rename(source, &renamed, &new_name, cx));
        let text = if item.name() == name { tr!("{name} changed", name) } else { tr!("Renamed to {name}", name) };
        self.say(Status { text, is_error: false }, cx);
        let kept = self.workspace.update(cx, |workspace, cx| workspace.rename_notes(source, item, name, cx));
        self.show(kept, cx);
        let objects = match item {
            // Foreign keys still have the old name.
            Item::Object(object) => vec![DbObject { name: name.to_owned(), ..object.clone() }, object.clone()],
            Item::Part { table, .. } => vec![table.clone()],
            Item::Schema(_) => Vec::new(),
        };
        self.structure_changed(source, &objects.iter().collect::<Vec<_>>(), window, cx);
    }

    /// With `cascade`, more than these can be gone.
    fn dropped(&mut self, source: Uuid, items: &[Item], cascade: bool, window: &mut Window, cx: &mut Context<Self>) {
        let gone = items.to_vec();
        self.in_all_windows(window, cx, move |app, window, cx| {
            gone.iter().for_each(|item| app.close_dropped(source, item, window, cx));
        });
        let name = match items {
            [item] => item.name().to_owned(),
            _ => counted(items.len(), "object"),
        };
        self.say(Status { text: tr!("{name} dropped", name), is_error: false }, cx);
        let object = |item| match item {
            &Item::Schema(_) => None,
            Item::Object(object) | Item::Part { table: object, .. } => Some(object),
        };
        let changed: Option<Vec<&DbObject>> = items.iter().map(object).collect();
        self.structure_changed(source, &changed.filter(|_| !cascade).unwrap_or_default(), window, cx);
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
        if source.engine == Engine::MongoDb {
            let place = (object.schema.clone(), Some(object.name.clone()));
            return self.import_documents(path, source, place, window, cx);
        }
        let workspace = self.workspace.clone();
        let Some(table) = workspace.read(cx).table(id, &object.schema, &object.name).cloned() else { return };
        let (app, object) = (cx.weak_entity(), object.clone());
        let to = (object.schema.clone(), &table);
        let on_done = move |done: Done, window: &mut Window, cx: &mut App| {
            let _ = app.update(cx, |app, cx| {
                let text =
                    tr!("{rows} imported into {name}", rows = counted(done.outcome.count, "row"), name = object.name);
                app.say_outcome(text, done.outcome, cx);
                app.rows_changed(id, &object, window, cx);
            });
        };
        ImportForm::open(path, to, source, &workspace, on_done, window, cx);
    }

    fn generate_data(&mut self, id: Uuid, table: &DbObject, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.writable(id, cx) else { return };
        let (app, object) = (cx.weak_entity(), table.clone());
        let on_done = move |done: Done, window: &mut Window, cx: &mut App| {
            let _ = app.update(cx, |app, cx| {
                let rows = counted(grouped(done.outcome.count as u64), "row");
                let text = tr!("{rows} added to {name}", rows, name = object.name);
                app.say_outcome(text, done.outcome, cx);
                app.rows_changed(id, &object, window, cx);
            });
        };
        GenerateForm::open(table.clone(), source, &self.workspace, on_done, window, cx);
    }

    /// Makes a table of the records of a file, and shows it.
    pub fn import_new(&mut self, path: PathBuf, id: Uuid, schema: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.writable(id, cx) else { return };
        if source.engine == Engine::MongoDb {
            return self.import_documents(path, source, (schema, None), window, cx);
        }
        let app = cx.weak_entity();
        let on_done = move |Done { source, work, outcome }: Done, window: &mut Window, cx: &mut App| {
            let Work::Import(import) = &*work else { return };
            let (schema, name) = (import.schema.clone(), import.table.clone());
            let _ = app.update(cx, |app, cx| {
                app.say_outcome(
                    tr!("{rows} imported into {name}", rows = counted(outcome.count, "row"), name),
                    outcome,
                    cx,
                );
                let table = DbObject { schema, name, kind: ObjectKind::Table(TableKind::Table) };
                app.structure_changed(source.id, &[&table], window, cx);
                // It waits for the new structure, which has the table.
                app.handle(&explorer::open_object(source.id, &table), window, cx);
            });
        };
        ImportNewForm::open(path, schema, source, &self.workspace, on_done, window, cx);
    }

    /// Fills a collection of MongoDB, which does not have to be there, and shows a new one.
    fn import_documents(
        &mut self,
        path: PathBuf,
        source: DataSource,
        place: (String, Option<String>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app = cx.weak_entity();
        let on_done = move |Done { source, work, outcome }: Done, window: &mut Window, cx: &mut App| {
            let Work::ImportDocuments(import) = &*work else { return };
            let (schema, name) = (import.database.clone(), import.collection.clone());
            let _ = app.update(cx, |app, cx| {
                let count = counted(outcome.count, "document");
                app.say_outcome(tr!("{rows} imported into {name}", rows = count, name), outcome, cx);
                let is_new = app.workspace.read(cx).table(source.id, &schema, &name).is_none();
                let collection = DbObject { schema, name, kind: ObjectKind::Table(TableKind::Table) };
                // Documents can also bring new fields, which the completion wants to know.
                app.structure_changed(source.id, &[&collection], window, cx);
                app.rows_changed(source.id, &collection, window, cx);
                if is_new {
                    app.handle(&explorer::open_object(source.id, &collection), window, cx);
                }
            });
        };
        ImportDocumentsForm::open(path, place, source, &self.workspace, on_done, window, cx);
    }

    /// Writes the rows of these tables, or of all in the schema if there are none.
    pub fn export_tables(
        &mut self,
        folder: PathBuf,
        id: Uuid,
        (schema, names): (String, Vec<String>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let brief = self
            .workspace
            .read(cx)
            .brief_tables(id, |known, table| known.name == schema && (names.is_empty() || names.contains(&table.name)));
        let (again, what) = (folder.clone(), (schema.clone(), names.clone()));
        let export = move |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            app.export_tables(again, id, what, window, cx);
        };
        if self.wait_for_tables(id, brief, window, cx, export) {
            return;
        }
        let workspace = self.workspace.clone();
        let known = workspace.read(cx);
        let Some((source, catalog)) = known.source(id).cloned().zip(known.catalog(id)) else { return };
        let Some(found) = catalog.schemas.iter().find(|known| known.name == schema) else { return };
        let is_wanted = |table: &&Table| match names.is_empty() {
            true => table.kind == TableKind::Table,
            false => names.contains(&table.name),
        };
        let tables: Vec<Table> = found.tables.iter().filter(is_wanted).cloned().collect();
        let app = cx.weak_entity();
        let place = file_name(&folder);
        let on_done = move |Done { outcome, .. }: Done, _: &mut Window, cx: &mut App| {
            let text = tr!("{rows} exported to {file}", rows = counted(outcome.count, "row"), file = place);
            let _ = app.update(cx, |app, cx| app.say_outcome(text, outcome, cx));
        };
        let export = TablesExport {
            schema,
            tables,
            format: FileFormat::Text(Format::Csv),
            options: settings::settings(cx).export,
            folder,
        };
        ExportTablesForm::open(source, export, &workspace, on_done, window, cx);
    }

    /// Writes a schema, or only some of its tables.
    pub fn dump(
        &mut self,
        path: PathBuf,
        id: Uuid,
        what: (String, Vec<String>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = self.workspace.clone();
        let Some(source) = workspace.read(cx).source(id).cloned() else { return };
        let app = cx.weak_entity();
        let on_done = move |Done { work, outcome, .. }: Done, _: &mut Window, cx: &mut App| {
            let Work::Dump(dump) = &*work else { return };
            let what = if dump.with_rows { counted(outcome.count, "row") } else { tr!("Structure").into() };
            let text = tr!("{what} written to {file}", what, file = file_name(&dump.path));
            let _ = app.update(cx, |app, cx| app.say_outcome(text, outcome, cx));
        };
        DumpForm::open(source, what, path, &workspace, on_done, window, cx);
    }

    /// Asks which of the rows that belong to these to write into a file with them.
    pub fn export_related(
        &mut self,
        id: Uuid,
        rows: ChosenRows,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<RelatedDialog>> {
        let source = self.workspace.read(cx).source(id)?.clone();
        Some(RelatedDialog::open(rows, &source, &self.workspace, window, cx))
    }

    /// Lets the program of the server write a file.
    pub fn back_up(
        &mut self,
        path: PathBuf,
        id: Uuid,
        what: (Option<String>, Option<String>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = self.workspace.clone();
        let Some(source) = workspace.read(cx).source(id).cloned() else { return };
        let app = cx.weak_entity();
        let file = file_name(&path);
        let on_done = move |Done { outcome, .. }: Done, window: &mut Window, cx: &mut App| {
            let what = counted(outcome.count, "kilobyte");
            let text = tr!("{what} written to {file}", what, file);
            let _ = app.update(cx, |app, cx| app.say(Status { text, is_error: false }, cx));
            if let Some(messages) = outcome.warning {
                tell(tr!("Messages of the Program"), messages, window, cx);
            }
        };
        ToolForm::back_up(source, what, path, &workspace, on_done, window, cx);
    }

    /// Lets the program of the server read a file.
    pub fn restore(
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
        let file = file_name(&path);
        let on_done = move |Done { outcome, .. }: Done, window: &mut Window, cx: &mut App| {
            let text = tr!("{file} restored", file);
            let _ = app.update(cx, |app, cx| {
                app.say(Status { text, is_error: false }, cx);
                app.all_changed(id, window, cx);
            });
            if let Some(messages) = outcome.warning {
                tell(tr!("Messages of the Program"), messages, window, cx);
            }
        };
        let opened = ToolForm::restore(source, schema, path, &workspace, on_done, window, cx);
        if opened.is_err() {
            self.show(opened, cx);
        }
    }

    /// Nobody knows what a file has done.
    fn all_changed(&mut self, source: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        self.structure_changed(source, &[], window, cx);
        self.in_all_windows(window, cx, move |app, window, cx| {
            for tab in app.tabs_of(source, cx) {
                if let Tab::Table(tab) = tab {
                    tab.update(cx, |tab, cx| tab.rows_changed(window, cx));
                }
            }
        });
    }

    /// Without a target, the user chooses one in the dialog.
    pub fn run_files(
        &mut self,
        paths: Vec<PathBuf>,
        target: Option<(Uuid, Option<String>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = match target {
            Some((id, schema)) => {
                let Some(source) = self.writable(id, cx) else { return };
                Some((source, schema))
            }
            None => None,
        };
        let workspace = self.workspace.clone();
        let app = cx.weak_entity();
        let on_done = move |done: Vec<Done>, window: &mut Window, cx: &mut App| {
            let Some(Work::Script(script)) = done.first().map(|done| &*done.work) else { return };
            let count: usize = done.iter().map(|done| done.outcome.count).sum();
            let (statements, file) = (counted(count, "statement"), files_name(&script.paths));
            let text = match done.len() {
                1 => tr!("{statements} of {file} run", statements, file),
                many => {
                    tr!("{statements} of {file} run in {targets}", statements, file, targets = counted(many, "target"))
                }
            };
            let ids: BTreeSet<Uuid> = done.iter().map(|done| done.source.id).collect();
            let _ = app.update(cx, |app, cx| {
                app.say(Status { text, is_error: false }, cx);
                ids.into_iter().for_each(|id| app.all_changed(id, window, cx));
            });
            let has_many = done.len() > 1;
            let warnings = done.into_iter().filter_map(|Done { source, outcome, .. }| {
                let warning = outcome.warning?;
                Some(if has_many { format!("{}: {warning}", source.title()) } else { warning })
            });
            let warnings = warnings.collect::<Vec<_>>().join("\n\n");
            if !warnings.is_empty() {
                tell(tr!("Not Everything Has Worked"), warnings, window, cx);
            }
        };
        ScriptForm::open(target, paths, &workspace, on_done, window, cx);
    }

    fn copy_tables(
        &mut self,
        id: Uuid,
        tables: &[DbObject],
        to: Option<Place>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = self.workspace.clone();
        let known = workspace.read(cx);
        let Some(source) = known.source(id).cloned() else { return };
        // The rows of one can refer to those of another.
        let tables = change::targets_first(tables.to_vec(), known.catalog(id));
        let structure = |object: DbObject| {
            let table = known.table(id, &object.schema, &object.name)?.clone();
            Some((object.schema, table))
        };
        let tables: Vec<_> = tables.into_iter().filter_map(structure).collect();
        if tables.is_empty() {
            return;
        }
        CopyForm::open_tables(source, tables, to, &workspace, Self::when_copied(cx), window, cx);
    }

    fn copy_result(&mut self, id: Uuid, result: &CopiedResult, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.workspace.clone();
        let Some(source) = workspace.read(cx).source(id).cloned() else { return };
        CopyForm::open_result(source, result.clone(), &workspace, Self::when_copied(cx), window, cx);
    }

    fn when_copied(cx: &Context<Self>) -> impl Fn(Done, &mut Window, &mut App) + 'static {
        let app = cx.weak_entity();
        move |Done { source, work, outcome }: Done, window: &mut Window, cx: &mut App| {
            let (to, with_rows): (Vec<_>, _) = match &*work {
                Work::Copy { copies, .. } => {
                    let to = copies.iter().map(|copy| (&copy.to, !copy.create.is_empty()));
                    (to.collect(), copies.iter().any(|copy| copy.with_rows))
                }
                Work::CopyResult { copy, .. } => (vec![(&copy.to, !copy.create.is_empty())], true),
                _ => return,
            };
            let kind = ObjectKind::Table(TableKind::Table);
            let object =
                |to: &EditTarget| DbObject { schema: to.schema.clone(), name: to.table.clone(), kind: kind.clone() };
            let (new, old): (Vec<_>, Vec<_>) = to.iter().partition(|(_, is_new)| *is_new);
            let [new, old] = [new, old].map(|tables| tables.iter().map(|(to, _)| object(to)).collect::<Vec<_>>());
            let _ = app.update(cx, |app, cx| {
                let name = match &to[..] {
                    [(to, _)] => to.table.clone(),
                    tables => counted(tables.len(), "table"),
                };
                let text = match with_rows {
                    true => tr!("{rows} copied into {name}", rows = counted(outcome.count, "row"), name),
                    false => tr!("{name} was created without rows", name),
                };
                app.say_outcome(text, outcome, cx);
                for table in &old {
                    app.rows_changed(source.id, table, window, cx);
                }
                if !new.is_empty() {
                    app.structure_changed(source.id, &new.iter().collect::<Vec<_>>(), window, cx);
                }
            });
        }
    }

    fn say_outcome(&mut self, mut text: String, outcome: Outcome, cx: &mut Context<Self>) {
        let is_error = outcome.warning.is_some();
        if let Some(warning) = outcome.warning {
            text += &format!(". {}", language::message(&warning));
        }
        self.say(Status { text, is_error }, cx);
    }

    fn rows_changed(&mut self, source: Uuid, table: &DbObject, window: &mut Window, cx: &mut Context<Self>) {
        let table = table.clone();
        self.in_all_windows(window, cx, move |app, window, cx| {
            for tab in app.tabs_of(source, cx) {
                if let Tab::Table(tab) = tab
                    && (&tab.read(cx).schema, &tab.read(cx).table) == (&table.schema, &table.name)
                {
                    tab.update(cx, |tab, cx| tab.rows_changed(window, cx));
                }
            }
            cx.notify();
        });
    }

    /// Loads the same data again in other tabs. Who has edits there decides about that later.
    fn data_saved(&mut self, by: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(saved) = self.tabs.iter().find(|tab| tab.id() == by).and_then(|tab| tab.saved(cx)) else { return };
        self.in_all_windows(window, cx, move |app, window, cx| {
            let others = app.tabs.iter().filter(|tab| tab.id() != by && tab.unsaved(cx).is_none());
            let others = others.filter(|tab| tab.saved(cx).is_some_and(|other| other.is_same_as(&saved)));
            for tab in others.cloned().collect::<Vec<_>>() {
                match tab {
                    Tab::Table(tab) => tab.update(cx, |tab, cx| tab.rows_changed(window, cx)),
                    Tab::Redis(tab) => tab.update(cx, |tab, cx| tab.reload(window, cx)),
                    Tab::Csv(tab) => tab.update(cx, |tab, cx| tab.follow_file(cx)),
                    _ => {}
                }
            }
        });
    }

    fn refresh_schema(&mut self, source: Uuid, schema: &str, cx: &mut Context<Self>) {
        let schemas = BTreeSet::from([schema.to_owned()]);
        self.workspace.update(cx, |workspace, cx| workspace.refresh_schemas(source, schemas, cx));
    }

    /// Loads the structure again, which table tabs follow, and the SQL of the objects.
    /// Without objects, this can be anything.
    fn structure_changed(&mut self, source: Uuid, objects: &[&DbObject], window: &mut Window, cx: &mut Context<Self>) {
        let changed = Affected::of(objects, self.workspace.read(cx).catalog(source));
        self.workspace.update(cx, |workspace, cx| workspace.follow_change(source, changed, cx));
        self.reload_ddl(source, objects.iter().copied().cloned().collect(), window, cx);
    }

    fn reload_ddl(&mut self, source: Uuid, objects: Vec<DbObject>, window: &mut Window, cx: &mut Context<Self>) {
        self.in_all_windows(window, cx, move |app, window, cx| {
            for tab in app.tabs_of(source, cx) {
                if let Tab::Ddl(tab) = tab
                    && objects.contains(&tab.read(cx).object)
                {
                    tab.update(cx, |tab, cx| tab.follow(None, window, cx));
                }
            }
            cx.notify();
        });
    }

    fn change_virtual_keys(
        &mut self,
        source: Uuid,
        table: &DbObject,
        change: impl FnOnce(&mut Vec<ForeignKey>),
        cx: &mut Context<Self>,
    ) {
        let changed =
            self.workspace.update(cx, |workspace, cx| workspace.change_virtual_keys(source, table, change, cx));
        if let Err(error) = changed {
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
        Rc::new(cx.listener(|app, Confirmed { source, passwords, is_password }: &Confirmed, window, cx| {
            let (id, workspace) = (source.id, app.workspace.read(cx));
            let current = workspace.source(id).filter(|_| *is_password);
            let current = current.map(|now| DataSource { save_password: source.save_password, ..now.clone() });
            // The data source can be gone by now.
            if *is_password && current.is_none() {
                return;
            }
            let source = current.as_ref().unwrap_or(source);
            let has_password = passwords.password.is_some() || passwords.ssh.is_some();
            let is_new = workspace.source(id).is_none();
            let connects_anew = workspace.connects_anew(source);
            let saved = app.workspace.update(cx, |workspace, cx| workspace.put(source.clone(), passwords, cx));
            app.show(saved, cx);
            if is_new || has_password || connects_anew {
                app.explorer.update(cx, |explorer, cx| explorer.select_source(id, window, cx));
                app.workspace.update(cx, |workspace, cx| workspace.refresh_all(id, cx));
            }
        }))
    }

    /// For a script. The app connects only where it is connected already.
    fn change_source(
        &mut self,
        change: &SourceChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ripgrip_db::Result<ListedSource> {
        let workspace = self.workspace.read(cx);
        match change.step(workspace.sources())? {
            SourceStep::Put(source) => {
                let connects_anew = workspace.connects_anew(&source);
                self.workspace.update(cx, |workspace, cx| {
                    workspace.put((*source).clone(), &Credentials::default(), cx)?;
                    if connects_anew {
                        workspace.refresh_all(source.id, cx);
                    }
                    Ok(ListedSource::from(&*source))
                })
            }
            SourceStep::Remove(id) => {
                let source = workspace.source(id).expect("it is from this list");
                let listed = ListedSource::from(source);
                self.remove_source(id, window, cx);
                Ok(listed)
            }
        }
    }

    fn remove_source(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        self.in_all_windows(window, cx, move |app, window, cx| {
            for error in app.save_consoles(cx) {
                app.show(Err(error), cx);
            }
            app.drop_tabs(window, cx, |tab, cx| tab.source(cx).root() == id);
        });
        let removed = self.workspace.update(cx, |workspace, cx| workspace.remove(id, cx));
        self.show(removed, cx);
        self.drop_bookmarks(|tab| tab.source == id, cx);
    }

    fn delete_console(&mut self, console: &Console, window: &mut Window, cx: &mut Context<Self>) {
        let (source, content) = (console.source, TabContent::Console(console.name.clone()));
        self.drop_bookmarks(|tab| (tab.source, &tab.content) == (source, &content), cx);
        let store = self.workspace.read(cx).store.clone();
        let path = store.console_path(console);
        let text = self.open_texts(cx).remove(&path).map_or_else(|| store.load_console(console), |t| Ok(t.to_string()));
        let kept = text.and_then(|text| store.keep_version(&path, &text, Ended::Deleted));
        self.show(kept, cx);
        self.in_all_windows(window, cx, move |app, window, cx| {
            app.drop_tabs(window, cx, |tab, cx| {
                tab.saved(cx).is_some_and(|tab| (tab.source, &tab.content) == (source, &content))
            });
        });
        let deleted = self.workspace.update(cx, |workspace, cx| workspace.delete_console(console, cx));
        self.show(deleted, cx);
    }

    // ------------------------------------------------------------------------
    // Files
    // ------------------------------------------------------------------------

    /// Opens a file as the text or the table that it is, unless there is a tab for it already.
    pub fn open_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if is_parquet(&path) {
            return self.query_files(&[path], window, cx);
        }
        let is_table = is_csv(&path);
        let Some(source) = self.source_of_files(cx) else { return };
        let ways = [is_table, !is_table].map(|as_table| SavedTab::new(&source, file_content(&path, as_table)));
        let wanted = ways.iter().find(|way| self.find_open(way, cx).is_some()).unwrap_or(&ways[0]);
        self.open_file_tab(wanted.clone(), window, cx);
    }

    fn open_text(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(source) = self.source_of_files(cx) {
            self.open_file_tab(SavedTab::new(&source, TabContent::File(path)), window, cx);
        }
    }

    fn open_file_tab(&mut self, wanted: SavedTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.open(wanted, window, cx) {
            self.follow_files(window, cx);
        }
    }

    /// Shows a file as a table or as a text, in place of the tab that shows it the other way.
    fn edit_file(&mut self, path: &Path, as_table: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.source_of_files(cx) else { return };
        let wanted = SavedTab::new(&source, file_content(path, as_table));
        let other = SavedTab::new(&source, file_content(path, !as_table));
        let Some(other) = self.find_open(&other, cx).filter(|_| self.find_open(&wanted, cx).is_none()) else {
            return self.open_file_tab(wanted, window, cx);
        };
        if let Some(lost) = other.unsaved(cx) {
            return self.show(Err(DbError::query(lost)), cx);
        }
        match self.build(&SavedTab::new(other.source(cx), wanted.content), window, cx) {
            Ok(view) => {
                let id = view.id();
                if let Some(tab) = self.tabs.tab_mut(other.id()) {
                    tab.view = view;
                }
                self.activate(id, window, cx);
            }
            Err(error) => self.show(Err(error), cx),
        }
    }

    /// The text of a file needs a database to run on.
    fn source_of_files(&mut self, cx: &mut Context<Self>) -> Option<DataSource> {
        let source = self.current_source(cx).and_then(|id| self.workspace.read(cx).source(id)).cloned();
        if source.is_none() {
            self.show(Err(DbError::query(tr!("Add a data source first"))), cx);
        }
        source
    }

    /// Shows what other programs have written to the open files.
    fn follow_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for console in self.tabs.consoles(cx) {
            console.update(cx, |console, cx| console.follow_file(window, cx));
        }
        for tab in self.csv_tabs() {
            tab.update(cx, |tab, cx| tab.follow_file(cx));
        }
    }

    fn csv_tabs(&self) -> Vec<Entity<CsvTab>> {
        let tabs = self.tabs.iter().filter_map(|tab| if let Tab::Csv(tab) = tab { Some(tab.clone()) } else { None });
        tabs.collect()
    }

    // ------------------------------------------------------------------------
    // Closing the window
    // ------------------------------------------------------------------------

    fn save_consoles(&mut self, cx: &mut Context<Self>) -> Vec<DbError> {
        let consoles = self.tabs.consoles(cx).into_iter();
        consoles.filter_map(|tab| tab.update(cx, |tab, cx| tab.save_console(cx)).err()).collect()
    }

    /// macOS ends the app without a question if the user logs out, or quits it in the Dock.
    fn keep_unsaved_files(&mut self, cx: &mut Context<Self>) {
        for console in self.tabs.consoles(cx) {
            if console.read(cx).is_unsaved_file() {
                console.update(cx, |console, cx| console.keep_version(Ended::Edited, cx));
            }
        }
        for tab in self.csv_tabs() {
            if tab.read(cx).has_changes(cx) {
                tab.update(cx, |tab, cx| tab.keep_version(cx));
            }
        }
    }

    /// Returns whether the app ends. It does not if the new version cannot take its place.
    fn end(updates: bool, cx: &mut App) -> bool {
        if updates {
            return Updates::restart(cx);
        }
        cx.quit();
        true
    }

    /// Saves what can be saved, and asks about the rest.
    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.updates_at_end = false;
        let bounds = window.window_bounds().get_bounds();
        self.save_bounds(bounds, cx);
        if self.is_main {
            let bounds = [bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height].map(f32::from);
            // Losing the window position is not worth a question.
            let state = WindowState { bounds: Some(bounds), panels: self.panels_to_save(), dark: None };
            let _ = self.workspace.read(cx).store.save_window(&state);
        }
        let lost = self.save_before_closing(cx);
        if self.quitting || lost.is_empty() {
            self.about_to_close(cx);
            return true;
        }
        if let Some(open) = self.quit_question.take() {
            window.close_dialog_by_id(open, cx);
        }
        // The question may be about something in another window.
        window.activate_window();
        let (title, button) =
            if self.is_main { (tr!("Quit?"), tr!("Quit")) } else { (tr!("Close Window?"), tr!("Close")) };
        let question = Question { title, message: lost.join("\n"), button };
        self.quit_question = Some(self.confirm(question, window, cx, |app, window, cx| {
            app.quitting = true;
            if app.is_main {
                app.quitting = Self::end(app.updates_at_end, cx);
            } else if app.may_close(window, cx) {
                window.remove_window();
            }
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

    /// Looks in what is selected in the explorer, if the user is there.
    fn on_find_in_data(&mut self, _: &FindInData, window: &mut Window, cx: &mut Context<Self>) {
        let explorer = self.explorer.read(cx);
        let everywhere = |source| (source, SearchScope::default());
        let place = match explorer.contains_focus(window, cx) {
            true => explorer.search_scope().or_else(|| explorer.current_source().map(everywhere)),
            false => self.current_source(cx).map(everywhere),
        };
        if let Some((source, scope)) = place {
            self.handle(&Action::FindInData { source, scope }, window, cx);
        }
    }

    fn on_close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.active_id() {
            self.request_close(Which::This, tab, window, cx);
        }
    }

    fn on_close_other_tabs(&mut self, _: &CloseOtherTabs, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.active_id() {
            self.request_close(Which::Others, tab, window, cx);
        }
    }

    fn on_close_all_tabs(&mut self, _: &CloseAllTabs, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.active_id() {
            self.request_close(Which::All, tab, window, cx);
        }
    }

    fn on_reopen_tab(&mut self, _: &ReopenTab, window: &mut Window, cx: &mut Context<Self>) {
        self.reopen_tab(window, cx);
    }

    fn on_pin_tab(&mut self, _: &PinTab, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.active_id() {
            self.toggle_pin(tab, cx);
        }
    }

    fn on_next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        self.step_tab(true, window, cx);
    }

    fn on_previous_tab(&mut self, _: &PreviousTab, window: &mut Window, cx: &mut Context<Self>) {
        self.step_tab(false, window, cx);
    }

    fn on_split_right(&mut self, _: &SplitRight, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.active_id() {
            self.split_same(tab, self.tabs.current().id, Axis::Horizontal, false, window, cx);
        }
    }

    fn on_split_down(&mut self, _: &SplitDown, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.active_id() {
            self.split_same(tab, self.tabs.current().id, Axis::Vertical, false, window, cx);
        }
    }

    fn on_split_and_move_right(&mut self, _: &SplitAndMoveRight, window: &mut Window, cx: &mut Context<Self>) {
        self.split_active(Axis::Horizontal, window, cx);
    }

    fn on_split_and_move_down(&mut self, _: &SplitAndMoveDown, window: &mut Window, cx: &mut Context<Self>) {
        self.split_active(Axis::Vertical, window, cx);
    }

    fn split_active(&mut self, axis: Axis, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.active_id() {
            self.split_off(tab, self.tabs.current().id, axis, false, window, cx);
        }
    }

    fn on_move_to_next_split(&mut self, _: &MoveToNextSplit, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.active_id() {
            self.move_to_next_group(tab, window, cx);
        }
    }

    fn on_next_split(&mut self, _: &NextSplit, window: &mut Window, cx: &mut Context<Self>) {
        self.step_group(true, window, cx);
    }

    fn on_previous_split(&mut self, _: &PreviousSplit, window: &mut Window, cx: &mut Context<Self>) {
        self.step_group(false, window, cx);
    }

    fn on_turn_split(&mut self, _: &TurnSplit, _: &mut Window, cx: &mut Context<Self>) {
        self.tabs.turn_split();
        self.save_tabs(cx);
        cx.notify();
    }

    fn on_unsplit(&mut self, _: &Unsplit, window: &mut Window, cx: &mut Context<Self>) {
        self.join_groups(false, window, cx);
    }

    fn on_unsplit_all(&mut self, _: &UnsplitAll, window: &mut Window, cx: &mut Context<Self>) {
        self.join_groups(true, window, cx);
    }

    fn on_change_window(&mut self, _: &ChangeWindow, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.active_id() {
            self.change_window(tab, window, cx);
        }
    }

    fn on_open_file(&mut self, _: &OpenFile, window: &mut Window, cx: &mut Context<Self>) {
        choose_file(window, cx, Self::open_file);
    }

    fn on_save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_console(cx) {
            tab.update(cx, |tab, cx| tab.save(window, cx));
        } else if let Some(Tab::Csv(tab)) = self.tabs.active() {
            tab.update(cx, |tab, cx| tab.save(window, cx));
        }
    }

    fn on_save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Tab::Csv(tab)) = self.tabs.active() {
            return tab.update(cx, |tab, cx| tab.save_as(window, cx));
        }
        let Some((active, tab)) = self.tabs.active().zip(self.active_console(cx)) else { return };
        let [name, ..] = active.names(cx);
        let name = match tab.read(cx).path().and_then(|path| path.file_name()) {
            Some(name) => name.to_string_lossy().into_owned(),
            None => format!("{name}.sql"),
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

    fn on_go_to_name(&mut self, _: &GoToName, window: &mut Window, cx: &mut Context<Self>) {
        self.go_to(Scope::All, false, window, cx);
    }

    fn on_find_command(&mut self, _: &FindCommand, window: &mut Window, cx: &mut Context<Self>) {
        self.go_to(Scope::Commands, false, window, cx);
    }

    fn on_show_recent(&mut self, _: &ShowRecent, window: &mut Window, cx: &mut Context<Self>) {
        self.go_to(Scope::Recent, false, window, cx);
    }

    fn on_switch_tab(&mut self, _: &SwitchTab, window: &mut Window, cx: &mut Context<Self>) {
        self.go_to(Scope::Recent, true, window, cx);
    }

    fn on_back(&mut self, _: &Back, window: &mut Window, cx: &mut Context<Self>) {
        self.step_place(true, window, cx);
    }

    fn on_forward(&mut self, _: &Forward, window: &mut Window, cx: &mut Context<Self>) {
        self.step_place(false, window, cx);
    }

    fn on_last_edit(&mut self, _: &LastEdit, window: &mut Window, cx: &mut Context<Self>) {
        self.go_to_last_edit(window, cx);
    }

    fn on_select_in_explorer(&mut self, _: &SelectInExplorer, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.active() {
            self.select_in_explorer(tab, true, cx);
        }
    }

    fn on_settings(&mut self, _: &OpenSettings, window: &mut Window, cx: &mut Context<Self>) {
        self.show_settings(None, window, cx);
    }

    pub(super) fn show_settings(&mut self, at: Option<&'static str>, window: &mut Window, cx: &mut Context<Self>) {
        if !window.has_active_dialog(cx) {
            SettingsDialog::open(&self.workspace, self.current_source(cx), at, window, cx);
        }
    }

    fn on_zoom(&mut self, step: &Zoom, _: &mut Window, cx: &mut Context<Self>) {
        let zoom = settings(cx).zoom;
        let zoom = match step {
            Zoom::In => ZOOMS.into_iter().find(|larger| *larger > zoom),
            Zoom::Out => ZOOMS.into_iter().rev().find(|smaller| *smaller < zoom),
            Zoom::Reset => Some(100),
        };
        if let Some(zoom) = zoom {
            self.change_settings(|settings| settings.zoom = zoom, cx);
            self.say(Status { text: tr!("Zoom {zoom}%", zoom), is_error: false }, cx);
        }
    }

    fn change_settings(&mut self, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        if let Err(error) = settings::change(&self.workspace, cx, change) {
            let text = tr!("The settings could not be saved: {error}", error = language::message(&error.message));
            self.say(Status { text, is_error: true }, cx);
        }
    }

    fn on_paste_earlier(&mut self, _: &PasteEarlier, window: &mut Window, cx: &mut Context<Self>) {
        clips::paste_earlier(window, cx);
    }

    fn on_templates(&mut self, _: &OpenTemplates, window: &mut Window, cx: &mut Context<Self>) {
        if !window.has_active_dialog(cx) {
            TemplatesDialog::open(&self.workspace, self.current_source(cx), None, window, cx);
        }
    }

    fn on_csv_formats(&mut self, _: &OpenCsvFormats, window: &mut Window, cx: &mut Context<Self>) {
        if !window.has_active_dialog(cx) {
            CsvStylesDialog::open(&self.workspace, window, cx);
        }
    }

    fn change_export(&mut self, options: ExportOptions, cx: &mut Context<Self>) {
        if let Err(error) = settings::change(&self.workspace.clone(), cx, |settings| settings.export = options) {
            self.say(Status { text: error.message, is_error: true }, cx);
        }
    }

    /// Opens a new console with this text. `false` if that has failed, which the user then already knows.
    fn new_query(&mut self, source: Uuid, sql: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(source) = self.workspace.read(cx).source(source).cloned() else { return false };
        let console = self.workspace.update(cx, |workspace, cx| {
            let console = workspace.new_console(&source, cx)?;
            workspace.store.save_console(&console, sql)?;
            Ok(console)
        });
        match console {
            Ok(console) => {
                self.handle(&Action::OpenConsole(console), window, cx);
                true
            }
            Err(error) => {
                self.show(Err(error), cx);
                false
            }
        }
    }

    fn on_run_files(&mut self, _: &RunFiles, window: &mut Window, cx: &mut Context<Self>) {
        if !window.has_active_dialog(cx) {
            let workspace = self.workspace.read(cx);
            let current = self.current_source(cx).and_then(|id| workspace.source(id));
            let target = current.filter(|source| source.engine.is_relational() && !source.read_only);
            self.run_files(Vec::new(), target.map(|source| (source.id, None)), window, cx);
        }
    }

    fn on_mcp_server(&mut self, _: &OpenMcpServer, window: &mut Window, cx: &mut Context<Self>) {
        if !window.has_active_dialog(cx) {
            McpDialog::open(&self.workspace, window, cx);
        }
    }

    fn on_run(&mut self, _: &Run, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_console(cx) {
            return tab.update(cx, |tab, cx| tab.execute_or_submit(window, cx));
        }
        match self.tabs.active() {
            Some(Tab::Table(tab)) => tab.update(cx, |tab, cx| tab.submit(window, cx)),
            Some(Tab::Csv(tab)) => tab.update(cx, |tab, cx| tab.save(window, cx)),
            Some(Tab::Result(tab)) => tab.update(cx, |tab, cx| tab.submit(window, cx)),
            Some(Tab::CompareRows(tab)) => tab.update(cx, |tab, cx| tab.submit(window, cx)),
            Some(Tab::Undo(tab)) => tab.update(cx, |tab, cx| tab.submit(window, cx)),
            Some(Tab::Redis(tab)) => tab.update(cx, |tab, cx| tab.submit(window, cx)),
            Some(Tab::Ddl(tab)) => tab.update(cx, |tab, cx| tab.submit(window, cx)),
            Some(Tab::Search(tab)) => tab.update(cx, |tab, cx| tab.find(window, cx)),
            Some(Tab::Channels(tab)) => tab.update(cx, |tab, cx| tab.listen(window, cx)),
            Some(Tab::Debug(tab)) => tab.update(cx, |tab, cx| tab.debug(Debug::Resume, window, cx)),
            Some(
                Tab::Compare(_)
                | Tab::CompareResults(_)
                | Tab::Diagram(_)
                | Tab::Status(_)
                | Tab::Checkup(_)
                | Tab::Memory(_)
                | Tab::Console(_)
                | Tab::Waiting(_),
            )
            | None => {}
        }
    }

    fn active_console(&self, cx: &App) -> Option<Entity<ConsoleTab>> {
        self.tabs.active()?.console(cx)
    }

    fn on_debug(&mut self, command: &Debug, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Tab::Debug(tab)) = self.tabs.active() {
            tab.update(cx, |tab, cx| tab.debug(*command, window, cx));
        }
    }

    fn on_choose_run(&mut self, _: &ChooseRun, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_console(cx) {
            tab.update(cx, |tab, cx| tab.execute(RunScope::Ask, window, cx));
        }
    }

    fn on_results_in_editor(&mut self, _: &ResultsInEditor, _: &mut Window, cx: &mut Context<Self>) {
        let turn = |settings: &mut Settings| settings.results_in_editor = !settings.results_in_editor;
        let changed = settings::change(&self.workspace, cx, turn);
        self.show(changed, cx);
    }

    fn on_explain(&mut self, _: &Explain, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_console(cx) {
            tab.update(cx, |tab, cx| tab.explain(false, window, cx));
        }
    }

    /// The rows that the statements of the current data source have changed, whichever tab they are from.
    fn on_undo_changes(&mut self, _: &UndoChanges, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let Some(root) = self.tabs.active().map(|tab| tab.source(cx).root()) else { return };
        self.show_changes(root, window, cx);
    }

    fn show_changes(&mut self, root: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.workspace.read(cx);
        let Some(source) = workspace.source(root).cloned() else { return };
        let changes = match workspace.store.changes(root) {
            Ok(changes) => changes,
            Err(error) => return self.show(Err(error), cx),
        };
        let (app, listed) = (cx.weak_entity(), changes.clone());
        let choose = Rc::new(move |index: usize, _: &str, window: &mut Window, cx: &mut App| {
            let action = Action::UndoChange { source: root, change: Box::new(listed[index].clone()) };
            let _ = app.update(cx, |app, cx| app.handle(&action, window, cx));
        });
        StatementList::open_changes(&changes, &source, &self.workspace, choose, window, cx);
    }

    fn on_show_history(&mut self, _: &ShowHistory, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_console(cx) {
            tab.update(cx, |tab, cx| tab.show_history(window, cx));
        }
    }

    fn on_reload(&mut self, _: &Reload, window: &mut Window, cx: &mut Context<Self>) {
        match self.tabs.active() {
            Some(Tab::Table(tab)) => tab.update(cx, |tab, cx| tab.reload(window, cx)),
            Some(Tab::Csv(tab)) => tab.update(cx, |tab, cx| tab.reload(window, cx)),
            Some(Tab::Result(tab)) => tab.update(cx, |tab, cx| tab.reload(window, cx)),
            Some(Tab::Ddl(tab)) => tab.update(cx, |tab, cx| tab.reload(window, cx)),
            Some(Tab::Compare(tab)) => tab.update(cx, |tab, cx| tab.load(window, cx)),
            Some(Tab::CompareRows(tab)) => tab.update(cx, |tab, cx| tab.compare(window, cx)),
            Some(Tab::Undo(tab)) => tab.update(cx, |tab, cx| tab.load(window, cx)),
            Some(Tab::Search(tab)) => tab.update(cx, |tab, cx| tab.find(window, cx)),
            Some(Tab::Diagram(tab)) => tab.update(cx, |tab, cx| tab.reload(cx)),
            Some(Tab::Redis(tab)) => tab.update(cx, |tab, cx| tab.reload(window, cx)),
            Some(Tab::Status(tab)) => tab.update(cx, |tab, cx| tab.reload(cx)),
            Some(Tab::Checkup(tab)) => tab.update(cx, |tab, cx| tab.reload(cx)),
            Some(Tab::Memory(tab)) => tab.update(cx, |tab, cx| tab.reload(cx)),
            Some(Tab::Channels(tab)) => tab.update(cx, |tab, cx| tab.reload(cx)),
            Some(Tab::Debug(tab)) => tab.update(cx, |tab, cx| tab.load(window, cx)),
            Some(Tab::Console(_) | Tab::CompareResults(_) | Tab::Waiting(_)) | None => {}
        }
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        // On Linux the button of the title bar closes the window without asking.
        let close = cx.listener(|app, _, window, cx| {
            if app.may_close(window, cx) {
                window.remove_window();
            }
        });
        let bar =
            TitleBar::new().h(TITLE_BAR_HEIGHT).bg(colors.frame).border_color(colors.border).on_close_window(close);
        if !self.is_main {
            let title = self.tabs.active().map(|tab| tab.names(cx)[3].clone());
            let leave = self.leave_button(cx).map(|button| h_flex().mr(dp(8.)).occlude().child(button));
            return bar.child(div().font_weight(FontWeight::SEMIBOLD).children(title)).children(leave);
        }
        let dark = cx.theme().is_dark();
        let (icon, label) =
            if dark { (IconName::Sun, tr!("Light Theme")) } else { (IconName::Moon, tr!("Dark Theme")) };
        let theme = icon_button(icon, label, true, cx).on_click(cx.listener(move |app, _, _, cx| {
            app.change_settings(|settings| settings.look = if dark { Look::Light } else { Look::Dark }, cx);
        }));
        // Windows moves the window by itself where the title bar can be dragged, and keeps the
        // end of a click there. So this place must not count as a part of the bar.
        let settings = icon_button(IconName::Settings, tr!("Settings"), true, cx)
            .on_click(cx.listener(|app, _, window, cx| app.on_settings(&OpenSettings, window, cx)));
        // All the room is for the tab then.
        let panels = |side| self.focused.is_none().then(|| self.panel_buttons(side, cx));
        let [left, right] = [Side::Left, Side::Right].map(panels);
        let start = h_flex().flex_none().gap(dp(6.)).occlude().children(self.menu_button(cx));
        let start = start.when(self.has_menu && left.is_some(), |start| start.child(toolbar_separator(cx)));
        let end = h_flex().flex_none().mr(dp(8.)).gap(dp(2.)).occlude();
        let end = end.children(self.leave_button(cx)).children(right).child(toolbar_separator(cx));
        // The bar of the library is never narrower than what is in its flow.
        let content = h_flex().absolute().inset_0().justify_between();
        bar.child(content.child(start.children(left)).child(self.place_box(cx)).child(end.child(theme).child(settings)))
    }

    /// Where the tab in front belongs. It has the color of the data source, so that nobody takes
    /// one server for another.
    fn place_box(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let path = self.path(cx);
        let workspace = self.workspace.read(cx);
        let source = self.current_source(cx).and_then(|id| workspace.source(id));
        let color = source.and_then(|source| source.color);
        let icon = source.map(|source| {
            let (icon, tint) = source_icon(source, workspace, cx.theme().is_dark(), &colors);
            icon.size(dp(15.)).flex_none().text_color(tint)
        });
        let title = source.map_or_else(|| NAME.to_owned(), |source| source.title());
        // In a small window, this makes room for the names.
        let kind = source.map(|source| small_text(kind_name(source), colors.text_muted));
        let kind = kind.map(|kind| kind.min_w_0().flex_shrink(1000.).truncate());
        h_flex()
            .flex_1()
            // At least the logo of the database.
            .min_w(dp(37.))
            .max_w(dp(460.))
            .h(dp(28.))
            .mx(dp(12.))
            .px(dp(10.))
            .gap(dp(8.))
            .overflow_hidden()
            .rounded(dp(6.))
            .border_1()
            .border_color(color.map_or(colors.control_edge, theme::source_color))
            .bg(color.map_or(colors.surface, |color| colors.row(color)))
            .children(icon)
            .map(|place| match path {
                Some(path) => place.child(div().occlude().min_w_0().overflow_hidden().child(path)),
                None => place.child(div().min_w_0().truncate().child(title)),
            })
            .child(div().flex_1())
            .children(kind)
    }

    /// What to do next, shown while no tab is open.
    fn welcome(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let lines = v_flex().size_full().items_center().justify_center().gap(dp(10.)).text_color(colors.text_muted);
        if self.current_source(cx).is_none() {
            let explorer = self.explorer.downgrade();
            let add = Button::new("welcome-source").label(tr!("New Data Source"));
            let add = opens_menu(add, move |menu, _, cx| new_source_menu(menu, emit_from(explorer.clone()), cx));
            return lines.child(add);
        }
        let with_key = |link: AnyElement, command| {
            let key = settings::shortcut(command, cx).map(|key| div().text_size(SMALL_TEXT).child(key));
            h_flex().gap(dp(8.)).child(link).children(key)
        };
        let console = text_button("welcome-console", tr!("New Query Console"), colors.link)
            .on_click(cx.listener(|app, _, window, cx| app.on_new_console(&NewConsole, window, cx)));
        let go_to = text_button("welcome-go-to", tr!("Go to a Table by Name"), colors.link)
            .on_click(cx.listener(|app, _, window, cx| app.on_go_to_name(&GoToName, window, cx)));
        let open = text_button("welcome-open", tr!("Open SQL File"), colors.link)
            .on_click(cx.listener(|app, _, window, cx| app.on_open_file(&OpenFile, window, cx)));
        lines
            .child(with_key(console.into_any_element(), "console.new"))
            .child(with_key(go_to.into_any_element(), "go-to"))
            .child(with_key(open.into_any_element(), "file.open"))
    }
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !window.has_active_dialog(cx)
            && let Some(focus) = window.focused(cx)
        {
            self.last_focus = Some(focus.downgrade());
        }
        let colors = palette(cx);
        self.tell_output(cx);
        let tabs = self.tab_area(cx);
        let drop_zone = cx.has_active_drag().then(|| Self::file_drop_zone(window, cx));
        let center = self.with_panels(tabs, cx);
        v_flex()
            .id("main-window")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            // Whatever is dragged next may be something else.
            .capture_any_mouse_down(cx.listener(|app, _, _, _| app.held = None))
            .on_drag_move(cx.listener(Self::on_tab_dragged))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_let_go_outside))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(cx.listener(Self::on_new_console))
            .on_action(cx.listener(Self::on_find_in_data))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_close_other_tabs))
            .on_action(cx.listener(Self::on_close_all_tabs))
            .on_action(cx.listener(Self::on_reopen_tab))
            .on_action(cx.listener(Self::on_pin_tab))
            .on_action(cx.listener(Self::on_next_tab))
            .on_action(cx.listener(Self::on_previous_tab))
            .on_action(cx.listener(Self::on_split_right))
            .on_action(cx.listener(Self::on_split_down))
            .on_action(cx.listener(Self::on_split_and_move_right))
            .on_action(cx.listener(Self::on_split_and_move_down))
            .on_action(cx.listener(Self::on_move_to_next_split))
            .on_action(cx.listener(Self::on_next_split))
            .on_action(cx.listener(Self::on_previous_split))
            .on_action(cx.listener(Self::on_turn_split))
            .on_action(cx.listener(Self::on_unsplit))
            .on_action(cx.listener(Self::on_unsplit_all))
            .on_action(cx.listener(Self::on_change_window))
            .on_action(cx.listener(Self::on_open_file))
            .on_action(cx.listener(Self::on_query_files))
            .on_action(cx.listener(Self::on_save))
            .on_action(cx.listener(Self::on_save_as))
            .on_action(cx.listener(Self::on_toggle_explorer))
            .on_action(cx.listener(Self::on_structure))
            .on_action(cx.listener(Self::on_find_in_files))
            .on_action(cx.listener(Self::on_replace_in_files))
            .on_action(cx.listener(Self::on_sql_log))
            .on_action(cx.listener(Self::on_export_settings))
            .on_action(cx.listener(Self::on_import_settings))
            .on_action(cx.listener(Self::on_log))
            .on_action(cx.listener(Self::on_report))
            .on_action(cx.listener(Self::on_about))
            .on_action(cx.listener(Self::on_updates))
            .on_action(cx.listener(Self::on_manual))
            .on_action(cx.listener(Self::on_shortcuts))
            .on_action(cx.listener(Self::on_compare_clipboard))
            .on_action(cx.listener(Self::on_compare_with))
            .on_action(cx.listener(Self::on_show_versions))
            .on_action(cx.listener(Self::on_show_files))
            .on_action(cx.listener(Self::on_attach_folder))
            .on_action(cx.listener(Self::on_copy_path))
            .on_action(cx.listener(Self::on_show_in_file_manager))
            .on_action(cx.listener(Self::on_show_bookmarks))
            .on_action(cx.listener(Self::on_toggle_bookmark))
            .on_action(cx.listener(Self::on_next_bookmark))
            .on_action(cx.listener(Self::on_previous_bookmark))
            .on_action(cx.listener(Self::on_problems))
            .on_action(cx.listener(Self::on_output))
            .on_action(cx.listener(Self::on_notifications))
            .on_action(cx.listener(Self::on_hide_panel))
            .on_action(cx.listener(Self::on_hide_all_panels))
            .on_action(cx.listener(Self::on_full_screen))
            .on_action(cx.listener(Self::on_focus_mode))
            .on_action(cx.listener(Self::on_present))
            .on_action(cx.listener(Self::on_go_to_name))
            .on_action(cx.listener(Self::on_find_command))
            .on_action(cx.listener(Self::on_show_recent))
            .on_action(cx.listener(Self::on_switch_tab))
            .on_action(cx.listener(Self::on_back))
            .on_action(cx.listener(Self::on_forward))
            .on_action(cx.listener(Self::on_last_edit))
            .on_action(cx.listener(Self::on_zoom))
            .on_action(cx.listener(Self::on_text_size))
            .on_action(cx.listener(Self::on_paste_earlier))
            .on_action(cx.listener(Self::on_record_macro))
            .on_action(cx.listener(Self::on_play_last_macro))
            .on_action(cx.listener(Self::on_play_macro))
            .on_action(cx.listener(Self::on_delete_macro))
            .on_action(cx.listener(Self::on_wrap_lines))
            .on_action(cx.listener(Self::on_show_spaces))
            .on_action(cx.listener(Self::on_select_in_explorer))
            // The two extra buttons that many mice have.
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|app, _, window, cx| app.step_place(true, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|app, _, window, cx| app.step_place(false, window, cx)),
            )
            .on_action(cx.listener(Self::on_open_menu))
            .on_action(cx.listener(Self::on_settings))
            .on_action(cx.listener(Self::on_show_sources))
            .on_action(cx.listener(Self::on_templates))
            .on_action(cx.listener(Self::on_csv_formats))
            .on_action(cx.listener(Self::on_run))
            .on_action(cx.listener(Self::on_choose_run))
            .on_action(cx.listener(Self::on_results_in_editor))
            .on_action(cx.listener(Self::on_result_in_tab))
            .on_action(cx.listener(Self::on_compare_runs))
            .on_action(cx.listener(Self::on_explain))
            .on_action(cx.listener(Self::on_show_history))
            .on_action(cx.listener(Self::on_undo_changes))
            .on_action(cx.listener(Self::on_mcp_server))
            .on_action(cx.listener(Self::on_run_files))
            .on_action(cx.listener(Self::on_reload))
            .on_action(cx.listener(Self::on_debug))
            .size_full()
            .bg(colors.frame)
            .text_color(colors.text)
            .text_size(TEXT)
            .child(self.title_bar(cx))
            .child(div().flex_1().min_h_0().child(center))
            .map(|window| match &self.focused {
                // An error must not get lost.
                Some(_) if !self.status.is_error => window,
                _ => window.child(self.status_bar(cx)),
            })
            .children(drop_zone)
    }
}

fn file_content(path: &Path, as_table: bool) -> TabContent {
    match as_table {
        true => TabContent::Csv { path: path.to_owned(), style: None },
        false => TabContent::File(path.to_owned()),
    }
}
