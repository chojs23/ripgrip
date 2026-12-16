//! A query console: an SQL editor, its session, and the results below it.

use std::{
    ops::Range,
    time::{Duration, Instant},
};

use egui::{Id, Key, Modifiers, ScrollArea, Ui};
use rdg_db::{Catalog, Console, DataSource, Engine, ErrorKind, Finish, Store, Window};
use rdg_sql::{StatementKind, completion_context, statement_kind, tokenize};

use crate::{
    action::{Action, counted},
    backend::{Backend, Command, Event, Execution, SessionHandle},
    editor::SqlEditor,
    icons,
    results::{PageMove, ResultRequest, ResultView},
    theme::{self, TOOLBAR_HEIGHT, palette},
    widgets::{hairline, icon_button, tab, tinted_icon_button, toolbar, toolbar_separator},
};

pub const PAGE_SIZE: usize = 500;
/// Typing pauses this long before the console is saved.
const SAVE_DELAY: Duration = Duration::from_secs(1);

pub struct ConsoleTab {
    pub console: Console,
    source: DataSource,
    id: Id,
    editor: SqlEditor,
    session: SessionHandle,
    run: Option<Run>,
    output: Vec<LogLine>,
    results: Vec<ResultView>,
    /// `None` shows the output log.
    shown: Option<usize>,
    manual: bool,
    in_transaction: bool,
    changed_at: Option<Instant>,
    /// A statement changed the structure, so the explorer has to load it again.
    schema_changed: bool,
    /// New settings that wait until the session has nothing to lose.
    next_source: Option<DataSource>,
}

/// What the session is working on.
struct Run {
    started: Instant,
    kind: RunKind,
}

enum RunKind {
    /// Statements from the editor, with their place in the text for error marks.
    Script(Vec<Range<usize>>),
    /// Another page for the result with this index.
    Page(usize),
    Export,
}

enum LogKind {
    Statement,
    Info,
    Error,
}

struct LogLine {
    kind: LogKind,
    text: String,
}

impl ConsoleTab {
    pub fn open(backend: &Backend, source: &DataSource, console: Console, text: String) -> Self {
        let id = Id::unique(("console", console.source, &console.name));
        Self {
            editor: SqlEditor::new(id.with("editor"), text),
            session: backend.session(source),
            console,
            source: source.clone(),
            id,
            run: None,
            output: Vec::new(),
            results: Vec::new(),
            shown: None,
            manual: false,
            in_transaction: false,
            changed_at: None,
            schema_changed: false,
            next_source: None,
        }
    }

    /// Uses changed connection settings as soon as no statement or transaction is open.
    pub fn update_source(&mut self, source: &DataSource) {
        self.next_source = Some(source.clone());
    }

    /// Why closing this tab would lose something.
    pub fn unsaved(&self) -> Option<String> {
        self.in_transaction
            .then(|| format!("{} has an open transaction. Closing it rolls the transaction back.", self.console.name))
    }

    pub fn save(&mut self, store: &Store) -> Option<Action> {
        self.changed_at.take()?;
        store.save_console(&self.console, &self.editor.text).err().map(|e| Action::error(e.message))
    }

    /// Saves after a pause in typing. Called on every frame, also while hidden.
    pub fn autosave(&mut self, ctx: &egui::Context, store: &Store) -> Option<Action> {
        let waited = self.changed_at?.elapsed();
        if waited >= SAVE_DELAY {
            return self.save(store);
        }
        ctx.request_repaint_after(SAVE_DELAY - waited);
        None
    }

    pub fn has_results(&self) -> bool {
        !self.output.is_empty()
    }

    fn execute(&mut self) {
        if self.run.is_some() {
            return;
        }
        let ranges = self.editor.statements_to_run(self.source.engine);
        if ranges.is_empty() {
            return;
        }
        let statements = ranges.iter().map(|r| self.editor.text[r.clone()].to_owned()).collect();
        self.editor.error = None;
        self.results.clear();
        self.shown = None;
        self.start(RunKind::Script(ranges), Command::Run { statements, window: Window::first(PAGE_SIZE) });
    }

    fn start(&mut self, kind: RunKind, command: Command) {
        self.run = Some(Run { started: Instant::now(), kind });
        self.session.send(command);
    }

