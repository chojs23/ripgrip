//! Query results, and the controls they share with table data.

use std::{collections::HashSet, path::PathBuf};

use gpui_kit::{
    App, Bounds, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, Pixels, SharedString, Subscription,
    Window,
    assets::IconName,
    base::TestSupportExt as _,
    canvas,
    component::{
        Sizable as _,
        button::Button,
        h_flex,
        input::{InputEvent, InputState},
        menu::PopupMenuItem,
        popover::Popover,
        v_flex,
    },
    div,
    prelude::*,
    px,
};
use ripgrip_db::{
    Catalog, DataSource, Engine, Outcome, ResultSet,
    compare_results::{LoadedRows, ResultComparison},
    edit::{self, Edits, OutdatedCell},
    export::{self, FileFormat, Format},
    export_options::{ExportOptions, Exported},
    navigate,
    related::ChosenRows,
    status::Stop,
};
use uuid::Uuid;

use crate::{
    action::{Action, CopiedResult, Status},
    app::OpenCsvFormats,
    backend::{Command, Rows},
    choice_list::ChoiceList,
    comparison_view::{Between, ComparisonView, comparison_bar},
    concerns::{agree, changing},
    data_view::{DataEvent, DataView, edit_buttons, notes, panel_toggles, picture_toggles, totals, view_options},
    editor::colored,
    files::choose_new_file,
    grid::GridModel as _,
    language::{self, counted, tr},
    pages::{PageMove, Pages, page_label, pager},
    settings,
    table_data::{Arrangement, TableData},
    theme::{TEXT, code_font, dp, palette},
    widgets::{bottom_bar, error_bar, icon_button, opens_menu, rows_filter, small_text, speaks, toolbar_separator},
    workspace::Workspace,
};

/// One result set of a console, or in a tab of its own.
pub struct ResultView {
    /// The first table of the query. It names the tab and exported files.
    pub title: String,
    pub sql: String,
    /// The one that the session of the SQL had chosen for names without a schema.
    pub schema: Option<String>,
    /// The statement only reads, so it may run again to get another page or to
    /// export every row. Running an `INSERT ... RETURNING` again would add rows.
    pub repeatable: bool,
    /// The statement in the text of the console that the rows come from, and where it was. Its
    /// parameters still have their names. `None` in a tab of its own.
    pub statement: Option<(usize, String)>,
    shows_sql: bool,
    has_pages: bool,
    pages: Pages,
    /// The data source of the rows, once the console is on another one. Then nothing can be asked
    /// for any more.
    left: Option<Uuid>,
    engine: Engine,
    busy: bool,
    error: Option<String>,
    pub data: Entity<DataView>,
    /// The rows from before, while the query runs again to show what has changed since then.
    before: Option<LoadedRows>,
    /// What the last run has changed, in place of all rows.
    changes: Option<(Entity<ComparisonView>, [Subscription; 2])>,
    filter: Entity<InputState>,
    /// A narrow toolbar has more than one row.
    toolbar_height: Option<Pixels>,
    /// Lets somebody hear what the result asks for. A new owner takes the place of the old one.
    owner: Vec<Subscription>,
    _subscriptions: [Subscription; 3],
}

/// What a result needs its owner for.
#[derive(Clone)]
pub enum ResultRequest {
    /// Loads the rows from this one on.
    Page(usize),
    /// Finds out how many rows there are.
    Count,
    /// Loads the same page again, without a word about it.
    Refresh,
    /// Runs the query again and writes every row to the file.
    ExportAll { format: FileFormat, path: PathBuf },
    /// Puts the rows into a table. The data source is that of the rows, if it is not the one of the
    /// owner.
    Copy(Option<Uuid>, CopiedResult),
    /// Runs the statements as one transaction.
    Submit(Edits),
    /// Opens another table with the rows that match the filter.
    Follow { schema: String, table: String, filter: String },
    /// Writes these rows into a file, with those of other tables that belong to them.
    ExportRelated(ChosenRows),
    /// Opens the list of what can stand in the current cell, and looks for this text.
    Choose(String),
    /// Selects the statement in the text of the console.
    GoToStatement,
}

