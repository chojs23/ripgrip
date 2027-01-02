//! Rows in a grid, and edits that are submitted together. Table tabs and query
//! results both show their rows in one of these.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, Pixels, SharedString, Subscription, Task, Window,
    actions,
    assets::IconName,
    component::{
        Selectable as _, WindowExt as _,
        button::Button,
        h_flex,
        input::{InputEvent, TextareaState},
        menu::PopupMenuItem,
        resizable::{h_resizable, resizable_panel, v_resizable},
        tooltip::Tooltip,
        v_flex,
    },
    div,
    prelude::*,
    px, relative,
};
use ripgrip_db::{
    Column, DataSource, Engine, ResultSet, RowColor, RowColors, SourceColor, TableNotes, Value, ValueKind, cell_file,
    condition,
    document::{Node, Spacing, is_json, is_json_document},
    edit::{Edits, OutdatedCell},
    export::Format,
    related::ChosenRows,
    summary::Summary,
    totals::{Numbers, Totals},
};
use uuid::Uuid;

use crate::{
    action::{Status, size_text},
    attribute_dialog::ask_for_attribute,
    cell_picture::{self, Shown},
    chart::{ChartView, ShownChart},
    clips,
    columns_dialog::manage_columns,
    diff_dialog::compare_two,
    edit_rows::Edit,
    files::{choose_file, choose_new_file, file_name},
    filter_dialog::{Choice, FilterDialog},
    grid::{Block, Grid, GridEvent, GridModel as _, Heat, ManageColumns, Transpose},
    keys::bind,
    language::{self, counted, tr},
    map::{MapView, ShownMap},
    outdated_dialog::{Clash, ask_whose},
    peek::Peek,
    record_panel::RecordPanel,
    results::copied_as,
    settings::settings,
    summary_dialog::{Summarized, SummaryDialog},
    table_data::{Arrangement, Condition, RememberedRow, TableData, next_sort},
    theme::{SMALL_TEXT, TEXT, code_font, code_text, dp, palette},
    widgets::{
        Question, ask, ask_showing, dialog_footer, icon_button, opens_menu, plain, small_text, spoken, text_area,
        text_button, tinted_icon_button, toggle_button, toolbar_separator,
    },
    workspace::Workspace,
};

/// The context of the value panel.
const VALUE: &str = "ValuePanel";

actions!(data_view, [LeaveValue]);

pub fn bind_keys(cx: &mut App) {
    bind("escape", LeaveValue, Some("ValuePanel > Input"), cx);
}

/// A larger one makes a statement that hardly any server takes.
const MAX_FILE: u64 = 32 * 1024 * 1024;

/// In seconds.
const REFRESH_TIMES: [u64; 5] = [5, 10, 30, 60, 300];

pub struct DataView {
    pub grid: Entity<Grid<TableData>>,
    value: Entity<ValuePanel>,
    record: Entity<RecordPanel>,
    chart: Entity<ChartView>,
    map: Entity<MapView>,
    /// Takes the place of the grid and its panels.
    picture: Option<Picture>,
    /// Whether the rows are somewhere in the world.
    has_places: bool,
    show_value: bool,
    show_record: bool,
    side_width: Pixels,
    /// Whether the owner can load the same rows again without asking.
    can_refresh: bool,
    /// Load them again and again, with this time in between.
    refresh: Option<Duration>,
    next_refresh: Option<Task<()>>,
    /// Looks for the text of the filter once the user has typed it.
    next_search: Option<Task<()>>,
    engine: Engine,
    /// Where the rows come from, if it can be asked for others or told about changes.
    source: Option<(Entity<Workspace>, Uuid)>,
    /// Who keeps the colors of the rows. All views of the same rows follow it.
    colors: Option<(Entity<Workspace>, Uuid, Subscription)>,
    /// The table of the rows, or what stands for one in other formats.
    pub table: String,
    /// About the selected cells, if there are several.
    totals: Option<SharedString>,
    _subscriptions: [Subscription; 4],
}

/// Other ways to show the rows.
#[derive(Clone, Copy, PartialEq)]
enum Picture {
    Chart,
    Map,
}

/// How the user looks at some rows.
pub struct Look {
    columns: Vec<Column>,
    is_turned: bool,
    heat: Option<Heat>,
    chart: Option<ShownChart>,
    map: Option<ShownMap>,
    refresh: Option<Duration>,
}

/// What the owner of the view has to do.
pub enum DataEvent {
    /// Sort by the column. The others that the rows are sorted by only stay if it `adds` to them.
    Sort { column: usize, adds: bool },
    /// Write these edits in one transaction. A file has no statements, and is written as a whole.
    Submit(Edits),
    /// The changes cannot be submitted, for this reason.
    Refused(String),
    /// The changes are gone, and with them the reason for an error.
    Reverted,
    /// Show the rows of another table that match the filter.
    Follow { schema: String, table: String, filter: String },
    /// Write these rows into a file, with those of other tables that belong to them.
    ExportRelated(ChosenRows),
    /// Look for the rows that also match this condition.
    Filter(String),
    /// Tell what the values of the column are like in all rows, and not only in the loaded ones.
    Summarize { column: usize },
    /// Open a [`ChoiceList`](crate::choice_list::ChoiceList) that looks for this text.
    Choose(String),
    /// Load the same rows again, unless something is in the way.
    Refresh,
    /// Remember the new layout of the columns.
    Arranged,
    /// Show this message.
    Tell(Status),
}

impl EventEmitter<DataEvent> for DataView {}

impl Focusable for DataView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.grid.focus_handle(cx)
    }
}

impl DataView {
    pub fn new(
        data: TableData,
        engine: Engine,
        table: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let grid = cx.new(|cx| Grid::new(data, engine, window, cx));
        let value = cx.new(|cx| ValuePanel::new(window, cx));
        let record = cx.new(|_| RecordPanel::new(grid.clone()));
        let chart = cx.new(|_| ChartView::new(grid.clone()));
        let map = cx.new(|_| MapView::new(grid.clone()));
        let has_places = map.update(cx, |map, cx| map.look_for_places(cx));
        let subscriptions = [
            cx.subscribe_in(&grid, window, |view, _, event: &GridEvent, window, cx| view.on_grid(event, window, cx)),
            cx.observe_in(&grid, window, |view, grid, window, cx| {
                view.totals = describe_selection(grid.read(cx), cx);
                view.follow(window, cx);
                cx.notify();
            }),
            cx.subscribe(&value, |view, value, ValueEdited { text, is_first }, cx| {
                let Some((row, column)) = value.read(cx).cell else { return };
                view.edit_rows(cx, |data| {
                    // All letters that the user types into one cell are one step.
                    if *is_first {
                        data.end_step();
                    }
                    match data.is_sql(row, column) {
                        true => data.enter_sql(row, column, text),
                        false => data.enter(row, column, text),
                    }
                });
            }),
            cx.subscribe(&chart, |_, _, status: &Status, cx| cx.emit(DataEvent::Tell(status.clone()))),
        ];
        Self {
            grid,
            value,
            record,
            chart,
            map,
            picture: None,
            has_places,
            show_value: false,
            show_record: false,
            side_width: px(300.),
            can_refresh: false,
            refresh: None,
            next_refresh: None,
            next_search: None,
            engine,
            source: None,
            colors: None,
            table: table.into(),
            totals: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn refreshable(self, can_refresh: bool) -> Self {
        Self { can_refresh, ..self }
    }

    /// Changes go to this data source, which can ask before them.
    pub fn set_source(&mut self, workspace: &Entity<Workspace>, id: Uuid) {
        self.source = Some((workspace.clone(), id));
    }

    pub fn source<'a>(&self, cx: &'a App) -> Option<&'a DataSource> {
        self.source.as_ref().and_then(|(workspace, id)| workspace.read(cx).source(*id))
    }

