//! Query results, and the controls they share with table data.

use std::{collections::HashSet, path::PathBuf};

use gpui_kit::{
    App, Bounds, Context, Div, Entity, EventEmitter, Pixels, SharedString, Subscription, Window,
    assets::IconName,
    canvas,
    component::{
        Sizable as _, Size, h_flex,
        input::{InputEvent, InputState},
        menu::PopupMenuItem,
        v_flex,
    },
    div,
    prelude::*,
    px,
};
use ripgrip_db::{
    Catalog, DataSource, Engine, Outcome, ResultSet, Window as RowWindow,
    compare_results::LoadedRows,
    edit::{self, Edits, OutdatedCell},
    export::{self, FileFormat, Format},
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
    concerns::{agree, changing},
    data_view::{DataEvent, DataView, edit_buttons, notes, panel_toggles, picture_toggles, totals, view_options},
    files::choose_new_file,
    grid::GridModel as _,
    language::{self, counted, tr},
    settings::{self, settings},
    table_data::{Arrangement, TableData},
    theme::{dp, palette},
    widgets::{error_bar, icon_button, opens_menu, small_text, text_field, toolbar, toolbar_separator},
    workspace::Workspace,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageMove {
    First,
    Previous,
    Next,
    Reload,
}

impl PageMove {
    /// The offset of the page that this leads to.
    pub fn from(self, page: &ResultSet, cx: &App) -> usize {
        match self {
            PageMove::First => 0,
            PageMove::Previous => page.offset.saturating_sub(settings(cx).page_size),
            // The user may have changed the size since this page was loaded.
            PageMove::Next => page.offset + page.rows.len(),
            PageMove::Reload => page.offset,
        }
    }
}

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
    has_pages: bool,
    /// The data source of the rows, once the console is on another one. Then nothing can be asked
    /// for any more.
    left: Option<Uuid>,
    engine: Engine,
    busy: bool,
    error: Option<String>,
    pub data: Entity<DataView>,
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
    Page(PageMove),
    /// Loads the same page again, without a word about it.
    Refresh,
    /// Runs the query again and writes every row to the file.
    ExportAll {
        format: FileFormat,
        path: PathBuf,
    },
    /// Puts the rows into a table. The data source is that of the rows, if it is not the one of the
    /// owner.
    Copy(Option<Uuid>, CopiedResult),
    /// Runs the statements as one transaction.
    Submit(Edits),
    /// Opens another table with the rows that match the filter.
    Follow {
        schema: String,
        table: String,
        filter: String,
    },
    /// Writes these rows into a file, with those of other tables that belong to them.
    ExportRelated(ChosenRows),
    /// Opens the list of what can stand in the current cell, and looks for this text.
    Choose(String),
}

