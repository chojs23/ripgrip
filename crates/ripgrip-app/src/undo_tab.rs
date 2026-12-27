//! Puts back the rows that a statement has changed or deleted. They are shown as edits of the table, so
//! that the user sees what is going to happen, and can leave some of it out.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, Subscription, Window,
    assets::IconName,
    component::{Disableable as _, Sizable as _, button::Button, checkbox::Checkbox, h_flex, v_flex},
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::{
    DataSource, DbError, DbObject, ErrorKind, ObjectKind, Outcome, Table, TableKind,
    compare_rows::{RowChanges, RowDifferences},
    undo::{Change, Undo},
};

use crate::{
    action::Action,
    backend::{Command, Event, SessionHandle, Work},
    choice_list::ChoiceList,
    compare_rows_tab::difference_counts,
    data_view::{DataEvent, DataView, notes, panel_toggles, review_buttons, totals, view_options},
    language::{self, counted, tr},
    statement_list::ago,
    table_data::{TableData, next_sort},
    table_tab::read_only_mark,
    tasks::{LongTask, Origin},
    theme::{SMALL_TEXT, code_font, dp, palette},
    widgets::{error_bar, icon_button, small_text, spinner, spoken, toolbar},
    workspace::Workspace,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Running {
    Reading,
    /// With the number of rows so far.
    Submitting(usize),
}

pub struct UndoTab {
    pub source: DataSource,
    change: Change,
    workspace: Entity<Workspace>,
    /// Without its rows, which the grid has.
    found: Option<Undo>,
    /// Rows that somebody has changed since get their old values too.
    with_newer: bool,
    data: Entity<DataView>,
    session: Option<SessionHandle>,
    running: Option<Running>,
    task: Option<Entity<LongTask>>,
    stop: Arc<AtomicBool>,
    error: Option<String>,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<Action> for UndoTab {}

impl Focusable for UndoTab {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.data.focus_handle(cx)
    }
}

impl Drop for UndoTab {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl UndoTab {
    pub fn new(
        workspace: &Entity<Workspace>,
        source: DataSource,
        change: Change,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let data = cx.new(|cx| DataView::new(TableData::default(), source.engine, change.table.clone(), window, cx));
        data.update(cx, |data, _| data.set_source(workspace, source.id));
        let subscriptions = [
            cx.subscribe_in(&data, window, |tab, _, event: &DataEvent, window, cx| match event {
                DataEvent::Sort { column } => {
                    let column = *column;
                    tab.data.update(cx, |data, cx| data.arrange(cx, move |rows| next_sort(rows, column)));
                }
                DataEvent::Submit(statements) => tab.apply(statements.clone(), window, cx),
                DataEvent::Tell(status) => cx.emit(Action::Status(status.clone())),
                DataEvent::Choose(search) => {
                    ChoiceList::open(&tab.data, search, &tab.source, &tab.workspace, window, cx)
                }
                DataEvent::Refused(problem) => {
                    tab.error = Some(problem.clone());
                    cx.notify();
                }
                DataEvent::Reverted => tab.error = None,
                DataEvent::Follow { .. }
                | DataEvent::ExportRelated(_)
                | DataEvent::Filter(_)
                | DataEvent::Summarize { .. }
                | DataEvent::Refresh
                | DataEvent::Arranged => {}
            }),
            cx.observe(&data, |_, _, cx| cx.notify()),
            cx.observe_in(workspace, window, |tab, _, window, cx| tab.follow(window, cx)),
        ];
        let id = source.id;
        let mut tab = Self {
            source,
            change,
            workspace: workspace.clone(),
            found: None,
            with_newer: false,
            data,
            session: None,
            running: None,
            task: None,
            stop: Arc::default(),
            error: None,
            _subscriptions: subscriptions,
        };
        workspace.update(cx, |workspace, cx| workspace.ensure_loaded(id, cx));
        tab.follow(window, cx);
        tab
    }

    pub fn title(&self) -> String {
        tr!("Undo in {name}", name = self.change.table)
    }

    /// The first look at the rows has to wait until the structure is loaded.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.found.is_none() && self.running.is_none() && self.error.is_none() {
            self.load(window, cx);
        }
        cx.notify();
    }

    fn table<'a>(&self, workspace: &'a Workspace) -> Option<&'a Table> {
        workspace.table(self.source.id, &self.change.schema, &self.change.table)
    }

    // ------------------------------------------------------------------------
    // Reading and submitting
    // ------------------------------------------------------------------------

    pub fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.workspace.read(cx);
        let (store, table) = (workspace.store.clone(), self.table(workspace).cloned());
        let is_known = workspace.catalog(self.source.id).is_some();
        if self.running.is_some() || !is_known {
            return;
        }
        let Some(table) = table else {
            self.error = Some(tr!("There is no {name} any more", name = self.change.table));
            return cx.notify();
        };
        let (change, table) = (Box::new(self.change.clone()), Box::new(table));
        self.start(Running::Reading, window, cx);
        self.send(Command::FindUndo { store, change, table, with_newer: self.with_newer }, cx);
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.update(cx, |data, cx| data.submit(window, cx));
    }

    fn apply(&mut self, statements: Vec<String>, window: &Window, cx: &mut Context<Self>) {
        let (Some(undo), None) = (&self.found, self.running) else { return };
        let columns = undo.columns.iter().map(|column| column.name.clone()).collect();
        let changes = RowChanges { statements, target: undo.target.clone(), columns };
        let work = Work::PutBack { change: Box::new(self.change.clone()), changes };
        self.start(Running::Submitting(0), window, cx);
        self.send(Command::Work { work: Arc::new(work), stop: self.stop.clone() }, cx);
    }

    fn start(&mut self, running: Running, window: &Window, cx: &mut Context<Self>) {
        let backend = self.workspace.read(cx).backend.clone();
        self.session = Some(backend.session(&self.source, window, cx, Self::on_event));
        (self.running, self.error, self.stop) = (Some(running), None, Arc::default());
        let tab = cx.weak_entity();
        let stop = move |cx: &mut App| {
            let _ = tab.update(cx, |tab, cx| tab.stop(cx));
        };
        let title = format!("{} [{}]", self.title(), self.source.title());
        self.task = Some(LongTask::start(title, Origin::Tab(cx.entity_id()), stop, cx));
    }

    fn send(&self, command: Command, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            session.send(command);
        }
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        // Only once, as a second cancel could hit the rollback.
        if !self.stop.swap(true, Ordering::Relaxed)
            && let Some(session) = &self.session
        {
            session.cancel();
        }
        cx.notify();
    }

    fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Progress(count) => {
                self.running = Some(Running::Submitting(count));
                if let Some(task) = &self.task {
                    LongTask::set_progress(task, counted(count, "row"), cx);
                }
            }
            Event::UndoFound(result) => {
                self.end(result.as_ref().as_ref().err(), cx);
                match *result {
                    Ok(undo) => self.show(undo, cx),
                    Err(error) => self.failed(&error, "", cx),
                }
            }
            Event::WorkDone(result) => {
                self.end(result.as_ref().err(), cx);
                match result {
                    Ok(outcome) => self.submitted(outcome, window, cx),
                    Err(error) => self.failed(&error, tr!("Nothing was changed."), cx),
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn end(&mut self, error: Option<&DbError>, cx: &mut Context<Self>) {
        self.running = None;
        if let Some(task) = self.task.take() {
            LongTask::end(&task, error.map(|error| error.message.as_str()), cx);
        }
    }

    fn failed(&mut self, error: &DbError, result: &str, cx: &mut Context<Self>) {
        if let Some(secret) = error.missing_secret() {
            cx.emit(Action::AskPassword(self.source.id, secret));
        }
        self.error = Some(match error.kind {
            ErrorKind::Cancelled => tr!("Stopped. {result}", result).trim_end().to_owned(),
            _ => language::message(&error.message).into_owned(),
        });
    }

    fn show(&mut self, undo: Undo, cx: &mut Context<Self>) {
        let target = (!self.source.read_only).then(|| undo.target.clone());
        let data = TableData::of_differences(&undo.found, undo.columns.clone(), target);
        self.data.update(cx, |view, cx| view.replace(data, false, cx));
        // It does not matter who has put them back.
        if undo.found.rows.is_empty() && undo.newer == 0 && !self.change.is_undone {
            self.change.is_undone = true;
            if let Err(error) = self.workspace.read(cx).store.mark_undone(self.change.id) {
                cx.emit(Action::error(error.message));
            }
        }
        self.found = Some(Undo { found: RowDifferences { rows: Vec::new(), ..undo.found }, ..undo });
    }

    fn submitted(&mut self, outcome: Outcome, window: &mut Window, cx: &mut Context<Self>) {
        let table = self.change.table.clone();
        let text = tr!("{rows} of {table} put back", rows = counted(outcome.count, "row"), table);
        cx.emit(match outcome.warning {
            Some(warning) => Action::error(format!("{text}. {}", language::message(&warning))),
            None => Action::info(text),
        });
        let kind = ObjectKind::Table(TableKind::Table);
        let table = DbObject { schema: self.change.schema.clone(), name: table, kind };
        cx.emit(Action::RowsChanged { source: self.source.id, table });
        // Shows what is left, such as rows that the user has taken out.
        self.load(window, cx);
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    /// The statement that all of this is about.
    fn statement(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
        let sql = self.change.sql.split_whitespace().take(60).collect::<Vec<_>>().join(" ");
        let sql = spoken(sql).flex_1().min_w_0().truncate().font_family(code_font(cx)).text_size(SMALL_TEXT);
        let progress = self.running.map(|running| {
            let text = match running {
                _ if self.stop.load(Ordering::Relaxed) => tr!("Stopping…").to_owned(),
                Running::Reading => tr!("loading…").to_owned(),
                Running::Submitting(count) => tr!("{rows} changed", rows = counted(count, "row")),
            };
            let stop = Button::new("stop").label(tr!("Stop")).small();
            let stop = stop.on_click(cx.listener(|tab, _, _, cx| tab.stop(cx)));
            h_flex().gap(dp(8.)).child(spinner(cx)).child(small_text(text, colors.text_muted)).child(stop)
        });
        let reload = icon_button(IconName::RefreshCw, tr!("Reload Page"), self.running.is_none(), cx)
            .on_click(cx.listener(|tab, _, window, cx| tab.load(window, cx)));
        toolbar(cx)
            .flex_nowrap()
            .gap(dp(8.))
            .child(reload)
            .child(sql)
            .children(progress)
            .child(small_text(ago(now.saturating_sub(self.change.at)), colors.text_muted).pr(dp(8.)))
    }

    /// What the rows in the grid do not tell.
    fn hints(&self, undo: &Undo, cx: &mut Context<Self>) -> Option<Div> {
        let colors = palette(cx);
        let newer = (undo.newer > 0).then(|| {
            let rows = counted(undo.newer, "row");
            let text = tr!("Also undo {rows} changed since then", rows);
            let choose = cx.listener(|tab, on: &bool, window, cx| {
                tab.with_newer = *on;
                tab.load(window, cx);
            });
            let checkbox = Checkbox::new("newer").label(text.clone()).accessibility_label(text);
            checkbox.checked(self.with_newer).disabled(self.running.is_some()).on_change(choose)
        });
        let missed = (self.change.missed > 0).then(|| {
            let rows = counted(self.change.missed, "row");
            small_text(tr!("{rows} more changed, old values unknown", rows), colors.warning)
        });
        // Whether the database deletes them too is up to the foreign key, which is not known here.
        let catalog = self.workspace.read(cx).catalog(self.source.id).filter(|_| undo.found.missing > 0);
        let tables = catalog.into_iter().flat_map(|catalog| &catalog.schemas).flat_map(|schema| &schema.tables);
        let refers = |table: &&Table| {
            let mut keys = table.foreign_keys.iter();
            table.name != self.change.table
                && keys.any(|key| key.target_table == self.change.table && key.target_schema == self.change.schema)
        };
        let names: Vec<&str> = tables.filter(refers).map(|table| table.name.as_str()).collect();
        let others = (!names.is_empty()).then(|| {
            let text = tr!("Not kept: rows deleted with these in {names}", names = names.join(", "));
            small_text(text, colors.text_muted).truncate()
        });
        let has_any = newer.is_some() || missed.is_some() || others.is_some();
        has_any.then(|| {
            v_flex()
                .flex_none()
                .items_start()
                .gap(dp(6.))
                .px(dp(12.))
                .py(dp(8.))
                .border_b_1()
                .border_color(colors.border)
                .children(newer)
                .children(missed)
                .children(others)
        })
    }

    fn summary(&self, undo: &Undo, window: &Window, cx: &App) -> Div {
        let can_submit = self.data.read(cx).is_editable(cx) && undo.found.count() > 0;
        toolbar(cx)
            .when(can_submit, |bar| bar.child(review_buttons(&self.data, self.running.is_none(), window, cx)))
            .child(difference_counts(&undo.found, cx))
            .child(totals(&self.data, cx))
            .child(notes(&self.data, window, cx))
            .when(self.source.read_only, |bar| bar.child(read_only_mark(cx)))
            .child(view_options(&self.data, cx))
            .child(panel_toggles(&self.data, window, cx))
    }
}

impl Render for UndoTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = palette(cx).text_muted;
        let error = self.error.clone().map(|error| error_bar(error, cx));
        let found = self.found.clone();
        let hints = found.as_ref().and_then(|undo| self.hints(undo, cx));
        let summary = found.as_ref().map(|undo| self.summary(undo, window, cx));
        let is_done = found.as_ref().is_some_and(|undo| undo.found.count() == 0);
        let content = match found {
            Some(_) if !is_done => div().size_full().child(self.data.clone()),
            _ => {
                let hint = match self.running {
                    None if is_done => tr!("The rows are as they were before"),
                    _ => "",
                };
                h_flex().size_full().justify_center().text_color(muted).child(spoken(hint)).child(
                    // Takes the focus, so that the shortcuts of the tab work.
                    div().track_focus(&self.data.focus_handle(cx)),
                )
            }
        };
        v_flex()
            .size_full()
            .child(self.statement(cx))
            .children(error)
            .children(hints)
            .child(div().flex_1().min_h_0().child(content))
            .children(summary)
    }
}