    /// The data source of the rows has other settings now.
    pub fn follow_source(&mut self, old: &DataSource, new: &DataSource, cx: &mut Context<Self>) {
        if !old.reads_like(new) {
            self.change(cx, |data| data.is_outdated = true);
        }
    }

    /// Shows the colors that the user has given to the rows of this data source, and lets them change these. Not for
    /// rows whose colors already tell something else.
    pub fn keep_colors(&mut self, workspace: &Entity<Workspace>, id: Uuid, cx: &mut Context<Self>) {
        let changed = cx.observe(workspace, |view, _, cx| view.follow_colors(cx));
        self.colors = Some((workspace.clone(), id, changed));
        self.follow_colors(cx);
    }

    fn follow_colors(&self, cx: &mut Context<Self>) {
        let colors = self.colors_of(self.data(cx), cx);
        if self.data(cx).colors != colors {
            self.change(cx, |data| data.colors = colors);
        }
    }

    fn colors_of(&self, data: &TableData, cx: &App) -> Option<Vec<(usize, RowColor)>> {
        let (workspace, id, _) = self.colors.as_ref()?;
        let state = workspace.read(cx).state(*id);
        Some(state.map(|state| RowColors::of_result(data.columns(), &state.row_colors)).unwrap_or_default())
    }

    fn color_rows(&self, color: Option<SourceColor>, cx: &mut Context<Self>) {
        let (Some((workspace, id, _)), Some((row, column))) = (&self.colors, self.grid.read(cx).current(cx)) else {
            return;
        };
        let (data, workspace, id) = (self.data(cx), workspace.clone(), *id);
        let Some(origin) = data.columns()[column].origin.clone() else { return };
        let value = data.value(row, column).clone();
        let saved = workspace.update(cx, |workspace, cx| {
            let change = |tables: &mut TableNotes<RowColors>| {
                let table = tables.entry(origin.schema).or_default().entry(origin.table).or_default();
                table.set(origin.column, value, color);
            };
            workspace.change_row_colors(id, change, cx)
        });
        if let Err(error) = saved {
            let error = language::message(&error.message);
            let text = tr!("The color could not be saved: {error}", error);
            cx.emit(DataEvent::Tell(Status { text, is_error: true }));
        }
    }