impl EventEmitter<ResultRequest> for ResultView {}
impl EventEmitter<Action> for ResultView {}

impl Focusable for ResultView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.shown(cx).focus_handle(cx)
    }
}

impl ResultView {
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// `None` before it has been drawn.
    pub fn toolbar_height(&self) -> Option<Pixels> {
        self.toolbar_height
    }

    pub fn new(
        title: String,
        sql: String,
        repeatable: bool,
        engine: Engine,
        result: ResultSet,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let data = TableData::of_query(result, Arrangement::default());
        Self::with_data(title, sql, repeatable, engine, data, window, cx)
    }

    /// The same result for another window, with its edits. Fields and grids belong to the window that
    /// they were made in.
    pub fn again(old: &Entity<Self>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let old = old.read(cx);
        let Self { left, repeatable, engine, .. } = *old;
        let (title, sql, rows) = (old.title.clone(), old.sql.clone(), old.data.read(cx));
        let (data, look, old_schema) = (rows.data(cx).clone(), rows.look(cx), old.schema.clone());
        let (filter, pages) = (data.arrangement().filter.clone(), old.pages.clone());
        let view = Self::with_data(title, sql, repeatable, engine, data, window, cx);
        view.filter.update(cx, |field, cx| field.set_value(filter, window, cx));
        view.data.update(cx, |data, cx| data.go_on_with(&look, cx));
        Self { left, schema: old_schema, pages, ..view }
    }

