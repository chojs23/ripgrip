//! A query console: SQL and its session. The results are shown below it.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::{
    AnyElement, AnyWindowHandle, App, Context, Div, Entity, EntityId, EventEmitter, SharedString, Subscription, Task,
    Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        Disableable as _, Icon, Sizable as _, Size,
        button::{Button, ButtonVariants as _},
        input::Rope,
        menu::{PopupMenu, PopupMenuItem},
        tooltip::Tooltip,
    },
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::{
    Charset, Console, DataSource, DbError, Ended, Engine, ErrorKind, Finish, Isolation, RunScope, SavedTab, Store,
    TabContent, Target, TextFormat, Window as RowWindow, Written, csv_table::is_csv, may_change, risks::Sizes,
    shell::collection_of,
};
use ripgrip_sql::{Bound, StatementKind, completion_context, statement_kind, title_before};
use uuid::Uuid;

use crate::{
    action::Action,
    app::Explain,
    backend::{Command, Event, Execution},
    concerns::{self, Concerns, agree},
    console_session::{ConsoleSession, User},
    data_view::Look,
    editor::{Changed, Outcome, PlaceId, RunChoice, SqlEditor},
    files::SqlFile,
    journal::Journal,
    language::{self, counted, isolation_label, tenths, time_span, tr},
    log_lines::LogKind,
    output::{Output, Pane},
    parameters::{Answers, ParameterDialog},
    pick_dialog::one_line,
    plan_view::PlanView,
    results::{ResultRequest, ResultView, answer, exported},
    settings::{self, settings},
    statement_list::StatementList,
    statement_output::{OutputRequest, StatementOutput},
    table_tab::read_only_mark,
    tasks::{LongTask, Origin},
    theme::{SMALL_TEXT, TEXT, dp, palette},
    widgets::{
        Question, ask, ask_showing, bottom_bar, icon_button, long_menu, opens_menu, speaks, spinner,
        tinted_icon_button, toggle_button, toolbar_separator,
    },
    workspace::{self, Workspace},
};

/// Typing pauses this long before the console is saved.
const SAVE_DELAY: Duration = Duration::from_secs(1);
/// How often the running time is updated.
const TICK: Duration = Duration::from_millis(100);

/// Where the text of a tab is kept.
pub enum Document {
    /// Is saved while the user types.
    Console(Console),
    /// Belongs to the user, who decides when it is saved.
    File(SqlFile),
}

pub struct ConsoleTab {
    document: Document,
    pub output: Entity<Output>,
    workspace: Entity<Workspace>,
    source: DataSource,
    /// The one that the user works in.
    pub editor: Entity<SqlEditor>,
    /// One for each tab that shows this console. All have the same text.
    editors: Vec<TextEditor>,
    /// The editor that Undo works in. What another one takes back is one more edit for the rest.
    keeper_of_edits: EntityId,
    session: Entity<ConsoleSession>,
    window: AnyWindowHandle,
    run: Option<Run>,
    /// New settings that wait until the session has nothing to lose.
    next_source: Option<DataSource>,
    unsaved_text: bool,
    /// The text of a file as it is on disk.
    saved: Rope,
    /// The last values of parameters.
    answers: Answers,
    /// How the user has looked at the results before these ones. Running a query again keeps that.
    looks: Vec<Look>,
    autosave: Task<()>,
    _session_changed: Subscription,
    _workspace_changed: Subscription,
}

struct TextEditor {
    editor: Entity<SqlEditor>,
    _subscriptions: [Subscription; 2],
}

/// What the session is working on.
struct Run {
    started: Instant,
    kind: RunKind,
    /// Has the statements, and shows what is said about them.
    editor: Entity<SqlEditor>,
    task: Entity<LongTask>,
    /// The last error, if there was one.
    error: Option<String>,
    /// Where the output goes, if that is below the statements.
    below: Option<BelowStatements>,
    /// Redraws the running time.
    _ticker: Task<()>,
}

/// Collects what comes of a statement until it is done.
struct BelowStatements {
    /// One for each statement of the run.
    places: Vec<PlaceId>,
    notes: Vec<(LogKind, SharedString)>,
    results: Vec<Entity<ResultView>>,
}

enum RunKind {
    /// Statements from the editor.
    Script(Vec<Step>),
    /// Another page for a result, or the same one again.
    Page(Entity<ResultView>),
    /// The number of all rows of a result.
    Count(Entity<ResultView>),
    /// The same page, only because some time has passed.
    Refresh(Entity<ResultView>),
    /// Edits in the rows of a result.
    Submit(Entity<ResultView>),
    /// Statements that may do harm wait for the sizes of their tables.
    Weigh {
        script: Vec<Step>,
        concerns: Concerns,
    },
    Export,
}

impl RunKind {
    /// The result that gets other rows, or has its edits submitted.
    fn result(&self) -> Option<&Entity<ResultView>> {
        match self {
            Self::Page(view) | Self::Refresh(view) | Self::Submit(view) => Some(view),
            Self::Script(_) | Self::Weigh { .. } | Self::Export | Self::Count(_) => None,
        }
    }
}

/// SQL of the editor that the user wants to run.
#[derive(Clone)]
struct Part {
    /// Where it starts in the text.
    start: usize,
    sql: String,
    /// From the comment above it.
    title: Option<String>,
}

impl Part {
    fn range(&self) -> Range<usize> {
        self.start..self.start + self.sql.len()
    }
}

/// A part with the values of its parameters.
#[derive(Clone)]
struct Step {
    part: Part,
    bound: Bound,
}

/// The text has changed.
pub struct Edited;

/// The text of a console from before it was saved. Keeping it as an earlier version has to wait for the disk.
struct Replaced {
    store: Store,
    path: PathBuf,
    old: Rope,
    new: Rope,
}

impl Replaced {
    fn keep(self) -> ripgrip_db::Result<()> {
        self.store.keep_before_edit(&self.path, &self.old.to_string(), &self.new.to_string())
    }
}

impl EventEmitter<Action> for ConsoleTab {}
impl EventEmitter<Edited> for ConsoleTab {}

impl ConsoleTab {
    pub fn new(
        workspace: &Entity<Workspace>,
        source: DataSource,
        document: Document,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let schema = match &document {
            Document::Console(console) if source.engine.enters_schemas() => console.schema.clone(),
            _ => None,
        };
        let editor = cx.new(|cx| {
            let editor = SqlEditor::new(text, source.id, source.engine, workspace, window, cx);
            let mut editor = editor.with_vim(window, cx);
            editor.set_schema(schema.as_deref(), cx);
            editor.show_outcomes(cx);
            editor
        });
        let session = ConsoleSession::open(&source, source.manual_commit, schema, workspace, cx);
        // A console goes on at its end, but a file is read from its start.
        if let Document::File(file) = &document {
            editor.update(cx, |editor, cx| {
                editor.set_caret(0, cx);
                if is_csv(&file.path) {
                    editor.leave_unchecked(cx);
                }
            });
        }
        let saved = editor.read(cx).rope(cx);
        let workspace_changed = cx.observe_in(workspace, window, |tab, workspace, window, cx| {
            if let Some(source) = workspace.read(cx).source(tab.source.id).filter(|s| **s != tab.source) {
                tab.next_source = Some(source.clone());
                tab.use_next_source(window, cx);
            }
            tab.find_targets(cx);
            // A server that is known now can have databases that the text names.
            tab.load_named(cx);
            // The toolbar names the default schema.
            cx.notify();
        });
        let tab = Self {
            document,
            output: cx.new(|_| Output::default()),
            _session_changed: Self::enter(&session, window, cx),
            session,
            window: window.window_handle(),
            workspace: workspace.clone(),
            source,
            editors: vec![Self::follow_editor(&editor, window, cx)],
            keeper_of_edits: editor.entity_id(),
            editor,
            run: None,
            next_source: None,
            unsaved_text: false,
            saved,
            answers: Answers::new(),
            looks: Vec::new(),
            autosave: Task::ready(()),
            _workspace_changed: workspace_changed,
        };
        tab.load_named(cx);
        tab
    }

    // ------------------------------------------------------------------------
    // Several editors
    // ------------------------------------------------------------------------

    fn follow_editor(editor: &Entity<SqlEditor>, window: &mut Window, cx: &mut Context<Self>) -> TextEditor {
        let subscriptions = [
            cx.subscribe_in(editor, window, |tab, editor, _: &Changed, window, cx| {
                tab.copy_text(editor, window, cx);
                tab.text_changed(cx);
            }),
            cx.subscribe(editor, |_, _, action: &Action, cx| cx.emit(action.clone())),
        ];
        TextEditor { editor: editor.clone(), _subscriptions: subscriptions }
    }