    fn request(&mut self, index: usize, request: ResultRequest) {
        let view = &self.results[index];
        let sql = view.sql.clone();
        match request {
            ResultRequest::Page(movement) => {
                let offset = match movement {
                    PageMove::First => 0,
                    PageMove::Previous => view.offset().saturating_sub(PAGE_SIZE),
                    PageMove::Next => view.offset() + PAGE_SIZE,
                    PageMove::Reload => view.offset(),
                };
                let window = Window { offset, limit: Some(PAGE_SIZE) };
                self.start(RunKind::Page(index), Command::Run { statements: vec![sql], window });
            }
            ResultRequest::ExportAll { format, path } => {
                let table = rdg_db::complete::identifier(self.source.engine, &self.table_name(&sql));
                self.start(RunKind::Export, Command::Export { sql, table, format, path });
            }
        }
    }

    /// Handles what the session reported since the last frame.
    pub fn poll(&mut self, backend: &Backend, actions: &mut Vec<Action>) {
        if self.run.is_none()
            && !self.in_transaction
            && let Some(source) = self.next_source.take()
        {
            self.session = backend.session(&source);
            self.session.send(Command::SetManual(self.manual));
            self.source = source;
        }
        while let Some(event) = self.session.poll() {
            match event {
                Event::Started { sql } => self.log(LogKind::Statement, sql),
                Event::Finished(execution) => self.finished(*execution, actions),
                Event::RunDone => self.run = None,
                Event::Transaction { open, result } => {
                    self.in_transaction = open;
                    // Other sessions only see the new structure after the commit.
                    if !open && std::mem::take(&mut self.schema_changed) {
                        actions.push(Action::Refresh(self.source.id));
                    }
                    if let Err(error) = result {
                        self.log(LogKind::Error, error.message);
                    }
                }
                Event::Exported(result) => {
                    self.run = None;
                    actions.push(match result {
                        Ok((path, rows)) => {
                            Action::info(format!("{} exported to {}", counted(rows, "row"), path.display()))
                        }
                        Err(error) => Action::error(error.message),
                    });
                }
                Event::Applied(_) | Event::Counted(_) => {}
            }
        }
    }

    fn finished(&mut self, execution: Execution, actions: &mut Vec<Action>) {
        let Execution { index, sql, window, result, notices, elapsed } = execution;
        for notice in notices {
            self.log(LogKind::Info, notice);
        }
        let took = format!("in {} ms", elapsed.as_millis());
        match result {
            Ok((results, finish)) => {
                self.schema_changed |= changes_schema(&sql, self.source.engine);
                match finish {
                    Finish::Affected(rows) => {
                        self.log(LogKind::Info, format!("{} affected {took}", counted(rows, "row")))
                    }
                    Finish::Done => self.log(LogKind::Info, format!("completed {took}")),
                    Finish::Rows => {}
                }
                let page = match self.run.as_ref().map(|run| &run.kind) {
                    Some(RunKind::Page(page)) => Some(*page),
                    _ => None,
                };
                for result in results {
                    let rows = result.rows.len();
                    let from = window.offset + 1;
                    self.log(LogKind::Info, format!("{} retrieved starting from {from} {took}", counted(rows, "row")));
                    if let Some(view) = page.and_then(|page| self.results.get_mut(page)) {
                        view.replace(result);
                        continue;
                    }
                    let repeatable = statement_kind(&sql, self.source.engine.dialect()) == StatementKind::Query;
                    let title = self.table_name(&sql);
                    self.results.push(ResultView::new(title, sql.clone(), repeatable, result));
                    self.shown = Some(self.results.len() - 1);
                }
            }
            Err(error) => {
                if let Some(Run { kind: RunKind::Script(ranges), .. }) = &self.run
                    && let (Some(range), Some(position)) = (ranges.get(index), error.position)
                {
                    self.editor.error = Some(range.start + position);
                }
                if error.kind == ErrorKind::Auth {
                    actions.push(Action::AskPassword(self.source.id));
                }
                self.log(LogKind::Error, error.message);
                self.shown = None;
            }
        }
    }

    fn log(&mut self, kind: LogKind, text: String) {
        self.output.push(LogLine { kind, text });
    }

    /// Names a result after the first table in its query.
    fn table_name(&self, sql: &str) -> String {
        let context = completion_context(sql, sql.len(), self.source.engine.dialect());
        context.relations.into_iter().next().map_or_else(|| "result".into(), |r| r.name)
    }