    fn with_data(
        title: String,
        sql: String,
        repeatable: bool,
        engine: Engine,
        data: TableData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let data = cx.new(|cx| DataView::new(data, engine, title.clone(), window, cx).refreshable(repeatable));
        let filter = cx.new(|cx| InputState::new(window, cx).clean_on_escape());
        settings::hint(&filter, || tr!("Filter loaded rows"), window, cx);
        let subscriptions = [
            cx.subscribe(&data, |view, _, event: &DataEvent, cx| match event {
                &DataEvent::Sort { column, adds } => view.data.update(cx, |data, cx| data.sort(column, adds, cx)),
                DataEvent::Submit(_) if view.busy => {}
                DataEvent::Submit(edits) => cx.emit(ResultRequest::Submit(edits.clone())),
                DataEvent::Refused(problem) => {
                    view.error = Some(problem.clone());
                    cx.notify();
                }
                DataEvent::Reverted => view.error = None,
                DataEvent::Tell(status) => cx.emit(Action::Status(status.clone())),
                DataEvent::Follow { schema, table, filter } => {
                    let (schema, table, filter) = (schema.clone(), table.clone(), filter.clone());
                    cx.emit(ResultRequest::Follow { schema, table, filter });
                }
                DataEvent::ExportRelated(rows) => cx.emit(ResultRequest::ExportRelated(rows.clone())),
                DataEvent::Choose(search) => cx.emit(ResultRequest::Choose(search.clone())),
                // The user is looking at what another run has changed.
                DataEvent::Refresh if view.changes.is_some() => {}
                DataEvent::Refresh if view.busy || view.error.is_some() => {}
                DataEvent::Refresh if view.asks_again(cx) => {
                    view.data.update(cx, |data, cx| data.set_refresh(None, cx));
                    view.error = Some(not_refreshed());
                    cx.notify();
                }
                DataEvent::Refresh => cx.emit(ResultRequest::Refresh),
                // Only rows of a table are looked for again.
                DataEvent::Filter(_) | DataEvent::Summarize { .. } => {}
                // Another query can have other columns with the same names.
                DataEvent::Arranged => {}
            }),
            cx.observe(&data, |_, _, cx| cx.notify()),
            cx.subscribe(&filter, |view, filter, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let filter = filter.read(cx).value().to_string();
                    view.data.update(cx, |data, cx| data.arrange(cx, |arrangement| arrangement.filter = filter));
                }
            }),
        ];
        Self {
            title,
            sql,
            schema: None,
            repeatable,
            statement: None,
            shows_sql: false,
            has_pages: true,
            pages: Pages::default(),
            left: None,
            engine,
            busy: false,
            error: None,
            toolbar_height: None,
            owner: Vec::new(),
            data,
            before: None,
            changes: None,
            filter,
            _subscriptions: subscriptions,
        }
    }

    /// Shows rows that are complete, and that no statement of the user has read.
    pub fn of_list(name: &str, engine: Engine, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let rows = ResultSet::default();
        Self { has_pages: false, ..Self::new(name.into(), String::new(), false, engine, rows, window, cx) }
    }

    /// Shows a newer version of the list. The selection goes along with its rows, which the first
    /// column tells apart.
    pub fn follow(&mut self, rows: ResultSet, cx: &mut Context<Self>) {
        let old = self.data.read(cx).data(cx);
        let same_columns = old.result.columns == rows.columns;
        let old = old.arrangement().clone();
        let data = TableData::of_list(rows, if same_columns { old } else { old.without_columns() }, &[]);
        let grid = self.data.read(cx).grid.clone();
        grid.update(cx, |grid, cx| grid.follow(data, 0, cx));
    }

    /// Shows a newer version of the list. Its first column tells the rows apart, if they are sessions.
    pub fn renew(&mut self, rows: ResultSet, stops: &'static [Stop], cx: &mut Context<Self>) {
        let old = self.data.read(cx).data(cx);
        let same_columns = old.result.columns == rows.columns;
        let old = old.arrangement().clone();
        let data = TableData::of_list(rows, if same_columns { old } else { old.without_columns() }, stops);
        let grid = self.data.read(cx).grid.clone();
        grid.update(cx, |grid, cx| match same_columns && !stops.is_empty() {
            true => grid.follow(data, 0, cx),
            false => grid.replace(data, same_columns, cx),
        });
    }

    /// Shows another page of the same query, or what has changed in this one.
    pub fn replace(&mut self, result: ResultSet, window: &mut Window, cx: &mut Context<Self>) {
        self.compare_runs(&result, window, cx);
        let old = self.data.read(cx).data(cx);
        let same_columns = old.result.columns == result.columns;
        let keep_place = same_columns && old.result.offset == result.offset;
        let old = old.arrangement().clone();
        let data = TableData::of_query(result, if same_columns { old } else { old.without_columns() });
        self.data.update(cx, |view, cx| view.replace(data, keep_place, cx));
        self.error = None;
    }

    /// Runs the query again and shows what is not as before.
    pub fn show_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.repeatable || self.busy {
            return;
        }
        self.after_edits(window, cx, |view, cx| {
            view.before = Some(view.loaded(cx));
            cx.emit(ResultRequest::Refresh);
        });
    }

    fn compare_runs(&mut self, now: &ResultSet, window: &mut Window, cx: &mut Context<Self>) {
        let comparison = self.before.take().and_then(|before| {
            let is_same = before.result.columns == now.columns;
            let primary_key = if is_same { before.primary_key.clone() } else { Vec::new() };
            ResultComparison::new([before, LoadedRows { engine: self.engine, result: now.clone(), primary_key }])
        });
        let Some(comparison) = comparison else {
            self.changes = None;
            return;
        };
        if let Some((changes, _)) = &self.changes {
            return changes.update(cx, |changes, cx| changes.renew(comparison, cx));
        }
        let (engine, name) = (self.engine, self.title.clone());
        let changes = cx.new(|cx| ComparisonView::new(Between::Runs, comparison, engine, name, window, cx));
        let subscriptions = [
            cx.subscribe(&changes, |_, _, action: &Action, cx| cx.emit(action.clone())),
            cx.observe(&changes, |_, _, cx| cx.notify()),
        ];
        self.changes = Some((changes, subscriptions));
    }

    fn close_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.changes = None;
        self.data.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// The rows on the screen, which are all or only those that have changed.
    pub fn shown<'a>(&'a self, cx: &'a App) -> &'a Entity<DataView> {
        self.changes.as_ref().map_or(&self.data, |(changes, _)| &changes.read(cx).data)
    }

    /// Lines above the rows, such as an error.
    pub fn lines_above(&self, cx: &App) -> usize {
        let warning = self.changes.as_ref().and_then(|(changes, _)| changes.read(cx).warning());
        usize::from(self.error.is_some()) + usize::from(warning.is_some())
    }

    /// Finds out if the rows can be edited, and which rows of other tables belong to
    /// them. That changes with the data source and with what is known about its structure.
    pub fn find_target(&mut self, source: &DataSource, catalog: Option<&Catalog>, cx: &mut Context<Self>) {
        if self.left.is_some() {
            return;
        }
        let result = &self.data.read(cx).data(cx).result;
        let links = catalog.map(|catalog| navigate::links(result, source.engine, catalog)).unwrap_or_default();
        let home = catalog.and_then(|catalog| edit::query_target(&self.sql, result, source.engine, catalog));
        let can_edit = !source.read_only && self.repeatable;
        self.data.update(cx, |view, cx| {
            view.change(cx, |data| {
                data.set_home(home, can_edit);
                data.links = links;
            })
        });
    }

    /// Keeps only the rows, without a way back to their database.
    pub fn freeze(&mut self, source: Uuid, cx: &mut Context<Self>) {
        self.left.get_or_insert(source);
        self.repeatable = false;
        self.data.update(cx, |view, cx| {
            view.stop_refreshing(cx);
            view.change(cx, |data| {
                data.revert();
                data.set_home(None, false);
                data.links = Vec::new();
            });
        });
    }

    /// The next rows come from this query.
    pub fn change_query(&mut self, sql: String) {
        (self.sql, self.pages) = (sql, Pages::default());
    }

    pub fn belong_to(&mut self, owner: Vec<Subscription>) {
        self.owner = owner;
        self.statement = None;
    }

    /// Tells how submitting the edits has ended. If the database has them, this returns the command that loads the page
    /// again, as only the database knows defaults and what triggers have changed.
    pub fn submitted(&mut self, result: ripgrip_db::Result<()>, cx: &mut Context<Self>) -> Option<Command> {
        if let Err(error) = result {
            self.set_error(Some(error.message), cx);
            return None;
        }
        cx.emit(Action::info(tr!("Changes to {name} submitted", name = self.title)));
        self.pages.total = None;
        self.data.update(cx, |view, cx| view.change(cx, TableData::accept));
        if self.asks_again(cx) {
            self.set_error(Some(not_refreshed()), cx);
            return None;
        }
        Some(self.page(self.offset(cx), false, cx))
    }

    /// Asks what becomes of edits that were not submitted, as somebody else has changed these cells.
    pub fn ask_about(&self, cells: Vec<OutdatedCell>, window: &mut Window, cx: &mut Context<Self>) {
        self.data.update(cx, |view, cx| view.ask_about(cells, window, cx));
    }

    pub fn set_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.error = error;
        cx.notify();
    }

    /// A busy session cannot load another page.
    pub fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy = busy;
        if !busy {
            // The query has failed, or there was none.
            self.before = None;
        }
        cx.notify();
    }

    pub fn result<'a>(&self, cx: &'a App) -> &'a ResultSet {
        &self.data.read(cx).data(cx).result
    }

    pub fn offset(&self, cx: &App) -> usize {
        self.result(cx).offset
    }

    pub fn left(&self) -> Option<Uuid> {
        self.left
    }

    /// The rows as the database has sent them, without the edits of the user.
    pub fn loaded(&self, cx: &App) -> LoadedRows {
        let data = self.data.read(cx).data(cx);
        let primary_key = (0..data.result.columns.len()).filter(|&column| data.is_key(column)).collect();
        LoadedRows { engine: self.engine, result: data.result.clone(), primary_key }
    }

    /// Asks for a comparison with another result.
    pub fn compare(&mut self, cx: &mut Context<Self>) {
        cx.emit(Action::CompareResult(cx.entity_id()));
    }

    pub fn open_in_tab(&mut self, cx: &mut Context<Self>) {
        cx.emit(Action::OpenResult(cx.entity_id()));
    }

    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.repeatable && !self.busy {
            self.load(PageMove::Reload, window, cx);
        }
    }

    /// Reads the rows from this one on. `afresh` also reads those of other data sources again.
    pub fn page(&self, offset: usize, afresh: bool, cx: &App) -> Command {
        let window = self.pages.window(offset, cx);
        // A statement that writes was kept when it ran, and is not run again for a page.
        Command::Run { statements: vec![self.sql.clone()], window, afresh, keeper: None }
    }

    /// The session loads other rows for this result or submits its edits, or it is done with that.
    pub fn lock(&self, is_locked: bool, cx: &mut Context<Self>) {
        self.data.update(cx, |view, cx| view.lock(is_locked, cx));
    }

    fn load(&mut self, movement: PageMove, window: &mut Window, cx: &mut Context<Self>) {
        self.after_edits(window, cx, move |view, cx| {
            let shown = &view.data.read(cx).data(cx).result;
            let request = match view.pages.follow(movement, shown, cx) {
                Some(offset) => ResultRequest::Page(offset),
                None => ResultRequest::Count,
            };
            cx.emit(request);
        });
    }

    /// Runs the query once more with this, when the user agrees to what it loses and changes.
    fn after_edits(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl Fn(&mut Self, &mut Context<Self>) + Clone + 'static,
    ) {
        let this = cx.weak_entity();
        self.data.update(cx, |data, cx| {
            data.before_loading(window, cx, move |window, cx| {
                let _ = this.update(cx, |view, cx| view.run_again(window, cx, then.clone()));
            });
        });
    }

    /// The rows are counted. This leads to the last page, if the user has asked for that.
    pub fn counted(&mut self, total: ripgrip_db::Result<String>, cx: &mut Context<Self>) {
        match total {
            Ok(total) => {
                if let Some(last) = self.pages.counted(total, cx) {
                    cx.emit(ResultRequest::Page(last));
                }
            }
            Err(error) => self.error = Some(error.message),
        }
        cx.notify();
    }

    /// Whether the user has to agree each time that this query runs.
    fn asks_again(&self, cx: &App) -> bool {
        self.data.read(cx).source(cx).is_some_and(|source| !changing([&*self.sql], source).is_empty())
    }

    /// Does what runs the query once more, after a question if that can change something.
    fn run_again(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) {
        let Some(source) = self.data.read(cx).source(cx).cloned() else { return then(self, cx) };
        let sql = self.sql.clone();
        agree(self, &[sql], &source, window, cx, move |view, _, cx| then(view, cx));
    }

    fn show_sql(&mut self, shows: bool, cx: &mut Context<Self>) {
        self.shows_sql = shows;
        cx.notify();
    }

    /// The button that shows what has run, with the values of its parameters.
    fn sql_button(&self, cx: &mut Context<Self>) -> Option<Popover> {
        if self.sql.is_empty() {
            return None;
        }
        let view = cx.entity();
        let button = icon_button(IconName::FileCode, tr!("Show Query"), true, cx);
        let popover = Popover::new("sql")
            .trigger(button)
            .open(self.shows_sql)
            .on_open_change(cx.listener(|view, open: &bool, _, cx| view.show_sql(*open, cx)))
            .content(move |_, _, cx| view.update(cx, |view, cx| view.query(cx)));
        Some(popover)
    }

    fn query(&self, cx: &mut Context<Self>) -> Div {
        let sql = SharedString::from(self.sql.clone());
        let text = speaks(div().id("query"), sql.clone())
            .test_support()
            .max_h(dp(260.))
            .overflow_y_scroll()
            .font_family(code_font(cx))
            .child(colored(sql, self.engine.dialect(), cx));
        let copy = Button::new("copy").small().label(tr!("Copy")).on_click(cx.listener(|view, _, _, cx| {
            cx.emit(Action::Copy(view.sql.clone()));
            view.show_sql(false, cx);
        }));
        let go = self.statement.is_some().then(|| {
            Button::new("go").small().label(tr!("Go to Query")).on_click(cx.listener(|view, _, _, cx| {
                cx.emit(ResultRequest::GoToStatement);
                view.show_sql(false, cx);
            }))
        });
        v_flex()
            .w(dp(520.))
            .gap(dp(10.))
            .text_size(TEXT)
            .child(text)
            .child(h_flex().gap(dp(8.)).child(copy).children(go))
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let query = self.repeatable.then(|| self.sql.clone());
        let result = CopiedResult::new(self.title.clone(), self.result(cx), query, self.engine);
        cx.emit(ResultRequest::Copy(self.left, result));
    }

    fn exported(&self, cx: &App) -> Exported {
        let data = self.data.read(cx).data(cx);
        data.exported(&self.title, &data.columns_for(false), settings::settings(cx).export)
    }

    fn export(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        match target {
            Target::Clipboard(format) => {
                for action in copy_as(self.result(cx), format, self.engine, self.exported(cx)) {
                    cx.emit(action);
                }
            }
            Target::Options(options) => cx.emit(Action::ChangeExport(options)),
            Target::Table if self.repeatable => self.run_again(window, cx, |view, cx| view.copy(cx)),
            Target::Table => self.copy(cx),
            Target::File(format) => {
                choose_new_file(&format.file_name(&self.title), window, cx, move |view, path, window, cx| {
                    if view.repeatable {
                        let format = format.clone();
                        view.run_again(window, cx, move |_, cx| {
                            cx.emit(ResultRequest::ExportAll { format: format.clone(), path: path.clone() });
                        });
                    } else {
                        let saved = export::save(view.result(cx), &path, format, view.engine, view.exported(cx));
                        cx.emit(exported(saved.map(|outcome| (path, outcome))));
                    }
                })
            }
        }
    }
}