    /// Makes one more editor for the text. It starts at the same place.
    pub fn add_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<SqlEditor> {
        let (text, source, engine) = (self.text(cx), self.source.id, self.source.engine);
        let (workspace, current) = (self.workspace.clone(), self.editor.clone());
        let schema = self.session.read(cx).schema().map(str::to_owned);
        let editor = cx.new(|cx| {
            let editor = SqlEditor::new(text, source, engine, &workspace, window, cx);
            let mut editor = editor.with_vim(window, cx);
            editor.set_schema(schema.as_deref(), cx);
            editor.show_outcomes(cx);
            editor.start_like(&current, cx);
            editor
        });
        self.editors.push(Self::follow_editor(&editor, window, cx));
        editor
    }

    /// The user goes on in this editor.
    pub fn enter_editor(&mut self, editor: Entity<SqlEditor>, cx: &mut Context<Self>) {
        if self.editor != editor {
            editor.update(cx, SqlEditor::come_back);
            self.editor = editor;
            cx.notify();
        }
    }

    pub fn close_editor(&mut self, editor: EntityId, cx: &mut Context<Self>) {
        self.editors.retain(|other| other.editor.entity_id() != editor);
        let Some(next) = self.editors.first().map(|other| other.editor.clone()) else { return };
        if self.keeper_of_edits == editor {
            self.keeper_of_edits = next.entity_id();
        }
        if self.editor.entity_id() == editor {
            self.enter_editor(next, cx);
        }
    }

    /// Brings the edit of one editor to the others.
    fn copy_text(&self, from: &Entity<SqlEditor>, window: &mut Window, cx: &mut Context<Self>) {
        if self.editors.len() < 2 {
            return;
        }
        let (text, selected) = (from.read(cx).text(cx), from.read(cx).selected_range(cx));
        for TextEditor { editor, .. } in self.editors.iter().filter(|other| other.editor != *from) {
            // Another editor has only taken something back for the one that the user is in, who
            // wants to see it.
            let place = (*editor == self.editor).then(|| selected.clone());
            editor.update(cx, |editor, cx| editor.follow_text(&text, place, window, cx));
        }
    }

    /// The editor that has to undo in the place of this one.
    pub fn keeper_of_edits(&self, asked: EntityId) -> Option<Entity<SqlEditor>> {
        let mut others = self.editors.iter().map(|other| &other.editor).filter(|other| other.entity_id() != asked);
        others.find(|other| other.entity_id() == self.keeper_of_edits).cloned()
    }

    pub fn keeps_edits(&mut self, editor: EntityId) {
        self.keeper_of_edits = editor;
    }

    fn in_editors(&self, cx: &mut Context<Self>, mut act: impl FnMut(&mut SqlEditor, &mut Context<SqlEditor>)) {
        for TextEditor { editor, .. } in &self.editors {
            editor.update(cx, &mut act);
        }
    }