    pub fn show_editor(&mut self, ui: &mut Ui, catalog: Option<&Catalog>) {
        // Taken before the editor runs, so that Enter does not also add a line.
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)) {
            self.execute();
        }
        toolbar(ui, TOOLBAR_HEIGHT, |ui| self.controls(ui));
        hairline(ui);
        if self.editor.show(ui, self.source.engine, catalog) {
            self.changed_at = Some(Instant::now());
        }
    }

    fn controls(&mut self, ui: &mut Ui) {
        let colors = palette(ui);
        let running = self.run.is_some();
        if tinted_icon_button(ui, icons::PLAY, "Execute", !running, false, colors.success).clicked() {
            self.execute();
        }
        if tinted_icon_button(ui, icons::STOP, "Cancel Running Statement", running, false, colors.danger).clicked() {
            self.session.cancel();
        }
        toolbar_separator(ui);

        let mode = |manual| if manual { "Tx: Manual" } else { "Tx: Auto" };
        let before = self.manual;
        egui::ComboBox::from_id_salt(self.id.with("tx")).selected_text(mode(self.manual)).width(96.0).show_ui(
            ui,
            |ui| {
                for manual in [false, true] {
                    ui.selectable_value(&mut self.manual, manual, mode(manual));
                }
            },
        );
        if self.manual != before {
            self.session.send(Command::SetManual(self.manual));
        }
        let pending = self.in_transaction && !running;
        if icon_button(ui, icons::CHECK, "Commit", pending).clicked() {
            self.session.send(Command::Commit);
        }
        if icon_button(ui, icons::ARROW_U_UP_LEFT, "Roll Back", pending).clicked() {
            self.session.send(Command::Rollback);
        }

        if let Some(run) = &self.run {
            let seconds = run.started.elapsed().as_secs_f32();
            ui.add(egui::Spinner::new().size(14.0).color(colors.text_muted));
            ui.label(egui::RichText::new(format!("{seconds:.1} s")).font(theme::small()).color(colors.text_muted));
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let name = egui::RichText::new(&self.source.name).font(theme::small()).color(colors.text_muted);
            ui.label(name);
            if self.source.read_only {
                let lock = egui::RichText::new(icons::LOCK_SIMPLE).font(theme::icon(15.0)).color(colors.warning);
                ui.label(lock).on_hover_text("Read-only");
            }
        });
    }

    pub fn show_results(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let colors = palette(ui);
        toolbar(ui, TOOLBAR_HEIGHT, |ui| {
            if tab(ui, icons::LIST_BULLETS, colors.text_muted, "Output", self.shown.is_none(), false).clicked {
                self.shown = None;
            }
            for (index, result) in self.results.iter().enumerate() {
                let selected = self.shown == Some(index);
                if tab(ui, icons::TABLE, colors.link, &result.title, selected, false).clicked {
                    self.shown = Some(index);
                }
            }
        });
        hairline(ui);

        let busy = self.run.is_some();
        match self.shown {
            Some(index) => {
                let table = self.results[index].title.clone();
                let id = self.id.with(("result", index));
                let view = &mut self.results[index];
                if let Some(request) = view.show(ui, id, self.source.engine, &table, busy, actions) {
                    self.request(index, request);
                }
            }
            None => self.show_output(ui),
        }
    }

    fn show_output(&self, ui: &mut Ui) {
        let colors = palette(ui);
        let frame = egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 6));
        frame.show(ui, |ui| {
            ScrollArea::both().id_salt(self.id.with("output")).auto_shrink(false).stick_to_bottom(true).show(
                ui,
                |ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    for line in &self.output {
                        let (text, color) = match line.kind {
                            LogKind::Statement => (format!("{}> {}", self.source.name, line.text), colors.text),
                            LogKind::Info => (line.text.clone(), colors.text_muted),
                            LogKind::Error => (line.text.clone(), colors.danger),
                        };
                        let text = egui::RichText::new(text).font(theme::code()).color(color);
                        ui.add(egui::Label::new(text).extend());
                    }
                },
            );
        });
    }
}

fn changes_schema(sql: &str, engine: Engine) -> bool {
    let first = tokenize(sql, engine.dialect()).into_iter().find(|t| !t.is_trivia());
    first.is_some_and(|t| {
        ["CREATE", "ALTER", "DROP", "RENAME"].iter().any(|word| word.eq_ignore_ascii_case(&sql[t.range()]))
    })
}
