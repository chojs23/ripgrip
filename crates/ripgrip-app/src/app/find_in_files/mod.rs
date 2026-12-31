//! Finds a text in all consoles and files, and replaces it. It also finds the places that use
//! something of the database.

mod texts;

use std::{
    collections::HashMap,
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, Focusable as _, Global, HighlightStyle, ScrollStrategy,
    SharedString, StyledText, Subscription, Task, UniformListScrollHandle, WeakEntity, Window,
    assets::IconName,
    component::{
        Disableable as _, WindowExt as _,
        button::Button,
        h_flex,
        input::{InputEvent, InputState, Rope},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::*,
    uniform_list,
};
use ripgrip_db::{
    DbObject, Engine,
    code::UsageSearch,
    text_search::{FoundLine, TextQuery, TextSearch, files_in, lines_with},
};
use ripgrip_sql::Dialect;
use uuid::Uuid;

use crate::{
    app::{
        MainWindow,
        commands::{FindInFiles, ReplaceInFiles},
        find_in_files::texts::{Finder, FoundFile, Language, Replacement, Script, Work, read},
    },
    editor::SqlEditor,
    files::MAX_SIZE,
    language::{counted, tr},
    search_list::{self, Key, search_row},
    theme::{ROW_HEIGHT, SMALL_TEXT, TEXT, code_font, dp, palette},
    widgets::{
        Question, ask, choice, dialog_button, dialog_footer, plain, small_text, spinner, tell, text_field,
        toggle_button,
    },
    workspace::Workspace,
};

const ROWS: f32 = 10.;
const PREVIEW_HEIGHT: f32 = 190.;
/// Nobody reads more than this. Without an end, one letter would find most lines of all files.
const MAX_LINES: usize = 5000;
/// Typing goes on for a moment before the search starts.
const PAUSE: Duration = Duration::from_millis(150);
const PATTERN: &str = "SELECT $columns$ FROM $table$";

#[derive(Clone, PartialEq)]
pub enum Within {
    Everywhere,
    Consoles,
    Folder(PathBuf),
}

impl Within {
    fn label(&self) -> SharedString {
        match self {
            Within::Everywhere => tr!("Everywhere").into(),
            Within::Consoles => tr!("Consoles").into(),
            Within::Folder(folder) => folder.display().to_string().into(),
        }
    }
}

/// What the dialog was about when it was open last, so that the user can go on with it.
#[derive(Clone)]
struct Last {
    query: TextQuery,
    with: String,
    scope: Within,
    chosen: Option<(PathBuf, usize)>,
}

impl Global for Last {}

/// Something of the database whose usages the dialog shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subject {
    pub source: Uuid,
    pub object: DbObject,
    pub column: Option<String>,
}

impl Subject {
    fn name(&self) -> String {
        match &self.column {
            Some(column) => format!("{}.{column}", self.object.name),
            None => self.object.name.clone(),
        }
    }
}

/// The usages that the dialog showed last, and the chosen one. So the user can go through them
/// one by one.
struct LastSubject(Subject, Option<(PathBuf, usize)>);

impl Global for LastSubject {}

struct Start {
    this: WeakEntity<MainWindow>,
    scope: Option<Within>,
    replaces: bool,
    subject: Option<Subject>,
}

pub struct FindDialog {
    app: WeakEntity<MainWindow>,
    workspace: Entity<Workspace>,
    folders: Vec<PathBuf>,
    /// Its text is in `field`.
    options: TextQuery,
    field: Entity<InputState>,
    with: Entity<InputState>,
    replaces: bool,
    scopes: Vec<Within>,
    /// Position in `scopes`.
    scope: usize,
    search: Option<Arc<TextSearch>>,
    /// The language of files that belong to no data source.
    usual: Dialect,
    /// Without it, the dialog is about a text.
    subject: Option<Subject>,
    /// Has the focus if there is no field.
    focus: FocusHandle,
    /// Why there is no search.
    problem: Option<String>,
    found: Vec<FoundFile>,
    /// Positions in `found`, and in the lines there.
    rows: Vec<(usize, usize)>,
    /// Position in `rows`.
    selected: usize,
    /// The line that is selected as soon as it is found.
    wanted: Option<(PathBuf, usize)>,
    /// It is there as long as it runs.
    running: Option<Task<()>>,
    preview: Entity<SqlEditor>,
    previewed: Option<PathBuf>,
    reading: Task<()>,
    scroll: UniformListScrollHandle,
    _subscriptions: [Subscription; 1],
}

