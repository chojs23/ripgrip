//! Files from outside, and where those of the tabs are.

use std::{
    fs::File,
    io::Read as _,
    path::{Path, PathBuf},
    time::Duration,
};

use gpui_kit::{
    App, Context, Entity, ExternalPaths, Global, MouseButton, MouseMoveEvent, PlatformInput, Window, div,
    http_client::Url, prelude::*,
};
use ripgrip_db::{
    Asked, Caller, Console, DataSource, DbError, Engine, Panel, Result, SavedTab, TabContent, Target, Value, Wish,
    edit::literal,
};
use ripgrip_sql::Dialect;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::{
    app::{
        MainWindow, Opened,
        bookmarks::Bookmarks,
        commands::{AttachFolder, CopyPath, QueryFiles, Run, ShowFiles, ShowInFileManager},
        tab::Tab,
        windows::Windows,
    },
    clips,
    console::ConsoleTab,
    explorer::Spot,
    files::{choose_files, choose_folder, is_file_name},
    language::tr,
    line_dialog::ask_for_text,
    merge_dialog::MergeDialog,
    theme::palette,
};

/// What the file of a database is usually called.
const DATABASES: [(&str, Engine); 7] = [
    ("db", Engine::Sqlite),
    ("db3", Engine::Sqlite),
    ("sqlite", Engine::Sqlite),
    ("sqlite3", Engine::Sqlite),
    ("s3db", Engine::Sqlite),
    ("duckdb", Engine::DuckDb),
    ("ddb", Engine::DuckDb),
];

/// macOS tells the app about files to open as `file://` URLs. It takes Korean letters apart in there, and
/// only the name on the disk is the one that the rest of the app knows.
pub fn files_in_urls(urls: &[String]) -> Vec<PathBuf> {
    let files = urls.iter().filter_map(|url| Url::parse(url).ok()?.to_file_path().ok());
    files.map(|file| file.canonicalize().unwrap_or(file)).collect()
}

/// Does what comes in for as long as the app runs.
pub fn grant_wishes(window: Opened, mut inbox: UnboundedReceiver<Asked>, cx: &mut App) {
    cx.spawn(async move |cx| {
        let (window, app) = window.await.expect("a window can be opened");
        while let Some(asked) = inbox.recv().await {
            let granted = window.update(cx, |_, window, cx| {
                // A script that changes the data sources is no reason to disturb the user.
                if !matches!(asked.wish, Wish::Change(_)) {
                    cx.activate(true);
                    window.activate_window();
                }
                app.update(cx, |app, cx| app.grant(asked, window, cx));
            });
            if granted.is_err() {
                return;
            }
        }
    })
    .detach();
}

/// Processes that wait until none of these files has a tab any more.
#[derive(Default)]
pub struct Waiting(Vec<(Vec<PathBuf>, Caller)>);

impl Global for Waiting {}

impl Waiting {
    /// To be called when tabs have changed.
    pub fn check(cx: &mut App) {
        if cx.try_global::<Self>().is_none_or(|waiting| waiting.0.is_empty()) {
            return;
        }
        cx.spawn(async move |cx| {
            // On its way to another window, a tab is in none for a moment.
            cx.background_executor().timer(Duration::from_millis(300)).await;
            cx.update(|cx| {
                let open = Windows::files(cx);
                cx.default_global::<Self>().0.retain(|(files, _)| files.iter().any(|file| open.contains(file)));
            });
        })
        .detach();
    }
}

/// The kind of database that a file is, if it is one. Some programs give theirs another name, or none at all.
fn database_in(path: &Path) -> Option<Engine> {
    let mut start = [0; 16];
    let has_start = File::open(path).and_then(|mut file| file.read_exact(&mut start)).is_ok();
    match &start {
        b"SQLite format 3\0" if has_start => return Some(Engine::Sqlite),
        [_, _, _, _, _, _, _, _, b'D', b'U', b'C', b'K', ..] if has_start => return Some(Engine::DuckDb),
        _ => {}
    }
    // A new one can still be empty.
    let extension = path.extension()?.to_string_lossy().to_lowercase();
    DATABASES.iter().find(|(name, _)| *name == extension).map(|(_, engine)| *engine)
}

pub fn is_parquet(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("parquet"))
}

