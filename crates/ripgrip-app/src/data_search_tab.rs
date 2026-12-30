//! Looks for a text in the rows of many tables, when nobody knows where it is.

use std::{
    collections::BTreeSet,
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, ScrollStrategy,
    SharedString, Subscription, Task, UniformListScrollHandle, Window,
    assets::IconName,
    component::{
        Disableable as _, Icon, Sizable as _, Size,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{InputEvent, InputState},
        menu::PopupMenuItem,
        resizable::{h_resizable, resizable_panel},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    px, uniform_list,
};
use ripgrip_db::{
    DataSource, DbError, DbObject, ErrorKind, ResultSet, Table, TableKind, Window as RowWindow,
    data_search::{DataSearch, Match, SearchedColumns},
    navigate::links,
};

use crate::{
    action::Action,
    backend::{Command, Event, Execution, SessionHandle},
    data_view::{DataEvent, DataView, notes, panel_toggles, picture_toggles, totals, view_options},
    journal::Journal,
    language::{self, counted, tr},
    search_list::{self, Key, search_row},
    settings,
    table_data::{Arrangement, TableData},
    tasks::{LongTask, Origin},
    theme::{SMALL_TEXT, TEXT, dp, palette},
    widgets::{
        choice, error_bar, long_menu, opens_menu, small_text, spinner, spoken, text_button, text_field, toggle_button,
        toolbar,
    },
    workspace::{TableName, Workspace},
};

const KINDS: [Match; 5] = [Match::Contains, Match::Is, Match::StartsWith, Match::EndsWith, Match::Pattern];
const COLUMNS: [SearchedColumns; 3] = [SearchedColumns::All, SearchedColumns::Text, SearchedColumns::Numbers];
/// Of each table.
const LIMITS: [usize; 4] = [10, 100, 500, 1000];
/// In seconds, for each table. A server must not work on a huge one for hours.
const TIMES: [u64; 4] = [5, 30, 120, 600];

/// Where to look. Without anything, that is every schema that the explorer shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchScope {
    pub schemas: BTreeSet<String>,
    pub tables: Vec<DbObject>,
}

impl SearchScope {
    fn is_empty(&self) -> bool {
        self.schemas.is_empty() && self.tables.is_empty()
    }

    /// Views only repeat the rows of tables, and the rows of a foreign table are in another
    /// database. So the user has to choose those by themselves.
    fn has(&self, schema: &str, table: &Table) -> bool {
        let is_chosen = |object: &DbObject| object.schema == schema && object.name == table.name;
        table.kind == TableKind::Table && self.schemas.contains(schema) || self.tables.iter().any(is_chosen)
    }
}

/// A table that was searched, or is about to be.
struct Searched {
    schema: String,
    table: Table,
    /// Finds the rows in the table.
    condition: String,
    /// `None` until the search gets there. An error says why the table was not searched.
    found: Option<Result<ResultSet, String>>,
}

impl Searched {
    fn is_shown(&self) -> bool {
        self.found.as_ref().is_some_and(|found| found.as_ref().map_or(true, |rows| !rows.rows.is_empty()))
    }
}

pub struct DataSearchTab {
    pub source: DataSource,
    workspace: Entity<Workspace>,
    scope: SearchScope,
    /// Its text is in `field`.
    options: DataSearch,
    field: Entity<InputState>,
    limit: usize,
    seconds: u64,
    /// What `tables` are the result of.
    search: Option<DataSearch>,
    tables: Vec<Searched>,
    /// How many were in the scope. Some have no column that can have the text.
    total: usize,
    /// Position in `tables`.
    selected: Option<usize>,
    data: Entity<DataView>,
    session: Option<SessionHandle>,
    /// What the searches have done so far.
    pub journal: Option<Entity<Journal>>,
    task: Option<Entity<LongTask>>,
    /// For the columns of the tables.
    waiting: Option<Task<()>>,
    stop: Arc<AtomicBool>,
    error: Option<String>,
    scroll: UniformListScrollHandle,
    _subscriptions: [Subscription; 4],
}

impl EventEmitter<Action> for DataSearchTab {}

impl Focusable for DataSearchTab {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl Drop for DataSearchTab {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(session) = self.session.as_ref().filter(|_| self.task.is_some()) {
            session.cancel();
        }
    }
}