/// Does what a result asks for. What takes a session comes back as a command for that of the owner.
pub fn answer<T: EventEmitter<Action>>(
    view: &Entity<ResultView>,
    request: &ResultRequest,
    source: &DataSource,
    workspace: &Entity<Workspace>,
    window: &mut Window,
    cx: &mut Context<T>,
) -> Option<Command> {
    let result = view.read(cx);
    match request.clone() {
        ResultRequest::Page(offset) => return Some(result.page(offset, false, cx)),
        ResultRequest::Count => return Some(Command::CountRows(result.sql.clone())),
        ResultRequest::Refresh => return Some(result.page(result.offset(cx), true, cx)),
        ResultRequest::ExportAll { format, path } => {
            let (rows, table) = (Rows::OfQuery(result.sql.clone()), result.exported(cx));
            return Some(Command::Export { rows, table, format, path });
        }
        ResultRequest::Submit(edits) => {
            // The edits name the schema of each table.
            let keeper = workspace.read(cx).keeper(source, None, cx);
            return Some(Command::Apply { edits, keeper });
        }
        ResultRequest::Follow { schema, table, filter } => {
            cx.emit(Action::OpenTable { source: source.id, schema, table, filter: Some(filter) });
        }
        ResultRequest::ExportRelated(rows) => cx.emit(Action::ExportRelated { source: source.id, rows }),
        ResultRequest::Copy(from, result) => {
            cx.emit(Action::CopyResult { source: from.unwrap_or(source.id), result });
        }
        ResultRequest::Choose(search) => {
            let data = result.data.clone();
            ChoiceList::open(&data, &search, source, workspace, window, cx);
        }
        // Only a console has a text.
        ResultRequest::GoToStatement => {}
    }
    None
}

