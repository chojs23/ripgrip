//! Goes through the texts of tabs, consoles and files.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{App, Context, SharedString, Task, Window, component::input::Rope, prelude::*};
use ripgrip_db::{
    Catalog, Console, Ended, SavedTab, Store, TabContent,
    text_search::{FoundLine, TextSearch},
};
use ripgrip_sql::Dialect;
use uuid::Uuid;

use crate::{
    action::Action,
    app::{MainWindow, tab::Tab, windows::Windows},
    editor::SqlEditor,
    files::SqlFile,
};

/// The list of what was found grows in such steps.
const STEP: Duration = Duration::from_millis(100);

/// Something with a text.
#[derive(Clone)]
pub(super) enum Script {
    Console(Console),
    File(PathBuf),
}

pub(super) struct FoundFile {
    pub script: Script,
    pub path: PathBuf,
    pub name: SharedString,
    pub lines: Vec<FoundLine>,
}

/// Finds the lines in the text of a path that belong into the list.
pub(super) type Finder = Arc<dyn Fn(&Path, &str) -> Vec<FoundLine> + Send + Sync>;

/// What is left to look through.
pub(super) struct Work {
    scripts: Box<dyn Iterator<Item = (Script, PathBuf)> + Send>,
    /// The texts of the tabs, which can be newer than those on disk.
    open: HashMap<PathBuf, Rope>,
    /// The paths of the tabs by the real ones.
    names: HashMap<PathBuf, PathBuf>,
    finder: Finder,
    /// The real paths. A folder can be in another one, and a link next to its file.
    seen: HashSet<PathBuf>,
}

impl Work {
    pub fn new(
        scripts: Box<dyn Iterator<Item = (Script, PathBuf)> + Send>,
        open: HashMap<PathBuf, Rope>,
        finder: Finder,
    ) -> Self {
        let names = open.keys().map(|path| (real(path), path.clone())).collect();
        Self { scripts, open, names, finder, seen: HashSet::new() }
    }

    /// Goes on for a moment. Also says whether there is more.
    pub fn step(&mut self) -> (Vec<FoundFile>, bool) {
        let (end, mut found) = (Instant::now() + STEP, Vec::new());
        while Instant::now() < end {
            let Some((mut script, mut path)) = self.scripts.next() else { return (found, false) };
            let real = real(&path);
            if let (Script::File(file), Some(name)) = (&mut script, self.names.get(&real)) {
                (*file, path) = (name.clone(), name.clone());
            }
            if !self.seen.insert(real) {
                continue;
            }
            // Pictures and the like are no texts, and that is no error here.
            let Some(text) = read(&path, self.open.get(&path)) else { continue };
            let lines = (self.finder)(&path, &text);
            if !lines.is_empty() {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned().into();
                found.push(FoundFile { script, path, name, lines });
            }
        }
        (found, true)
    }
}

/// One file can have several paths. Replacing in each of them would change its text more than once.
fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_owned())
}

pub(super) fn read(path: &Path, open: Option<&Rope>) -> Option<String> {
    match open {
        Some(text) => Some(text.to_string()),
        None => SqlFile::open(path.to_owned()).ok().map(|(_, text)| text),
    }
}

/// The language of the text of a path.
pub(super) type Language = Arc<dyn Fn(&Path) -> Dialect + Send + Sync>;

/// What to put in the place of what was found.
pub(super) struct Replacement {
    pub search: Arc<TextSearch>,
    pub with: String,
    pub language: Language,
    /// The files, each with the only line that changes if not all do.
    pub files: HashMap<PathBuf, Option<FoundLine>>,
}

impl Replacement {
    /// Writes a file that is not open in a tab. Returns what went wrong.
    fn write(&self, path: &Path, store: &Store) -> Option<String> {
        let only = self.files.get(path)?.as_ref();
        let written = SqlFile::open(path.to_owned()).and_then(|(mut file, mut text)| {
            if let Some((edit, _)) = self.search.replace(&text, (self.language)(path), &self.with, only) {
                store.keep_version(path, &text, Ended::Replaced)?;
                text.replace_range(edit.range, &edit.text);
                file.write(&text)?;
            }
            Ok(())
        });
        written.err().map(|error| error.message)
    }
}

