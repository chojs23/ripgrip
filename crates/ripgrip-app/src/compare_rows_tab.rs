//! Compares the rows of two tables. The differences are shown as edits of one of them,
//! which make it like the other when they are submitted.

use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, Hsla, SharedString, Subscription, Window,
    assets::IconName,
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::PopupMenuItem,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::{
    DataSource, DbError, DbObject, ErrorKind, ObjectKind, Outcome, Table,
    compare_rows::{RowChanges, RowComparison, RowDifferences},
    complete::Clause,
    edit::{self, EditTarget},
};
use uuid::Uuid;

use crate::{
    action::Action,
    backend::{Command, Event, SessionHandle, Work},
    choice_list::ChoiceList,
    concerns::agree,
    data_view::{DataEvent, DataView, notes, panel_toggles, review_buttons, totals, view_options},
    editor::{ClauseField, FieldEvent},
    language::{self, counted, tr},
    place::{Place, place_picker},
    table_data::TableData,
    table_tab::read_only_mark,
    tasks::{LongTask, Origin},
    theme::{TEXT, code_font, dp, palette},
    widgets::{
        choice, error_bar, icon_button, long_menu, opens_menu, small_text, spinner, spoken, toolbar, toolbar_separator,
    },
    workspace::Workspace,
};

/// The positions of both tables in arrays.
const MODEL: usize = 0;
const TARGET: usize = 1;

/// A table, as far as the user has chosen it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Side {
    place: Place,
    table: Option<String>,
}

impl Side {
    fn resolve<'a>(&self, workspace: &'a Workspace) -> Option<(DataSource, EditTarget, &'a Table)> {
        let (source, schema) = self.place.resolve(workspace)?;
        let table = workspace.table(source.id, &schema, self.table.as_ref()?)?;
        let name = EditTarget { engine: source.engine, schema, table: table.name.clone() };
        Some((source, name, table))
    }

    /// Takes the table with the same name as on the other side, and forgets one that is gone.
    fn settle(&mut self, other: &Side, workspace: &Workspace) {
        self.place.settle(&other.place, workspace);
        let Place { source: Some(source), schema: Some(schema) } = &self.place else { return };
        if workspace.catalog(*source).is_none() {
            return;
        }
        let name = self.table.as_ref().or(other.table.as_ref().filter(|_| self.place != other.place));
        self.table = name.filter(|name| workspace.table(*source, schema, name).is_some()).cloned();
    }
}

/// Both tables with their data sources. The names alone are often the same on two servers.
type Tables = [(DataSource, EditTarget); 2];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Running {
    Comparing,
    Submitting,
}

pub struct CompareRowsTab {
    /// The data source of the table that changes.
    pub source: DataSource,
    sides: [Side; 2],
    workspace: Entity<Workspace>,
    /// Columns that may differ, such as the time of the last change.
    ignored: BTreeSet<String>,
    filter: Entity<ClauseField>,
    /// Made from the choices above, or what is wrong with them.
    comparison: Result<RowComparison, SharedString>,
    /// What the rows in the grid are the result of, with the number of rows.
    shown: Option<(RowComparison, RowDifferences)>,
    /// The tables that `shown` is about, or will be once they are compared.
    compared: Option<Tables>,
    data: Entity<DataView>,
    session: Option<SessionHandle>,
    /// With the number of rows so far.
    running: Option<(Running, usize)>,
    task: Option<Entity<LongTask>>,
    stop: Arc<AtomicBool>,
    error: Option<String>,
    _subscriptions: [Subscription; 4],
}

impl EventEmitter<Action> for CompareRowsTab {}

impl Focusable for CompareRowsTab {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.data.focus_handle(cx)
    }
}