    /// Replaces the text without a way back through Undo.
    fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.in_editors(cx, |editor, cx| editor.set_text(text.to_owned(), window, cx));
    }

    /// Edits in results below the statements of this editor, which close with it.
    pub fn unsaved_below(&self, editor: &Entity<SqlEditor>, cx: &App) -> Option<String> {
        let outputs = editor.read(cx).outputs(None, cx);
        let count: usize = outputs.iter().map(|output| output.read(cx).unsaved(cx)).sum();
        (count > 0).then(|| self.unsaved_results(count))
    }

    fn unsaved_results(&self, count: usize) -> String {
        tr!("{name}: {changes} to its results not submitted.", name = self.name(), changes = counted(count, "change"))
    }

    // ------------------------------------------------------------------------
    // The document
    // ------------------------------------------------------------------------

    /// Completion and the checks need the structure of the data sources that a query joins.
    fn load_named(&self, cx: &mut Context<Self>) {
        if self.source.joins {
            let (text, workspace) = (self.text(cx), self.workspace.clone());
            // The workspace may be the one that calls this.
            cx.defer(move |cx| workspace.update(cx, |workspace, cx| workspace.ensure_named_loaded(&text, cx)));
        }
    }

    /// Whether there are transactions and plans.
    fn has_plans(&self) -> bool {
        self.source.engine.is_relational() && !self.source.joins && !self.source.is_written()
    }

    pub fn source(&self) -> &DataSource {
        &self.source
    }

    pub fn content(&self) -> TabContent {
        match &self.document {
            Document::Console(console) => TabContent::Console(console.name.clone()),
            Document::File(file) => TabContent::File(file.path.clone()),
        }
    }

    /// What it takes to open the same tab again.
    pub fn to_save(&self) -> SavedTab {
        SavedTab::new(&self.source, self.content())
    }

    /// Whether a file has changes that are not on the disk. Consoles are saved by themselves.
    pub fn is_unsaved_file(&self) -> bool {
        self.path().is_some() && self.unsaved_text
    }

    /// The path of the file, unless this is a console.
    pub fn path(&self) -> Option<&Path> {
        match &self.document {
            Document::Console(_) => None,
            Document::File(file) => Some(&file.path),
        }
    }

    /// Why closing this tab would lose something.
    pub fn unsaved(&self, cx: &App) -> Option<String> {
        let name = self.name();
        let session = self.session.read(cx);
        let transaction = session.in_transaction().then(|| match session.users().len() {
            0 | 1 => tr!("Closing {name} rolls back its open transaction.", name),
            _ => tr!("Closing {name} rolls back the open transaction of its session.", name),
        });
        let lost: Vec<_> = transaction.into_iter().chain(self.unsaved_without_session(cx)).collect();
        (!lost.is_empty()).then(|| lost.join("\n"))
    }

    /// The same if its session goes on with another console.
    pub fn unsaved_without_session(&self, cx: &App) -> Option<String> {
        let count = self.unsaved_edits(cx);
        let edits = (count > 0).then(|| self.unsaved_results(count));
        let text = self.is_unsaved_file().then(|| tr!("{name} has changes that are not saved.", name = self.name()));
        let lost: Vec<_> = edits.into_iter().chain(text).collect();
        (!lost.is_empty()).then(|| lost.join("\n"))
    }

    /// All consoles that use its session, also this one.
    pub fn users_of_session(&self, cx: &App) -> Vec<Entity<Self>> {
        self.session.read(cx).users()
    }

    /// Whether closing this tab would stop something that changes data or writes a file. A query that only reads can
    /// run again.
    pub fn is_changing(&self) -> bool {
        match self.run.as_ref().map(|run| &run.kind) {
            Some(RunKind::Script(steps)) => steps.iter().any(|step| may_change(&step.part.sql, self.source.engine)),
            Some(RunKind::Submit(_) | RunKind::Export) => true,
            _ => false,
        }
    }

    pub fn is_running(&self) -> bool {
        self.run.is_some()
    }

    /// Whether the text of a file is all that closing this tab would lose.
    pub fn loses_only_text(&self, cx: &App) -> bool {
        self.is_unsaved_file() && !self.session.read(cx).in_transaction() && self.unsaved_edits(cx) == 0
    }

    /// Goes on with text that is not in the file yet.
    pub fn put_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.set_text(&text, window, cx);
        self.unsaved_text = true;
        cx.notify();
    }

    fn unsaved_edits(&self, cx: &App) -> usize {
        self.results(cx).iter().map(|result| result.read(cx).data.read(cx).unsaved(cx)).sum()
    }

    /// All results that are open, wherever they are.
    fn results(&self, cx: &App) -> Vec<Entity<ResultView>> {
        let mut results: Vec<_> = self.output.read(cx).results().cloned().collect();
        results.extend(self.results_below(None, cx));
        results
    }

    /// The results below all statements, or below some of those in the editor that the user is in.
    pub fn results_below(&self, statements: Option<&[Range<usize>]>, cx: &App) -> Vec<Entity<ResultView>> {
        let editors = self.editors.iter().map(|other| &other.editor);
        let editors = editors.filter(|editor| statements.is_none() || **editor == self.editor);
        let outputs = editors.flat_map(|editor| editor.read(cx).outputs(statements, cx));
        outputs.flat_map(|output| output.read(cx).results().to_vec()).collect()
    }

    /// Finds out again which results can be edited.
    fn find_targets(&self, cx: &mut Context<Self>) {
        for result in self.results(cx) {
            self.find_target(&result, cx);
        }
    }

    fn find_target(&self, result: &Entity<ResultView>, cx: &mut Context<Self>) {
        let workspace = self.workspace.clone();
        result.update(cx, |result, cx| {
            let catalog = workspace.read(cx).shared_catalog(self.source.id);
            result.find_target(&self.source, catalog.as_deref(), cx);
        });
    }

    /// Saves a console after a pause in typing.
    fn text_changed(&mut self, cx: &mut Context<Self>) {
        // Undo can lead back to what is on disk.
        self.unsaved_text = self.path().is_none() || self.editor.read(cx).rope(cx) != self.saved;
        cx.emit(Edited);
        self.load_named(cx);
        if self.path().is_some() {
            return cx.notify();
        }
        self.autosave = cx.spawn(async move |tab, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            let Ok(Some((store, console, text))) = tab.read_with(cx, |tab, cx| tab.unsaved_console(cx)) else { return };
            // The disk can be slow. If the user goes on typing until it is done, this starts all over.
            let written = cx.background_spawn(async move { store.write_console(&console, &text.to_string()) }).await;
            let _ = tab.update(cx, |tab, cx| match written.and_then(|written| tab.replace_console(written, cx)) {
                Ok(None) => {}
                Ok(Some(replaced)) => {
                    let kept = cx.background_spawn(async move { replaced.keep() });
                    // The next key must not end this one.
                    cx.spawn(async move |tab, cx| {
                        if let Err(error) = kept.await {
                            let _ = tab.update(cx, |_, cx| cx.emit(Action::error(error.message)));
                        }
                    })
                    .detach();
                }
                Err(error) => cx.emit(Action::error(error.message)),
            });
        });
    }

    fn unsaved_console(&self, cx: &App) -> Option<(Store, Console, Rope)> {
        let Document::Console(console) = &self.document else { return None };
        let store = &self.workspace.read(cx).store;
        self.unsaved_text.then(|| (store.clone(), console.clone(), self.editor.read(cx).rope(cx)))
    }

    pub fn save_console(&mut self, cx: &App) -> ripgrip_db::Result<()> {
        let Some((store, console, text)) = self.unsaved_console(cx) else { return Ok(()) };
        let replaced = self.replace_console(store.write_console(&console, &text.to_string())?, cx)?;
        replaced.map_or(Ok(()), Replaced::keep)
    }

    fn replace_console(&mut self, written: Written, cx: &App) -> ripgrip_db::Result<Option<Replaced>> {
        // Somebody can have saved it in the meantime.
        let Some((store, console, new)) = self.unsaved_console(cx) else { return Ok(None) };
        written.accept()?;
        self.unsaved_text = false;
        let old = std::mem::replace(&mut self.saved, new.clone());
        Ok(Some(Replaced { path: store.console_path(&console), store, old, new }))
    }

    /// Keeps the text as an earlier version, because something is about to replace much of it.
    pub fn keep_version(&self, ended: Ended, cx: &mut Context<Self>) {
        let store = &self.workspace.read(cx).store;
        let path = match &self.document {
            Document::Console(console) => store.console_path(console),
            Document::File(file) => file.path.clone(),
        };
        if let Err(error) = store.keep_version(&path, &self.text(cx), ended) {
            cx.emit(Action::error(error.message));
        }
    }

    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if settings(cx).format_on_save {
            self.editor.update(cx, |editor, cx| editor.format_all(window, cx));
        }
        let Document::File(file) = &self.document else {
            let action =
                self.save_console(cx).map_or_else(|e| Action::error(e.message), |()| Action::info(tr!("Saved")));
            return cx.emit(action);
        };
        if !file.changed_on_disk() {
            return self.write_file(cx);
        }
        let question = Question {
            title: tr!("Overwrite the File?"),
            message: tr!("{name} has changed on disk.", name = file.name()),
            button: tr!("Overwrite"),
        };
        let tab = cx.weak_entity();
        ask(question, window, cx, move |_, cx| {
            let _ = tab.update(cx, |tab, cx| tab.write_file(cx));
        });
    }

    fn write_file(&mut self, cx: &mut Context<Self>) {
        let text = self.text(cx);
        let Document::File(file) = &mut self.document else { return };
        let written = file.write(&text).and_then(|()| {
            self.unsaved_text = false;
            let before = std::mem::replace(&mut self.saved, self.editor.read(cx).rope(cx));
            self.workspace.read(cx).store.keep_before_edit(&file.path, &before.to_string(), &text)
        });
        cx.emit(match written {
            Ok(()) => Action::info(tr!("{name} saved", name = file.path.display())),
            Err(error) => Action::error(error.message),
        });
        self.workspace.update(cx, |workspace, cx| workspace.follow_files(cx));
        cx.notify();
    }

    pub fn text(&self, cx: &App) -> String {
        self.editor.read(cx).text(cx)
    }

    /// Goes on with the same text in another file.
    pub fn move_to(&mut self, file: SqlFile, cx: &mut Context<Self>) {
        self.document = Document::File(file);
        self.unsaved_text = false;
        self.saved = self.editor.read(cx).rope(cx);
        cx.notify();
    }

    /// The file has another name now.
    pub fn follow_name(&mut self, content: TabContent, cx: &mut Context<Self>) {
        match (&mut self.document, content) {
            (Document::File(file), TabContent::File(path)) => file.path = path,
            (Document::Console(console), TabContent::Console(name)) => console.name = name,
            _ => return,
        }
        cx.notify();
    }

    /// Reads the file again if another program has changed it. Unsaved changes win, and
    /// saving them asks first.
    pub fn follow_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Document::File(file) = &mut self.document else { return };
        if self.unsaved_text || !file.changed_on_disk() {
            return;
        }
        let text = file.read();
        if text.as_ref().is_ok_and(|text| self.saved != text.as_str()) {
            self.keep_version(Ended::Outside, cx);
        }
        self.show_text(text, window, cx);
    }

    fn show_text(&mut self, text: ripgrip_db::Result<String>, window: &mut Window, cx: &mut Context<Self>) {
        match text {
            Ok(text) => {
                self.set_text(&text, window, cx);
                self.saved = self.editor.read(cx).rope(cx);
                cx.notify();
            }
            Err(error) => cx.emit(Action::error(error.message)),
        }
    }

    /// How the file of this tab is written.
    pub fn format(&self) -> Option<TextFormat> {
        match &self.document {
            Document::File(file) => Some(file.format),
            Document::Console(_) => None,
        }
    }

    /// Reads the file again with another encoding, because the first guess was wrong.
    pub fn read_as(&mut self, charset: Charset, window: &mut Window, cx: &mut Context<Self>) {
        let Document::File(file) = &mut self.document else { return };
        let text = file.read_as(charset);
        self.show_text(text, window, cx);
    }

    /// Writes the file in another way from now on.
    pub fn save_with(&mut self, format: TextFormat, window: &mut Window, cx: &mut Context<Self>) {
        // Not every encoding has all letters of the text.
        if let Err(error) = format.encode(&self.text(cx)) {
            return cx.emit(Action::error(error.message));
        }
        if let Document::File(file) = &mut self.document {
            file.format = format;
            self.save(window, cx);
        }
    }

    /// Goes to the data source that the user has chosen for this file or its folder.
    pub fn follow_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.to_save();
        let source = self.workspace.update(cx, |workspace, _| workspace.source_of(&saved));
        if let Some(source) = source.filter(|source| source.id != self.source.id) {
            self.choose_source(source.id, window, cx);
        }
    }

    /// Runs the SQL on another database from now on.
    fn choose_source(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_results(self.unsaved_edits(cx), window, cx, move |tab, window, cx| {
            tab.next_source = tab.workspace.read(cx).source(id).cloned();
            if let (Some(path), Some(source)) = (tab.path(), &tab.next_source) {
                let target = Some(Target::from(source));
                let saved = tab.workspace.update(cx, |workspace, cx| workspace.set_target(path, target, cx));
                if let Err(error) = saved {
                    cx.emit(Action::error(error.message));
                }
            }
            tab.use_next_source(window, cx);
            if let Some(source) = &tab.next_source {
                let text = tr!("Switches to {source} after this transaction", source = source.title());
                cx.emit(Action::info(text));
            }
            tab.workspace.update(cx, |workspace, cx| workspace.ensure_loaded(id, cx));
        });
    }

    /// Switches to changed connection settings, unless a statement or transaction
    /// is open.
    fn use_next_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        if self.run.is_some() || session.is_busy || session.in_transaction() {
            return;
        }
        if let Some(source) = self.next_source.take() {
            if source.id == self.source.id {
                self.session.update(cx, |session, cx| session.follow(&source, cx));
            } else {
                // What the user has chosen here goes along, but not what the old data source asks for.
                let is_chosen = self.session.read(cx).manual && !self.source.manual_commit;
                let session =
                    ConsoleSession::open(&source, source.manual_commit || is_chosen, None, &self.workspace, cx);
                self.use_session(session, window, cx);
            }
            self.in_editors(cx, |editor, cx| editor.set_source(&source, cx));
            // The rows of another database cannot be edited or paged here.
            if source.id != self.source.id {
                self.output.update(cx, |output, cx| output.leave(&self.source, cx));
                self.in_editors(cx, SqlEditor::close_outputs);
                cx.emit(Action::info(tr!("Runs on {source} now", source = source.title())));
                if let Document::Console(console) = &mut self.document {
                    console.database = source.parent.map(|_| source.database.clone());
                    let saved = self.workspace.update(cx, |workspace, cx| workspace.console_moved(console, cx));
                    if let Err(error) = saved {
                        cx.emit(Action::error(error.message));
                    }
                }
            }
            let old = std::mem::replace(&mut self.source, source);
            for result in self.results(cx) {
                let data = result.read(cx).data.clone();
                data.update(cx, |data, cx| data.follow_source(&old, &self.source, cx));
            }
            self.find_targets(cx);
            cx.notify();
        }
    }

    /// Runs the SQL in this session from now on.
    fn use_session(&mut self, session: Entity<ConsoleSession>, window: &mut Window, cx: &mut Context<Self>) {
        let id = cx.entity_id();
        self.session.update(cx, |old, cx| old.leave(id, cx));
        self._session_changed = Self::enter(&session, window, cx);
        self.session = session;
        self.follow_schema(cx);
        self.busy_changed(cx);
    }

    fn enter(session: &Entity<ConsoleSession>, window: &mut Window, cx: &mut Context<Self>) -> Subscription {
        let user = User { console: cx.weak_entity(), window: window.window_handle() };
        session.update(cx, |session, cx| session.enter(user, cx));
        cx.observe_in(session, window, |tab, _, window, cx| {
            tab.use_next_source(window, cx);
            tab.follow_schema(cx);
            tab.busy_changed(cx);
        })
    }

    /// Reads names without a schema as the session does, and remembers that for the next start.
    fn follow_schema(&mut self, cx: &mut Context<Self>) {
        let schema = self.session.read(cx).schema().map(str::to_owned);
        self.in_editors(cx, |editor, cx| editor.set_schema(schema.as_deref(), cx));
        if let Document::Console(console) = &mut self.document
            && console.schema != schema
        {
            console.schema = schema;
            let saved = self.workspace.update(cx, |workspace, cx| workspace.console_moved(console, cx));
            if let Err(error) = saved {
                cx.emit(Action::error(error.message));
            }
        }
    }

    /// The SQL of an old result runs where it ran before, whatever the session has chosen since then.
    fn where_it_ran(&self, view: &Entity<ResultView>, command: Command, cx: &App) -> Command {
        let (schema, back) = (view.read(cx).schema.clone(), self.session.read(cx).schema().map(str::to_owned));
        if schema == back || !self.source.engine.enters_schemas() {
            return command;
        }
        Command::Within { schema, back, command: Box::new(command) }
    }

    /// Whether nothing can start now. If another console is the reason, the user hears about it.
    fn is_blocked(&self, cx: &mut Context<Self>) -> bool {
        let is_shared = self.run.is_none() && self.session.read(cx).is_busy;
        if is_shared {
            cx.emit(Action::error(tr!("Another console uses the session now")));
        }
        is_shared || self.run.is_some()
    }

    /// Submits the edits of a result while the user works in it, and otherwise runs
    /// the SQL in the editor.
    pub fn execute_or_submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut shown = self.results_below(None, cx);
        shown.extend(self.output.read(cx).shown_result().cloned());
        let mut shown = shown.into_iter().map(|result| result.read(cx).data.clone());
        match shown.find(|data| data.read(cx).is_editable(cx) && data.read(cx).contains_focus(window, cx)) {
            Some(data) => data.update(cx, |data, cx| data.submit(window, cx)),
            None => self.execute(settings(cx).run_scope, window, cx),
        }
    }

    pub fn execute(&mut self, scope: RunScope, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_parts(scope, window, cx, |tab, parts, window, cx| {
            let in_editor = settings(cx).results_in_editor;
            let ranges: Vec<_> = parts.iter().map(Part::range).collect();
            let below = tab.results_below(in_editor.then_some(&*ranges), cx);
            let below: usize = below.iter().map(|result| result.read(cx).data.read(cx).unsaved(cx)).sum();
            let count = if in_editor { below } else { below + tab.output.read(cx).unsaved_to_clear(cx) };
            tab.replace_results(count, window, cx, move |tab, window, cx| {
                tab.with_values(parts.clone(), window, cx, |tab, script, window, cx| {
                    tab.check_and_run(script, window, cx)
                });
            });
        });
    }

    /// Finds the SQL to run, and asks the user if it can be more than one thing. Without any SQL
    /// nothing happens.
    fn choose_parts(
        &mut self,
        scope: RunScope,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl Fn(&mut Self, Vec<Part>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.is_blocked(cx) {
            return;
        }
        self.editor.update(cx, |editor, cx| editor.close_list(cx));
        let text = self.text(cx);
        let part = |range: Range<usize>| Part {
            start: range.start,
            title: title_before(&text, range.start).map(str::to_owned),
            sql: text[range].to_owned(),
        };
        let choices = self.editor.read(cx).choices_to_run(&text, scope, cx);
        let choices = choices.into_iter().map(|(scope, ranges)| (scope, ranges.into_iter().map(part).collect()));
        let mut choices: Vec<(RunScope, Vec<Part>)> = choices.collect();
        choices.retain(|(_, parts)| !parts.is_empty());
        if choices.len() < 2 {
            return choices.into_iter().for_each(|(_, parts)| then(self, parts, window, cx));
        }
        let row = |(scope, parts): &(RunScope, Vec<Part>)| RunChoice {
            title: one_line(&parts[0].sql),
            places: parts.iter().map(Part::range).collect(),
            note: match scope {
                RunScope::Query => tr!("query").into(),
                RunScope::Rest => tr!("to the end: {count}", count = counted(parts.len(), "statement")).into(),
                RunScope::Everything => tr!("everything: {count}", count = counted(parts.len(), "statement")).into(),
                RunScope::Statement | RunScope::StatementOrQuery | RunScope::Ask => tr!("statement").into(),
            },
        };
        let rows = choices.iter().map(row).collect();
        let whole = choices.iter().position(|(scope, _)| *scope == RunScope::Statement).unwrap_or(0);
        let tab = cx.weak_entity();
        self.editor.update(cx, |editor, cx| {
            editor.choose_run(rows, whole, window, cx, move |index, window, cx| {
                let parts = choices[index].1.clone();
                let _ = tab.update(cx, |tab, cx| then(tab, parts, window, cx));
            });
        });
    }

    /// Does something that ends current results, after asking if that would throw away edits.
    /// `count` says how many.
    fn replace_results(
        &mut self,
        count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if count == 0 {
            return then(self, window, cx);
        }
        let question = Question {
            title: tr!("Discard Changes?"),
            message: tr!("{changes} not submitted.", changes = counted(count, "change")),
            button: tr!("Discard"),
        };
        let tab = cx.weak_entity();
        ask(question, window, cx, move |window, cx| {
            let _ = tab.update(cx, |tab, cx| then(tab, window, cx));
        });
    }

    /// Runs the SQL, after a question if that loses data or makes others wait, or if the data source asks
    /// before each change.
    fn check_and_run(&mut self, script: Vec<Step>, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.workspace.read(cx);
        let catalog = workspace.catalog_in(self.source.id, self.session.read(cx).schema());
        // A console in a transaction still has the settings from before a change of them.
        let source = workspace.source(self.source.id).unwrap_or(&self.source);
        // A value can be SQL as well, such as the call of a routine.
        let statements = script.iter().map(|step| step.bound.sql.as_str());
        let mut concerns = Concerns::new(statements, source, catalog.as_deref());
        if !settings(cx).asks_before_risks {
            concerns.risks.clear();
        }
        let tables = concerns.tables();
        if tables.is_empty() {
            return self.ask_and_run(script, &concerns, &Sizes::default(), window, cx);
        }
        if !self.is_blocked(cx) {
            self.start(RunKind::Weigh { script, concerns }, Command::Weigh(tables), cx);
        }
    }

    /// Goes on once the sizes of the tables are known. Most changes of a small table are no reason to ask.
    fn weighed(&mut self, result: ripgrip_db::Result<Sizes>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Run { kind: RunKind::Weigh { script, concerns }, .. }) = &self.run else { return };
        let (script, concerns) = (script.clone(), concerns.clone());
        let sizes = match result {
            Ok(sizes) => sizes,
            Err(error) if error.kind == ErrorKind::Query => Sizes::default(),
            // The statement would not get any further.
            Err(error) => {
                self.show_output(cx);
                self.failed(0, &error, cx);
                return self.stop(window, cx);
            }
        };
        self.stop(window, cx);
        self.ask_and_run(script, &concerns, &sizes, window, cx);
    }

    fn ask_and_run(
        &mut self,
        script: Vec<Step>,
        concerns: &Concerns,
        sizes: &Sizes,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (lines, changes) = (concerns.lines(sizes), concerns.changes.clone());
        if lines.is_empty() && changes.is_empty() {
            return self.run_script(script, cx);
        }
        let title: SharedString = match () {
            () if !changes.is_empty() => tr!("Run This on {source}?", source = self.source.title()).into(),
            () if !self.source.engine.dialect().is_sql() => tr!("Run This Command?").into(),
            () if lines.len() == concerns.commands.len() => tr!("Run Without WHERE?").into(),
            () => tr!("Run This SQL?").into(),
        };
        let tab = cx.weak_entity();
        ask_showing(
            title,
            tr!("Run"),
            dp(if changes.is_empty() { 400. } else { 560. }),
            move |cx| match changes.is_empty() {
                true => concerns::list(&lines, cx),
                false => concerns::changes(&changes, &lines, cx),
            },
            window,
            cx,
            move |_, cx| {
                let _ = tab.update(cx, |tab, cx| tab.run_script(script.clone(), cx));
            },
        );
    }

    fn run_script(&mut self, script: Vec<Step>, cx: &mut Context<Self>) {
        // Another console can have started something while the question was open.
        if self.is_blocked(cx) {
            return;
        }
        self.remember(&script, cx);
        let statements = script.iter().map(|step| step.bound.sql.clone()).collect();
        let ranges: Vec<_> = script.iter().map(|step| step.part.range()).collect();
        let in_editor = settings(cx).results_in_editor;
        let old = if in_editor { self.results_below(Some(&ranges), cx) } else { self.results(cx) };
        // A mistake in the SQL leaves no results. The looks wait until it is corrected.
        if !old.is_empty() {
            self.looks = old.iter().map(|result| result.read(cx).data.read(cx).look(cx)).collect();
        }
        if !in_editor {
            self.output.update(cx, |output, cx| output.clear(cx));
            self.in_editors(cx, SqlEditor::close_outputs);
            self.show_output(cx);
        }
        let keeper = self.workspace.read(cx).keeper(&self.source, self.session.read(cx).schema(), cx);
        let window = RowWindow::first(settings(cx).page_size);
        let command = Command::Run { statements, window, afresh: true, keeper };
        self.start(RunKind::Script(script), command, cx);
        self.in_editors(cx, |editor, cx| editor.await_outcomes(&ranges, cx));
        if let Some(run) = self.run.as_mut().filter(|_| in_editor) {
            let places = self.editor.update(cx, |editor, cx| {
                ranges.into_iter().map(|statement| editor.await_output(statement, cx)).collect()
            });
            run.below = Some(BelowStatements { places, notes: Vec::new(), results: Vec::new() });
        }
    }

    /// Lets the user put an old statement into the editor.
    pub fn show_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entries = match self.workspace.read(cx).store.history(self.source.root()) {
            Ok(entries) => entries,
            Err(error) => return cx.emit(Action::error(error.message)),
        };
        let editor = self.editor.clone();
        let insert = Rc::new(move |_, sql: &str, window: &mut Window, cx: &mut App| {
            editor.update(cx, |editor, cx| editor.insert(sql, window, cx));
        });
        StatementList::open_history(entries, &self.source, &self.workspace, insert, window, cx);
    }

    /// Shows how the database runs the statements, instead of their rows.
    pub fn explain(&mut self, analyze: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_plans() {
            return;
        }
        let scope = match settings(cx).run_scope {
            // Nobody wants the plans of a whole script.
            RunScope::Rest | RunScope::Everything => RunScope::Statement,
            scope => scope,
        };
        self.choose_parts(scope, window, cx, move |tab, parts, window, cx| {
            tab.with_values(parts, window, cx, move |tab, script, window, cx| {
                let statements: Vec<String> = script.iter().map(|step| step.bound.sql.clone()).collect();
                let source = tab.workspace.read(cx).source(tab.source.id).unwrap_or(&tab.source).clone();
                // Without measuring, nothing runs.
                let running = if analyze { statements.clone() } else { Vec::new() };
                agree(tab, &running, &source, window, cx, move |tab, _, cx| {
                    if tab.is_blocked(cx) {
                        return;
                    }
                    tab.remember(&script, cx);
                    tab.output.update(cx, |output, cx| output.clear_plans(cx));
                    tab.show_output(cx);
                    let command = Command::Explain { statements: statements.clone(), analyze };
                    tab.start(RunKind::Script(script.clone()), command, cx);
                });
            });
        });
    }

    /// Asks for the values of the parameters.
    fn with_values(
        &mut self,
        parts: Vec<Part>,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl Fn(&mut Self, Vec<Step>, &mut Window, &mut Context<Self>) + Clone + 'static,
    ) {
        if self.is_blocked(cx) {
            return;
        }
        self.in_editors(cx, SqlEditor::clear_error);
        let statements = parts.iter().map(|part| part.sql.clone()).collect();
        let tab = cx.weak_entity();
        let on_bound = Rc::new(move |bound: Vec<Bound>, answers: Answers, window: &mut Window, cx: &mut App| {
            let script: Vec<_> = parts.iter().cloned().zip(bound).map(|(part, bound)| Step { part, bound }).collect();
            let (tab, then) = (tab.clone(), then.clone());
            // Without parameters this is called while the tab is still busy here.
            window.defer(cx, move |window, cx| {
                let _ = tab.update(cx, |tab, cx| {
                    tab.answers.extend(answers);
                    then(tab, script, window, cx);
                });
            });
        });
        ParameterDialog::open(statements, self.answers.clone(), &self.source, &self.workspace, on_bound, window, cx);
    }

    /// The history gets what the user has written, without the values of parameters.
    fn remember(&self, script: &[Step], cx: &mut Context<Self>) {
        let statements: Vec<String> = script.iter().map(|step| step.part.sql.clone()).collect();
        let store = &self.workspace.read(cx).store;
        if let Err(error) = store.add_history(self.source.root(), &statements, self.source.engine.dialect()) {
            cx.emit(Action::error(error.message));
        }
    }

    pub fn name(&self) -> String {
        match &self.document {
            Document::Console(console) => console.name.clone(),
            Document::File(file) => file.name(),
        }
    }

    fn start(&mut self, kind: RunKind, command: Command, cx: &mut Context<Self>) {
        let ticker = cx.spawn(async move |tab, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if tab.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let tab = cx.weak_entity();
        let stop = move |cx: &mut App| {
            let _ = tab.update(cx, |tab, cx| tab.session.read(cx).cancel());
        };
        let title = format!("{} [{}]", self.name(), self.source.title());
        let task = LongTask::start(title, Origin::Tab(cx.entity_id()), stop, cx);
        // One run can follow another at once, such as a reload after a submit.
        self.end_run(cx);
        if let Some(view) = kind.result() {
            view.update(cx, |view, cx| view.lock(true, cx));
        }
        let (started, editor) = (Instant::now(), self.editor.clone());
        self.run = Some(Run { started, kind, editor, task, error: None, below: None, _ticker: ticker });
        let user = User { console: cx.weak_entity(), window: self.window };
        self.session.update(cx, |session, cx| session.start(command, user, cx));
        self.busy_changed(cx);
    }

    fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_run(cx);
        self.use_next_source(window, cx);
        self.busy_changed(cx);
    }

    fn end_run(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = self.run.take() {
            if let Some(view) = run.kind.result() {
                view.update(cx, |view, cx| view.lock(false, cx));
            }
            LongTask::end(&run.task, run.error.as_deref(), cx);
            self.session.update(cx, |session, cx| session.finish(cx));
            run.editor.update(cx, |editor, cx| editor.stop_waiting(cx));
            self.in_editors(cx, SqlEditor::end_outcomes);
        }
    }

    fn busy_changed(&mut self, cx: &mut Context<Self>) {
        let busy = self.run.is_some() || self.session.read(cx).is_busy;
        for result in self.results(cx) {
            result.update(cx, |result, cx| result.set_busy(busy, cx));
        }
        cx.notify();
    }

    fn on_request(
        &mut self,
        view: &Entity<ResultView>,
        request: &ResultRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(request, ResultRequest::GoToStatement) {
            return self.go_to_statement(view, window, cx);
        }
        // What takes no session also works while a statement runs.
        let Some(command) = answer(view, request, &self.source, &self.workspace, window, cx) else { return };
        let is_refresh = matches!(request, ResultRequest::Refresh);
        if is_refresh && self.session.read(cx).is_busy || !is_refresh && self.is_blocked(cx) {
            return;
        }
        let command = self.where_it_ran(view, command, cx);
        let kind = match request {
            ResultRequest::Page(_) => RunKind::Page(view.clone()),
            ResultRequest::Count => RunKind::Count(view.clone()),
            ResultRequest::Refresh => RunKind::Refresh(view.clone()),
            ResultRequest::Submit(_) => {
                view.update(cx, |view, cx| view.set_error(None, cx));
                RunKind::Submit(view.clone())
            }
            ResultRequest::ExportAll { .. } => RunKind::Export,
            ResultRequest::Follow { .. }
            | ResultRequest::ExportRelated(_)
            | ResultRequest::Copy(..)
            | ResultRequest::Choose(_)
            | ResultRequest::GoToStatement => return,
        };
        self.start(kind, command, cx);
    }

    /// The text can have changed since the statement ran. Of several that are the same, the closest one is meant.
    fn go_to_statement(&self, view: &Entity<ResultView>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((start, sql)) = view.read(cx).statement.clone() else { return };
        let text = self.text(cx);
        match text.match_indices(&sql).map(|(place, _)| place).min_by_key(|place| place.abs_diff(start)) {
            Some(place) => self.editor.update(cx, |editor, cx| {
                editor.go_to(place..place + sql.len(), cx);
                gpui_kit::Focusable::focus_handle(editor, cx).focus(window, cx);
            }),
            None => cx.emit(Action::info(tr!("The query was changed or removed"))),
        }
    }

    fn submitted(&mut self, result: ripgrip_db::Result<()>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Run { kind: RunKind::Submit(view), .. }) = &self.run else { return };
        let view = view.clone();
        match view.update(cx, |view, cx| view.submitted(result, cx)) {
            Some(command) => {
                let command = self.where_it_ran(&view, command, cx);
                self.start(RunKind::Page(view), command, cx);
            }
            None => self.stop(window, cx),
        }
    }

    /// Leaves a result to another owner. That is not possible while the session works for it, and
    /// then this returns `false`.
    pub fn give_away(&mut self, result: &Entity<ResultView>, cx: &mut Context<Self>) -> bool {
        if self.run.as_ref().and_then(|run| run.kind.result()) == Some(result) {
            return false;
        }
        let below = self.editors.iter().flat_map(|other| other.editor.read(cx).outputs(None, cx));
        let below: Vec<_> = below.filter(|output| output.read(cx).results().contains(result)).collect();
        for output in below {
            self.take_from_below(&output, result, cx);
        }
        self.output.update(cx, |output, cx| output.give_away(result.entity_id(), cx));
        cx.notify();
        true
    }

    pub fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Finished(execution) => self.finished(*execution, window, cx),
            Event::Explained { index, result } => match result {
                Ok(plan) => {
                    let view = cx.new(|_| PlanView::new(plan));
                    self.output.update(cx, |output, cx| output.add(Pane::Plan(view), None, cx));
                }
                Err(error) => self.failed(index, &error, cx),
            },
            Event::RunDone => self.stop(window, cx),
            Event::Transaction { result, .. } => {
                // It belongs to no statement, so that the editor has no place for it.
                if let Err(error) = result {
                    cx.emit(Action::error(error.message));
                }
            }
            Event::Schema(Err(error)) => cx.emit(Action::error(error.message)),
            Event::Schema(Ok(_)) => {}
            Event::Exported(result) => {
                self.stop(window, cx);
                cx.emit(exported(result));
            }
            Event::Applied(result) => self.submitted(result, window, cx),
            Event::Outdated(cells) => {
                let Some(Run { kind: RunKind::Submit(view), .. }) = &self.run else { return };
                let view = view.clone();
                self.stop(window, cx);
                view.update(cx, |view, cx| view.ask_about(cells, window, cx));
            }
            Event::Weighed(result) => self.weighed(result, window, cx),
            Event::Loading { table, rows } => {
                if let Some(run) = &self.run {
                    let progress = tr!("{table}: {rows}", table, rows = counted(rows, "row"));
                    LongTask::set_progress(&run.task, progress, cx);
                }
            }
            Event::Counted(total) => {
                let Some(Run { kind: RunKind::Count(view), .. }) = &self.run else { return };
                let view = view.clone();
                self.stop(window, cx);
                view.update(cx, |view, cx| view.counted(total, cx));
            }
            // Only a dialog imports rows.
            Event::Progress(_) | Event::WorkDone(_) | Event::Compared(_) | Event::UndoFound(_) => {}
            Event::Browsed { .. }
            | Event::KeyDescribed { .. }
            | Event::Folders(_)
            | Event::KeysMeasured(_)
            | Event::RelatedFound(_)
            | Event::Learned(_)
            | Event::Heard(_)
            | Event::ListeningEnded(_)
            | Event::Channels(_)
            | Event::Published(_)
            | Event::Groups(_)
            | Event::Status(_)
            | Event::CheckedUp(_)
            | Event::Summarized(_)
            | Event::ChoicesFound(_)
            | Event::Disconnected
            | Event::Stopped { .. } => {}
        }
    }

    fn finished(&mut self, execution: Execution, window: &mut Window, cx: &mut Context<Self>) {
        let Execution { index, sql, window: rows, result, notices, elapsed } = execution;
        if let (Some(RunKind::Refresh(view)), Ok((results, _))) = (self.run.as_ref().map(|run| &run.kind), &result) {
            let view = view.clone();
            if let Some(result) = results.first().cloned() {
                view.update(cx, |view, cx| view.replace(result, window, cx));
                self.find_target(&view, cx);
            }
            return;
        }
        for notice in notices {
            self.note(LogKind::Info, &notice);
        }
        let outcome = if result.is_ok() { Outcome::Done(elapsed) } else { Outcome::Failed(elapsed) };
        self.in_editors(cx, |editor, cx| editor.show_outcome(index, outcome, cx));
        let took = tr!("in {time} ms", time = elapsed.as_millis());
        match result {
            Ok((results, finish)) => {
                self.session.update(cx, |session, cx| session.follow_statement(&sql, cx));
                match finish {
                    Finish::Affected(rows) => {
                        self.note(LogKind::Info, &tr!("{rows} affected {took}", rows = counted(rows, "row"), took))
                    }
                    Finish::Done => self.note(LogKind::Info, &tr!("completed {took}", took)),
                    Finish::Rows => {}
                }
                let page = match self.run.as_ref().map(|run| &run.kind) {
                    Some(RunKind::Page(view)) => Some(view.clone()),
                    _ => None,
                };
                for result in results {
                    let (count, from) = (counted(result.rows.len(), "row"), rows.offset + 1);
                    self.note(
                        LogKind::Info,
                        &tr!("{rows} retrieved starting from {first} {took}", rows = count, first = from, took),
                    );
                    match &page {
                        Some(view) => {
                            view.update(cx, |view, cx| view.replace(result, window, cx));
                            self.find_target(view, cx);
                        }
                        None => self.add_result(index, &sql, result, window, cx),
                    }
                }
            }
            Err(error) => self.failed(index, &error, cx),
        }
        self.show_below(index, window, cx);
    }

    /// Puts what has come of a statement below it, if that is where the user wants it.
    fn show_below(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Run { below: Some(below), editor, .. }) = &mut self.run else { return };
        let Some(&place) = below.places.get(index) else { return };
        let editor = editor.clone();
        let (notes, results) = (std::mem::take(&mut below.notes), std::mem::take(&mut below.results));
        let output = cx.new(|_| StatementOutput::new(notes, results.clone()));
        cx.subscribe_in(&output, window, Self::on_output_request).detach();
        if !editor.update(cx, |editor, cx| editor.show_below(place, output, cx)) {
            for result in results {
                self.output.update(cx, |output, cx| output.add(Pane::Result(result), None, cx));
                self.show_output(cx);
            }
        }
    }

    /// Takes a result out of the place below its statement, which closes with its last one.
    fn take_from_below(&self, output: &Entity<StatementOutput>, result: &Entity<ResultView>, cx: &mut Context<Self>) {
        output.update(cx, |output, cx| output.remove(result, cx));
        if output.read(cx).results().is_empty() {
            self.in_editors(cx, |editor, cx| editor.close_output(output, cx));
        }
    }

    fn on_output_request(
        &mut self,
        output: &Entity<StatementOutput>,
        request: &OutputRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match request {
            OutputRequest::ToPanel(result) => {
                self.take_from_below(output, result, cx);
                self.output.update(cx, |output, cx| output.add(Pane::Result(result.clone()), None, cx));
                self.show_output(cx);
                cx.notify();
            }
            OutputRequest::Close => {
                let (count, output) = (output.read(cx).unsaved(cx), output.clone());
                self.replace_results(count, window, cx, move |tab, _, cx| {
                    tab.in_editors(cx, |editor, cx| editor.close_output(&output, cx));
                });
            }
        }
    }

    /// Lets the user see the error, and marks its place in the text.
    fn failed(&mut self, index: usize, error: &DbError, cx: &mut Context<Self>) {
        if let Some(Run { kind: RunKind::Script(script), editor, .. }) = &self.run
            && let (Some(step), Some(position)) = (script.get(index), error.position)
        {
            let offset = step.part.start + step.bound.original_offset(position);
            editor.clone().update(cx, |editor, cx| editor.show_error(offset, &error.message, cx));
        }
        if let Some(question) = Action::question(self.source.id, error) {
            cx.emit(question);
        }
        self.note(LogKind::Error, &error.message);
        if let Some(Run { kind: RunKind::Refresh(view), .. }) = &self.run {
            // It would only fail again.
            let data = view.read(cx).data.clone();
            data.update(cx, |data, cx| data.set_refresh(None, cx));
        }
        if let Some(run) = &mut self.run {
            run.error = Some(error.message.clone());
        }
        self.output.update(cx, |output, cx| output.show_log(cx));
    }

    fn add_result(
        &mut self,
        index: usize,
        sql: &str,
        result: ripgrip_db::ResultSet,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let engine = self.source.engine;
        let repeatable = statement_kind(sql, engine.dialect()) == StatementKind::Query;
        let (title, sql) = (self.table_name(sql), sql.to_owned());
        let view = cx.new(|cx| ResultView::new(title, sql, repeatable, engine, result, window, cx));
        let owner = [
            cx.subscribe_in(&view, window, Self::on_request),
            cx.subscribe(&view, |_, _, action: &Action, cx| cx.emit(action.clone())),
        ];
        let schema = self.session.read(cx).schema().map(str::to_owned);
        let step = match self.run.as_ref().map(|run| &run.kind) {
            Some(RunKind::Script(script)) => script.get(index),
            _ => None,
        };
        let statement = step.map(|step| (step.part.start, step.part.sql.clone()));
        let name = step.and_then(|step| step.part.title.clone());
        view.update(cx, |view, _| {
            view.belong_to(owner.into());
            view.schema = schema;
            view.statement = statement;
        });
        self.find_target(&view, cx);
        let data = view.read(cx).data.clone();
        data.update(cx, |data, cx| {
            data.set_source(&self.workspace, self.source.id);
            data.keep_colors(&self.workspace, self.source.id, cx);
            self.looks.iter().for_each(|look| data.go_on_with(look, cx));
        });
        if let Some(below) = self.run.as_mut().and_then(|run| run.below.as_mut()) {
            return below.results.push(view);
        }
        self.output.update(cx, |output, cx| output.add(Pane::Result(view), name, cx));
    }

    /// What its session has done, also for other consoles.
    pub fn journal(&self, cx: &App) -> Entity<Journal> {
        self.session.read(cx).journal()
    }

    /// The user has asked for something, and wants to see what comes of it.
    fn show_output(&self, cx: &mut Context<Self>) {
        let lines = self.journal(cx).read(cx).lines.clone();
        lines.update(cx, |lines, cx| lines.scroll_to_end(cx));
        cx.emit(Action::ShowOutput);
    }

    /// Keeps what is said about a statement for the place below it, if its result goes there. The
    /// output has it from the session itself.
    fn note(&mut self, kind: LogKind, text: &str) {
        if let Some(below) = self.run.as_mut().and_then(|run| run.below.as_mut()) {
            let text = language::message(text);
            below.notes.extend(text.lines().map(|line| (kind, SharedString::from(line.to_owned()))));
        }
    }

    /// Names a result after the first table in its query, or after the command.
    fn table_name(&self, sql: &str) -> String {
        if !self.source.engine.has_tables() {
            return sql.split_ascii_whitespace().next().unwrap_or_default().to_ascii_uppercase();
        }
        if self.source.engine == Engine::MongoDb {
            return collection_of(sql).unwrap_or_else(|| tr!("result").into());
        }
        let context = completion_context(sql, sql.len(), self.source.engine.dialect());
        context.relations.into_iter().next().map_or_else(|| tr!("result").into(), |r| r.name)
    }

    pub fn controls(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let (running, busy) = (self.is_running(), self.session.read(cx).is_busy);
        let session = self.session.read(cx);
        let pending = session.in_transaction() && !session.is_busy;
        let (is_relational, has_plans) = (self.source.engine.is_relational(), self.has_plans());
        let key = settings::shortcut("run", cx).map(|key| div().text_size(SMALL_TEXT).opacity(0.8).child(key));
        let execute = Button::new("execute")
            .primary()
            .h(dp(28.))
            .px(dp(12.))
            .accessibility_label(tr!("Execute"))
            .disabled(busy)
            .child(Icon::new(IconName::Play).size(dp(14.)))
            .child(div().text_size(TEXT).child(tr!("Execute")))
            .children(key);
        let cancel = tinted_icon_button(IconName::Square, tr!("Cancel Running Statement"), running, colors.danger, cx);
        let format = icon_button(IconName::WandSparkles, tr!("Format SQL"), true, cx);
        let history = icon_button(IconName::RotateCcwClock, tr!("Query History"), true, cx);
        let is_on = settings(cx).results_in_editor;
        let in_editor = toggle_button(IconName::BetweenHorizontalEnd, tr!("Results Below Their Statements"), is_on, cx)
            .on_click(cx.listener(|tab, _, _, cx| {
                let changed = settings::change(&tab.workspace, cx, |settings| {
                    settings.results_in_editor = !settings.results_in_editor;
                });
                if let Err(error) = changed {
                    cx.emit(Action::error(error.message));
                }
            }));
        let commit = icon_button(IconName::Check, tr!("Commit"), pending, cx);
        let roll_back = icon_button(IconName::Undo2, tr!("Roll Back"), pending, cx);
        let limit = settings(cx).tell_transaction_after;
        let age = session.open_for(cx).filter(|seconds| *seconds > 0).map(|seconds| {
            let is_long = limit.is_some_and(|limit| seconds >= limit.into());
            let time = time_span(seconds);
            let label = tr!("Open for {time}", time);
            speaks(div().id("transaction-age"), label.clone())
                .test_support()
                .text_size(SMALL_TEXT)
                .text_color(if is_long { colors.warning } else { colors.text_muted })
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                .child(time)
        });
        let elapsed = self.run.as_ref().map(|run| format!("{} s", tenths(run.started.elapsed().as_secs_f64())));
        let source_menu = self.source_menu(cx);
        let name = source_menu.is_none().then(|| self.source.title());
        bottom_bar(cx)
            .min_h(dp(42.))
            .child(execute.on_click(cx.listener(|tab, _, window, cx| tab.execute(settings(cx).run_scope, window, cx))))
            .child(cancel.on_click(cx.listener(|tab, _, _, cx| tab.session.read(cx).cancel())))
            .when(is_relational, |bar| {
                bar.when(has_plans, |bar| bar.child(self.explain_button(!busy, cx))).child(format.on_click(
                    cx.listener(|tab, _, window, cx| {
                        tab.editor.update(cx, |editor, cx| editor.format(window, cx));
                    }),
                ))
            })
            .child(history.on_click(cx.listener(|tab, _, window, cx| tab.show_history(window, cx))))
            .child(in_editor)
            // Redis and DynamoDB take the parts of a transaction together, so there is nothing to
            // look at and take back.
            .when(has_plans && self.source.engine.has_transactions(), |bar| {
                bar.child(toolbar_separator(cx))
                    .child(self.transaction_menu(cx))
                    .child(commit.on_click(cx.listener(|tab, _, _, cx| tab.tell(Command::Commit, cx))))
                    .child(roll_back.on_click(cx.listener(|tab, _, _, cx| tab.tell(Command::Rollback, cx))))
                    .children(age)
            })
            .when_some(elapsed, |bar, elapsed| {
                bar.child(spinner(cx)).child(div().text_size(SMALL_TEXT).text_color(colors.text_muted).child(elapsed))
            })
            // The name gives way first, so that the buttons of a narrow split stay in one row.
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_right()
                    .text_size(SMALL_TEXT)
                    .text_color(colors.text_muted)
                    .children(name),
            )
            .children(self.as_table_button(cx))
            .when(self.source.read_only, |bar| bar.child(read_only_mark(cx)))
            .children(self.session_menu(cx))
            .children(source_menu)
            .children(self.schema_menu(cx))
    }

    /// For a file with separated values.
    fn as_table_button(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let path = self.path().filter(|path| is_csv(path))?.to_owned();
        let button = icon_button(IconName::FileSpreadsheet, tr!("Edit as Table"), self.run.is_none(), cx);
        Some(button.on_click(cx.listener(move |_, _, _, cx| {
            cx.emit(Action::EditFile { path: path.clone(), as_table: true });
        })))
    }

    /// Chooses what names without a schema mean. Those that the explorer hides come last.
    fn schema_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let catalog = self.workspace.read(cx).catalog(self.source.id);
        let default = catalog.filter(|_| self.source.engine.enters_schemas())?.default_schema.clone();
        let current = self.session.read(cx).schema().map(str::to_owned).or_else(|| default.clone());
        let button = Button::new("schema")
            .ghost()
            .with_size(Size::Small)
            .icon(IconName::Layers)
            .label(current.clone().unwrap_or_else(|| format!("<{}>", tr!("schema"))));
        let (tab, workspace, source) = (cx.weak_entity(), self.workspace.clone(), self.source.id);
        let is_free = !self.session.read(cx).is_busy;
        let menu = opens_menu(button.dropdown_caret(true).tooltip(tr!("Schema")), move |menu, _, cx| {
            let choices = workspace.read(cx).choices(source, workspace::Part::Schemas);
            let choices = choices.into_iter().map(|(name, is_shown)| (name.to_owned(), is_shown));
            let (shown, hidden): (Vec<_>, Vec<_>) = choices.partition(|(_, is_shown)| *is_shown);
            let item = |menu: PopupMenu, (name, _): &(String, bool)| {
                let (tab, is_current) = (tab.clone(), current.as_ref() == Some(name));
                let schema = Some(name.clone()).filter(|name| Some(name) != default.as_ref());
                let item = PopupMenuItem::new(name.clone()).checked(is_current).disabled(!is_free);
                menu.item(item.on_click(move |_, _, cx| {
                    let _ = tab.update(cx, |tab, cx| tab.tell(Command::SetSchema(schema.clone()), cx));
                }))
            };
            let menu = shown.iter().fold(long_menu(menu, shown.len() + hidden.len(), cx), item);
            let menu = if hidden.is_empty() { menu } else { menu.separator().label(tr!("Hidden in the Explorer")) };
            hidden.iter().fold(menu, item)
        });
        Some(menu.into_any_element())
    }

    /// Chooses where the SQL runs. A console always belongs to the same data source, but a file
    /// does not.
    fn source_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let workspace = self.workspace.read(cx);
        let roots = match self.path() {
            Some(_) => workspace.sources().iter().map(|source| source.id).collect(),
            None => vec![self.source.root()],
        };
        let sources = roots.into_iter().flat_map(|id| workspace.with_databases(id));
        let sources: Vec<_> = sources.map(|source| (source.id, source.title())).collect();
        if sources.len() < 2 {
            return None;
        }
        let (tab, current) = (cx.weak_entity(), self.source.id);
        let button = Button::new("source").ghost().with_size(Size::Small).label(self.source.title());
        let menu = opens_menu(button.dropdown_caret(true).tooltip(tr!("Data Source")), move |menu, _, cx| {
            sources.iter().fold(long_menu(menu, sources.len(), cx), |menu, (id, name)| {
                let (tab, id) = (tab.clone(), *id);
                let item = PopupMenuItem::new(name.clone()).checked(id == current);
                menu.item(item.on_click(move |_, window, cx| {
                    let _ = tab.update(cx, |tab, cx| tab.choose_source(id, window, cx));
                }))
            })
        });
        Some(menu.into_any_element())
    }

    fn explain_button(&self, enabled: bool, cx: &mut Context<Self>) -> AnyElement {
        let button = icon_button(IconName::ListTree, tr!("Explain Plan"), enabled, cx);
        if !self.source.engine.can_analyze() {
            return button
                .on_click(cx.listener(|tab, _, window, cx| tab.explain(false, window, cx)))
                .into_any_element();
        }
        let tab = cx.weak_entity();
        let menu = opens_menu(button, move |menu, _, _| {
            let item = |label: &'static str, analyze| {
                let tab = tab.clone();
                PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = tab.update(cx, |tab, cx| tab.explain(analyze, window, cx));
                })
            };
            menu.item(item(tr!("Explain Plan"), false).action(Box::new(Explain)))
                .item(item(tr!("Run and Measure, Then Undo"), true))
        });
        menu.into_any_element()
    }

    fn transaction_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mode = |manual| if manual { tr!("Tx: Manual") } else { tr!("Tx: Auto") };
        let (tab, session) = (cx.weak_entity(), self.session.read(cx));
        let (current, isolation, is_open) = (session.manual, session.isolation, session.in_transaction());
        // What runs belongs to the console that has started it, and its events would come here.
        let is_busy = session.is_busy;
        let levels = self.source.engine.isolations();
        let button = Button::new("transaction")
            .ghost()
            .with_size(Size::Small)
            .label(mode(current))
            .dropdown_caret(true)
            .tooltip(tr!("Transaction Mode"));
        opens_menu(button, move |menu, _, _| {
            let menu = [false, true].into_iter().fold(menu, |menu, manual| {
                let tab = tab.clone();
                let choose = move |_: &_, _: &mut Window, cx: &mut App| {
                    let _ = tab.update(cx, |tab, cx| tab.set_manual(manual, cx));
                };
                let item = PopupMenuItem::new(mode(manual)).checked(manual == current);
                menu.item(item.disabled(is_busy).on_click(choose))
            });
            if levels.is_empty() {
                return menu;
            }
            let menu = menu.separator().label(tr!("Isolation Level"));
            std::iter::once(None).chain(levels.iter().copied().map(Some)).fold(menu, |menu, level| {
                let tab = tab.clone();
                let choose = move |_: &_, _: &mut Window, cx: &mut App| {
                    let _ = tab.update(cx, |tab, cx| tab.set_isolation(level, cx));
                };
                let item = PopupMenuItem::new(isolation_label(level)).checked(level == isolation);
                // It is for whole transactions.
                menu.item(item.disabled(is_open || is_busy).on_click(choose))
            })
        })
    }

    fn set_isolation(&mut self, isolation: Option<Isolation>, cx: &mut Context<Self>) {
        // The menu can be open since before something has started.
        if self.session.read(cx).isolation != isolation && !self.session.read(cx).is_busy {
            self.session.update(cx, |session, _| session.isolation = isolation);
            self.tell(Command::SetIsolation(isolation), cx);
        }
    }

    fn set_manual(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.session.read(cx).manual != manual && !self.session.read(cx).is_busy {
            self.session.update(cx, |session, _| session.manual = manual);
            self.tell(Command::SetManual(manual), cx);
        }
    }

    fn tell(&self, command: Command, cx: &mut Context<Self>) {
        let user = User { console: cx.weak_entity(), window: self.window };
        self.session.update(cx, |session, cx| {
            session.tell(command, user);
            cx.notify();
        });
    }

    /// Chooses the session, once there is more than one for this data source.
    fn session_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let name = |users: &[Entity<Self>]| {
            let names: Vec<String> = users.iter().map(|user| user.read(cx).name()).collect();
            tr!("Session of {consoles}", consoles = names.join(", "))
        };
        let others = ConsoleSession::others(&self.session, cx);
        let others: Vec<_> = others.into_iter().map(|(session, users)| (session, name(&users))).collect();
        let mut sharing = self.session.read(cx).users();
        sharing.retain(|user| user.entity_id() != cx.entity_id());
        if others.is_empty() && sharing.is_empty() {
            return None;
        }
        let own = tr!("A Session of Its Own");
        let shared = (!sharing.is_empty()).then(|| name(&sharing));
        let label = shared.clone().unwrap_or_else(|| tr!("Own Session").into());
        let button = Button::new("session").ghost().with_size(Size::Small).label(label);
        let (tab, is_free) = (cx.weak_entity(), !self.session.read(cx).is_busy);
        let menu = opens_menu(button.dropdown_caret(true).tooltip(tr!("Session")), move |menu, _, _| {
            let item = |label: String, session: Option<Entity<ConsoleSession>>| {
                let tab = tab.clone();
                PopupMenuItem::new(label).disabled(!is_free).on_click(move |_, window, cx| {
                    let _ = tab.update(cx, |tab, cx| tab.choose_session(session.clone(), window, cx));
                })
            };
            let menu = match &shared {
                Some(label) => menu.item(PopupMenuItem::new(label.clone()).checked(true)).item(item(own.into(), None)),
                None => menu.item(PopupMenuItem::new(own).checked(true)),
            };
            others.iter().fold(menu, |menu, (session, name)| menu.item(item(name.clone(), Some(session.clone()))))
        });
        Some(menu.into_any_element())
    }

    fn choose_session(&mut self, session: Option<Entity<ConsoleSession>>, window: &mut Window, cx: &mut Context<Self>) {
        let old = self.session.read(cx);
        if old.in_transaction() && old.users().len() == 1 {
            return cx.emit(Action::error(tr!("Commit or roll back the open transaction first")));
        }
        let session = session.unwrap_or_else(|| {
            let schema = self.session.read(cx).schema().map(str::to_owned);
            ConsoleSession::open(&self.source, self.source.manual_commit, schema, &self.workspace, cx)
        });
        self.use_session(session, window, cx);
    }
}