impl MainWindow {
    /// The texts of the tabs in all windows, with the paths where they belong.
    pub(in crate::app) fn open_texts(&self, cx: &App) -> HashMap<PathBuf, Rope> {
        let mut texts = self.own_texts(cx);
        for (_, other) in Windows::others(self.handle, cx) {
            if let Some(other) = other.upgrade() {
                texts.extend(other.read(cx).own_texts(cx));
            }
        }
        texts
    }

    fn own_texts(&self, cx: &App) -> HashMap<PathBuf, Rope> {
        self.of_editors(cx, |editor, cx| editor.rope(cx))
    }

    /// The data sources that the texts in the tabs run on, with the structure as they see it.
    pub(super) fn databases_of_texts(&self, cx: &App) -> HashMap<PathBuf, (Uuid, Option<Arc<Catalog>>)> {
        let mut databases = self.of_editors(cx, SqlEditor::database);
        for (_, other) in Windows::others(self.handle, cx) {
            if let Some(other) = other.upgrade() {
                databases.extend(other.read(cx).of_editors(cx, SqlEditor::database));
            }
        }
        databases
    }

    /// Asks the editors of the tabs in this window, by the paths of their texts.
    fn of_editors<R>(&self, cx: &App, ask: impl Fn(&SqlEditor, &App) -> R) -> HashMap<PathBuf, R> {
        let answer = |tab: &Tab| match tab {
            Tab::Console(view) => Some((self.path_of(tab, cx)?, ask(view.read(cx).editor.read(cx), cx))),
            _ => None,
        };
        self.tabs.iter().filter_map(answer).collect()
    }

    /// A file that is not open yet runs on this data source, or on the one that the user works with.
    pub(super) fn open_found(
        &mut self,
        script: &Script,
        place: Range<usize>,
        source: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = source.and_then(|id| self.workspace.read(cx).source(id)).cloned();
        let wanted = match script {
            Script::Console(console) => self.wanted(&Action::OpenConsole(console.clone()), cx),
            Script::File(path) => {
                let source = source.or_else(|| self.source_of_files(cx));
                source.map(|source| SavedTab::new(&source, TabContent::File(path.clone())))
            }
        };
        if let Some(wanted) = wanted {
            self.open_at(&wanted, move |editor, cx| editor.show_place(place.clone(), cx), window, cx);
        }
    }

    /// Opens a text, and goes somewhere in it. It may be in another window.
    pub(in crate::app) fn open_at(
        &mut self,
        wanted: &SavedTab,
        go: impl Fn(&mut SqlEditor, &mut Context<SqlEditor>) + Clone + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.find_open(wanted, cx).is_none() {
            let (tab, go) = (wanted.clone(), go.clone());
            if self.leave_to_other(wanted, cx, move |app, window, cx| app.open_at(&tab, go.clone(), window, cx)) {
                return;
            }
        }
        self.open(wanted.clone(), window, cx);
        // It is not there if it could not be opened.
        let open = self.tabs.active().filter(|tab| tab.saved(cx).is_some_and(|open| open.is_same_as(wanted)));
        if let Some(Tab::Console(tab)) = open {
            tab.read(cx).editor.clone().update(cx, |editor, cx| go(editor, cx));
        }
    }

    /// Changes the tabs through their editors, where Undo takes it back, and all other files on
    /// the disk. The result tells what went wrong.
    pub(super) fn replace_found(
        &mut self,
        replacement: Arc<Replacement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Vec<String>> {
        let open = self.open_texts(cx);
        let in_tabs = replacement.clone();
        self.in_all_windows(window, cx, move |app, window, cx| {
            for console in app.tabs.consoles(cx) {
                if let Some(path) = app.path_of_text(&console.read(cx).to_save(), cx)
                    && let Some(only) = in_tabs.files.get(&path)
                {
                    console.update(cx, |console, cx| console.keep_version(Ended::Replaced, cx));
                    console.read(cx).editor.clone().update(cx, |editor, cx| {
                        editor.replace_found(&in_tabs.search, &in_tabs.with, only.as_ref(), window, cx);
                    });
                }
            }
        });
        let store = self.workspace.read(cx).store.clone();
        cx.background_spawn(async move {
            let closed = replacement.files.keys().filter(|path| !open.contains_key(*path));
            closed.filter_map(|path| replacement.write(path, &store)).collect()
        })
    }
}