    pub fn data<'a>(&self, cx: &'a App) -> &'a TableData {
        self.grid.read(cx).model(cx)
    }

    /// Changes the rows, and redraws everything that depends on them.
    pub fn change<R>(&self, cx: &mut Context<Self>, change: impl FnOnce(&mut TableData) -> R) -> R {
        self.grid.update(cx, |grid, cx| grid.change(cx, change))
    }

    /// The same for something that the user does. Nothing happens while other rows are on their way.
    fn edit_rows<R>(&self, cx: &mut Context<Self>, change: impl FnOnce(&mut TableData) -> R) -> Option<R> {
        (!self.data(cx).is_locked).then(|| self.change(cx, change))
    }

    /// The owner loads other rows or submits the edits, or it is done with that.
    pub fn lock(&self, is_locked: bool, cx: &mut Context<Self>) {
        if self.data(cx).is_locked != is_locked {
            self.change(cx, |data| data.is_locked = is_locked);
        }
    }

    /// An edit that one undo takes back.
    fn step<R>(&self, cx: &mut Context<Self>, change: impl FnOnce(&mut TableData) -> R) -> Option<R> {
        self.edit_rows(cx, |data| {
            data.end_step();
            let result = change(data);
            data.end_step();
            result
        })
    }

    /// Shows other rows. `keep_place` is for a reload.
    pub fn replace(&self, mut data: TableData, keep_place: bool, cx: &mut Context<Self>) {
        data.colors = self.colors_of(&data, cx);
        self.grid.update(cx, |grid, cx| grid.replace(data, keep_place, cx));
    }

    /// Sorts or filters the loaded rows.
    pub fn arrange(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Arrangement) + 'static) {
        // Text in an open cell editor belongs to its row, which is about to move. The
        // grid reports it as an event, which arrives before the deferred part runs.
        self.grid.update(cx, |grid, cx| grid.commit(cx));
        let grid = self.grid.clone();
        cx.defer(move |cx| {
            grid.update(cx, |grid, cx| {
                grid.clear_selection(cx);
                grid.change(cx, |data| {
                    let mut arrangement = data.arrangement().clone();
                    change(&mut arrangement);
                    data.arrange(arrangement);
                });
                grid.scroll_to_top(cx);
            });
        });
    }

    /// Sorts the loaded rows, for owners that do not ask the database for that.
    pub fn sort(&mut self, column: usize, adds: bool, cx: &mut Context<Self>) {
        self.arrange(cx, move |arrangement| next_sort(&mut arrangement.sort, column, adds));
    }

    /// Shows nothing but the text of a single value, without a grid.
    pub fn show_alone(&mut self, is_alone: bool, cx: &mut Context<Self>) {
        self.value.update(cx, |value, _| value.is_alone = is_alone);
        cx.notify();
    }

    /// Whether there are changes, and whether there are rows to change.
    fn what_can_change(&self, idle: bool, cx: &App) -> (bool, bool) {
        let grid = self.grid.read(cx);
        let changed = self.data(cx).has_changes() || grid.has_uncommitted_text(cx);
        (idle && changed, idle && self.picture.is_none() && grid.current(cx).is_some())
    }

    /// How many rows it takes to show everything. Panels and pictures need the room of many.
    pub fn rows_to_show(&self, cx: &App) -> usize {
        let is_tall = self.picture.is_some() || self.show_value || self.show_record || self.grid.read(cx).is_turned(cx);
        let data = self.data(cx);
        match data.is_comparison {
            _ if is_tall => usize::MAX,
            // New rows are not in the first result.
            true => data.row_count(),
            false => data.result.rows.len(),
        }
    }

    pub fn is_editable(&self, cx: &App) -> bool {
        self.data(cx).target.is_some()
    }

    /// Whether the user is working in the grid or the value panel.
    pub fn contains_focus(&self, window: &Window, cx: &App) -> bool {
        let text = self.value.read(cx).text.focus_handle(cx);
        self.grid.focus_handle(cx).contains_focused(window, cx) || text.contains_focused(window, cx)
    }

    // ------------------------------------------------------------------------
    // Editing
    // ------------------------------------------------------------------------

    /// How many changes would be lost, with the text that is being typed.
    pub fn unsaved(&self, cx: &App) -> usize {
        self.data(cx).change_count() + usize::from(self.grid.read(cx).has_uncommitted_text(cx))
    }

    /// Puts text from an open cell editor into the rows, and then goes on.
    fn after_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.grid.update(cx, |grid, cx| grid.commit(cx));
        // The grid reports the edit as an event, which arrives before this.
        cx.defer_in(window, then);
    }

    /// Does something that replaces the rows, after asking if that would throw away
    /// edits.
    pub fn before_loading(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        load: impl Fn(&mut Window, &mut App) + 'static,
    ) {
        self.after_edit(window, cx, |view, window, cx| {
            let count = view.unsaved(cx);
            if count == 0 {
                // The owner may be drawing on this view, so it has to be free again.
                return window.defer(cx, load);
            }
            let question = Question {
                title: tr!("Discard Changes?"),
                message: tr!("{changes} not submitted.", changes = counted(count, "change")),
                button: tr!("Discard"),
            };
            ask(question, window, cx, load);
        });
    }

    fn on_grid(&mut self, event: &GridEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            GridEvent::Edit(parts) => self.edit(parts, cx),
            GridEvent::EditSql(cells, sql) => {
                self.step(cx, |data| {
                    cells.iter().for_each(|&(row, column)| data.enter_sql(row, column, sql));
                });
            }
            GridEvent::EditLines => {
                self.show_value = true;
                self.follow(window, cx);
                let text = self.value.read(cx).text.clone();
                text.update(cx, |text, cx| {
                    let end = text.value().len();
                    text.set_selected_range(end..end, cx);
                    text.focus(window, cx);
                });
            }
            GridEvent::Choose(search) => cx.emit(DataEvent::Choose(search.clone())),
            GridEvent::Paste { row, columns, block } => self.paste(*row, columns, block.clone(), cx),
            GridEvent::CopyRows(format) => self.copy_rows(format.clone(), cx),
            GridEvent::CopyList => self.copy_list(cx),
            GridEvent::Undo => self.show_step(self.edit_rows(cx, TableData::undo).flatten(), cx),
            GridEvent::Redo => self.show_step(self.edit_rows(cx, TableData::redo).flatten(), cx),
            GridEvent::SetNull => self.change_cells(cx, TableData::set_null),
            GridEvent::SetDefault => self.change_cells(cx, TableData::set_default),
            GridEvent::SetUuid => self.change_cells(cx, TableData::set_uuid),
            GridEvent::LoadFile => self.load_file(window, cx),
            GridEvent::SaveFile => self.save_file(window, cx),
            GridEvent::Compare => self.compare_cells(window, cx),
            GridEvent::CloneRow => {
                let Some((row, _)) = self.grid.read(cx).current(cx) else { return };
                let cloned = self.step(cx, |data| (data.clone_row(row), data.first_value_column()));
                if let Some((row, column)) = cloned {
                    self.grid.update(cx, |grid, cx| grid.select(row, column, window, cx));
                }
            }
            GridEvent::DeleteRows => self.delete_rows(cx),
            GridEvent::RevertRows => self.revert_rows(cx),
            GridEvent::Follow(index) => {
                let Some((row, column)) = self.grid.read(cx).current(cx) else { return };
                let followed = self.data(cx).followed(row, column).into_iter().nth(*index);
                if let Some((link, filter)) = followed {
                    let (schema, table) = (link.schema.clone(), link.table.clone());
                    cx.emit(DataEvent::Follow { schema, table, filter });
                }
            }
            GridEvent::Peek => {
                // The rows in that window have no source here. It goes on from them by itself.
                let Some((workspace, id)) = &self.source else { return };
                Peek::open(cx.weak_entity(), &self.grid, workspace, *id, window, cx);
            }
            GridEvent::ExportRelated => {
                let rows = self.grid.read(cx).selected_rows(cx);
                if let Some(rows) = rows.and_then(|rows| self.data(cx).chosen(rows)) {
                    cx.emit(DataEvent::ExportRelated(rows));
                }
            }
            &GridEvent::Sort { column, adds } => cx.emit(DataEvent::Sort { column, adds }),
            GridEvent::Filter { column } => self.ask_for_filter(*column, window, cx),
            GridEvent::ClearFilter { column } => self.filter_column(*column, None, cx),
            GridEvent::FilterBy(index) => {
                let Some((row, column)) = self.grid.read(cx).current(cx) else { return };
                let shows = |view: &Self, is_shown: &dyn Fn(&Value) -> bool, cx: &App| {
                    let values = view.data(cx).values_of(column).into_iter().map(|(value, _)| value);
                    Some(values.filter(is_shown).collect())
                };
                match self.data(cx).conditions_of(row, column).into_iter().nth(*index) {
                    Some(Condition::Sql(sql)) => cx.emit(DataEvent::Filter(sql)),
                    Some(Condition::Is(column, value)) => {
                        self.filter_column(column, Some(HashSet::from([value])), cx);
                    }
                    Some(Condition::IsNot(column, value)) => {
                        let shown = shows(self, &|other| *other != value, cx);
                        self.filter_column(column, shown, cx);
                    }
                    None => {}
                }
            }
            GridEvent::ColorRows(color) => self.color_rows(*color, cx),
            GridEvent::Summarize { column } => self.summarize(*column, window, cx),
            GridEvent::ManageColumns(column) => {
                let (grid, column) = (self.grid.clone(), *column);
                // The dialog reads the grid, which is still busy with this event.
                window.defer(cx, move |window, cx| manage_columns(&grid, column, window, cx));
            }
            GridEvent::Arranged => cx.emit(DataEvent::Arranged),
            // The Redis tab and the status tab hear these by themselves. Nobody else has such rows.
            GridEvent::Keys(_) | GridEvent::Stop(_) => {}
        }
    }

    fn ask_for_filter(&mut self, column: usize, window: &mut Window, cx: &mut Context<Self>) {
        let grid = self.grid.read(cx);
        let data = grid.model(cx);
        let choice = |(value, count)| Choice { text: grid.describe(&value, column, cx), value, count };
        let choices = data.values_of(column).into_iter().map(choice).collect();
        let shown = data.arrangement().columns.get(&column).cloned();
        let (info, view) = (data.result.columns[column].clone(), cx.weak_entity());
        let name = info.name.clone();
        let on_chosen = move |shown, _: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |view, cx| {
                // The rows can be others by now.
                if view.data(cx).columns().get(column) == Some(&info) {
                    view.filter_column(column, shown, cx);
                }
            });
        };
        FilterDialog::open(&name, choices, shown.as_ref(), on_chosen, window, cx);
    }

    fn summarize(&mut self, column: usize, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.data(cx);
        if data.filtered_by.is_some_and(Engine::can_sort) {
            return cx.emit(DataEvent::Summarize { column });
        }
        let info = data.columns()[column].clone();
        let summary = Summary::of(&info, data.shown_rows().map(|row| &row[column]));
        let is_page = data.result.has_more || data.result.offset > 0;
        let (is_name, view, same) = (data.has_names(column), cx.weak_entity(), info.clone());
        let choose = move |value: &Value, _: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |view, cx| {
                // The rows can be others by now.
                if view.data(cx).columns().get(column) == Some(&same) {
                    view.filter_column(column, Some(HashSet::from([value.clone()])), cx);
                }
            });
        };
        let of = Summarized { column: info, is_name, choose: Some(Rc::new(choose)) };
        SummaryDialog::of_rows(of, summary, is_page, window, cx);
    }

    /// Shows only the rows with this text. To look at many cells for each letter would hold up the typing.
    pub fn find(&mut self, text: String, cx: &mut Context<Self>) {
        const MANY_CELLS: usize = 100_000;
        const PAUSE: Duration = Duration::from_millis(150);

        let result = &self.data(cx).result;
        if result.rows.len() * result.columns.len() <= MANY_CELLS {
            self.next_search = None;
            return self.arrange(cx, move |arrangement| arrangement.filter = text);
        }
        self.next_search = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(PAUSE).await;
            let _ = view.update(cx, |view, cx| view.arrange(cx, move |arrangement| arrangement.filter = text));
        }));
    }

    /// Shows only the rows with one of these values in the column, or all.
    fn filter_column(&mut self, column: usize, shown: Option<HashSet<Value>>, cx: &mut Context<Self>) {
        self.arrange(cx, move |arrangement| {
            match shown {
                Some(shown) => arrangement.columns.insert(column, shown),
                None => arrangement.columns.remove(&column),
            };
        });
    }

    fn load_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let grid = self.grid.read(cx);
        let Some((row, column)) = grid.current(cx).filter(|_| grid.can_edit(cx)) else { return };
        let row = self.data(cx).remember(row);
        choose_file(window, cx, move |view, path, window, cx| view.load_from(row, column, path, window, cx));
    }

    pub fn load_from(
        &mut self,
        row: RememberedRow,
        column: usize,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = file_name(&path);
        let read = cx.background_spawn(async move {
            let is_large = std::fs::metadata(&path)?.len() > MAX_FILE;
            if is_large { Ok(None) } else { std::fs::read(&path).map(Some) }
        });
        cx.spawn_in(window, async move |view, cx| {
            let read = read.await;
            let _ = view.update(cx, |view, cx| {
                let row = view.data(cx).find(&row);
                let problem = match read {
                    Ok(Some(bytes)) => match row.and_then(|row| view.step(cx, |data| data.load(row, column, bytes))) {
                        Some(Ok(())) => return,
                        Some(Err(error)) => language::message(&error.message).into_owned(),
                        None => tr!("The row is no longer here").into(),
                    },
                    Ok(None) => tr!("It is larger than {size}", size = size_text(MAX_FILE)),
                    Err(error) => error.to_string(),
                };
                cx.emit(DataEvent::Tell(Status { text: format!("{name}: {problem}"), is_error: true }));
            });
        })
        .detach();
    }

    fn save_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((row, column)) = self.grid.read(cx).current(cx) else { return };
        let data = self.data(cx);
        let value = data.value(row, column).clone();
        let name = format!("{}.{}", data.columns()[column].name, cell_file::extension(&value));
        choose_new_file(&name, window, cx, move |view, path, _, cx| view.save_to(&value, &path, cx));
    }

    pub fn save_to(&mut self, value: &Value, path: &Path, cx: &mut Context<Self>) {
        let name = file_name(path);
        cx.emit(DataEvent::Tell(match std::fs::write(path, cell_file::to_bytes(value)) {
            Ok(()) => Status { text: tr!("{name} saved", name), is_error: false },
            Err(error) => Status { text: format!("{name}: {error}"), is_error: true },
        }));
    }

    fn compare_cells(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let grid = self.grid.read(cx);
        let Some(ends) = grid.ends(cx) else { return };
        let data = grid.model(cx);
        let values = ends.map(|(row, column)| data.value(row, column));
        let has_lines = |value: &Value| value.display().is_some_and(|text| is_json_document(&text));
        // Whoever compares JSON wants to know which part of it differs, and that needs lines.
        let is_json = values.iter().all(|value| has_lines(value));
        let texts = values.map(|value| {
            let text = value.display().unwrap_or_default();
            if is_json { Spacing::Lines.apply(&text) } else { text }
        });
        let names = ends.map(|(row, column)| {
            let null = data.value(row, column) == &Value::Null;
            let null = if null { format!(" {}", settings(cx).display.nulls.text()) } else { String::new() };
            let row = tr!("row {number}", number = data.row_label(row));
            format!("{}, {row}{null}", data.columns()[column].name).into()
        });
        compare_two(tr!("Compare Cells").into(), names, texts, window, cx);
    }

    fn change_cells(&self, cx: &mut Context<Self>, change: fn(&mut TableData, usize, usize)) {
        let cells = self.grid.read(cx).editable_cells(cx);
        self.step(cx, |data| cells.into_iter().for_each(|(row, column)| change(data, row, column)));
    }

    fn edit(&mut self, parts: &[(Vec<(usize, usize)>, String)], cx: &mut Context<Self>) {
        self.step(cx, |data| {
            for (cells, text) in parts {
                cells.iter().for_each(|&(row, column)| data.enter(row, column, text));
            }
        });
    }

    fn paste(&mut self, row: usize, columns: &[usize], block: Block, cx: &mut Context<Self>) {
        let Some(&column) = columns.first() else { return };
        let (rows, width) = (block.len(), block.iter().map(Vec::len).max().unwrap_or(0));
        let Some((done, left)) = self.step(cx, |data| data.paste(row, columns, block)) else { return };
        self.grid.update(cx, |grid, cx| grid.select_block((row, column), rows, width, cx));
        let cells = counted(done, "cell");
        let text = match left {
            0 => tr!("{cells} pasted", cells),
            left => tr!("{cells} pasted, {left} left out", cells, left),
        };
        cx.emit(DataEvent::Tell(Status { text, is_error: false }));
    }

    /// Copies the selected rows with all columns that the user sees, and with the changes that are not
    /// submitted yet.
    fn copy_rows(&mut self, format: Format, cx: &mut Context<Self>) {
        let grid = self.grid.read(cx);
        let (data, shown) = (grid.model(cx), grid.shown_columns(cx));
        let Some(rows) = grid.selected_rows(cx) else { return };
        let is_left_out = |column: &usize| format.is_insert() && data.is_virtual(*column);
        let shown: Vec<_> = shown.iter().copied().filter(|column| !is_left_out(column)).collect();
        let columns = shown.iter().map(|&column| data.columns()[column].clone()).collect();
        let table = data.exported(&self.table, &shown, settings(cx).export);
        let mut sql = HashSet::new();
        let rows = rows.enumerate().map(|(line, row)| {
            let cells = shown.iter().enumerate().map(|(place, &column)| {
                if data.is_sql(row, column) {
                    sql.insert((line, place));
                }
                data.value(row, column).clone()
            });
            cells.collect()
        });
        let chosen = ResultSet { columns, rows: rows.collect(), ..ResultSet::default() };
        let status = match copied_as(&chosen, sql, format, self.engine, table) {
            Ok((text, status)) => {
                clips::copy(text, cx);
                status
            }
            Err(status) => status,
        };
        cx.emit(DataEvent::Tell(status));
    }

    /// Copies the values of the selected cells as a list for `IN`. SQL that has not run yet has no value.
    fn copy_list(&mut self, cx: &mut Context<Self>) {
        let grid = self.grid.read(cx);
        let (Some(rows), Some(selected)) = (grid.selected_rows(cx), grid.selected_columns(cx)) else { return };
        let data = grid.model(cx);
        let columns: Vec<&Column> = selected.iter().map(|&column| &data.columns()[column]).collect();
        let rows = rows.filter(|&row| !selected.iter().any(|&column| data.is_sql(row, column)));
        let rows = rows.map(|row| selected.iter().map(|&column| data.value(row, column)).collect());
        let (text, count) = condition::list(self.engine, &columns, rows);
        let status = if count == 0 {
            Status { text: tr!("Nothing to copy").into(), is_error: true }
        } else {
            let values = if columns.len() == 1 { counted(count, "value") } else { counted(count, "row") };
            clips::copy(text, cx);
            Status { text: tr!("{values} copied for IN", values), is_error: false }
        };
        cx.emit(DataEvent::Tell(status));
    }

    fn add_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((row, column)) = self.step(cx, |data| (data.add_row(), data.first_value_column())) {
            self.grid.update(cx, |grid, cx| grid.select(row, column, window, cx));
        }
    }

    fn add_attribute(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // An open editor belongs to a cell, and that has to stay where it is.
        self.grid.update(cx, |grid, cx| grid.commit(cx));
        let grid = self.grid.downgrade();
        let Some(engine) = self.data(cx).has_attributes() else { return };
        ask_for_attribute(engine, window, cx, move |name, type_name, window, cx| {
            let _ = grid.update(cx, |grid, cx| {
                if grid.model(cx).is_locked {
                    return;
                }
                let column = grid.change_columns(cx, |data| data.add_attribute(name, type_name));
                let row = grid.current(cx).map_or(0, |(row, _)| row);
                if grid.model(cx).row_count() > 0 {
                    grid.select(row, column, window, cx);
                }
            });
        });
    }

    fn delete_rows(&mut self, cx: &mut Context<Self>) {
        if let Some(rows) = self.grid.read(cx).selected_rows(cx) {
            self.step(cx, |data| data.delete(rows));
        }
    }

    fn revert_rows(&mut self, cx: &mut Context<Self>) {
        if let Some(rows) = self.grid.read(cx).selected_rows(cx) {
            self.step(cx, |data| data.revert_rows(rows));
        }
    }

    fn revert(&mut self, cx: &mut Context<Self>) {
        self.step(cx, TableData::revert);
        cx.emit(DataEvent::Reverted);
        self.grid.update(cx, |grid, cx| grid.clear_selection(cx));
    }

    /// Shows the cells of a step that was taken back or done again.
    fn show_step(&mut self, changed: Option<Vec<(usize, usize)>>, cx: &mut Context<Self>) {
        let Some(cells) = changed else { return };
        self.grid.update(cx, |grid, cx| grid.select_cells(&cells, cx));
        if !self.data(cx).has_changes() {
            cx.emit(DataEvent::Reverted);
        }
    }

    /// Submits the changes, after a question if the data source asks before them.
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.after_edit(window, cx, |view, window, cx| {
            let asking = view.source(cx).filter(|source| source.asks_first()).map(DataSource::title);
            let has_statements = view.data(cx).statements().is_ok_and(|statements| !statements.is_empty());
            let Some(source) = asking.filter(|_| has_statements) else { return view.send(cx) };
            let rows = counted(view.data(cx).change_count(), "row");
            let message = tr!("{rows} will change.", rows);
            let (title, view) = (tr!("Submit to {source}?", source), cx.weak_entity());
            let content = move |_: &App| spoken(message.clone()).text_size(TEXT);
            ask_showing(title, tr!("Submit"), dp(480.), content, window, cx, move |_, cx| {
                let _ = view.update(cx, |view, cx| view.send(cx));
            });
        });
    }

    /// Leaves the changes to the owner of the view.
    fn send(&mut self, cx: &mut Context<Self>) {
        match self.data(cx).statements() {
            Ok(statements) if statements.is_empty() && !self.data(cx).has_file_changes() => {}
            Ok(statements) => {
                let over = self.data(cx).loaded_cells();
                cx.emit(DataEvent::Submit(Edits { statements, over }));
            }
            Err(problem) => cx.emit(DataEvent::Refused(problem)),
        }
    }

    /// Nothing was submitted, as somebody else has changed these cells. The user decides what becomes of them.
    pub fn ask_about(&self, cells: Vec<OutdatedCell>, window: &mut Window, cx: &mut Context<Self>) {
        let grid = self.grid.read(cx);
        let clash = |cell: &OutdatedCell| {
            let column = cell.place.1;
            let (key, edit, value) = self.data(cx).edited(cell.place);
            let key: Vec<_> = key.into_iter().map(|(column, value)| grid.describe(value, column, cx)).collect();
            let mine = match edit {
                Edit::Default if self.data(cx).is_field(column) => "<removed>".into(),
                Edit::Default => "<default>".into(),
                Edit::Sql => value.display().unwrap_or_default().into(),
                Edit::None | Edit::Value => grid.describe(value, column, cx),
            };
            Clash {
                key: key.join(", ").into(),
                column: self.data(cx).columns()[column].name.clone().into(),
                mine,
                now: grid.describe(&cell.now, column, cx),
            }
        };
        let (clashes, view) = (cells.iter().map(clash).collect(), cx.weak_entity());
        let page = self.data(cx).page().clone();
        ask_whose(&self.table, clashes, window, cx, move |keeps_edits, _, cx| {
            let _ = view.update(cx, |view, cx| {
                // Work in another window can load the rows again behind the question.
                if !Arc::ptr_eq(&page, view.data(cx).page()) {
                    return;
                }
                view.step(cx, |data| data.settle(&cells, keeps_edits));
                match keeps_edits {
                    true => view.send(cx),
                    false if !view.data(cx).has_changes() => cx.emit(DataEvent::Reverted),
                    false => {}
                }
            });
        });
    }

    fn preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.after_edit(window, cx, |view, window, cx| {
            let sql = match view.data(cx).statements() {
                // Commands of Redis end with the line.
                Ok(commands) if view.data(cx).key_edit().is_some() => commands.join("\n"),
                Ok(statements) => statements.join(";\n") + ";",
                Err(problem) => return cx.emit(DataEvent::Refused(problem)),
            };
            let text = cx.new(|cx| {
                let mut text = TextareaState::new(window, cx).default_value(sql);
                text.set_readonly(true, cx);
                text
            });
            let view = cx.weak_entity();
            window.open_dialog(cx, move |dialog, _, cx| {
                let submit = {
                    let view = view.clone();
                    // Whoever has read the statements needs no other question.
                    move |cx: &mut App| {
                        let _ = view.update(cx, |view, cx| view.send(cx));
                    }
                };
                let (enter, click) = (submit.clone(), submit);
                let sql = text_area(&text).aria_label(tr!("Pending Changes")).h(dp(320.)).text_size(TEXT);
                plain(dialog, dp(640.), cx)
                    .title(tr!("Preview Pending Changes"))
                    .child(div().font_family(code_font(cx)).child(sql))
                    .on_ok(move |_, _, cx| {
                        enter(cx);
                        true
                    })
                    .footer(dialog_footer(tr!("Submit"), true, move |window, cx| {
                        window.close_dialog(cx);
                        click(cx);
                    }))
            });
        });
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let grid = self.grid.clone();
        let cell = match (self.value.read(cx).is_alone, self.show_value) {
            (true, _) => (self.data(cx).row_count() > 0).then_some((0, 0)),
            (false, true) => grid.read(cx).current(cx),
            // A panel that nobody sees must not keep a picture.
            (false, false) => None,
        };
        self.value.update(cx, |value, cx| value.follow(&grid, cell, window, cx));
        if self.show_record {
            self.record.update(cx, RecordPanel::follow);
        }
        self.has_places = self.map.update(cx, |map, cx| map.look_for_places(cx));
        match self.picture {
            Some(Picture::Chart) => self.chart.update(cx, ChartView::follow),
            Some(Picture::Map) if self.has_places => self.map.update(cx, MapView::follow),
            // There is nothing to see any more.
            Some(Picture::Map) => self.picture = None,
            None => {}
        }
    }

    fn toggle(&mut self, picture: Picture, window: &mut Window, cx: &mut Context<Self>) {
        self.picture = Some(picture).filter(|picture| self.picture != Some(*picture));
        // The text in a cell belongs to the grid, which is about to go away.
        self.grid.update(cx, |grid, cx| grid.commit(cx));
        self.follow(window, cx);
        cx.notify();
    }

    pub fn look(&self, cx: &App) -> Look {
        Look {
            columns: self.data(cx).columns().to_vec(),
            is_turned: self.grid.read(cx).is_turned(cx),
            heat: self.grid.read(cx).heat(cx),
            refresh: self.refresh,
            chart: self.chart.read(cx).shown().filter(|_| self.picture == Some(Picture::Chart)).cloned(),
            map: self.map.read(cx).shown().filter(|_| self.picture == Some(Picture::Map)).cloned(),
        }
    }

    /// Goes on with the look of other rows, if these ones have the same columns.
    pub fn go_on_with(&mut self, look: &Look, cx: &mut Context<Self>) {
        if look.columns == self.data(cx).columns() {
            self.refresh = look.refresh.filter(|_| self.can_refresh);
            self.grid.update(cx, |grid, cx| {
                grid.set_turned(look.is_turned, cx);
                grid.set_heat(look.heat, cx);
            });
        }
        if let Some(chart) = look.chart.as_ref().filter(|chart| self.chart.read(cx).fits(chart, cx)) {
            self.picture = Some(Picture::Chart);
            self.chart.update(cx, |view, cx| {
                view.show(chart.clone());
                view.follow(cx);
            });
        }
        if let Some(map) = look.map.as_ref().filter(|_| self.has_places) {
            self.picture = Some(Picture::Map);
            self.map.update(cx, |view, cx| {
                view.show(map.clone());
                view.follow(cx);
            });
        }
    }

    pub fn set_refresh(&mut self, refresh: Option<Duration>, cx: &mut Context<Self>) {
        (self.refresh, self.next_refresh) = (refresh, None);
        cx.notify();
    }

    /// There is nobody to ask for the rows again.
    pub fn stop_refreshing(&mut self, cx: &mut Context<Self>) {
        self.can_refresh = false;
        self.set_refresh(None, cx);
    }

    /// Only a view that is on the screen gets here, so one behind others leaves the server alone.
    fn wait_for_refresh(&mut self, cx: &mut Context<Self>) {
        let Some(pause) = self.refresh.filter(|_| self.next_refresh.is_none()) else { return };
        let pause = cx.background_executor().timer(pause);
        self.next_refresh = Some(cx.spawn(async move |view, cx| {
            pause.await;
            let _ = view.update(cx, |view, cx| {
                view.next_refresh = None;
                // New rows would take the place of what the user is changing.
                if view.unsaved(cx) == 0 && !view.grid.read(cx).is_editing(cx) {
                    cx.emit(DataEvent::Refresh);
                }
                cx.notify();
            });
        }));
    }

    fn toggle_record(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_record = !self.show_record;
        self.follow(window, cx);
        cx.notify();
    }

    fn toggle_value(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_value = !self.show_value;
        self.follow(window, cx);
        cx.notify();
    }
}