impl Drop for CompareRowsTab {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl CompareRowsTab {
    pub fn new(
        workspace: &Entity<Workspace>,
        source: DataSource,
        table: &DbObject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let data = cx.new(|cx| DataView::new(TableData::default(), source.engine, table.name.clone(), window, cx));
        let hint = "created_at > '2024-01-01'".to_owned();
        let place = (source.id, source.engine, table.schema.as_str(), table.name.as_str());
        let filter = cx.new(|cx| ClauseField::new(Clause::Filter, "", hint, place, workspace, window, cx));
        let subscriptions = [
            cx.subscribe_in(&data, window, |tab, _, event: &DataEvent, window, cx| match event {
                &DataEvent::Sort { column, adds } => tab.data.update(cx, |data, cx| data.sort(column, adds, cx)),
                DataEvent::Submit(edits) => tab.apply(edits.statements.clone(), window, cx),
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
            cx.subscribe_in(&filter, window, |tab, _, event: &FieldEvent, window, cx| match event {
                FieldEvent::Changed => {}
                FieldEvent::Applied => tab.compare(window, cx),
                FieldEvent::Failed(error) => cx.emit(Action::error(error.clone())),
            }),
            cx.observe(workspace, |tab, _, cx| tab.follow(cx)),
        ];
        let target = Side { place: Place::new(source.id, table.schema.clone()), table: Some(table.name.clone()) };
        // A server can have the other table too, but a file seldom has the same one twice.
        let model = Place { source: (!source.engine.is_file()).then_some(source.id), schema: None };
        let mut tab = Self {
            sides: [Side { place: model, table: None }, target],
            source,
            workspace: workspace.clone(),
            ignored: BTreeSet::new(),
            filter,
            comparison: Err("".into()),
            shown: None,
            compared: None,
            data,
            session: None,
            running: None,
            task: None,
            stop: Arc::default(),
            error: None,
            _subscriptions: subscriptions,
        };
        tab.follow(cx);
        tab
    }

    pub fn title(&self) -> String {
        tr!("{name} Data Compare", name = self.sides[TARGET].table.as_deref().unwrap_or(&self.source.name))
    }

    fn choose(&mut self, sides: [Side; 2], cx: &mut Context<Self>) {
        self.sides = sides;
        self.ignored.clear();
        let ids: Vec<Uuid> = self.sides.iter().filter_map(|side| side.place.source).collect();
        self.workspace.update(cx, |workspace, cx| ids.into_iter().for_each(|id| workspace.ensure_loaded(id, cx)));
        self.follow(cx);
    }

    /// Finds out what can be compared, now that the choices or the tables are others.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let workspace = self.workspace.read(cx);
        let [model, target] = self.sides.clone();
        self.sides[MODEL].settle(&target, workspace);
        self.sides[TARGET].settle(&model, workspace);
        if let Some(source) = self.sides[TARGET].place.source.and_then(|id| workspace.source(id)) {
            self.source = source.clone();
        }
        // Both tables have the columns that are compared, so one of them is enough to complete names.
        if let Some((source, target, _)) = self.sides[TARGET].resolve(workspace) {
            self.filter.update(cx, |field, cx| field.move_to_source(&source, &target.schema, &target.table, cx));
        }
        // This is where the changes go, so it is also the one that can ask before them.
        self.data.update(cx, |data, _| data.set_source(&self.workspace, self.source.id));
        let workspace = self.workspace.read(cx);
        self.comparison = self.prepare(workspace);
        // Differences that are about other tables would be submitted to the wrong one.
        if self.running.is_none() && self.shown.is_some() && self.compared != self.tables(workspace) {
            self.show(None, cx);
        }
        cx.notify();
    }

    fn tables(&self, workspace: &Workspace) -> Option<Tables> {
        let [model, target] = self.sides.each_ref().map(|side| side.resolve(workspace));
        Some([model?, target?].map(|(source, name, _)| (source, name)))
    }

    fn prepare(&self, workspace: &Workspace) -> Result<RowComparison, SharedString> {
        let [model, target] = self.sides.each_ref().map(|side| side.resolve(workspace));
        let (Some((from, model, table)), Some((to, target, changed))) = (model, target) else {
            return Err(tr!("Choose a table to compare with").into());
        };
        if (from.id, &model) == (to.id, &target) {
            return Err(tr!("Choose two different tables").into());
        }
        let mut comparison = RowComparison::new(model, table, target, changed)?;
        comparison.ignored = self.ignored.clone();
        Ok(comparison)
    }

    fn show(&mut self, found: Option<(RowComparison, RowDifferences)>, cx: &mut Context<Self>) {
        let data = match &found {
            Some((comparison, found)) => {
                let target = (!self.source.read_only).then(|| comparison.target().clone());
                TableData::of_differences(found, comparison.columns(), target)
            }
            None => TableData::default(),
        };
        self.shown = found.map(|(comparison, found)| (comparison, RowDifferences { rows: Vec::new(), ..found }));
        self.data.update(cx, |view, cx| view.replace(data, false, cx));
        cx.notify();
    }

    // ------------------------------------------------------------------------
    // Comparing and submitting
    // ------------------------------------------------------------------------

    pub fn compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.comparison.is_err() || self.running.is_some() {
            return;
        }
        let (filter, workspace) = (self.filter.read(cx).text(cx), self.workspace.read(cx));
        let mut reads: Vec<(DataSource, Vec<String>)> = Vec::new();
        for (source, table, _) in self.sides.iter().filter_map(|side| side.resolve(workspace)) {
            let query = edit::table_query(source.engine, &table.schema, &table.table, &filter, "");
            match reads.iter_mut().find(|(known, _)| known.id == source.id) {
                Some((_, queries)) => queries.push(query),
                None => reads.push((source, vec![query])),
            }
        }
        self.agree_and_compare(reads, window, cx);
    }

