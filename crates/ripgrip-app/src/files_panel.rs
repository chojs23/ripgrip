//! The folders that the user has attached, with the files in them.

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    ops::Range,
    path::{Path, PathBuf},
};

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable, Role, ScrollStrategy,
    UniformListScrollHandle, WeakEntity, Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        button::Button,
        menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem, ShowContextMenu},
        scroll::{ScrollableElement as _, ScrollbarAxis},
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    uniform_list,
};
use ripgrip_db::{Ended, Panel, Target, csv_table::is_csv};
use ripgrip_sql::duckdb;

use crate::{
    action::Action,
    files::{SqlFile, choose_folder, is_file_name},
    keys::bind,
    language::tr,
    line_dialog::ask_for_text,
    panel::panel_bar,
    theme::{TEXT, dp, palette},
    widgets::{MenuKey, Question, TreeRow, ask, icon_button, long_menu, show_start, tree_list, tree_row},
    workspace::Workspace,
};

const CONTEXT: &str = "Files";

#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = files, no_json)]
enum Key {
    Previous,
    Next,
    Unfold,
    Fold,
    Open,
    /// As a table instead of a text, or the other way around.
    OpenOther,
    /// As a table in a query.
    Query,
    NewFile,
    NewFolder,
    Find,
    Compare,
    Versions,
    CopyPath,
    Show,
    Rename,
    Delete,
    Detach,
}

pub fn bind_keys(cx: &mut App) {
    bind("up", Key::Previous, Some(CONTEXT), cx);
    bind("down", Key::Next, Some(CONTEXT), cx);
    bind("right", Key::Unfold, Some(CONTEXT), cx);
    bind("left", Key::Fold, Some(CONTEXT), cx);
    bind("enter", Key::Open, Some(CONTEXT), cx);
    bind("f2", Key::Rename, Some(CONTEXT), cx);
    bind("shift-f6", Key::Rename, Some(CONTEXT), cx);
    bind("delete", Key::Delete, Some(CONTEXT), cx);
    // The usual key for it on a Mac.
    bind("secondary-backspace", Key::Delete, Some(CONTEXT), cx);
}

struct Entry {
    path: PathBuf,
    is_folder: bool,
}

#[derive(Clone)]
struct Line {
    path: PathBuf,
    depth: usize,
    /// Only a folder can be open or closed.
    open: Option<bool>,
    /// Why the folder above cannot be read.
    problem: Option<String>,
}

pub struct FilesPanel {
    workspace: Entity<Workspace>,
    folders: Vec<PathBuf>,
    open: HashSet<PathBuf>,
    /// What is in the folders that were opened so far.
    entries: HashMap<PathBuf, Result<Vec<Entry>, String>>,
    /// The visible lines, as drawn last.
    lines: Vec<Line>,
    selected: Option<PathBuf>,
    /// The selected line comes into view as soon as it is there.
    reveals: bool,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    menu_key: MenuKey,
}

impl EventEmitter<Action> for FilesPanel {}

impl Focusable for FilesPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl FilesPanel {
    pub fn new(workspace: &Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let folders = workspace.read(cx).store.load_folders();
        // The lines name data sources.
        cx.observe(workspace, |_, _, cx| cx.notify()).detach();
        let mut panel = Self {
            workspace: workspace.clone(),
            open: folders.iter().cloned().collect(),
            folders,
            entries: HashMap::new(),
            lines: Vec::new(),
            selected: None,
            reveals: false,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            menu_key: MenuKey::default(),
        };
        for folder in panel.folders.clone() {
            panel.read(folder, cx);
        }
        panel
    }

    // ------------------------------------------------------------------------
    // Folders
    // ------------------------------------------------------------------------

    pub fn folders(&self) -> &[PathBuf] {
        &self.folders
    }

    /// Shows a folder from now on.
    pub fn attach(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        if !self.folders.contains(&folder) {
            self.folders.push(folder.clone());
            self.save_folders(cx);
        }
        self.open.insert(folder.clone());
        self.selected = Some(folder.clone());
        self.reveals = true;
        self.read(folder, cx);
    }

    fn save_folders(&self, cx: &mut Context<Self>) {
        if let Err(error) = self.workspace.read(cx).store.save_folders(&self.folders) {
            cx.emit(Action::error(error.message));
        }
    }