/// The buttons that change rows, for the toolbar of the owner. A busy session cannot
/// submit, and its answer may replace the rows.
pub fn edit_buttons(view: &Entity<DataView>, idle: bool, window: &Window, cx: &App) -> Div {
    let (changed, _) = view.read(cx).what_can_change(idle, cx);
    row_buttons(view, idle, window, cx).child(submit_buttons(view, changed, window, cx))
}

/// The same without those that submit.
pub fn row_buttons(view: &Entity<DataView>, idle: bool, window: &Window, cx: &App) -> Div {
    let (changed, selected) = view.read(cx).what_can_change(idle, cx);
    let add = icon_button(IconName::Plus, tr!("Add Row"), idle && view.read(cx).picture.is_none(), cx);
    let delete = icon_button(IconName::Minus, tr!("Delete Rows"), selected, cx);
    let revert = icon_button(IconName::RotateCcw, tr!("Revert Changes"), changed, cx);
    let has_rows = !view.read(cx).value.read(cx).is_alone;
    let attribute = view.read(cx).data(cx).has_attributes().map(|engine| {
        let can_add = idle && view.read(cx).picture.is_none();
        let label = if engine == Engine::MongoDb { tr!("New Field…") } else { tr!("New Attribute…") };
        let button = icon_button(IconName::BetweenVerticalStart, label, can_add, cx);
        pressing(view, button, window, DataView::add_attribute)
    });
    h_flex()
        .gap(dp(4.))
        .children(attribute)
        .when(has_rows, |buttons| {
            buttons.child(pressing(view, add, window, DataView::add_row)).child(pressing(
                view,
                delete,
                window,
                |view, _, cx| view.delete_rows(cx),
            ))
        })
        .child(pressing(view, revert, window, |view, _, cx| view.revert(cx)))
}