impl ResultView {
    /// The bar below all rows.
    fn rows_bar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let result = self.result(cx);
        let view = cx.weak_entity();
        let (enabled, can_count) = (self.repeatable && !self.busy, self.repeatable && self.engine.can_sort());
        let pager = match self.has_pages {
            true => pager(&self.pages, result, enabled, can_count, cx, move |movement, window, cx| {
                let _ = view.update(cx, |view, cx| view.load(movement, window, cx));
            }),
            false => {
                let label = small_text(page_label(result, None), colors.text);
                div().px(dp(4.)).child(label).into_any_element()
            }
        };
        let view = cx.weak_entity();
        let exports =
            export_menus(self.engine, self.data.read(cx).data(cx), self.has_pages, cx, move |target, window, cx| {
                let _ = view.update(cx, |view, cx| view.export(target, window, cx));
            });
        let compare = self.has_pages.then(|| {
            icon_button(IconName::GitCompare, tr!("Compare With…"), true, cx)
                .on_click(cx.listener(|view, _, _, cx| view.compare(cx)))
        });
        let editable = self.data.read(cx).is_editable(cx);
        let edits = editable.then(|| edit_buttons(&self.data, !self.busy, window, cx));
        let filter = rows_filter(&self.filter);
        bottom_bar(cx)
            .child(pager)
            .child(toolbar_separator(cx))
            .children(edits)
            .child(exports)
            .children(self.repeatable.then(|| self.changes_button(cx)))
            .children(compare)
            .children(self.sql_button(cx))
            .child(totals(&self.data, cx))
            .children(notes(&self.data, window, cx))
            .child(filter)
            .child(view_options(&self.data, cx))
            .child(picture_toggles(&self.data, window, cx))
            .child(panel_toggles(&self.data, window, cx))
    }

    fn changes_button(&self, cx: &mut Context<Self>) -> Button {
        let can_run = self.repeatable && !self.busy;
        icon_button(IconName::Diff, tr!("Run Again and Show Changes"), can_run, cx)
            .on_click(cx.listener(|view, _, window, cx| view.show_changes(window, cx)))
    }

    /// The bar below the rows that have changed.
    fn changes_bar(&self, changes: &Entity<ComparisonView>, window: &Window, cx: &mut Context<Self>) -> Div {
        let back = icon_button(IconName::ArrowLeft, tr!("Back to All Rows"), true, cx)
            .on_click(cx.listener(|view, _, window, cx| view.close_changes(window, cx)));
        comparison_bar(changes, [back, self.changes_button(cx)], window, cx)
    }
}