impl MainWindow {
    pub fn grant(&mut self, asked: Asked, window: &mut Window, cx: &mut Context<Self>) {
        let Asked { wish, caller } = asked;
        match wish {
            Wish::Open { files, line, waits } => {
                self.open_paths(&files, window, cx);
                if let Some(line) = line {
                    let files = files.clone();
                    self.in_all_windows(window, cx, move |app, _, cx| app.go_to_line_of(&files, line, cx));
                }
                if waits {
                    cx.default_global::<Waiting>().0.push((files, caller));
                    Waiting::check(cx);
                }
            }
            Wish::Compare([left, right]) => self.compare_files(left, right, window, cx),
            Wish::Merge(versions) => {
                let source = self.current_source(cx).and_then(|id| self.workspace.read(cx).source(id));
                let dialect = source.map_or(Dialect::Postgres, |source| source.engine.dialect());
                let opened = MergeDialog::open(versions, dialect, caller, window, cx);
                self.show(opened, cx);
            }
            Wish::Change(change) => {
                let changed = self.change_source(&change, window, cx).map_err(|error| error.message);
                caller.answer(&serde_json::to_string(&changed).expect("it has only texts"));
            }
        }
    }

    fn go_to_line_of(&mut self, files: &[PathBuf], line: usize, cx: &mut Context<Self>) {
        for console in self.tabs.consoles(cx) {
            let content = console.read(cx).content();
            if matches!(&content, TabContent::File(path) if files.contains(path)) {
                console.read(cx).editor.clone().update(cx, |editor, cx| editor.show_line(line, cx));
            }
        }
    }