/// The buttons for changes that the user only has to look through.
pub fn review_buttons(view: &Entity<DataView>, idle: bool, window: &Window, cx: &App) -> Div {
    let (changed, selected) = view.read(cx).what_can_change(idle, cx);
    let revert = icon_button(IconName::RotateCcw, tr!("Revert Rows"), selected, cx);
    h_flex()
        .gap(dp(4.))
        .child(pressing(view, revert, window, |view, _, cx| view.revert_rows(cx)))
        .child(submit_buttons(view, changed, window, cx))
}

fn submit_buttons(view: &Entity<DataView>, changed: bool, window: &Window, cx: &App) -> Div {
    let preview = icon_button(IconName::Code, tr!("Preview Pending Changes"), changed, cx);
    let submit = tinted_icon_button(IconName::Upload, tr!("Submit"), changed, palette(cx).success, cx);
    h_flex()
        .gap(dp(4.))
        .child(pressing(view, preview, window, DataView::preview))
        .child(pressing(view, submit, window, DataView::submit))
        .child(toolbar_separator(cx))
}

fn pressing(
    view: &Entity<DataView>,
    button: Button,
    window: &Window,
    press: fn(&mut DataView, &mut Window, &mut Context<DataView>),
) -> Button {
    button.on_click(window.listener_for(view, move |view, _, window, cx| press(view, window, cx)))
}