impl Render for ResultView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (rows, bar) = match self.changes.as_ref().map(|(changes, _)| changes.clone()) {
            Some(changes) => {
                let bar = self.changes_bar(&changes, window, cx);
                (changes.into_any_element(), bar)
            }
            None => (self.data.clone().into_any_element(), self.rows_bar(window, cx)),
        };
        let error = self.error.clone().map(|error| error_bar(error, cx));
        let view = cx.weak_entity();
        let known = self.toolbar_height;
        let measure = move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            let height = Some(bounds.size.height);
            if height != known {
                // A view cannot ask for the next frame while this one is drawn.
                window.defer(cx, move |_, cx| {
                    let _ = view.update(cx, |view, cx| {
                        view.toolbar_height = height;
                        cx.notify();
                    });
                });
            }
        };
        let measure = canvas(measure, |_, _, _, _| ()).absolute().size_full();
        v_flex()
            .size_full()
            .children(error)
            .child(div().flex_1().min_h_0().w_full().child(rows))
            .child(div().relative().flex_none().w_full().child(bar).child(measure))
    }
}

pub fn not_refreshed() -> String {
    tr!("Not refreshed, as this may change something each time").into()
}

/// "6 rows", or which ones if there are more.
pub fn rows_label(result: &ResultSet) -> String {
    if result.is_part() { page_label(result, None) } else { counted(result.rows.len(), "row") }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Clipboard(Format),
    File(FileFormat),
    /// Of any data source.
    Table,
    /// Only changes what the next export contains.
    Options(ExportOptions),
}