    /// Lies above everything while the user drags something, and shows that the window takes files.
    /// What comes from within the app goes through it.
    pub(super) fn file_drop_zone(window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        // After typing, nothing counts as below the pointer until the mouse moves in this window.
        // Files that come from another app do not count as such a move, and would be ignored.
        if window.last_input_was_keyboard() {
            let (position, modifiers) = (window.mouse_position(), window.modifiers());
            let moved = MouseMoveEvent { position, pressed_button: Some(MouseButton::Left), modifiers };
            window.defer(cx, move |window, cx| {
                window.dispatch_event(PlatformInput::MouseMove(moved), cx);
            });
        }
        let light = palette(cx).accent.opacity(0.12);
        div()
            .id("file-drop")
            .absolute()
            .inset_0()
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(light))
            .on_drop(cx.listener(Self::on_drop_paths))
    }

    fn on_drop_paths(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        self.open_paths(paths.paths(), window, cx);
    }

    /// Opens what comes from another program: a script in a tab, a folder in the panel, and a
    /// database as a data source, which can be a new one.
    pub fn open_paths(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let mut new = Vec::new();
        for path in paths {
            if path.is_dir() {
                self.attach_folder(path.clone(), cx);
            } else if let Some(engine) = database_in(path) {
                let database = path.display().to_string();
                let source = DataSource { database, ..DataSource::new(engine) };
                let mut known = self.workspace.read(cx).sources().iter();
                let known = known.find(|known| known.is_same_database(&source)).cloned();
                if let Some(known) = known {
                    self.go_to_panel(Panel::Explorer, Some((known, Spot::Source)), cx);
                } else if !self.go_to_new_source(&source, window, cx) {
                    new.push(source);
                }
            } else {
                self.open_file(path.clone(), window, cx);
            }
        }
        if !new.is_empty() {
            self.show_sources(new, None, window, cx);
        }
    }

    /// Goes to the one for the same file, if it already waits in the dialog.
    fn go_to_new_source(&self, source: &DataSource, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let dialog = self.sources_dialog.upgrade();
        dialog.is_some_and(|dialog| dialog.update(cx, |dialog, cx| dialog.go_to_file(source, window, cx)))
    }

    /// Reads files like tables. DuckDB can do that without a database of its own, so that one in memory does, which is
    /// made with the first file.
    pub fn query_files(&mut self, files: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let in_memory = |source: &&DataSource| source.engine == Engine::DuckDb && source.database.is_empty();
        let known = self.workspace.read(cx).sources().iter().find(in_memory).map(|source| source.id);
        let source = known.map_or_else(
            || {
                let new = DataSource { name: "DuckDB".into(), ..DataSource::new(Engine::DuckDb) };
                self.workspace.update(cx, |workspace, cx| workspace.paste(vec![new], "", cx)).map(|ids| ids[0])
            },
            Ok,
        );
        match source {
            Ok(source) => {
                // DuckDB takes these letters for a pattern, which could find other files.
                let letter = |letter| match letter {
                    '[' | '*' | '?' => format!("[{letter}]"),
                    _ => letter.to_string(),
                };
                let name = |file: &PathBuf| {
                    let path = file.display().to_string();
                    // The long way to write a path of Windows starts like this, which is no pattern.
                    let (start, rest) = path.split_at(if path.starts_with(r"\\?\") { 4 } else { 0 });
                    let rest: String = rest.chars().map(letter).collect();
                    literal(Engine::DuckDb, &Value::Text(format!("{start}{rest}")))
                };
                let queries: Vec<_> = files.iter().map(|file| format!("SELECT * FROM {};\n", name(file))).collect();
                if self.new_query(source, &queries.join("\n"), window, cx) {
                    self.on_run(&Run, window, cx);
                }
            }
            Err(error) => self.show(Err(error), cx),
        }
    }

    pub(super) fn on_query_files(&mut self, _: &QueryFiles, window: &mut Window, cx: &mut Context<Self>) {
        choose_files(window, cx, |app, files, window, cx| app.query_files(&files, window, cx));
    }

    fn attach_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.files.update(cx, |files, cx| files.attach(folder, cx));
        self.go_to_panel(Panel::Files, None, cx);
    }

    pub(super) fn on_attach_folder(&mut self, _: &AttachFolder, window: &mut Window, cx: &mut Context<Self>) {
        choose_folder(window, cx, |app, folder, _, cx| app.attach_folder(folder, cx));
    }

    pub(super) fn on_show_files(&mut self, _: &ShowFiles, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_panel(Panel::Files, window, cx);
    }

    /// Where the text of a tab is on disk.
    pub(super) fn path_of(&self, tab: &Tab, cx: &App) -> Option<PathBuf> {
        self.path_of_text(&tab.saved(cx)?, cx)
    }

    pub(super) fn path_of_text(&self, saved: &SavedTab, cx: &App) -> Option<PathBuf> {
        match &saved.content {
            TabContent::File(path) | TabContent::Csv { path, .. } => Some(path.clone()),
            TabContent::Console(name) => {
                let workspace = self.workspace.read(cx);
                Some(workspace.store.console_path(workspace.console(saved.source, name)?))
            }
            _ => None,
        }
    }

    pub(super) fn copy_path(&self, tab: &Tab, cx: &mut Context<Self>) {
        if let Some(path) = self.path_of(tab, cx) {
            clips::copy(path.display().to_string(), cx);
        }
    }

    pub(super) fn show_in_file_manager(&self, tab: &Tab, cx: &mut Context<Self>) {
        if let Some(path) = self.path_of(tab, cx) {
            cx.reveal_path(&path);
        }
    }

    pub(super) fn on_copy_path(&mut self, _: &CopyPath, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.active() {
            self.copy_path(tab, cx);
        }
    }

    pub(super) fn on_show_in_file_manager(&mut self, _: &ShowInFileManager, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.active() {
            self.show_in_file_manager(tab, cx);
        }
    }

    /// The user has renamed a file or a folder. All that is about it goes along.
    pub(super) fn file_moved(&mut self, from: &Path, to: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let moved = {
            let (from, to) = (from.to_owned(), to.to_owned());
            move |path: &Path| {
                let rest = path.strip_prefix(&from).ok()?;
                // Joining nothing would add a slash.
                Some(if rest.as_os_str().is_empty() { to.clone() } else { to.join(rest) })
            }
        };
        let kept = self.workspace.read(cx).store.move_versions(&moved);
        self.show(kept, cx);
        let kept = self.workspace.update(cx, |workspace, cx| workspace.files_moved(&moved, cx));
        self.show(kept, cx);
        let change = move |tab: &mut SavedTab| {
            if let TabContent::File(path) | TabContent::Csv { path, .. } = &mut tab.content
                && let Some(to) = moved(path)
            {
                *path = to;
            }
        };
        self.change_tabs(change, window, cx);
    }

    /// Files that are open already run there from now on as well.
    pub(super) fn set_file_source(
        &mut self,
        path: &Path,
        target: Option<Target>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let saved = self.workspace.update(cx, |workspace, cx| workspace.set_target(path, target, cx));
        self.show(saved, cx);
        let path = path.to_owned();
        self.in_all_windows(window, cx, move |app, window, cx| {
            for console in app.tabs.consoles(cx) {
                if console.read(cx).path().is_some_and(|file| file.starts_with(&path)) {
                    console.update(cx, |console, cx| console.follow_target(window, cx));
                }
            }
        });
    }

    pub(super) fn rename_console(&mut self, console: &Console, window: &mut Window, cx: &mut Context<Self>) {
        let (app, console, now) = (cx.weak_entity(), console.clone(), console.name.clone());
        ask_for_text(tr!("Rename Console"), tr!("Name"), now, window, cx, move |name, window, cx| {
            let name = name.trim();
            if name != console.name {
                let _ = app.update(cx, |app, cx| {
                    let renamed = app.move_console(&console, name, window, cx);
                    app.show(renamed, cx);
                });
            }
        });
    }

    fn move_console(
        &mut self,
        console: &Console,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if !is_file_name(name) {
            return Err(DbError::query(tr!("This is not a name for a file")));
        }
        let content = TabContent::Console(console.name.clone());
        for open in self.consoles_everywhere(cx) {
            open.update(cx, |open, cx| if open.content() == content { open.save_console(cx) } else { Ok(()) })?;
        }
        let (source, to) = (console.source, name.to_owned());
        self.workspace.update(cx, |workspace, cx| workspace.rename_console(console, name, cx))?;
        let store = self.workspace.read(cx).store.clone();
        let [old, new] =
            [&console.name, &to].map(|name| store.console_path(&Console { name: name.clone(), ..console.clone() }));
        let kept = store.move_versions(|path| (path == old).then(|| new.clone()));
        let change = move |tab: &mut SavedTab| {
            if (tab.source, &tab.content) == (source, &content) {
                tab.content = TabContent::Console(to.clone());
            }
        };
        self.change_tabs(change, window, cx);
        if let Some(source) = self.workspace.read(cx).source(source).cloned() {
            let spot = Spot::Console(name.to_owned());
            self.explorer.update(cx, |explorer, cx| explorer.reveal(&source, &spot, window, cx));
        }
        kept
    }

    fn consoles_everywhere(&self, cx: &App) -> Vec<Entity<ConsoleTab>> {
        let others = Windows::others(self.handle, cx).into_iter().filter_map(|(_, app)| app.upgrade());
        let others = others.flat_map(|app| app.read(cx).tabs.consoles(cx));
        self.tabs.consoles(cx).into_iter().chain(others).collect()
    }

    /// Something that tabs are about has another name now.
    fn change_tabs(&mut self, change: impl Fn(&mut SavedTab) + 'static, window: &mut Window, cx: &mut Context<Self>) {
        let changed = Bookmarks::change(cx, |list| list.iter_mut().for_each(|b| change(&mut b.tab)));
        self.show(changed, cx);
        Windows::change_recent(cx, &change);
        self.in_all_windows(window, cx, move |app, _, cx| {
            for console in app.tabs.consoles(cx) {
                console.update(cx, |console, cx| {
                    let mut tab = console.to_save();
                    change(&mut tab);
                    if tab.content != console.content() {
                        console.follow_name(tab.content, cx);
                    }
                });
            }
            for tab in app.tabs.iter() {
                match tab {
                    Tab::Waiting(tab) => tab.update(cx, |tab, _| change(&mut tab.saved)),
                    Tab::Csv(tab) => {
                        let old = tab.read(cx).content();
                        let mut saved = SavedTab::new(&tab.read(cx).source, old.clone());
                        change(&mut saved);
                        if let TabContent::Csv { path, .. } = saved.content.clone()
                            && saved.content != old
                        {
                            tab.update(cx, |tab, cx| tab.follow_name(path, cx));
                        }
                    }
                    _ => {}
                }
            }
            app.tabs.change_closed(&change);
        });
    }
}
