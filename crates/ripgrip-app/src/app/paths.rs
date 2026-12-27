//! Files from outside, and where those of the tabs are.

use std::path::{Path, PathBuf};

use gpui_kit::{App, Context, ExternalPaths, MouseButton, MouseMoveEvent, PlatformInput, Window, div, prelude::*};
use ripgrip_db::{DataSource, Engine, Panel, SavedTab, TabContent};

use crate::{
    app::{
        MainWindow,
        bookmarks::Bookmarks,
        commands::{AttachFolder, CopyPath, ShowFiles, ShowInFileManager},
        tab::Tab,
        windows::Windows,
    },
    clips,
    files::choose_folder,
    theme::palette,
};

/// What the file of an SQLite database is usually called.
const DATABASES: [&str; 5] = ["db", "db3", "sqlite", "sqlite3", "s3db"];

impl MainWindow {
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

    /// Opens what the user has dropped on the window: a script in a tab, a folder in the panel,
    /// and a database as a new data source.
    fn on_drop_paths(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        for path in paths.paths() {
            let extension = path.extension().map(|extension| extension.to_string_lossy().to_lowercase());
            if path.is_dir() {
                self.attach_folder(path.clone(), cx);
            } else if extension.is_some_and(|extension| DATABASES.contains(&&*extension)) {
                let mut source = DataSource::new(Engine::Sqlite);
                source.database = path.display().to_string();
                self.show_sources(vec![source], None, window, cx);
            } else {
                self.open_file(path.clone(), window, cx);
            }
        }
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
            TabContent::File(path) => Some(path.clone()),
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
        let change = |content: &mut TabContent| {
            if let TabContent::File(path) = content
                && let Some(to) = moved(path)
            {
                *path = to;
            }
        };
        let changed = Bookmarks::change(cx, |list| list.iter_mut().for_each(|b| change(&mut b.tab.content)));
        self.show(changed, cx);
        let kept = self.workspace.read(cx).store.move_versions(&moved);
        self.show(kept, cx);
        Windows::change_recent(cx, |tab| change(&mut tab.content));
        self.in_all_windows(window, cx, move |app, _, cx| {
            for console in app.tabs.consoles(cx) {
                console.update(cx, |console, cx| {
                    if let Some(to) = console.path().and_then(&moved) {
                        console.follow_path(to, cx);
                    }
                });
            }
            for tab in app.tabs.iter() {
                if let Tab::Waiting(tab) = tab {
                    tab.update(cx, |tab, _| {
                        if let TabContent::File(path) = &mut tab.saved.content
                            && let Some(to) = moved(path)
                        {
                            *path = to;
                        }
                    });
                }
            }
        });
    }
}