    /// Reads the folders again, as other programs change them too.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        for folder in self.entries.keys().cloned().collect::<Vec<_>>() {
            self.read(folder, cx);
        }
    }

    /// A folder can be on a slow disk or in the network, so nothing waits for it.
    fn read(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let path = folder.clone();
        let entries = cx.background_executor().spawn(async move { entries(&path) });
        cx.spawn(async move |panel, cx| {
            let entries = entries.await;
            let _ = panel.update(cx, |panel, cx| {
                panel.entries.insert(folder, entries);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Selects a file, if one of the folders has it.
    pub fn reveal(&mut self, path: &Path, cx: &mut Context<Self>) -> bool {
        let Some(root) = self.folders.iter().find(|folder| path.starts_with(folder)).cloned() else { return false };
        for folder in path.ancestors().skip(1).take_while(|folder| folder.starts_with(&root)) {
            if self.open.insert(folder.to_owned()) || !self.entries.contains_key(folder) {
                self.read(folder.to_owned(), cx);
            }
        }
        self.selected = Some(path.to_owned());
        self.reveals = true;
        cx.notify();
        true
    }

    fn rebuild(&mut self) {
        let mut lines = Vec::new();
        // The next one is at the end.
        let mut left: Vec<(PathBuf, usize, bool)> = self.folders.iter().rev().map(|f| (f.clone(), 0, true)).collect();
        while let Some((path, depth, is_folder)) = left.pop() {
            let open = is_folder.then(|| self.open.contains(&path));
            match self.entries.get(&path).filter(|_| open == Some(true)) {
                Some(Ok(entries)) => {
                    left.extend(entries.iter().rev().map(|entry| (entry.path.clone(), depth + 1, entry.is_folder)));
                    lines.push(Line { path, depth, open, problem: None });
                }
                Some(Err(problem)) => {
                    lines.push(Line { path: path.clone(), depth, open, problem: None });
                    lines.push(Line { path, depth: depth + 1, open: None, problem: Some(problem.clone()) });
                }
                None => lines.push(Line { path, depth, open, problem: None }),
            }
        }
        self.lines = lines;
    }

    // ------------------------------------------------------------------------
    // What the user does
    // ------------------------------------------------------------------------

    fn selected_index(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.lines.iter().position(|line| line.path == *selected && line.problem.is_none())
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(line) = self.lines.get(index).filter(|line| line.problem.is_none()) {
            self.selected = Some(line.path.clone());
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn toggle(&mut self, folder: &Path, cx: &mut Context<Self>) {
        if !self.open.remove(folder) {
            self.open.insert(folder.to_owned());
            self.read(folder.to_owned(), cx);
        }
        cx.notify();
    }

    fn on_key(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.selected_index() else { return self.select(0, cx) };
        let line = self.lines[index].clone();
        match (key, line.open) {
            (Key::Previous, _) => self.select(index.saturating_sub(1), cx),
            (Key::Next, _) | (Key::Unfold, Some(true)) => self.select(index + 1, cx),
            (Key::Unfold, Some(false)) | (Key::Fold, Some(true)) => self.toggle(&line.path, cx),
            (Key::Unfold, None) => {}
            (Key::Fold, _) => {
                if let Some(parent) = self.lines[..index].iter().rposition(|other| other.depth < line.depth) {
                    self.select(parent, cx);
                }
            }
            (key, _) => self.act(*key, &line, window, cx),
        }
        if let Some(index) = self.selected_index() {
            show_start(&self.scroll, self.lines[index].depth, cx);
        }
    }

    fn act(&mut self, key: Key, line: &Line, window: &mut Window, cx: &mut Context<Self>) {
        let path = line.path.clone();
        let is_attached = self.folders.contains(&path);
        match key {
            Key::Open if line.open.is_some() => self.toggle(&path, cx),
            Key::Open => cx.emit(Action::OpenFile(path)),
            Key::OpenOther => cx.emit(Action::EditFile { as_table: !is_csv(&path), path }),
            Key::Query => cx.emit(Action::QueryFiles(vec![path])),
            Key::Find => cx.emit(Action::FindInFolder(path)),
            Key::Compare => cx.emit(Action::CompareFile(path)),
            Key::Versions => cx.emit(Action::ShowVersions(path)),
            Key::CopyPath => cx.emit(Action::Copy(path.display().to_string())),
            Key::Show => cx.reveal_path(&path),
            Key::NewFile => {
                self.ask_for_name(tr!("New SQL File"), String::new(), window, cx, move |panel, name, cx| {
                    let name = if name.contains('.') { name.to_owned() } else { format!("{name}.sql") };
                    let file = path.join(name);
                    File::create_new(&file).map_err(|error| describe(&file, &error))?;
                    panel.open.insert(path.clone());
                    panel.refresh_parent(&file, cx);
                    cx.emit(Action::OpenFile(file));
                    Ok(())
                })
            }
            Key::NewFolder => {
                self.ask_for_name(tr!("New Folder"), String::new(), window, cx, move |panel, name, cx| {
                    let folder = path.join(name);
                    fs::create_dir(&folder).map_err(|error| describe(&folder, &error))?;
                    panel.open.insert(path.clone());
                    panel.refresh_parent(&folder, cx);
                    Ok(())
                })
            }
            // Those belong to where the user has put them, and only leave this list.
            Key::Rename | Key::Delete if is_attached => {}
            Key::Rename => {
                let now = file_name(&path);
                self.ask_for_name(tr!("Rename File"), now, window, cx, move |panel, name, cx| {
                    let to = path.with_file_name(name);
                    if to != path && is_taken(&to, &path) {
                        return Err(tr!("{file} exists already", file = to.display()));
                    }
                    fs::rename(&path, &to).map_err(|error| describe(&path, &error))?;
                    panel.refresh_parent(&to, cx);
                    cx.emit(Action::FileMoved { from: path.clone(), to });
                    Ok(())
                });
            }
            Key::Delete => {
                let is_folder = line.open.is_some();
                let name = file_name(&path);
                let question = Question {
                    title: if is_folder { tr!("Delete Folder?") } else { tr!("Delete File?") },
                    message: match is_folder {
                        true => tr!("The folder {name} is deleted for good if it is empty.", name),
                        false => tr!("The file {name} is deleted for good.", name),
                    },
                    button: tr!("Delete"),
                };
                let panel = cx.weak_entity();
                ask(question, window, cx, move |_, cx| {
                    let _ = panel.update(cx, |panel, cx| {
                        // A file that is no text has no versions.
                        if !is_folder
                            && let Ok((_, text)) = SqlFile::open(path.clone())
                            && let Err(error) =
                                panel.workspace.read(cx).store.keep_version(&path, &text, Ended::Deleted)
                        {
                            cx.emit(Action::error(error.message));
                        }
                        let deleted = if is_folder { fs::remove_dir(&path) } else { fs::remove_file(&path) };
                        if let Err(error) = deleted {
                            cx.emit(Action::error(describe(&path, &error)));
                        }
                        panel.refresh_parent(&path, cx);
                    });
                });
            }
            Key::Detach => {
                self.folders.retain(|folder| *folder != path);
                self.save_folders(cx);
                cx.notify();
            }
            Key::Previous | Key::Next | Key::Unfold | Key::Fold => {}
        }
    }

    fn ask_for_name(
        &self,
        title: &'static str,
        now: String,
        window: &mut Window,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Self, &str, &mut Context<Self>) -> Result<(), String> + 'static,
    ) {
        let panel = cx.weak_entity();
        ask_for_text(title, tr!("Name"), now, window, cx, move |name, _, cx| {
            let name = name.trim();
            let _ = panel.update(cx, |panel, cx| {
                let done = match is_file_name(name) {
                    true => act(panel, name, cx),
                    false => Err(tr!("This is not a name for a file").into()),
                };
                if let Err(problem) = done {
                    cx.emit(Action::error(problem));
                }
            });
        });
    }

    fn refresh_parent(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.selected = Some(path.to_owned());
        if let Some(parent) = path.parent() {
            self.read(parent.to_owned(), cx);
        }
    }

    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        choose_folder(window, cx, |panel, folder, _, cx| panel.attach(folder, cx));
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    /// The label and the detail of a line.
    fn texts(&self, line: &Line, cx: &App) -> (String, String) {
        // Attached folders can have the same name.
        let parent = line.path.parent().filter(|_| line.depth == 0).map(|parent| parent.display().to_string());
        let workspace = self.workspace.read(cx);
        let target = workspace.own_target_of(&line.path).filter(|_| line.problem.is_none());
        let target = target.and_then(|target| Some(target.title(workspace.source(target.source)?)));
        let detail = [target, parent].into_iter().flatten().collect::<Vec<_>>().join("  ");
        (line.problem.clone().unwrap_or_else(|| file_name(&line.path)), detail)
    }

    fn row(&self, index: usize, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let (line, colors) = (self.lines[index].clone(), palette(cx));
        let is_attached = line.depth == 0;
        let (label, detail) = self.texts(&line, cx);
        let icon = match line.open {
            _ if line.problem.is_some() => IconName::CircleX,
            Some(true) => IconName::FolderOpen,
            Some(false) => IconName::Folder,
            None if label.ends_with(".sql") => IconName::FileCode,
            None => IconName::FileText,
        };
        let selected = line.problem.is_none() && self.selected.as_ref() == Some(&line.path);
        let row = TreeRow {
            index,
            depth: line.depth,
            open: line.open,
            icon: icon.into(),
            tint: if icon == IconName::FileCode { colors.link } else { colors.text_muted },
            mark: None,
            is_connected: false,
            label: label.into(),
            found: Vec::new(),
            badge: None,
            detail: detail.into(),
            is_message: line.problem.is_some(),
            selected,
            focused,
        };
        let folder = line.path.clone();
        let toggle = cx.listener(move |panel, _: &ClickEvent, _, cx| {
            cx.stop_propagation();
            panel.toggle(&folder, cx);
        });
        let (clicked, panel) = (line.clone(), cx.weak_entity());
        let focus = self.focus.clone();
        let row = tree_row(row, Box::new(toggle), cx)
            .when(selected, |row| row.child(self.menu_key.target()))
            .on_click(cx.listener(move |panel, event: &ClickEvent, window, cx| {
                panel.select(index, cx);
                if event.click_count() == 2 {
                    panel.act(Key::Open, &clicked, window, cx);
                }
            }))
            .context_menu(move |menu, window, cx| {
                let menu = menu.action_context(focus.clone());
                let item = |label: &'static str, key: Key| {
                    let (panel, line) = (panel.clone(), line.clone());
                    PopupMenuItem::new(label).action(Box::new(key)).on_click(move |_: &ClickEvent, window, cx| {
                        let _ = panel.update(cx, |panel, cx| panel.act(key, &line, window, cx));
                    })
                };
                if line.problem.is_some() {
                    return menu;
                }
                let other = if is_csv(&line.path) { tr!("Edit as Text") } else { tr!("Edit as Table") };
                let menu = match line.open {
                    Some(_) => menu
                        .item(item(tr!("New SQL File…"), Key::NewFile))
                        .item(item(tr!("New Folder…"), Key::NewFolder))
                        .separator()
                        .item(item(tr!("Find in Folder…"), Key::Find)),
                    None => menu
                        .item(item(tr!("Open"), Key::Open))
                        .item(item(other, Key::OpenOther))
                        .when(duckdb::reads_file(&file_name(&line.path)), |menu| {
                            menu.item(item(tr!("Query with SQL"), Key::Query))
                        })
                        .item(item(tr!("Compare With…"), Key::Compare))
                        .item(item(tr!("Earlier Versions…"), Key::Versions)),
                };
                let (chooser, path) = (panel.clone(), line.path.clone());
                let menu = menu
                    .separator()
                    .submenu(tr!("Data Source"), window, cx, move |menu, _, cx| source_menu(menu, &chooser, &path, cx))
                    .separator()
                    .item(item(tr!("Copy Path"), Key::CopyPath))
                    .item(item(tr!("Show in File Manager"), Key::Show))
                    .separator();
                match is_attached {
                    true => menu.item(item(tr!("Detach Folder"), Key::Detach)),
                    false => menu.item(item(tr!("Rename…"), Key::Rename)).item(item(tr!("Delete…"), Key::Delete)),
                }
            });
        div().w_full().px(dp(6.)).child(row).into_any_element()
    }
}

/// Where a file runs, or the files of a folder. Without a choice, that is where the user works at the time.
fn source_menu(menu: PopupMenu, panel: &WeakEntity<FilesPanel>, path: &Path, cx: &App) -> PopupMenu {
    let Some(open) = panel.upgrade() else { return menu };
    let workspace = open.read(cx).workspace.read(cx);
    let current = workspace.target_of(path);
    let sources = workspace.sources().iter().flat_map(|source| workspace.with_databases(source.id));
    let sources: Vec<_> = sources.map(|source| (source.title(), Some(Target::from(source)))).collect();
    let item = |menu: PopupMenu, (name, target): (String, Option<Target>)| {
        let (panel, path, is_current) = (panel.clone(), path.to_owned(), current == target.as_ref());
        menu.item(PopupMenuItem::new(name).checked(is_current).on_click(move |_, _, cx| {
            let choice = Action::SetFileSource { path: path.clone(), target: target.clone() };
            let _ = panel.update(cx, |_, cx| cx.emit(choice));
        }))
    };
    let menu = item(long_menu(menu, sources.len(), cx), (tr!("None").into(), None)).separator();
    sources.into_iter().fold(menu, item)
}

/// What is in a folder: other folders first, and nothing that is hidden.
fn entries(folder: &Path) -> Result<Vec<Entry>, String> {
    let entries = fs::read_dir(folder).map_err(|error| error.to_string())?;
    let visible = entries.flatten().filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'));
    let mut entries: Vec<Entry> = visible
        .map(|entry| {
            let path = entry.path();
            // This also looks at what a link leads to.
            Entry { is_folder: path.is_dir(), path }
        })
        .collect();
    entries.sort_by_cached_key(|entry| (!entry.is_folder, file_name(&entry.path).to_lowercase()));
    Ok(entries)
}

/// Whether something else than `from` has this name.
///
/// Some systems see no difference between capital and small letters, so `to` can be `from` itself. Then its folder
/// only has the old spelling.
fn is_taken(to: &Path, from: &Path) -> bool {
    let is_same = to.to_string_lossy().to_lowercase() == from.to_string_lossy().to_lowercase();
    match to.parent().filter(|_| is_same).map(fs::read_dir) {
        Some(Ok(entries)) => entries.flatten().any(|entry| Some(&*entry.file_name()) == to.file_name()),
        _ => to.exists(),
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

fn describe(path: &Path, error: &std::io::Error) -> String {
    format!("{}: {error}", path.display())
}

impl Render for FilesPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.rebuild();
        if self.reveals
            && let Some(index) = self.selected_index()
        {
            self.reveals = false;
            self.scroll.scroll_to_item(index, ScrollStrategy::Center);
            show_start(&self.scroll, self.lines[index].depth, cx);
        }
        let attach = icon_button(IconName::FolderPlus, tr!("Attach Folder"), true, cx)
            .on_click(cx.listener(|panel, _, window, cx| panel.choose_folder(window, cx)));
        let refresh = icon_button(IconName::RefreshCw, tr!("Refresh"), !self.folders.is_empty(), cx)
            .on_click(cx.listener(|panel, _, _, cx| panel.refresh(cx)));
        let bar = panel_bar(Panel::Files, [attach.into_any_element(), refresh.into_any_element()], cx);
        let panel = v_flex().size_full().text_size(TEXT).child(bar);
        if self.folders.is_empty() {
            let add = Button::new("first-folder").label(tr!("Attach Folder…"));
            let add = add.on_click(cx.listener(|panel, _, window, cx| panel.choose_folder(window, cx)));
            return panel.child(v_flex().items_center().p(dp(28.)).child(add));
        }
        let rows = cx.processor(|panel, range: Range<usize>, window, cx| {
            let focused = panel.focus.is_focused(window);
            range.map(|index| panel.row(index, focused, cx)).collect::<Vec<_>>()
        });
        let list = uniform_list("lines", self.lines.len(), rows);
        let lines = self.lines.iter().map(|line| {
            let (label, detail) = self.texts(line, cx);
            (line.depth, label, detail)
        });
        let list = tree_list(list, lines, &self.scroll, window, cx);
        let tree = div()
            .id("files")
            .role(Role::Tree)
            .aria_label(tr!("Files"))
            .test_support()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::on_key))
            .on_action(cx.listener(|panel, _: &ShowContextMenu, _, cx| {
                if let Some(index) = panel.selected_index() {
                    panel.select(index, cx);
                    panel.menu_key.press();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_free_if_only_its_spelling_changes() {
        let folder = tempfile::tempdir().unwrap();
        let [small, large] = ["a.sql", "A.sql"].map(|name| folder.path().join(name));
        fs::write(&small, "SELECT 1").unwrap();
        assert!(!is_taken(&large, &small));
        // Where the letters make a difference, this is another file.
        fs::write(&large, "SELECT 2").unwrap();
        let is_other = fs::read_dir(folder.path()).unwrap().count() == 2;
        assert_eq!(is_taken(&large, &small), is_other);
    }
}