/// Something that an export can contain or not.
pub struct ExportOption {
    pub label: &'static str,
    place: fn(&mut ExportOptions) -> &mut bool,
    fits: fn(&FileFormat) -> bool,
}

pub fn export_options() -> [ExportOption; 5] {
    let option = |label, place, fits| ExportOption { label, place, fits };
    // An `UPDATE` never has them.
    let can_skip = |format: &FileFormat| !matches!(format, FileFormat::Text(Format::SqlUpdates(_)));
    [
        option(tr!("Column Names"), |options| &mut options.column_names, FileFormat::is_grid),
        option(tr!("Row Numbers"), |options| &mut options.row_numbers, FileFormat::is_grid),
        option(tr!("Transpose"), |options| &mut options.transposed, FileFormat::is_grid),
        option(tr!("Table Definition"), |options| &mut options.definition, FileFormat::is_insert),
        option(tr!("Skip Computed Columns"), |options| &mut options.skips_computed, can_skip),
    ]
}

impl ExportOption {
    pub fn is_on(&self, mut options: ExportOptions) -> bool {
        *(self.place)(&mut options)
    }

    #[must_use]
    pub fn set(&self, mut options: ExportOptions, on: bool) -> ExportOptions {
        *(self.place)(&mut options) = on;
        options
    }