impl EventEmitter<ResultRequest> for ResultView {}
impl EventEmitter<Action> for ResultView {}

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
        let filter = data.arrangement().filter.clone();
        let view = Self::with_data(title, sql, repeatable, engine, data, window, cx);
        view.filter.update(cx, |field, cx| field.set_value(filter, window, cx));
        view.data.update(cx, |data, cx| data.go_on_with(&look, cx));
        Self { left, schema: old_schema, ..view }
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
            has_pages: true,
            left: None,
            engine,
            busy: false,
            error: None,
            toolbar_height: None,
            owner: Vec::new(),
            data,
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

    /// Shows another page of the same query.
    pub fn replace(&mut self, result: ResultSet, cx: &mut Context<Self>) {
        let old = self.data.read(cx).data(cx);
        let same_columns = old.result.columns == result.columns;
        let keep_place = same_columns && old.result.offset == result.offset;
        let old = old.arrangement().clone();
        let data = TableData::of_query(result, if same_columns { old } else { old.without_columns() });
        self.data.update(cx, |view, cx| view.replace(data, keep_place, cx));
        self.error = None;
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

    pub fn belong_to(&mut self, owner: Vec<Subscription>) {
        self.owner = owner;
    }

    /// Tells how submitting the edits has ended. If the database has them, this returns the command that loads the page
    /// again, as only the database knows defaults and what triggers have changed.
    pub fn submitted(&mut self, result: ripgrip_db::Result<()>, cx: &mut Context<Self>) -> Option<Command> {
        if let Err(error) = result {
            self.set_error(Some(error.message), cx);
            return None;
        }
        cx.emit(Action::info(tr!("Changes to {name} submitted", name = self.title)));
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
    fn page(&self, offset: usize, afresh: bool, cx: &App) -> Command {
        let window = RowWindow { offset, limit: Some(settings(cx).page_size) };
        // A statement that writes was kept when it ran, and is not run again for a page.
        Command::Run { statements: vec![self.sql.clone()], window, afresh, keeper: None }
    }

    /// The session loads other rows for this result or submits its edits, or it is done with that.
    pub fn lock(&self, is_locked: bool, cx: &mut Context<Self>) {
        self.data.update(cx, |view, cx| view.lock(is_locked, cx));
    }

    fn load(&mut self, movement: PageMove, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        self.data.update(cx, |data, cx| {
            data.before_loading(window, cx, move |window, cx| {
                let _ = this.update(cx, |view, cx| {
                    view.run_again(window, cx, move |_, cx| cx.emit(ResultRequest::Page(movement)));
                });
            });
        });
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

    fn copy(&mut self, cx: &mut Context<Self>) {
        let query = self.repeatable.then(|| self.sql.clone());
        let result = CopiedResult::new(self.title.clone(), self.result(cx), query, self.engine);
        cx.emit(ResultRequest::Copy(self.left, result));
    }

    fn export(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        match target {
            Target::Clipboard(format) => {
                for action in copy_as(self.result(cx), format, self.engine, &self.title) {
                    cx.emit(action);
                }
            }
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
                        let saved = export::save(view.result(cx), &path, format, view.engine, &view.title);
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
        ResultRequest::Page(movement) => return Some(result.page(movement.from(result.result(cx), cx), false, cx)),
        ResultRequest::Refresh => return Some(result.page(result.offset(cx), true, cx)),
        ResultRequest::ExportAll { format, path } => {
            let (rows, table) = (Rows::OfQuery(result.sql.clone()), result.title.clone());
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
    }
    None
}

impl Render for ResultView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let result = self.result(cx);
        let view = cx.weak_entity();
        let label = small_text(page_label(result, None), colors.text);
        let pager = match self.has_pages {
            true => pager(label, result, self.repeatable && !self.busy, cx, move |movement, window, cx| {
                let _ = view.update(cx, |view, cx| view.load(movement, window, cx));
            }),
            false => div().px(dp(4.)).child(label),
        };
        let view = cx.weak_entity();
        let exports = export_menus(self.engine, self.has_pages, cx, move |target, window, cx| {
            let _ = view.update(cx, |view, cx| view.export(target, window, cx));
        });
        let compare = self.has_pages.then(|| {
            icon_button(IconName::GitCompare, tr!("Compare With…"), true, cx)
                .on_click(cx.listener(|view, _, _, cx| view.compare(cx)))
        });
        let editable = self.data.read(cx).is_editable(cx);
        let edits = editable.then(|| edit_buttons(&self.data, !self.busy, window, cx));
        let filter = text_field(&self.filter).aria_label(tr!("Filter loaded rows")).with_size(Size::Small).w(dp(180.));
        let bar = toolbar(cx)
            .child(pager)
            .child(toolbar_separator(cx))
            .children(edits)
            .child(exports)
            .children(compare)
            .child(totals(&self.data, cx))
            .child(notes(&self.data, window, cx))
            .child(filter)
            .child(view_options(&self.data, cx))
            .child(picture_toggles(&self.data, window, cx))
            .child(panel_toggles(&self.data, window, cx));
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
            .child(div().relative().flex_none().w_full().child(bar).child(measure))
            .children(error)
            .child(div().flex_1().min_h_0().w_full().child(self.data.clone()))
    }
}

/// Page buttons around a label.
pub fn pager(
    label: impl IntoElement,
    result: &ResultSet,
    enabled: bool,
    cx: &App,
    on_move: impl Fn(PageMove, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let button = |icon, name, enabled, movement| {
        let on_move = on_move.clone();
        icon_button(icon, name, enabled, cx).on_click(move |_, window, cx| on_move(movement, window, cx))
    };
    let back = enabled && result.offset > 0;
    h_flex()
        .gap(dp(4.))
        .child(button(IconName::ChevronFirst, tr!("First Page"), back, PageMove::First))
        .child(button(IconName::ChevronLeft, tr!("Previous Page"), back, PageMove::Previous))
        .child(label)
        .child(button(IconName::ChevronRight, tr!("Next Page"), enabled && result.has_more, PageMove::Next))
        .child(button(IconName::RefreshCw, tr!("Reload Page"), enabled, PageMove::Reload))
}

/// "1-500 of 501+", or the exact number of rows once it is known.
pub fn page_label(result: &ResultSet, total: Option<&str>) -> String {
    let (offset, rows) = (result.offset, result.rows.len());
    if rows == 0 {
        return tr!("0 rows").into();
    }
    let of = match total {
        Some(total) => total.to_owned(),
        None if result.has_more => format!("{}+", offset + rows),
        None => (offset + rows).to_string(),
    };
    tr!("{first}-{last} of {all}", first = offset + 1, last = offset + rows, all = of)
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
}

/// The "Copy as" and "Export" menus.
pub fn export_menus(
    engine: Engine,
    into_tables: bool,
    cx: &App,
    on_choose: impl Fn(Target, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let menu = |icon, title: &'static str, items: Vec<(SharedString, Target)>| {
        let on_choose = on_choose.clone();
        opens_menu(icon_button(icon, title, true, cx), move |menu, _, _| {
            let menu = items.iter().fold(menu.min_w(px(160.)).label(title), |menu, (label, target)| {
                let (on_choose, target) = (on_choose.clone(), target.clone());
                let item = PopupMenuItem::new(label.clone());
                menu.item(item.on_click(move |_, window, cx| on_choose(target.clone(), window, cx)))
            });
            menu.separator().menu(tr!("CSV Formats…"), Box::new(OpenCsvFormats))
        })
    };
    let own = &settings::settings(cx).csv_styles;
    let copies = Format::all_for(engine, own).into_iter();
    let copies = copies.map(|format| (format.label().to_owned().into(), Target::Clipboard(format)));
    let files = FileFormat::all_for(engine, own).into_iter();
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

pub fn copy_as(result: &ResultSet, format: Format, engine: Engine, table: &str) -> Vec<Action> {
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
    table: &str,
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