impl FindDialog {
    fn new(app: &MainWindow, start: Start, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Start { this, scope, replaces, subject } = start;
        let last = cx.try_global::<Last>().filter(|_| subject.is_none()).cloned();
        let folders = app.files.read(cx).folders().to_vec();
        let mut scopes = vec![Within::Everywhere, Within::Consoles];
        scopes.extend(folders.iter().cloned().map(Within::Folder));
        let wanted = scope.or_else(|| last.as_ref().map(|last| last.scope.clone())).unwrap_or(Within::Everywhere);
        let scope = scopes.iter().position(|scope| *scope == wanted).unwrap_or_else(|| {
            scopes.push(wanted);
            scopes.len() - 1
        });
        let selected = app.tabs.active().and_then(|tab| tab.editor(cx)).and_then(|editor| {
            let selected = editor.read(cx).selected_text(cx);
            Some(selected).filter(|text| !text.is_empty() && !text.contains('\n'))
        });
        let mut field = |text: String, hint: &'static str| {
            cx.new(|cx| {
                let end = text.len();
                let mut field = InputState::new(window, cx).default_value(text).placeholder(hint);
                // Typing replaces what is there.
                field.set_selected_range(0..end, cx);
                field
            })
        };
        let options = last.as_ref().map(|last| last.query.clone()).unwrap_or_default();
        let text = selected.unwrap_or_else(|| options.text.clone());
        let is_same = text == options.text;
        let with = last.as_ref().map(|last| last.with.clone()).unwrap_or_default();
        let hint = if options.is_pattern { PATTERN } else { tr!("Text to find") };
        let (field, with) = (field(text, hint), field(with, tr!("Replace with")));
        let typed = cx.subscribe_in(&field, window, |dialog: &mut Self, _, event, window, cx| {
            if matches!(event, InputEvent::Change) {
                dialog.find(true, window, cx);
            }
        });
        let wanted = match &subject {
            Some(subject) => {
                let last = cx.try_global::<LastSubject>().filter(|last| last.0 == *subject);
                last.and_then(|last| last.1.clone())
            }
            None => last.and_then(|last| last.chosen).filter(|_| is_same),
        };
        // The colours are those of the database that the user works with.
        let source = subject.as_ref().map(|subject| subject.source).or_else(|| app.current_source(cx));
        let source = source.and_then(|id| app.workspace.read(cx).source(id));
        let (source, engine) = source.map_or((Uuid::nil(), Engine::Sqlite), |source| (source.id, source.engine));
        let preview = cx.new(|cx| SqlEditor::viewer(source, engine, &app.workspace, window, cx));
        Self {
            app: this,
            workspace: app.workspace.clone(),
            folders,
            options,
            field,
            with,
            replaces,
            scopes,
            scope,
            search: None,
            usual: if engine.dialect().is_sql() { engine.dialect() } else { Dialect::Postgres },
            subject,
            focus: cx.focus_handle(),
            problem: None,
            found: Vec::new(),
            rows: Vec::new(),
            selected: 0,
            wanted,
            running: None,
            preview,
            previewed: None,
            reading: Task::ready(()),
            scroll: UniformListScrollHandle::new(),
            _subscriptions: [typed],
        }
    }

    // ------------------------------------------------------------------------
    // Finding
    // ------------------------------------------------------------------------

    fn query(&self, cx: &App) -> TextQuery {
        TextQuery { text: self.field.read(cx).value().to_string(), ..self.options.clone() }
    }

    fn scripts(&self, open: &HashMap<PathBuf, Rope>, cx: &App) -> Box<dyn Iterator<Item = (Script, PathBuf)> + Send> {
        let workspace = self.workspace.read(cx);
        let consoles = workspace.sources().iter().filter_map(|source| workspace.state(source.id));
        let consoles = consoles.flat_map(|state| state.consoles.iter().cloned());
        let consoles =
            consoles.map(|console| (Script::Console(console.clone()), workspace.store.console_path(&console)));
        let file = |path: PathBuf| (Script::File(path.clone()), path);
        match &self.scopes[self.scope] {
            Within::Folder(folder) => Box::new(files_in(std::slice::from_ref(folder), MAX_SIZE).map(file)),
            Within::Consoles => Box::new(consoles.collect::<Vec<_>>().into_iter()),
            Within::Everywhere => {
                let mut open: Vec<_> = open.keys().cloned().collect();
                open.sort();
                let consoles = consoles.collect::<Vec<_>>().into_iter();
                // What is open comes last, as most of it is in the folders.
                Box::new(consoles.chain(files_in(&self.folders, MAX_SIZE).chain(open).map(file)))
            }
        }
    }

    /// Looks for the usages of something in the texts that run on its data source. A file that is
    /// not open can run anywhere, so it is taken for one of them.
    fn usage_finder(&self, subject: &Subject, cx: &App) -> Option<Finder> {
        let workspace = self.workspace.read(cx);
        let source = workspace.source(subject.source)?;
        let mut databases = HashMap::new();
        for root in workspace.sources() {
            let consoles = workspace.state(root.id).into_iter().flat_map(|state| &state.consoles);
            databases.extend(consoles.map(|console| {
                let database = console.database.as_deref();
                let id = database.map_or(root.id, |database| root.for_database(database).id);
                let catalog = workspace.catalog_in(id, console.schema.as_deref());
                (workspace.store.console_path(console), (id, catalog))
            }));
        }
        databases.extend(self.app.upgrade().map(|app| app.read(cx).databases_of_texts(cx)).unwrap_or_default());
        let search = UsageSearch::new(source.engine, subject.object.clone(), subject.column.clone());
        let (own, usual) = (subject.source, workspace.shared_catalog(subject.source));
        Some(Arc::new(move |path: &Path, text: &str| {
            let catalog = match databases.get(path) {
                Some((source, _)) if *source != own => return Vec::new(),
                Some((_, catalog)) => catalog,
                None => &usual,
            };
            lines_with(text, search.places(catalog.as_deref(), text))
        }))
    }

    /// A text has the language of the data source that it runs on.
    fn language(&self, cx: &App) -> Language {
        let workspace = self.workspace.read(cx);
        let mut known = HashMap::new();
        for source in workspace.sources() {
            let consoles = workspace.state(source.id).into_iter().flat_map(|state| &state.consoles);
            known.extend(consoles.map(|console| (workspace.store.console_path(console), source.engine.dialect())));
        }
        let open = self.app.upgrade().map(|app| app.read(cx).databases_of_texts(cx)).unwrap_or_default();
        let open = open.into_iter().filter_map(|(path, (id, _))| Some((path, workspace.source(id)?.engine.dialect())));
        known.extend(open);
        let (of_file, usual) = (workspace.languages_of_files(), self.usual);
        Arc::new(move |path| known.get(path).copied().or_else(|| of_file(path)).unwrap_or(usual))
    }

    fn finder(&self, cx: &App) -> Option<Finder> {
        match (&self.subject, self.search.clone()) {
            (Some(subject), _) => self.usage_finder(subject, cx),
            (None, Some(search)) => {
                let language = self.language(cx);
                Some(Arc::new(move |path: &Path, text: &str| search.lines(text, language(path))))
            }
            (None, None) => None,
        }
    }

    /// Starts again. What was found before stays on the screen until there is something new.
    fn find(&mut self, waits: bool, window: &mut Window, cx: &mut Context<Self>) {
        (self.search, self.problem, self.running) = (None, None, None);
        if self.subject.is_none() {
            let query = self.query(cx);
            if query.text.is_empty() {
                return self.clear(window, cx);
            }
            match TextSearch::new(&query) {
                Ok(search) => self.search = Some(Arc::new(search)),
                Err(error) => {
                    self.problem = Some(error.message);
                    return self.clear(window, cx);
                }
            }
        }
        self.running = Some(cx.spawn_in(window, async move |dialog, cx| {
            if waits {
                cx.background_executor().timer(PAUSE).await;
            }
            let texts = dialog.update(cx, |dialog, cx| {
                let open = dialog.open_texts(cx);
                Some((dialog.finder(cx)?, dialog.scripts(&open, cx), open))
            });
            let Ok(Some((finder, scripts, open))) = texts else { return };
            let mut work = cx.background_spawn(async move { Work::new(scripts, open, finder) }).await;
            let mut is_first = true;
            loop {
                let step = cx.background_spawn(async move {
                    let (found, has_more) = work.step();
                    (work, found, has_more)
                });
                let (left, found, has_more) = step.await;
                work = left;
                let goes_on = dialog.update_in(cx, |dialog, window, cx| {
                    if is_first {
                        dialog.clear(window, cx);
                    }
                    dialog.add(found, window, cx);
                    let goes_on = has_more && dialog.rows.len() < MAX_LINES;
                    if !goes_on {
                        // This ends the task, which has nothing left to do.
                        dialog.running = None;
                    }
                    goes_on
                });
                is_first = false;
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        }));
        cx.notify();
    }

    fn open_texts(&self, cx: &App) -> HashMap<PathBuf, Rope> {
        self.app.upgrade().map(|app| app.read(cx).open_texts(cx)).unwrap_or_default()
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.found.clear();
        self.rows.clear();
        // The text can be another one after a replacement.
        self.previewed = None;
        self.select(0, window, cx);
    }

    fn add(&mut self, found: Vec<FoundFile>, window: &mut Window, cx: &mut Context<Self>) {
        let is_first = self.rows.is_empty();
        for file in found {
            let index = self.found.len();
            let room = MAX_LINES - self.rows.len();
            self.rows.extend((0..file.lines.len()).take(room).map(|line| (index, line)));
            self.found.push(file);
        }
        let wanted = self.wanted.as_ref().and_then(|(path, number)| {
            let is_wanted = |&(file, line): &(usize, usize)| {
                let file: &FoundFile = &self.found[file];
                file.path == *path && file.lines[line].number >= *number
            };
            self.rows.iter().position(is_wanted)
        });
        if let Some(index) = wanted {
            self.wanted = None;
            self.select(index, window, cx);
        } else if is_first {
            self.select(0, window, cx);
        }
        cx.notify();
    }

    fn row(&self, index: usize) -> Option<(&FoundFile, &FoundLine)> {
        let &(file, line) = self.rows.get(index)?;
        Some((&self.found[file], &self.found[file].lines[line]))
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = index;
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        self.remember(cx);
        cx.notify();
        let Some((path, place)) = self.row(index).map(|(file, line)| (file.path.clone(), line.place.clone())) else {
            self.previewed = None;
            self.reading = Task::ready(());
            return self.preview.update(cx, |preview, cx| preview.set_text(String::new(), window, cx));
        };
        if self.previewed.as_ref() == Some(&path) {
            return self.preview.update(cx, |preview, cx| preview.show_place(place, cx));
        }
        let open = self.open_texts(cx).remove(&path);
        self.reading = cx.spawn_in(window, async move |dialog, cx| {
            let (from, open) = (path.clone(), open);
            let text = cx.background_spawn(async move { read(&from, open.as_ref()) }).await;
            let _ = dialog.update_in(cx, |dialog, window, cx| {
                dialog.previewed = Some(path);
                dialog.preview.update(cx, |preview, cx| {
                    preview.set_text(text.unwrap_or_default(), window, cx);
                    preview.show_place(place, cx);
                });
            });
        });
    }

    // ------------------------------------------------------------------------
    // What the user does
    // ------------------------------------------------------------------------

    fn on_step(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        self.wanted = None;
        self.select(key.step(self.selected, self.rows.len()), window, cx);
    }

    fn change(&mut self, change: impl FnOnce(&mut Self), window: &mut Window, cx: &mut Context<Self>) {
        change(self);
        self.find(false, window, cx);
    }

    /// Keeps what the dialog is about for the next time.
    fn remember(&self, cx: &mut App) {
        let chosen = self.row(self.selected).map(|(file, line)| (file.path.clone(), line.number));
        if let Some(subject) = &self.subject {
            return cx.set_global(LastSubject(subject.clone(), chosen));
        }
        let last = Last {
            query: self.query(cx),
            with: self.with.read(cx).value().to_string(),
            scope: self.scopes[self.scope].clone(),
            chosen,
        };
        cx.set_global(last);
    }

    /// Goes to the selected place. `false` if there is none.
    fn open_selected(dialog: &Entity<Self>, window: &mut Window, cx: &mut App) -> bool {
        let this = dialog.read(cx);
        let Some((file, line)) = this.row(this.selected) else { return false };
        let (script, place, app) = (file.script.clone(), line.place.clone(), this.app.clone());
        let source = this.subject.as_ref().map(|subject| subject.source);
        // The dialog gives the focus back when it closes, so that has to come first.
        window.defer(cx, move |window, cx| {
            let _ = app.update(cx, |app, cx| app.open_found(&script, place, source, window, cx));
        });
        true
    }

    fn ask_to_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let places = self.found.iter().flat_map(|file| &file.lines).map(|line| line.count).sum::<usize>();
        let (places, files) = (counted(places, "place"), counted(self.found.len(), "file"));
        let message = tr!("{places} in {files}. Files that are not open are saved at once.", places, files);
        let question = Question { title: tr!("Replace All?"), message, button: tr!("Replace All") };
        let dialog = cx.weak_entity();
        ask(question, window, cx, move |window, cx| {
            let _ = dialog.update(cx, |dialog, cx| dialog.replace(None, window, cx));
        });
    }

    /// Replaces the places in one line, or all of them.
    fn replace(&mut self, only: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(search), Some(app)) = (self.search.clone(), self.app.upgrade()) else { return };
        self.remember(cx);
        let files = match only {
            Some(row) => {
                let Some((file, line)) = self.row(row) else { return };
                HashMap::from([(file.path.clone(), Some(line.clone()))])
            }
            None => self.found.iter().map(|file| (file.path.clone(), None)).collect(),
        };
        // The next line is the one that the user goes on with.
        self.wanted = only.and_then(|row| self.row(row + 1)).map(|(file, line)| (file.path.clone(), line.number));
        let (with, language) = (self.with.read(cx).value().to_string(), self.language(cx));
        let replacement = Arc::new(Replacement { search, with, language, files });
        let done = app.update(cx, |app, cx| app.replace_found(replacement, window, cx));
        cx.spawn_in(window, async move |dialog, cx| {
            let problems = done.await;
            let _ = dialog.update_in(cx, |dialog, window, cx| {
                dialog.find(false, window, cx);
                if !problems.is_empty() {
                    tell(tr!("Not Everything Was Replaced"), problems.join("\n"), window, cx);
                }
            });
        })
        .detach();
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn draw_row(&self, index: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let colors = palette(cx);
        let (file, line) = self.row(index)?;
        let place = SharedString::from(format!("{}:{}", file.name, line.number));
        let style = HighlightStyle { background_color: Some(colors.found()), ..HighlightStyle::default() };
        let marks = line.marks.iter().map(|mark| (mark.clone(), style));
        let text = StyledText::new(line.text.clone()).with_highlights(marks.collect::<Vec<_>>());
        let press = cx.listener(move |dialog, event: &ClickEvent, window, cx| {
            dialog.wanted = None;
            dialog.select(index, window, cx);
            if event.click_count() == 2 {
                let dialog = cx.entity();
                // This reads the dialog, which is not possible while it handles a click.
                window.defer(cx, move |window, cx| {
                    window.close_dialog(cx);
                    Self::open_selected(&dialog, window, cx);
                });
            }
        });
        let row = search_row(index, line.text.clone().into(), index == self.selected, cx)
            .on_click(press)
            .child(div().flex_1().min_w_0().truncate().font_family(code_font(cx)).child(text))
            .child(div().flex_none().text_size(SMALL_TEXT).text_color(colors.text_muted).child(place));
        Some(row.into_any_element())
    }

    /// How much there is.
    fn summary(&self) -> String {
        match &self.problem {
            Some(problem) => problem.clone(),
            None if self.search.is_none() && self.subject.is_none() => String::new(),
            None if self.rows.is_empty() && self.running.is_some() => tr!("Searching…").into(),
            None if self.rows.is_empty() => tr!("Nothing found").into(),
            None if self.rows.len() == MAX_LINES => tr!("Only the first {count} lines", count = MAX_LINES),
            None => {
                let lines = counted(self.rows.len(), "line");
                tr!("{lines} in {files}", lines, files = counted(self.found.len(), "file"))
            }
        }
    }
}