/// The button for how the rows are shown.
pub fn view_options(view: &Entity<DataView>, cx: &App) -> impl IntoElement + use<> {
    let grid = view.read(cx).grid.clone();
    let button = icon_button(IconName::Eye, tr!("Data Options"), view.read(cx).picture.is_none(), cx);
    let view = view.clone();
    opens_menu(button, move |menu, window, cx| {
        let is_turned = grid.read(cx).is_turned(cx);
        let (now, heat, view) = (view.read(cx).refresh, grid.read(cx).heat(cx), view.clone());
        let (turned, heated) = (grid.clone(), grid.clone());
        let transpose = PopupMenuItem::new(tr!("Transpose")).checked(is_turned).on_click(move |_, _, cx| {
            turned.update(cx, |grid, cx| grid.set_turned(!is_turned, cx));
        });
        let menu = menu.action_context(grid.focus_handle(cx)).item(transpose.action(Box::new(Transpose))).submenu(
            tr!("Color Numbers by Size"),
            window,
            cx,
            move |menu, _, _| {
                let options = [
                    (None, tr!("Off")),
                    (Some(Heat::OfColumn), tr!("In Each Column")),
                    (Some(Heat::OfTable), tr!("In the Whole Table")),
                ];
                options.into_iter().fold(menu, |menu, (option, label)| {
                    let grid = heated.clone();
                    menu.item(PopupMenuItem::new(label).checked(option == heat).on_click(move |_, _, cx| {
                        grid.update(cx, |grid, cx| grid.set_heat(option, cx));
                    }))
                })
            },
        );
        let managed = view.clone();
        let columns = PopupMenuItem::new(tr!("Manage Columns…"))
            .action(Box::new(ManageColumns))
            .on_click(move |_, window, cx| manage_columns(&managed.read(cx).grid.clone(), None, window, cx));
        let menu = menu.item(columns);
        if !view.read(cx).can_refresh {
            return menu;
        }
        menu.submenu(tr!("Refresh Automatically"), window, cx, move |menu, _, _| {
            let every = REFRESH_TIMES.map(|seconds| Some(Duration::from_secs(seconds)));
            std::iter::once(None).chain(every).fold(menu, |menu, time| {
                let (view, label) = (view.clone(), time.map_or_else(|| tr!("Off").into(), every_time));
                menu.item(PopupMenuItem::new(label).checked(time == now).on_click(move |_, _, cx| {
                    view.update(cx, |view, cx| view.set_refresh(time, cx));
                }))
            })
        })
    })
}