impl DataSearchTab {
    pub fn new(
        workspace: &Entity<Workspace>,
        source: DataSource,
        scope: SearchScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx));
        settings::hint(&field, || tr!("Text to find in the rows"), window, cx);
        let data = cx.new(|cx| DataView::new(TableData::default(), source.engine, "", window, cx));
        data.update(cx, |data, cx| {
            data.set_source(workspace, source.id);
            data.keep_colors(workspace, source.id, cx);
        });
        let subscriptions = [
            cx.subscribe_in(&field, window, |tab, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    tab.find(window, cx);
                }
            }),
            cx.subscribe(&data, |tab, _, event: &DataEvent, cx| tab.on_data(event, cx)),
            cx.observe(&data, |_, _, cx| cx.notify()),
            cx.observe(workspace, |tab, workspace, cx| {
                if let Some(source) = workspace.read(cx).source(tab.source.id) {
                    tab.source = source.clone();
                }
                tab.find_links(cx);
                cx.notify();
            }),
        ];
        workspace.update(cx, |workspace, cx| workspace.ensure_loaded(source.id, cx));
        Self {
            source,
            workspace: workspace.clone(),
            scope,
            options: DataSearch::default(),
            field,
            limit: LIMITS[1],
            seconds: TIMES[1],
            search: None,
            tables: Vec::new(),
            total: 0,
            selected: None,
            data,
            session: None,
            journal: None,
            task: None,
            waiting: None,
            stop: Arc::default(),
            error: None,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    pub fn title(&self) -> String {
        match &self.search {
            Some(search) => tr!("Search for {text}", text = search.text),
            None => tr!("Find in Data").into(),
        }
    }

    fn on_data(&mut self, event: &DataEvent, cx: &mut Context<Self>) {
        match event {
            &DataEvent::Sort { column, adds } => self.data.update(cx, |data, cx| data.sort(column, adds, cx)),
            DataEvent::Follow { schema, table, filter } => {
                let (source, filter) = (self.source.id, Some(filter.clone()));
                cx.emit(Action::OpenTable { source, schema: schema.clone(), table: table.clone(), filter });
            }
            DataEvent::Tell(status) => cx.emit(Action::Status(status.clone())),
            DataEvent::Submit(_)
            | DataEvent::Refused(_)
            | DataEvent::Reverted
            | DataEvent::ExportRelated(_)
            | DataEvent::Filter(_)
            | DataEvent::Summarize { .. }
            | DataEvent::Choose(_)
            | DataEvent::Refresh
            | DataEvent::Arranged => {}
        }
    }

    // ------------------------------------------------------------------------
    // Searching
    // ------------------------------------------------------------------------

    /// With the schemas of the explorer, if nothing else is chosen.
    fn whole_scope(&self, workspace: &Workspace) -> SearchScope {
        match self.scope.is_empty() {
            true => {
                let schemas = workspace.shown_schemas(self.source.id).map(|schema| schema.name.clone());
                SearchScope { schemas: schemas.collect(), tables: Vec::new() }
            }
            false => self.scope.clone(),
        }
    }

    pub fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.field.read(cx).value().to_string();
        if self.task.is_some() || self.waiting.is_some() || text.is_empty() {
            return;
        }
        let search = DataSearch { text, ..self.options.clone() };
        let workspace = self.workspace.read(cx);
        let Some(catalog) = workspace.catalog(self.source.id) else {
            self.error = Some(tr!("The structure of this data source is not loaded yet").into());
            return cx.notify();
        };
        let (scope, engine) = (self.whole_scope(workspace), self.source.engine);
        let tables = catalog.schemas.iter().flat_map(|schema| schema.tables.iter().map(move |table| (schema, table)));
        let tables: Vec<_> = tables.filter(|(schema, table)| scope.has(&schema.name, table)).collect();
        if tables.iter().any(|(_, table)| table.is_brief) {
            let missing = workspace.brief_tables(self.source.id, |schema, table| scope.has(&schema.name, table));
            return self.find_later(missing, window, cx);
        }
        self.total = tables.len();
        let mut statements = Vec::new();
        self.tables.clear();
        for (schema, table) in tables {
            let condition = search.condition(engine, table);
            let statement = search.statement(engine, &schema.name, table, self.limit);
            let Some((condition, statement)) = condition.zip(statement) else { continue };
            statements.push(statement);
            self.tables.push(Searched { schema: schema.name.clone(), table: table.clone(), condition, found: None });
        }
        (self.search, self.error, self.stop) = (Some(search), None, Arc::default());
        self.select(None, cx);

        let backend = self.workspace.read(cx).backend.clone();
        let journal = self.journal.get_or_insert_with(|| cx.new(Journal::new)).clone();
        let session = backend.session_in(journal, &self.source, window, cx, Self::on_event);
        let (window, time) = (RowWindow::first(self.limit), Duration::from_secs(self.seconds));
        session.send(Command::Search { statements, window, time, stop: self.stop.clone() });
        self.session = Some(session);
        let tab = cx.weak_entity();
        let stop = move |cx: &mut App| {
            let _ = tab.update(cx, |tab, cx| tab.stop(cx));
        };
        let title = format!("{} [{}]", self.title(), self.source.title());
        self.task = Some(LongTask::start(title, Origin::Tab(cx.entity_id()), stop, cx));
        cx.notify();
    }

    /// Only the columns tell which tables can have the text.
    fn find_later(&mut self, tables: BTreeSet<TableName>, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.source.id;
        let waiting = self.workspace.update(cx, |workspace, cx| workspace.wait_for_tables(id, tables, cx));
        let Some(waiting) = waiting else { return };
        self.error = None;
        self.waiting = Some(cx.spawn_in(window, async move |tab, cx| {
            let answer = waiting.await;
            let _ = tab.update_in(cx, |tab, window, cx| {
                tab.waiting = None;
                match answer {
                    Ok(Ok(())) => tab.find(window, cx),
                    Ok(Err(error)) => tab.error = Some(error.message),
                    Err(_) => {}
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if !self.stop.swap(true, Ordering::Relaxed)
            && let Some(session) = &self.session
        {
            session.cancel();
        }
        cx.notify();
    }

    fn on_event(&mut self, event: Event, _: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Finished(execution) => self.searched(*execution, cx),
            Event::RunDone => {
                if let Some(task) = self.task.take() {
                    LongTask::end(&task, self.error.as_deref(), cx);
                }
                self.session = None;
            }
            _ => {}
        }
        cx.notify();
    }

    fn searched(&mut self, Execution { index, result, .. }: Execution, cx: &mut Context<Self>) {
        let found = match result {
            Ok((results, _)) => Ok(results.into_iter().next().unwrap_or_default()),
            Err(DbError { kind: ErrorKind::Cancelled, .. }) if self.stop.load(Ordering::Relaxed) => return,
            // About this table only. The others end the search.
            Err(DbError { kind: ErrorKind::Query | ErrorKind::Cancelled, message, .. }) => Err(message),
            Err(error) => {
                if let Some(question) = Action::question(self.source.id, &error) {
                    cx.emit(question);
                }
                self.error = Some(error.message);
                return;
            }
        };
        let is_hit = found.as_ref().is_ok_and(|rows| !rows.rows.is_empty());
        self.tables[index].found = Some(found);
        if is_hit && self.selected.is_none() {
            self.select(Some(index), cx);
        }
        if let Some(task) = &self.task {
            LongTask::set_progress(task, self.progress(), cx);
        }
    }

    fn progress(&self) -> String {
        let done = self.tables.iter().filter(|table| table.found.is_some()).count();
        tr!("{done} of {tables}", done, tables = counted(self.tables.len(), "table"))
    }

    // ------------------------------------------------------------------------
    // What the user does
    // ------------------------------------------------------------------------

    /// The tables in the list, as positions in `tables`.
    fn shown(&self) -> Vec<usize> {
        (0..self.tables.len()).filter(|index| self.tables[*index].is_shown()).collect()
    }

    fn find_links(&self, cx: &mut Context<Self>) {
        let catalog = self.workspace.read(cx).catalog(self.source.id);
        let result = &self.data.read(cx).data(cx).result;
        let links = catalog.map(|catalog| links(result, self.source.engine, catalog)).unwrap_or_default();
        self.data.update(cx, |view, cx| view.change(cx, |data| data.links = links));
    }

    fn select(&mut self, selected: Option<usize>, cx: &mut Context<Self>) {
        self.selected = selected;
        let chosen = selected.map(|index| &self.tables[index]);
        let name = chosen.map(|chosen| chosen.table.name.clone()).unwrap_or_default();
        let mut data = TableData::default();
        let mut first = None;
        if let (Some(Searched { table, found: Some(Ok(rows)), .. }), Some(search)) = (chosen, &self.search) {
            let engine = self.source.engine;
            let found = search.found(engine, table, rows);
            first = found.first().copied();
            data = TableData::of_query(rows.clone(), Arrangement::default());
            data.found = found.into_iter().collect();
        }
        self.data.update(cx, |view, cx| {
            view.table = name;
            view.replace(data, false, cx);
            // A table can have a hundred columns, and the text can be in the last one.
            if let Some((row, column)) = first {
                view.grid.update(cx, |grid, cx| grid.show(row, column, cx));
            }
        });
        self.find_links(cx);
        cx.notify();
    }

    fn on_step(&mut self, key: &Key, _: &mut Window, cx: &mut Context<Self>) {
        let shown = self.shown();
        let now = shown.iter().position(|index| Some(*index) == self.selected);
        let next = now.map_or(0, |now| key.step(now, shown.len()));
        if let Some(index) = shown.get(next).filter(|index| Some(**index) != self.selected) {
            self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
            self.select(Some(*index), cx);
        }
    }

    /// Opens the table with nothing but the rows that have the text.
    fn open_selected(&mut self, cx: &mut Context<Self>) {
        let Some(Searched { schema, table, condition, .. }) = self.selected.map(|index| &self.tables[index]) else {
            return;
        };
        let (source, filter) = (self.source.id, Some(condition.clone()));
        cx.emit(Action::OpenTable { source, schema: schema.clone(), table: table.name.clone(), filter });
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    /// Offers the schemas with a mark at those that are searched.
    fn scope_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let workspace = self.workspace.read(cx);
        let scope = self.whole_scope(workspace);
        let schemas: Vec<String> = workspace
            .catalog(self.source.id)
            .map_or_else(Vec::new, |catalog| catalog.schemas.iter().map(|schema| schema.name.clone()).collect());
        let of_schemas = || match scope.schemas.first() {
            Some(name) if scope.schemas.len() == 1 => name.clone(),
            _ => counted(scope.schemas.len(), "schema"),
        };
        let of_tables = || match scope.tables.as_slice() {
            [table] => table.name.clone(),
            tables => counted(tables.len(), "table"),
        };
        let label = match (scope.schemas.is_empty(), scope.tables.is_empty()) {
            (_, true) => of_schemas(),
            (true, false) => of_tables(),
            (false, false) => tr!("{one}, {other}", one = of_schemas(), other = of_tables()),
        };
        let button = Button::new("scope").label(label).accessibility_label(tr!("Where to look"));
        let this = cx.weak_entity();
        opens_menu(button.dropdown_caret(true), move |menu, _, cx| {
            let menu = long_menu(menu, schemas.len(), cx);
            schemas.iter().fold(menu, |menu, name| {
                let (this, scope, name) = (this.clone(), scope.clone(), name.clone());
                let is_searched = scope.schemas.contains(&name);
                let item = PopupMenuItem::new(name.clone()).checked(is_searched).on_click(move |_, _, cx| {
                    let mut scope = SearchScope { tables: Vec::new(), ..scope.clone() };
                    if !scope.schemas.remove(&name) {
                        scope.schemas.insert(name.clone());
                    }
                    let _ = this.update(cx, |tab, cx| {
                        tab.scope = scope;
                        cx.notify();
                    });
                });
                menu.item(item)
            })
        })
    }

    fn option<T: Copy + PartialEq + 'static>(
        &self,
        name: &'static str,
        options: impl IntoIterator<Item = T>,
        current: T,
        label: impl Fn(T) -> SharedString + 'static,
        set: fn(&mut Self, T),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.weak_entity();
        choice(name, options, current, label, move |option, _, cx| {
            let _ = this.update(cx, |tab, cx| {
                set(tab, option);
                cx.notify();
            });
        })
        .into_any_element()
    }

    fn options(&self, cx: &mut Context<Self>) -> Div {
        let kind = self.option(
            tr!("How to compare"),
            KINDS,
            self.options.how,
            kind_label,
            |tab, how| {
                tab.options.how = how;
            },
            cx,
        );
        let columns = self.option(
            tr!("Columns to look at"),
            COLUMNS,
            self.options.columns,
            columns_label,
            |tab, columns| {
                tab.options.columns = columns;
            },
            cx,
        );
        let rows = |limit| tr!("Up to {rows} per table", rows = counted(limit, "row")).into();
        let limit =
            self.option(tr!("Rows of each table"), LIMITS, self.limit, rows, |tab, limit| tab.limit = limit, cx);
        let time = |seconds| match seconds {
            0..60 => tr!("Up to {seconds} s per table", seconds).into(),
            _ => tr!("Up to {minutes} min per table", minutes = seconds / 60).into(),
        };
        let time =
            self.option(tr!("Time for each table"), TIMES, self.seconds, time, |tab, time| tab.seconds = time, cx);
        let scope = self.scope_menu(cx);
        toolbar(cx)
            .pl(dp(12.))
            .gap(dp(8.))
            .child(kind)
            .child(columns)
            .child(small_text(tr!("in"), palette(cx).text_muted))
            .child(scope)
            .child(limit)
            .child(time)
    }

    fn field(&self, cx: &mut Context<Self>) -> Div {
        let match_case = toggle_button(IconName::CaseSensitive, tr!("Match Case"), self.options.match_case, cx);
        let match_case = match_case.on_click(cx.listener(|tab, _, _, cx| {
            tab.options.match_case ^= true;
            cx.notify();
        }));
        let run = match self.task {
            Some(_) => {
                Button::new("stop").label(tr!("Stop")).small().on_click(cx.listener(|tab, _, _, cx| tab.stop(cx)))
            }
            None => Button::new("find")
                .label(tr!("Find"))
                .small()
                .primary()
                .disabled(self.field.read(cx).value().is_empty())
                .on_click(cx.listener(|tab, _, window, cx| tab.find(window, cx))),
        };
        let input = text_field(&self.field).aria_label(tr!("Text to find")).with_size(Size::Small);
        toolbar(cx)
            .pl(dp(12.))
            .gap(dp(8.))
            .key_context(search_list::CONTEXT)
            .on_action(cx.listener(Self::on_step))
            .child(Icon::new(IconName::DatabaseSearch).size(dp(15.)).text_color(palette(cx).text_muted))
            .child(div().flex_1().min_w_0().child(input))
            .child(match_case)
            .child(run)
    }

    /// How much there is, and how far the search is.
    fn summary(&self) -> String {
        let hits = self.tables.iter().filter_map(|table| table.found.as_ref()?.as_ref().ok());
        let hits: Vec<_> = hits.filter(|rows| !rows.rows.is_empty()).collect();
        let rows: usize = hits.iter().map(|rows| rows.rows.len()).sum();
        let has_more = hits.iter().any(|rows| rows.has_more);
        let all = counted(self.total, "table");
        match hits.len() {
            0 if self.task.is_some() || self.waiting.is_some() => tr!("Searching…").into(),
            0 => tr!("Nothing found in {tables}", tables = all),
            count if has_more => {
                tr!("At least {rows} in {count} of {tables}", rows = counted(rows, "row"), count, tables = all)
            }
            count => tr!("{rows} in {count} of {tables}", rows = counted(rows, "row"), count, tables = all),
        }
    }

    fn draw_table(&self, index: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let colors = palette(cx);
        let Searched { schema, table, found, .. } = &self.tables[index];
        let (icon, tint, note) = match found.as_ref()? {
            Ok(rows) if rows.has_more => (IconName::Table, colors.link, format!("{}+", rows.rows.len())),
            Ok(rows) => (IconName::Table, colors.link, rows.rows.len().to_string()),
            Err(_) => (IconName::TriangleAlert, colors.warning, tr!("not searched").into()),
        };
        let has_schemas = self.tables.iter().any(|other| other.schema != *schema);
        let name = if has_schemas { format!("{schema}.{}", table.name) } else { table.name.clone() };
        let press = cx.listener(move |tab, event: &ClickEvent, _, cx| {
            tab.select(Some(index), cx);
            if event.click_count() == 2 {
                tab.open_selected(cx);
            }
        });
        let row = search_row(index, format!("{name}, {note}").into(), Some(index) == self.selected, cx)
            .on_click(press)
            .child(Icon::new(icon).size(dp(15.)).text_color(tint))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .child(div().flex_none().text_size(SMALL_TEXT).text_color(colors.text_muted).child(note));
        Some(row.into_any_element())
    }

    fn draw_tables(&self, cx: &mut Context<Self>) -> Div {
        let shown = self.shown();
        let count = shown.len();
        let rows = cx.processor(move |tab, range: Range<usize>, _, cx| {
            range.filter_map(|row| tab.draw_table(*shown.get(row)?, cx)).collect::<Vec<_>>()
        });
        let list = uniform_list("tables", count, rows).track_scroll(&self.scroll).size_full();
        div().size_full().p(dp(4.)).child(list).vertical_scrollbar(&self.scroll)
    }

    /// The rows of the selected table, or why there are none.
    fn draw_rows(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let Some(Searched { schema, table, found: Some(found), .. }) = self.selected.map(|index| &self.tables[index])
        else {
            return v_flex().size_full();
        };
        let open = text_button("open-table", tr!("Open Table"), colors.link)
            .text_size(SMALL_TEXT)
            .whitespace_nowrap()
            .on_click(cx.listener(|tab, _, _, cx| tab.open_selected(cx)));
        let bar =
            toolbar(cx).pl(dp(12.)).gap(dp(8.)).child(small_text(format!("{schema}.{}", table.name), colors.text));
        let (bar, content) = match found {
            Ok(rows) => {
                let limit = rows.has_more.then(|| {
                    small_text(tr!("Only the first {rows}", rows = counted(rows.rows.len(), "row")), colors.warning)
                });
                let bar = bar
                    .child(open)
                    .children(limit)
                    .child(totals(&self.data, cx))
                    .children(notes(&self.data, window, cx))
                    .child(picture_toggles(&self.data, window, cx))
                    .child(view_options(&self.data, cx))
                    .child(panel_toggles(&self.data, window, cx));
                (bar, div().size_full().child(self.data.clone()))
            }
            Err(problem) => {
                let problem = language::message(problem).into_owned();
                let text = div().max_w(dp(460.)).text_center().child(spoken(problem).text_color(colors.text_muted));
                (bar, h_flex().size_full().justify_center().child(text))
            }
        };
        v_flex().size_full().child(bar).child(div().flex_1().min_h_0().w_full().child(content))
    }
}

fn kind_label(how: Match) -> SharedString {
    SharedString::new_static(match how {
        Match::Contains => tr!("Contains"),
        Match::Is => tr!("Is exactly"),
        Match::StartsWith => tr!("Starts with"),
        Match::EndsWith => tr!("Ends with"),
        Match::Pattern => tr!("Is like (% and _)"),
    })
}

fn columns_label(columns: SearchedColumns) -> SharedString {
    SharedString::new_static(match columns {
        SearchedColumns::All => tr!("All columns"),
        SearchedColumns::Text => tr!("Columns with text"),
        SearchedColumns::Numbers => tr!("Columns with numbers"),
    })
}

impl Render for DataSearchTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let is_stopping = self.stop.load(Ordering::Relaxed);
        let progress = self.task.is_some().then(|| {
            let text = if is_stopping { tr!("Stopping…").into() } else { self.progress() };
            h_flex().gap(dp(8.)).child(spinner(cx)).child(small_text(text, colors.text_muted))
        });
        let failed = self.tables.iter().filter(|table| matches!(table.found, Some(Err(_)))).count();
        let failed = (failed > 0)
            .then(|| small_text(tr!("{tables} not searched", tables = counted(failed, "table")), colors.warning));
        // After a stop or a lost connection.
        let left = self.tables.iter().filter(|table| table.found.is_none()).count();
        let left = (left > 0 && self.task.is_none())
            .then(|| small_text(tr!("Ended before {tables}", tables = counted(left, "table")), colors.warning));
        let summary = self.search.is_some().then(|| {
            toolbar(cx)
                .pl(dp(12.))
                .gap(dp(12.))
                .child(small_text(self.summary(), colors.text_muted))
                .children(failed)
                .children(left)
                .children(progress)
        });
        let content = match self.tables.iter().any(Searched::is_shown) {
            true => {
                let tables = resizable_panel().size(px(240.)).size_range(px(140.)..px(600.)).fixed();
                let rows = self.draw_rows(window, cx);
                h_resizable("search-results")
                    .child(tables.child(self.draw_tables(cx)))
                    .child(
                        resizable_panel().child(div().size_full().border_l_1().border_color(colors.border).child(rows)),
                    )
                    .into_any_element()
            }
            false => div().size_full().into_any_element(),
        };
        v_flex()
            .size_full()
            .text_size(TEXT)
            .child(self.field(cx))
            .child(self.options(cx))
            .children(self.error.clone().map(|error| error_bar(error, cx)))
            .children(summary)
            .child(div().flex_1().min_h_0().w_full().map(|area| area.child(content)))
    }
}