impl Render for FindDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let option = |icon, label, is_on: bool, turn: fn(&mut TextQuery)| {
            let turn = cx.listener(move |dialog: &mut Self, _: &ClickEvent, window, cx| {
                let was_pattern = dialog.options.is_pattern;
                dialog.change(|dialog| turn(&mut dialog.options), window, cx);
                if dialog.options.is_pattern != was_pattern {
                    let hint = if was_pattern { tr!("Text to find") } else { PATTERN };
                    dialog.field.update(cx, |field, cx| field.set_placeholder(hint, window, cx));
                }
            });
            toggle_button(icon, label, is_on, cx).on_click(turn)
        };
        let TextQuery { match_case, whole_words, is_regex, is_pattern, .. } = self.options;
        let options = h_flex()
            .gap(dp(2.))
            .child(option(IconName::CaseSensitive, tr!("Match Case"), match_case, |o| o.match_case = !o.match_case))
            .child(option(IconName::WholeWord, tr!("Whole Words"), whole_words && !is_pattern, |o| {
                (o.whole_words, o.is_pattern) = (!o.whole_words || o.is_pattern, false);
            }))
            .child(option(IconName::Regex, tr!("Regular Expression"), is_regex && !is_pattern, |o| {
                (o.is_regex, o.is_pattern) = (!o.is_regex || o.is_pattern, false);
            }))
            .child(option(IconName::Braces, tr!("SQL Pattern"), is_pattern, |o| o.is_pattern = !o.is_pattern));
        let field = div().flex_1().child(text_field(&self.field).aria_label(tr!("Text to find")));
        let with = self.replaces.then(|| text_field(&self.with).aria_label(tr!("Replace with")));

        let labels: Vec<_> = self.scopes.iter().map(Within::label).collect();
        let dialog = cx.weak_entity();
        let scope = choice(
            tr!("Where to look"),
            0..self.scopes.len(),
            self.scope,
            move |index| labels[index].clone(),
            move |index, window, cx| {
                let _ = dialog.update(cx, |dialog, cx| dialog.change(|dialog| dialog.scope = index, window, cx));
            },
        );
        let color = if self.problem.is_some() { colors.danger } else { colors.text_muted };
        let summary = small_text(self.summary(), color).truncate();
        let places = h_flex()
            .gap(dp(8.))
            .child(div().max_w(dp(420.)).overflow_hidden().child(scope))
            .child(div().flex_1().min_w_0().child(summary))
            .children(self.running.is_some().then(|| spinner(cx)));

        let rows = cx.processor(|dialog, range: Range<usize>, _, cx| {
            range.filter_map(|index| dialog.draw_row(index, cx)).collect::<Vec<_>>()
        });
        let list = uniform_list("found", self.rows.len(), rows).track_scroll(&self.scroll).size_full();
        let list = div().h(ROW_HEIGHT * ROWS).child(list).vertical_scrollbar(&self.scroll);
        let preview = div().h(dp(PREVIEW_HEIGHT)).rounded(dp(6.)).overflow_hidden().bg(colors.surface);
        let is_text = self.subject.is_none();
        v_flex()
            .key_context(if is_text { search_list::CONTEXT } else { search_list::SOURCES_CONTEXT })
            .when(!is_text, |list| list.track_focus(&self.focus))
            .on_action(cx.listener(Self::on_step))
            .text_size(TEXT)
            .gap(dp(8.))
            .when(is_text, |list| list.child(h_flex().gap(dp(8.)).child(field).child(options)))
            .children(with)
            .child(places)
            .child(list)
            .child(preview.child(self.preview.clone()))
    }
}