/// The buttons that show the rows as a picture. Most rows are nowhere, and need no map.
pub fn picture_toggles(view: &Entity<DataView>, window: &Window, cx: &App) -> Div {
    let state = view.read(cx);
    let toggle = |icon, label, picture| {
        let button = toggle_button(icon, label, state.picture == Some(picture), cx);
        button.on_click(window.listener_for(view, move |view, _, window, cx| view.toggle(picture, window, cx)))
    };
    let chart = toggle(IconName::ChartColumn, tr!("Show Chart"), Picture::Chart);
    let map = state.has_places.then(|| toggle(IconName::Map, tr!("Show Map"), Picture::Map));
    h_flex().gap(dp(4.)).children(map).child(chart)
}

/// The buttons that open the panels next to the grid.
pub fn panel_toggles(view: &Entity<DataView>, window: &Window, cx: &App) -> Div {
    let state = view.read(cx);
    let toggle = |icon, label, is_open| {
        let has_grid = state.picture.is_none();
        icon_button(icon, label, has_grid, cx).selected(has_grid && is_open)
    };
    let record = toggle(IconName::TableProperties, tr!("Show Record"), state.show_record);
    let value = toggle(IconName::PanelRight, tr!("Show Value Panel"), state.show_value);
    h_flex()
        .gap(dp(4.))
        .child(record.on_click(window.listener_for(view, |view, _, window, cx| view.toggle_record(window, cx))))
        .child(value.on_click(window.listener_for(view, |view, _, window, cx| view.toggle_value(window, cx))))
}

fn every_time(time: Duration) -> String {
    match time.as_secs() {
        seconds @ 0..60 => tr!("Every {seconds} s", seconds),
        seconds => tr!("Every {minutes} min", minutes = seconds / 60),
    }
}

/// Says what goes on with the rows, as a click ends it: that some are hidden by the filters of
/// the columns, and that they are loaded again and again.
pub fn notes(view: &Entity<DataView>, window: &Window, cx: &App) -> Option<Div> {
    let data = view.read(cx).data(cx);
    let refresh = view.read(cx).refresh.map(|time| {
        text_button("stop-refreshing", every_time(time), palette(cx).link)
            .text_size(SMALL_TEXT)
            .whitespace_nowrap()
            .tooltip(|window, cx| Tooltip::new(tr!("Stop Refreshing")).build(window, cx))
            .on_click(window.listener_for(view, |view, _, _, cx| view.set_refresh(None, cx)))
    });
    let is_filtered = !data.arrangement().columns.is_empty();
    let shown = tr!("{shown} of {all} rows shown", shown = data.row_count(), all = data.row_total());
    let filters = is_filtered.then(|| {
        text_button("clear-filters", shown, palette(cx).link)
            .text_size(SMALL_TEXT)
            .whitespace_nowrap()
            .tooltip(|window, cx| Tooltip::new(tr!("Clear Filters")).build(window, cx))
            .on_click(window.listener_for(view, |view, _, _, cx| {
                view.arrange(cx, |arrangement| arrangement.columns.clear());
            }))
    });
    (refresh.is_some() || filters.is_some()).then(|| h_flex().gap(dp(8.)).children(refresh).children(filters))
}

/// Fills the free part of a toolbar with the totals of the selected cells.
pub fn totals(view: &Entity<DataView>, cx: &App) -> Div {
    let text = view.read(cx).totals.clone().map(|text| small_text(text, palette(cx).text_muted).truncate());
    // Without a text there is no space around it either, as the buttons can need it in a narrow split.
    h_flex().flex_1().min_w_0().justify_end().when_some(text, |totals, text| totals.px(dp(8.)).child(text))
}

fn describe_selection(grid: &Grid<TableData>, cx: &App) -> Option<SharedString> {
    let totals = Totals::of(grid.selected_values(cx));
    let Totals { cells, values, numbers } = totals;
    let mut text = counted(Some(cells).filter(|cells| *cells > 1)?, "cell");
    if values < cells {
        text = tr!("{one}, {other}", one = text, other = tr!("{count} not null", count = values));
    }
    if let Some(Numbers { sum, average, min, max }) = numbers {
        text += "   ";
        text += &tr!("Sum {sum}   Avg {average}   Min {min}   Max {max}", sum, average, min, max);
    }
    Some(text.into())
}

impl Render for DataView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.wait_for_refresh(cx);
        if self.value.read(cx).is_alone {
            return div().size_full().child(self.value.clone());
        }
        if let Some(picture) = self.picture {
            let picture = match picture {
                Picture::Chart => self.chart.clone().into_any_element(),
                Picture::Map => self.map.clone().into_any_element(),
            };
            // Without the focus of the grid, the shortcuts of the tab would not work.
            return div().size_full().track_focus(&self.grid.focus_handle(cx)).child(picture);
        }
        let side = match (self.show_record, self.show_value) {
            (true, true) => {
                let value = resizable_panel().size(px(180.)).size_range(px(80.)..px(900.)).child(self.value.clone());
                let panels = v_resizable("side-split").child(resizable_panel().child(self.record.clone()));
                panels.child(value).into_any_element()
            }
            (true, false) => self.record.clone().into_any_element(),
            (false, true) => self.value.clone().into_any_element(),
            (false, false) => return div().size_full().child(self.grid.clone()),
        };
        // A panel that starts hidden would open at its smallest size, so there is no
        // split while nothing is open. That is why the width is kept here.
        let side = resizable_panel().size(self.side_width).size_range(px(160.)..px(900.)).fixed().child(side);
        let view = cx.weak_entity();
        let leave = |view: &mut Self, _: &LeaveValue, window: &mut Window, cx: &mut Context<Self>| {
            view.grid.focus_handle(cx).focus(window, cx);
        };
        let panels = h_resizable("side-panel")
            .on_resize(move |state, _, cx| {
                if let Some(width) = state.read(cx).sizes().get(1).copied() {
                    let _ = view.update(cx, |view, _| view.side_width = width);
                }
            })
            .child(resizable_panel().child(self.grid.clone()))
            .child(side);
        div().size_full().on_action(cx.listener(leave)).child(panels)
    }
}