    pub fn fits(&self, format: &FileFormat) -> bool {
        (self.fits)(format)
    }

    /// Whether one of the formats of this engine takes it.
    fn fits_engine(&self, engine: Engine) -> bool {
        FileFormat::all_for(engine, &[], &[]).iter().any(|format| self.fits(format))
    }
}

/// The "Copy as" and "Export" menus.
pub fn export_menus(
    engine: Engine,
    data: &TableData,
    into_tables: bool,
    cx: &App,
    on_choose: impl Fn(Target, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let menu = |icon, title: &'static str, items: Vec<(SharedString, Target)>| {
        let on_choose = on_choose.clone();
        opens_menu(icon_button(icon, title, true, cx), move |menu, window, cx| {
            let menu = items.iter().fold(menu.min_w(px(160.)).label(title), |menu, (label, target)| {
                let (on_choose, target) = (on_choose.clone(), target.clone());
                let item = PopupMenuItem::new(label.clone());
                menu.item(item.on_click(move |_, window, cx| on_choose(target.clone(), window, cx)))
            });
            let on_choose = on_choose.clone();
            let menu = menu.separator().submenu(tr!("Options"), window, cx, move |menu, _, cx| {
                let now = settings::settings(cx).export;
                export_options().into_iter().filter(|option| option.fits_engine(engine)).fold(menu, |menu, option| {
                    let (on_choose, is_on) = (on_choose.clone(), option.is_on(now));
                    let target = Target::Options(option.set(now, !is_on));
                    let item = PopupMenuItem::new(option.label).checked(is_on);
                    menu.item(item.on_click(move |_, window, cx| on_choose(target.clone(), window, cx)))
                })
            });
            menu.menu(tr!("CSV Formats…"), Box::new(OpenCsvFormats))
        })
    };
    let own = &settings::settings(cx).csv_styles;
    let table = data.table_columns(&(0..data.columns().len()).collect::<Vec<_>>());
    let copies = Format::all_for(engine, own, &table).into_iter();
    let copies = copies.map(|format| (format.label().to_owned().into(), Target::Clipboard(format)));
    let files = FileFormat::all_for(engine, own, &table).into_iter();
    let files = files.map(|format| (format.label().to_owned().into(), Target::File(format)));
    let files = files.chain(into_tables.then(|| (tr!("Table of a Data Source…").into(), Target::Table)));
    h_flex().gap(dp(4.)).child(menu(IconName::Copy, tr!("Copy Page As"), copies.collect())).child(menu(
        IconName::FileDown,
        tr!("Export All Rows"),
        files.collect(),
    ))
}

/// Tells how an export has ended.
pub fn exported(result: ripgrip_db::Result<(PathBuf, Outcome)>) -> Action {
    match result {
        Ok((path, Outcome { count, warning })) => {
            let text = tr!("{rows} exported to {file}", rows = counted(count, "row"), file = path.display());
            match warning {
                Some(warning) => Action::error(format!("{text}. {}", language::message(&warning))),
                None => Action::info(text),
            }
        }
        Err(error) => Action::error(error.message),
    }
}

pub fn copy_as(result: &ResultSet, format: Format, engine: Engine, table: Exported) -> Vec<Action> {
    match copied_as(result, HashSet::new(), format, engine, table) {
        Ok((text, status)) => vec![Action::Copy(text), Action::Status(status)],
        Err(status) => vec![Action::Status(status)],
    }
}

/// The rows as a text for the clipboard, and what to tell the user about it. In the cells of `sql`, as row and
/// column, is SQL and no value.
pub fn copied_as(
    result: &ResultSet,
    sql: HashSet<(usize, usize)>,
    format: Format,
    engine: Engine,
    table: Exported,
) -> Result<(String, Status), Status> {
    let name = format.label().to_owned();
    match export::to_string_with_sql(result, sql, format, engine, table) {
        Ok(text) => {
            let done = tr!("{rows} copied as {format}", rows = counted(result.rows.len(), "row"), format = name);
            Ok((text, Status { text: done, is_error: false }))
        }
        Err(error) => Err(Status { text: error.message, is_error: true }),
    }
}