impl MainWindow {
    pub(super) fn on_find_in_files(&mut self, _: &FindInFiles, window: &mut Window, cx: &mut Context<Self>) {
        self.find_in_files(None, false, None, window, cx);
    }

    pub(super) fn on_replace_in_files(&mut self, _: &ReplaceInFiles, window: &mut Window, cx: &mut Context<Self>) {
        self.find_in_files(None, true, None, window, cx);
    }

    pub(super) fn find_in_files(
        &mut self,
        scope: Option<Within>,
        replaces: bool,
        subject: Option<Subject>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let usages = subject.as_ref().map(|subject| tr!("Usages of {name}", name = subject.name()));
        let title = usages.unwrap_or_else(|| match replaces {
            true => tr!("Replace in Files").into(),
            false => tr!("Find in Files").into(),
        });
        let title = SharedString::from(title);
        let start = Start { this: cx.weak_entity(), scope, replaces, subject };
        let dialog = cx.new(|cx| FindDialog::new(self, start, window, cx));
        dialog.update(cx, |dialog, cx| dialog.find(false, window, cx));
        let this = dialog.read(cx);
        let focus = if this.subject.is_some() { this.focus.clone() } else { this.field.focus_handle(cx) };
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        window.open_dialog(cx, move |frame, _, cx| {
            let (enter, click) = (dialog.clone(), dialog.clone());
            let this = dialog.read(cx);
            let any = !this.rows.is_empty();
            // Whoever sees only a part should not change all of it.
            let sees_all = any && this.running.is_none() && this.rows.len() < MAX_LINES;
            let button = |id, label, enabled: bool, act: fn(&mut FindDialog, &mut Window, &mut Context<FindDialog>)| {
                let dialog = dialog.clone();
                dialog_button(Button::new(id).label(label).disabled(!enabled), move |window, cx| {
                    dialog.update(cx, |dialog, cx| act(dialog, window, cx));
                })
            };
            let buttons = replaces.then(|| {
                let one = button("replace", tr!("Replace"), any, |dialog, window, cx| {
                    dialog.replace(Some(dialog.selected), window, cx);
                });
                h_flex().gap(dp(8.)).child(one).child(button(
                    "replace-all",
                    tr!("Replace All…"),
                    sees_all,
                    FindDialog::ask_to_replace,
                ))
            });
            let open = dialog_footer(tr!("Open"), any, move |window, cx| {
                if FindDialog::open_selected(&click, window, cx) {
                    window.close_dialog(cx);
                }
            });
            plain(frame, dp(860.), cx)
                .title(title.clone())
                .child(dialog.clone())
                .on_ok(move |_, window, cx| FindDialog::open_selected(&enter, window, cx))
                .footer(h_flex().justify_between().child(div().children(buttons)).child(open))
        });
    }
}