// ----------------------------------------------------------------------------
// The value panel
// ----------------------------------------------------------------------------

/// Shows a cell in full, next to the grid.
struct ValuePanel {
    title: Option<SharedString>,
    text: Entity<TextareaState>,
    shown: Shown,
    /// The cell that the text belongs to.
    cell: Option<(usize, usize)>,
    /// How the value is laid out, if it is JSON that has a line for each part in here.
    spacing: Option<Spacing>,
    /// The user has changed the cell since the panel shows it.
    is_typing: bool,
    /// There is no grid next to it.
    is_alone: bool,
    _changed: Subscription,
}

/// The value was changed by the user.
struct ValueEdited {
    text: String,
    /// The first change since the panel shows the cell.
    is_first: bool,
}

impl EventEmitter<ValueEdited> for ValuePanel {}

impl ValuePanel {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| TextareaState::new(window, cx));
        let changed = cx.subscribe(&text, |panel, text, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let is_first = !std::mem::replace(&mut panel.is_typing, true);
                cx.emit(ValueEdited { text: panel.value_of(&text.read(cx).value()), is_first });
            }
        });
        cx.on_release(|panel, cx| {
            if let Shown::Picture(_, picture) = &panel.shown {
                cx.drop_image(picture.clone(), None);
            }
        })
        .detach();
        Self {
            title: None,
            text,
            shown: Shown::Text,
            cell: None,
            spacing: None,
            is_typing: false,
            is_alone: false,
            _changed: changed,
        }
    }

    fn show(&mut self, shown: Shown, window: &mut Window, cx: &mut Context<Self>) {
        // The graphics card keeps a picture until somebody says that it is no longer needed.
        if let Shown::Picture(_, old) = std::mem::replace(&mut self.shown, shown) {
            cx.drop_image(old, Some(window));
        }
        cx.notify();
    }

    fn look_for_picture(
        &mut self,
        grid: &Entity<Grid<TableData>>,
        (row, column): (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = grid.read(cx).model(cx);
        let value = data.value(row, column);
        // Of a long value of Redis, only the start is there.
        let is_cut = self.is_alone && data.result.has_more;
        // A picture must not take the place of the text while the user types.
        let is_typed = || value.display().is_some_and(|text| text == self.value_of(&self.text.read(cx).value()));
        let bytes = cell_picture::bytes_of(value).filter(|_| !is_cut && !(self.is_typing && is_typed()));
        if bytes == self.shown.bytes() {
            return;
        }
        let Some(bytes) = bytes.cloned().map(Arc::new) else { return self.show(Shown::Text, window, cx) };
        let (same, renderer, grid) = (bytes.clone(), cx.svg_renderer(), grid.clone());
        let picture = cx.background_spawn(async move { (cell_picture::decode(&same, renderer), same) });
        let work = cx.spawn_in(window, async move |panel, cx| {
            let (picture, bytes) = picture.await;
            let _ = panel.update_in(cx, |panel, window, cx| {
                let shown = match picture {
                    Some(picture) => Shown::Picture(bytes, picture),
                    None => Shown::Broken(bytes),
                };
                panel.show(shown, window, cx);
                panel.follow(&grid, panel.cell, window, cx);
            });
        });
        self.show(Shown::Loading { bytes, _work: work }, window, cx);
    }

    /// The value that a text in the panel stands for. Lines are only there for the user, so
    /// JSON goes back to the layout that it came in.
    fn value_of(&self, text: &str) -> String {
        match self.spacing {
            Some(spacing) if is_json(text) => spacing.apply(text),
            _ => text.to_owned(),
        }
    }

    fn follow(
        &mut self,
        grid: &Entity<Grid<TableData>>,
        cell: Option<(usize, usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        let was_here = self.cell == cell;
        self.cell = cell;
        self.is_typing &= was_here;
        let Some((row, index)) = cell else {
            self.title = None;
            return self.show(Shown::Text, window, cx);
        };
        self.look_for_picture(grid, (row, index), window, cx);
        let data = grid.read(cx).model(cx);
        let editable = data.can_edit(row, index);
        let (column, value) = (&data.columns()[index], data.value(row, index));
        let kind = if data.is_sql(row, index) { "SQL" } else { &*column.type_name };
        self.title = Some(format!("{}  {kind}", column.name).into());
        if !self.shown.is_text() {
            return;
        }
        let text = value.display().unwrap_or_default();
        let document = if let Value::Document(text) = value { Node::parse(text) } else { None };
        let hint = if *value == Value::Null { settings(cx).display.nulls.text() } else { "" };

        // The panel also hears about its own edits. Setting the text again would move the caret.
        let shown = self.text.read(cx).value();
        let is_same = self.value_of(&shown) == text || document.is_some() && Node::parse(&shown) == document;
        let new_text = (!was_here || !is_same).then(|| {
            // Whoever edits a text must get back what was there, apart from the edit.
            let can_be_json = column.kind == ValueKind::Json || !data.has_types();
            let spacing = Spacing::of(&text).filter(|_| can_be_json && is_json_document(&text));
            self.spacing = spacing.filter(|_| editable && document.is_none());
            // The space in a document of DynamoDB means nothing.
            let has_lines = document.is_some() || if editable { spacing.is_some() } else { is_json_document(&text) };
            if has_lines { Spacing::Lines.apply(&text) } else { text }
        });
        self.text.update(cx, |state, cx| {
            state.set_placeholder(hint, window, cx);
            state.set_readonly(!editable, cx);
            if let Some(text) = new_text.filter(|text| state.value() != *text) {
                state.set_value(text, window, cx);
            }
        });
    }
}

impl Render for ValuePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let picture = match &self.shown {
            Shown::Text | Shown::Broken(_) => None,
            Shown::Loading { .. } => Some(div().into_any_element()),
            Shown::Picture(bytes, picture) => Some(cell_picture::draw(bytes, picture, cx).into_any_element()),
        };
        if self.is_alone {
            if let Some(picture) = picture {
                return div().size_full().p(dp(8.)).child(picture);
            }
            let text = text_area(&self.text).aria_label(tr!("Value of the key")).appearance(false);
            let text = text.h(relative(1.)).text_size(code_text(cx));
            return div().size_full().font_family(code_font(cx)).child(text);
        }
        let panel = v_flex().key_context(VALUE).size_full().p(dp(8.)).gap(dp(6.));
        let panel = panel.border_l_1().border_color(colors.border);
        let Some(title) = self.title.clone() else {
            return panel.child(small_text(tr!("Select a cell to see its value"), colors.text_faint));
        };
        let content = picture.unwrap_or_else(|| {
            let text = text_area(&self.text).aria_label(tr!("Value")).h(relative(1.)).text_size(code_text(cx));
            div().size_full().font_family(code_font(cx)).child(text).into_any_element()
        });
        panel
            .child(div().text_size(SMALL_TEXT).text_color(colors.text_muted).truncate().child(title))
            .child(div().flex_1().min_h_0().child(content))
    }
}