    /// The filter runs on both sides, so each data source can ask.
    fn agree_and_compare(
        &mut self,
        mut reads: Vec<(DataSource, Vec<String>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((source, queries)) = reads.pop() else { return self.start_comparing(window, cx) };
        agree(self, &queries, &source, window, cx, move |tab, window, cx| {
            tab.agree_and_compare(reads.clone(), window, cx);
        });
    }

    fn start_comparing(&mut self, window: &Window, cx: &mut Context<Self>) {
        let model = self.sides[MODEL].place.source.and_then(|id| self.workspace.read(cx).source(id)).cloned();
        let (Ok(comparison), Some(model), None) = (&self.comparison, model, self.running) else { return };
        let mut comparison = comparison.clone();
        comparison.filter = self.filter.read(cx).text(cx).trim().to_owned();
        self.compared = self.tables(self.workspace.read(cx));
        let stop = self.start(Running::Comparing, window, cx);
        self.send(Command::CompareRows { comparison: Box::new(comparison), model: Box::new(model), stop }, cx);
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.update(cx, |data, cx| data.submit(window, cx));
    }

    fn apply(&mut self, statements: Vec<String>, window: &Window, cx: &mut Context<Self>) {
        let (Some((comparison, _)), None) = (&self.shown, self.running) else { return };
        let columns = comparison.columns().into_iter().map(|column| column.name).collect();
        let changes = RowChanges { statements, target: comparison.target().clone(), columns };
        let stop = self.start(Running::Submitting, window, cx);
        self.send(Command::Work { work: Arc::new(Work::ChangeRows(changes)), stop }, cx);
    }

    fn start(&mut self, running: Running, window: &Window, cx: &mut Context<Self>) -> Arc<AtomicBool> {
        let backend = self.workspace.read(cx).backend.clone();
        self.session = Some(backend.session(&self.source, window, cx, Self::on_event));
        (self.running, self.error, self.stop) = (Some((running, 0)), None, Arc::default());
        let tab = cx.weak_entity();
        let stop = move |cx: &mut App| {
            let _ = tab.update(cx, |tab, cx| tab.stop(cx));
        };
        let title = format!("{} [{}]", self.title(), self.source.title());
        self.task = Some(LongTask::start(title, Origin::Tab(cx.entity_id()), stop, cx));
        self.stop.clone()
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
                if let Some((_, so_far)) = &mut self.running {
                    *so_far = count;
                }
                if let Some(task) = &self.task {
                    LongTask::set_progress(task, counted(count, "row"), cx);
                }
            }
            Event::Compared(result) => {
                self.end(result.as_ref().as_ref().err().map(|(_, error)| error), cx);
                match *result {
                    Ok(found) => {
                        if self.compared == self.tables(self.workspace.read(cx)) {
                            self.filter.update(cx, |field, cx| field.remember(&found.0.filter, cx));
                        }
                        self.show(Some(found), cx);
                        // The tables may be others since then.
                        self.follow(cx);
                    }
                    Err((source, error)) => self.failed(source, &error, "", cx),
                }
            }
            Event::WorkDone(result) => {
                self.end(result.as_ref().err(), cx);
                match result {
                    Ok(outcome) => self.submitted(outcome, window, cx),
                    Err(error) => self.failed(self.source.id, &error, tr!("Nothing was changed."), cx),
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

    fn failed(&mut self, source: Uuid, error: &DbError, result: &str, cx: &mut Context<Self>) {
        if let Some(secret) = error.missing_secret() {
            cx.emit(Action::AskPassword(source, secret));
        }
        self.error = Some(match error.kind {
            ErrorKind::Cancelled => tr!("Stopped. {result}", result).trim_end().to_owned(),
            _ => error.message.clone(),
        });
    }

    fn submitted(&mut self, outcome: Outcome, window: &mut Window, cx: &mut Context<Self>) {
        let Some((comparison, _)) = &self.shown else { return };
        let EditTarget { schema, table, .. } = comparison.target().clone();
        let text = tr!("{rows} of {table} changed", rows = counted(outcome.count, "row"), table);
        cx.emit(match outcome.warning {
            Some(warning) => Action::error(format!("{text}. {}", language::message(&warning))),
            None => Action::info(text),
        });
        let kind = ObjectKind::Table(ripgrip_db::TableKind::Table);
        cx.emit(Action::RowsChanged { source: self.source.id, table: DbObject { schema, name: table, kind } });
        // Shows what is left, and what triggers have changed.
        self.show(None, cx);
        self.compare(window, cx);
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn picker(&self, side: usize, names: [&'static str; 3], cx: &mut Context<Self>) -> Div {
        let chosen = &self.sides[side];
        let this = cx.weak_entity();
        let place = place_picker(
            [names[0], names[1]],
            &chosen.place,
            &self.workspace,
            |_| true,
            move |place, _, cx| {
                let _ = this.update(cx, |tab, cx| {
                    let mut sides = tab.sides.clone();
                    sides[side] = Side { place, table: None };
                    tab.choose(sides, cx);
                });
            },
            cx,
        );
        let workspace = self.workspace.read(cx);
        let schema = chosen.place.resolve(workspace).and_then(|(source, schema)| {
            let catalog = workspace.catalog(source.id)?;
            catalog.schemas.iter().find(|known| known.name == schema)
        });
        let tables = schema.map(|schema| {
            let tables = schema.tables.iter().filter(|table| side == MODEL || !table.kind.is_view());
            let tables: Vec<SharedString> = tables.map(|table| table.name.clone().into()).collect();
            let current = tables.iter().position(|name| Some(&**name) == chosen.table.as_deref());
            let (options, this) = ((0..tables.len()).map(Some), cx.weak_entity());
            let listed = tables.clone();
            let label = move |index: Option<usize>| index.map_or(tr!("Choose a table").into(), |at| tables[at].clone());
            choice(names[2], options, current, label, move |index, _, cx| {
                let table = index.map(|index| listed[index].to_string());
                let _ = this.update(cx, |tab, cx| {
                    let mut sides = tab.sides.clone();
                    sides[side].table = table;
                    tab.choose(sides, cx);
                });
            })
        });
        h_flex().gap(dp(4.)).child(place).children(tables)
    }

    /// The columns with a mark, which the user takes away from those that may differ.
    fn column_menu(&self, comparison: &RowComparison, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let columns = comparison.columns().into_iter().filter(|column| !column.primary_key);
        let columns: Vec<(String, bool)> =
            columns.map(|column| (column.name.clone(), !self.ignored.contains(&column.name))).collect();
        let compared = columns.iter().filter(|(_, is_compared)| *is_compared).count();
        let label = match compared == columns.len() {
            true => tr!("All columns").to_owned(),
            false => tr!("{count} of {all} columns", count = compared, all = columns.len()),
        };
        let button = Button::new("columns").label(label).small().accessibility_label(tr!("Columns to compare"));
        let this = cx.weak_entity();
        opens_menu(button.dropdown_caret(true), move |menu, _, cx| {
            let menu = long_menu(menu, columns.len(), cx);
            columns.iter().fold(menu, |menu, (name, is_compared)| {
                let (this, column) = (this.clone(), name.clone());
                let item = PopupMenuItem::new(name.clone()).checked(*is_compared).on_click(move |_, _, cx| {
                    let _ = this.update(cx, |tab, cx| {
                        if !tab.ignored.remove(&column) {
                            tab.ignored.insert(column.clone());
                        }
                        tab.follow(cx);
                    });
                });
                menu.item(item)
            })
        })
    }

    fn options(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let filter = h_flex()
            .flex_1()
            .min_w_0()
            .font_family(code_font(cx))
            .text_size(TEXT)
            .gap(dp(8.))
            .child(div().text_color(colors.keyword).child(self.filter.read(cx).label()))
            .child(div().flex_1().min_w_0().child(self.filter.clone()));
        let progress = self.running.map(|(running, count)| {
            let text = match running {
                _ if self.stop.load(Ordering::Relaxed) => tr!("Stopping…").to_owned(),
                Running::Comparing => tr!("{rows} read", rows = counted(count, "row")),
                Running::Submitting => tr!("{rows} changed", rows = counted(count, "row")),
            };
            h_flex().gap(dp(8.)).child(spinner(cx)).child(small_text(text, colors.text_muted))
        });
        let run = match self.running {
            Some(_) => {
                Button::new("stop").label(tr!("Stop")).small().on_click(cx.listener(|tab, _, _, cx| tab.stop(cx)))
            }
            None => Button::new("compare")
                .label(tr!("Compare"))
                .small()
                .primary()
                .disabled(self.comparison.is_err())
                .on_click(cx.listener(|tab, _, window, cx| tab.compare(window, cx))),
        };
        let columns = self.comparison.as_ref().ok().cloned().map(|comparison| self.column_menu(&comparison, cx));
        toolbar(cx).pl(dp(12.)).gap(dp(8.)).child(filter).children(progress).children(columns).child(run)
    }

    fn summary(&self, found: &RowDifferences, window: &Window, cx: &App) -> Div {
        let colors = palette(cx);
        let text = match found.count() {
            0 => small_text(tr!("Both have the same {rows}", rows = counted(found.same, "row")), colors.text_muted),
            _ => small_text(tr!("{count} the same", count = found.same), colors.text_muted),
        };
        let kept = self.data.read(cx).data(cx).row_total();
        let is_cut = (found.count() > kept).then(|| {
            small_text(
                tr!("The list has {count} of {all} differences", count = kept, all = found.count()),
                colors.warning,
            )
        });
        let can_submit = self.data.read(cx).is_editable(cx) && found.count() > 0;
        toolbar(cx)
            .when(can_submit, |bar| bar.child(review_buttons(&self.data, self.running.is_none(), window, cx)))
            .child(difference_counts(found, cx).child(text).children(is_cut))
            .child(totals(&self.data, cx))
            .child(notes(&self.data, window, cx))
            .when(self.source.read_only, |bar| bar.child(read_only_mark(cx)))
            .child(view_options(&self.data, cx))
            .child(panel_toggles(&self.data, window, cx))
    }
}

/// How many rows are new, changed and deleted.
pub fn difference_counts(found: &RowDifferences, cx: &App) -> Div {
    let colors = palette(cx);
    difference_parts([
        (found.missing, tr!("{count} new", count = found.missing), colors.success),
        (found.changed, tr!("{count} changed", count = found.changed), colors.link),
        (found.extra, tr!("{count} deleted", count = found.extra), colors.danger),
    ])
}

/// Says how many there are of each kind, if there are any.
pub fn difference_parts(parts: [(usize, String, Hsla); 3]) -> Div {
    let parts = parts.into_iter().filter(|(count, ..)| *count > 0);
    h_flex().px(dp(4.)).gap(dp(12.)).children(parts.map(|(_, text, color)| small_text(text, color)))
}

impl Render for CompareRowsTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let (muted, warning) = (colors.text_muted, colors.warning);
        let idle = self.running.is_none();
        let swap =
            icon_button(IconName::ArrowLeftRight, tr!("Swap"), idle, cx).on_click(cx.listener(|tab, _, _, cx| {
                let [model, target] = tab.sides.clone();
                tab.choose([target, model], cx);
            }));
        let target =
            self.picker(TARGET, [tr!("Data source to change"), tr!("Schema to change"), tr!("Table to change")], cx);
        let model =
            self.picker(MODEL, [tr!("Data source to match"), tr!("Schema to match"), tr!("Table to match")], cx);
        let tables = toolbar(cx)
            .child(swap)
            .child(toolbar_separator(cx))
            .child(small_text(tr!("Change"), muted))
            .child(target)
            .child(small_text(tr!("to match"), muted))
            .child(model);
        let error = self.error.clone().map(|error| error_bar(error, cx));
        let summary = self.shown.as_ref().map(|(_, found)| self.summary(found, window, cx));
        let left_out = self.comparison.as_ref().ok().filter(|comparison| !comparison.left_out.is_empty());
        let left_out = left_out.map(|comparison| {
            let text = tr!("Not compared: {names}", names = comparison.left_out.join(", "));
            div().px(dp(12.)).py(dp(6.)).child(small_text(text, warning).truncate())
        });
        let content = match &self.shown {
            Some(_) => div().size_full().child(self.data.clone()),
            None => {
                let hint = match (&self.comparison, idle) {
                    (Err(missing), true) => missing.clone(),
                    _ => "".into(),
                };
                h_flex().size_full().justify_center().text_color(muted).child(spoken(hint)).child(
                    // Takes the focus, so that the shortcuts of the tab work.
                    div().track_focus(&self.data.focus_handle(cx)),
                )
            }
        };
        v_flex()
            .size_full()
            .child(tables)
            .child(self.options(cx))
            .children(error)
            .children(left_out)
            .children(summary)
            .child(div().flex_1().min_h_0().w_full().child(content))
    }
}
