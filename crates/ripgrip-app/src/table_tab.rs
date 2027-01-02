//! The data editor: one table, page by page, with edits that are submitted together.

use std::rc::Rc;

use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, Subscription, Window,
    assets::IconName,
    component::{Icon, h_flex, tooltip::Tooltip, v_flex},
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::{
    DataSource, DbObject, Engine, ObjectKind, TabContent, Table, Value, ValueKind, VirtualColumn,
    complete::Clause,
    condition::{both, conditions},
    edit::{self, EditTarget},
    navigate::links,
    summary::{Subject, Summary},
};

use crate::{
    action::{Action, CopiedResult},
    backend::{Command, Event, Rows, SessionHandle},
    choice_list::ChoiceList,
    concerns::{agree, changing},
    data_view::{DataEvent, DataView, edit_buttons, notes, panel_toggles, picture_toggles, totals, view_options},
    editor::{ClauseField, FieldEvent},
    files::choose_new_file,
    grid::GridModel as _,
    journal::Journal,
    language::{self, counted, tr},
    pages::{Pages, pager},
    results::{Target, copy_as, export_menus, exported, not_refreshed},
    settings::settings,
    summary_dialog::{Summarized, SummaryDialog},
    table_data::{Destination, TableData, next_sort},
    tasks::{LongTask, Origin},
    theme::{TEXT, TOOLBAR_HEIGHT, code_font, dp, palette},
    widgets::{bottom_bar, error_bar, icon_button, spinner, tinted_icon_button, toolbar, toolbar_separator},
    workspace::Workspace,
};

pub struct TableTab {
    pub source: DataSource,
    pub schema: String,
    pub table: String,
    /// The structure as last seen in the catalog.
    info: Table,
    virtual_columns: Vec<VirtualColumn>,
    workspace: Entity<Workspace>,
    session: SessionHandle,
    /// New settings that wait until the running statement is done.
    next_source: Option<DataSource>,
    pub data: Entity<DataView>,
    filter: Entity<ClauseField>,
    order: Entity<ClauseField>,
    /// The condition that was remembered last, or that has come from a link or a saved tab. Only
    /// others are worth remembering.
    known: String,
    /// How many virtual columns are in the rows that were asked for last.
    asked_columns: usize,
    /// The page that was asked for last, and the one in the grid.
    requested: Page,
    shown: Option<Page>,
    /// Set by clicking headers, the most important column first. Typing an ORDER BY by hand clears it.
    sort: Vec<(String, bool)>,
    pages: Pages,
    /// What the session works on.
    task: Option<Entity<LongTask>>,
    /// Whether that writes a file, which would be incomplete.
    exports: bool,
    error: Option<String>,
    _subscriptions: [Subscription; 5],
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    pub offset: usize,
    /// SQL for `WHERE` and `ORDER BY`.
    pub filter: String,
    pub order: String,
}

impl EventEmitter<Action> for TableTab {}

impl Focusable for TableTab {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.data.focus_handle(cx)
    }
}

impl TableTab {
    pub fn new(
        workspace: &Entity<Workspace>,
        source: DataSource,
        schema: String,
        info: Table,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let backend = workspace.read(cx).backend.clone();
        let data = cx.new(|cx| {
            DataView::new(TableData::default(), source.engine, info.name.clone(), window, cx).refreshable(true)
        });
        data.update(cx, |data, cx| {
            data.set_source(workspace, source.id);
            data.keep_colors(workspace, source.id, cx);
        });
        let layout = workspace.read(cx).store.table_note(&source, &schema, &info.name);
        data.read(cx).grid.clone().update(cx, |grid, cx| grid.keep_layout(layout, cx));
        // Only an exact key saves DynamoDB from reading the whole table.
        let key = info.columns.iter().find(|column| column.primary_key).filter(|_| !source.engine.is_relational());
        let filter_hint = match key {
            _ if source.engine == Engine::MongoDb => "{status: \"new\", total: {$gt: 100}}".to_owned(),
            Some(key) => {
                let example = if key.type_name == "number" { "1" } else { "'…'" };
                format!("{} = {example}", edit::quote(source.engine, &key.name))
            }
            None => "id > 100 AND status = 'new'".to_owned(),
        };
        let place = (source.id, source.engine, schema.as_str(), info.name.as_str());
        let filter =
            cx.new(|cx| ClauseField::new(Clause::Filter, &page.filter, filter_hint, place, workspace, window, cx));
        let order_hint = match source.engine {
            Engine::MongoDb => "{created_at: -1}",
            engine if engine.is_relational() => "created_at DESC",
            _ => "",
        };
        let order = cx.new(|cx| {
            ClauseField::new(Clause::Order, &page.order, order_hint.to_owned(), place, workspace, window, cx)
        });
        let subscriptions = [
            cx.subscribe_in(&data, window, |tab, _, event: &DataEvent, window, cx| match event {
                DataEvent::Sort { column, adds } => tab.sort_by(*column, *adds, window, cx),
                DataEvent::Submit(_) if tab.is_busy() => {}
                DataEvent::Submit(edits) => {
                    let keeper = tab.workspace.read(cx).keeper(&tab.source, None, cx);
                    tab.send(Command::Apply { edits: edits.clone(), keeper }, cx);
                }
                DataEvent::Refused(problem) => {
                    tab.error = Some(problem.clone());
                    cx.notify();
                }
                DataEvent::Reverted => tab.error = None,
                DataEvent::Tell(status) => cx.emit(Action::Status(status.clone())),
                DataEvent::Follow { schema, table, filter } => cx.emit(Action::OpenTable {
                    source: tab.source.id,
                    schema: schema.clone(),
                    table: table.clone(),
                    filter: Some(filter.clone()),
                }),
                DataEvent::ExportRelated(rows) => {
                    cx.emit(Action::ExportRelated { source: tab.source.id, rows: rows.clone() });
                }
                DataEvent::Refresh if tab.error.is_none() => tab.refresh(tab.requested.clone(), window, cx),
                DataEvent::Refresh => {}
                DataEvent::Filter(condition) => {
                    let typed = tab.filter.read(cx).text(cx);
                    tab.filter(both(tab.engine(), &typed, condition), window, cx);
                }
                DataEvent::Summarize { column } => tab.summarize(*column, window, cx),
                DataEvent::Choose(search) => {
                    ChoiceList::open(&tab.data, search, &tab.source, &tab.workspace, window, cx)
                }
                DataEvent::Arranged => tab.save_layout(cx),
            }),
            cx.observe(&data, |_, _, cx| cx.notify()),
            cx.subscribe_in(&filter, window, |tab, _, event: &FieldEvent, window, cx| match event {
                FieldEvent::Changed => {}
                FieldEvent::Applied => tab.request(tab.page(0, cx), window, cx),
                FieldEvent::Failed(error) => cx.emit(Action::error(error.clone())),
            }),
            cx.subscribe_in(&order, window, |tab, _, event: &FieldEvent, window, cx| match event {
                FieldEvent::Changed => tab.sort.clear(),
                FieldEvent::Applied => tab.request(tab.page(0, cx), window, cx),
                FieldEvent::Failed(_) => {}
            }),
            cx.observe_in(workspace, window, |tab, workspace, window, cx| {
                tab.workspace_changed(&workspace, window, cx);
            }),
        ];
        let virtual_columns = workspace.read(cx).virtual_columns(source.id, &schema, &info.name).to_vec();
        let mut tab = Self {
            session: backend.session(&source, window, cx, Self::on_event),
            workspace: workspace.clone(),
            source,
            schema,
            table: info.name.clone(),
            virtual_columns,
            info,
            next_source: None,
            data,
            filter,
            order,
            known: page.filter.clone(),
            asked_columns: 0,
            requested: Page::default(),
            shown: None,
            sort: Vec::new(),
            pages: Pages::default(),
            task: None,
            exports: false,
            error: None,
            _subscriptions: subscriptions,
        };
        tab.refresh(page, window, cx);
        tab
    }

    pub fn content(&self) -> TabContent {
        let Page { filter, order, .. } = self.requested.clone();
        TabContent::Table { schema: self.schema.clone(), table: self.table.clone(), filter, order }
    }

    /// What its session has done.
    pub fn journal(&self) -> Entity<Journal> {
        self.session.journal.clone()
    }

    pub fn info(&self) -> &Table {
        &self.info
    }

    /// Goes to a column, in the row where the user is.
    pub fn go_to_column(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(column) = self.data(cx).result.columns.iter().position(|column| column.name == name) else { return };
        let grid = self.data.read(cx).grid.clone();
        grid.update(cx, |grid, cx| {
            let row = grid.current(cx).map_or(0, |(row, _)| row);
            grid.select(row, column, window, cx);
        });
    }

    fn data<'a>(&self, cx: &'a App) -> &'a TableData {
        self.data.read(cx).data(cx)
    }

    fn offset(&self, cx: &App) -> usize {
        self.data(cx).result.offset
    }

    /// Why closing this tab would lose something.
    pub fn unsaved(&self, cx: &App) -> Option<String> {
        let count = self.data.read(cx).unsaved(cx);
        (count > 0)
            .then(|| tr!("{name}: {changes} not submitted.", name = self.table, changes = counted(count, "change")))
    }

    /// The table to find the rows in again.
    fn home(&self) -> Option<EditTarget> {
        // An item of DynamoDB can only be found by its key, and that takes the right to see it.
        let has_key = || self.info.columns.iter().any(|column| column.primary_key);
        let can_find = self.engine().is_relational() || has_key();
        let has_rows = !self.info.kind.is_view() && can_find;
        has_rows.then(|| EditTarget { engine: self.engine(), schema: self.schema.clone(), table: self.table.clone() })
    }

    /// Where edits go, if the rows can be edited.
    fn target(&self) -> Option<EditTarget> {
        self.home().filter(|_| !self.source.read_only)
    }

    fn engine(&self) -> Engine {
        self.source.engine
    }

    fn workspace_changed(&mut self, workspace: &Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = workspace.read(cx);
        let mut has_new_columns = false;
        let known = workspace.table(self.source.id, &self.schema, &self.table).filter(|table| !table.is_brief);
        if let Some(table) = known.filter(|table| **table != self.info) {
            has_new_columns = table.columns != self.info.columns;
            self.info = table.clone();
        }
        let virtual_columns = workspace.virtual_columns(self.source.id, &self.schema, &self.table);
        if virtual_columns != self.virtual_columns {
            self.virtual_columns = virtual_columns.to_vec();
            has_new_columns = true;
        }
        if let Some(source) = workspace.source(self.source.id).filter(|s| **s != self.source) {
            self.next_source = Some(source.clone());
            self.use_next_source(window, cx);
        }
        self.find_links(cx);
        // Edits are worth more than the new columns. The next reload shows those.
        if has_new_columns && self.data.read(cx).unsaved(cx) == 0 {
            self.catch_up(window, cx);
        }
    }

    fn use_next_source(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        if let Some(source) = self.next_source.take() {
            let backend = self.workspace.read(cx).backend.clone();
            self.session = backend.session_in(self.journal(), &source, window, cx, Self::on_event);
            let old = std::mem::replace(&mut self.source, source);
            let target = self.target();
            self.data.update(cx, |view, cx| {
                view.follow_source(&old, &self.source, cx);
                view.change(cx, |data| data.target = target.map(Destination::Table));
            });
            cx.notify();
        }
    }

    // ------------------------------------------------------------------------
    // Loading and submitting
    // ------------------------------------------------------------------------

    /// The page at `offset`, with the filter and order that are in the fields now. Another filter finds other rows, so
    /// it starts with the first of them.
    fn page(&self, offset: usize, cx: &App) -> Page {
        let filter = self.filter.read(cx).text(cx);
        // What was stopped has shown no rows, so its filter starts with the first page as well.
        let shown = self.shown.as_ref().unwrap_or(&self.requested);
        let offset = if filter == shown.filter { offset } else { 0 };
        Page { offset, filter, order: self.order.read(cx).text(cx) }
    }

    /// What reads the rows of a page.
    fn query(&self, page: &Page) -> String {
        self.query_with(&self.virtual_columns, page)
    }

    fn query_with(&self, virtual_columns: &[VirtualColumn], page: &Page) -> String {
        let Page { filter, order, .. } = page;
        let order = if order.trim().is_empty() { self.info.sorted_by.as_deref().unwrap_or_default() } else { order };
        edit::table_query_with(self.engine(), &self.schema, &self.table, virtual_columns, filter, order)
    }

    /// The condition as the database understands it.
    fn condition(&self, page: &Page) -> String {
        VirtualColumn::expand(&self.virtual_columns, self.engine(), &page.filter)
    }

    /// Goes on with what runs a query of this table, after a question if the filter or the order can change something.
    fn agree(
        &mut self,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let source = self.source.clone();
        agree(self, &[query], &source, window, cx, then);
    }

    fn must_agree(&self, page: &Page) -> bool {
        !changing([&*self.query(page)], &self.source).is_empty()
    }

    /// Loads a page, after asking if that would throw away edits.
    fn request(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        let tab = cx.weak_entity();
        self.data.update(cx, |data, cx| {
            data.before_loading(window, cx, move |window, cx| {
                let _ = tab.update(cx, |tab, cx| {
                    if !tab.is_busy() {
                        let page = page.clone();
                        tab.agree(tab.query(&page), window, cx, move |tab, _, cx| tab.load(page.clone(), cx));
                    }
                });
            });
        });
    }

    /// Loads a page that the user has not asked for. If they have to agree, it waits until they do. They may be typing
    /// another filter, which has to wait for Enter, so this is for the page that they have requested last.
    fn refresh(&mut self, page: Page, window: &Window, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        if !self.must_agree(&page) {
            return self.load(page, cx);
        }
        let problem = match self.shown {
            Some(_) => not_refreshed(),
            None => {
                self.requested = page;
                tr!("Not loaded, as this may change something each time").into()
            }
        };
        self.data.update(cx, |data, cx| data.set_refresh(None, cx));
        self.done(Some(problem), window, cx);
    }

    /// Loads the page again after a change that was not made here.
    fn catch_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.requested.clone();
        match self.must_agree(&page) {
            true => self.refresh(page, window, cx),
            false => self.request(page, window, cx),
        }
    }

    fn load(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        if self.requested.filter != page.filter {
            self.pages.total = None;
        }
        let sql = self.query(&page);
        let window = self.pages.window(page.offset, cx);
        self.requested = page;
        self.asked_columns = self.virtual_columns.len();
        self.send(Command::Run { statements: vec![sql], window, afresh: true, keeper: None }, cx);
    }

    fn send(&mut self, command: Command, cx: &mut Context<Self>) {
        let tab = cx.weak_entity();
        let stop = move |cx: &mut App| {
            let _ = tab.update(cx, |tab, _| tab.session.cancel());
        };
        let title = format!("{} [{}]", self.table, self.source.title());
        self.task = Some(LongTask::start(title, Origin::Tab(cx.entity_id()), stop, cx));
        self.error = None;
        self.exports = matches!(command, Command::Export { .. });
        if matches!(command, Command::Run { .. } | Command::Apply { .. }) {
            self.data.update(cx, |view, cx| view.lock(true, cx));
        }
        self.session.send(command);
        cx.notify();
    }

    pub fn is_busy(&self) -> bool {
        self.task.is_some()
    }

    pub fn is_exporting(&self) -> bool {
        self.is_busy() && self.exports
    }

    fn end_task(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        if let Some(task) = self.task.take() {
            LongTask::end(&task, error.as_deref(), cx);
        }
        self.data.update(cx, |view, cx| view.lock(false, cx));
    }

    fn done(&mut self, error: Option<String>, window: &Window, cx: &mut Context<Self>) {
        if error.is_some() {
            self.error = error;
        }
        self.end_task(self.error.clone(), cx);
        self.use_next_source(window, cx);
        cx.notify();
    }

    pub fn follow_link(&mut self, filter: String, window: &mut Window, cx: &mut Context<Self>) {
        self.known = filter.clone();
        self.filter(filter, window, cx);
    }

    /// Shows only the rows that match, as if the user had typed it.
    fn filter(&mut self, filter: String, window: &mut Window, cx: &mut Context<Self>) {
        self.filter.update(cx, |field, cx| field.set_text(filter, window, cx));
        self.request(self.page(0, cx), window, cx);
    }

    fn summarize(&mut self, column: usize, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.shown.as_ref().map(|page| self.query(page)).unwrap_or_default();
        self.agree(query, window, cx, move |tab, window, cx| tab.show_summary(column, window, cx));
    }

    fn show_summary(&mut self, column: usize, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.data(cx);
        let info = data.columns()[column].clone();
        let (engine, tab, same) = (self.engine(), cx.weak_entity(), info.clone());
        let choose = move |value: &Value, window: &mut Window, cx: &mut App| {
            let condition = conditions(engine, &same, value).into_iter().next();
            let _ = tab.update(cx, |tab, cx| {
                if let Some(condition) = condition {
                    let typed = tab.filter.read(cx).text(cx);
                    tab.filter(both(engine, &typed, &condition), window, cx);
                }
            });
        };
        // Without equality, there is no filter that finds a value.
        let choose = (info.kind != ValueKind::Json).then(|| Rc::new(choose) as _);
        let of = Summarized { column: info.clone(), is_name: data.has_names(column), choose };
        if data.is_virtual(column) {
            let summary = Summary::of(&info, data.shown_rows().map(|row| &row[column]));
            return SummaryDialog::of_rows(of, summary, data.result.is_part(), window, cx);
        }
        let subject = Subject {
            schema: self.schema.clone(),
            table: self.table.clone(),
            column: info,
            filter: self.shown.as_ref().map(|page| self.condition(page)).unwrap_or_default(),
            reads_all: false,
        };
        let backend = self.workspace.read(cx).backend.clone();
        SummaryDialog::of_table(of, subject, &self.source, &backend, window, cx);
    }

    /// The table has another name now. Edits stay, and will go to the new one.
    pub fn move_to(&mut self, schema: String, table: String, cx: &mut Context<Self>) {
        self.info.name = table.clone();
        for field in [&self.filter, &self.order] {
            field.read(cx).move_to(&schema, &table);
        }
        let before = std::mem::replace(&mut self.schema, schema);
        let before = (before, std::mem::replace(&mut self.table, table));
        let target = self.target();
        self.data.update(cx, |view, cx| {
            view.change(cx, |data| {
                data.target = target.map(Destination::Table);
                data.follow_rename((&before.0, &before.1), (&self.schema, &self.table));
            })
        });
        self.save_layout(cx);
        self.filter.update(cx, |field, cx| field.keep_used(cx));
        cx.notify();
    }

    fn save_layout(&self, cx: &mut Context<Self>) {
        let Some(layout) = self.data.read(cx).grid.read(cx).layout(cx) else { return };
        let saved = self.workspace.read(cx).store.save_table_note(&self.source, &self.schema, &self.table, layout);
        if let Err(error) = saved {
            cx.emit(Action::error(tr!(
                "The layout of the columns could not be saved: {error}",
                error = language::message(&error.message)
            )));
        }
    }

    /// Finds the rows of other tables that belong to the rows in the grid.
    fn find_links(&self, cx: &mut Context<Self>) {
        let catalog = self.workspace.read(cx).catalog(self.source.id);
        let links = catalog.map(|catalog| links(&self.data(cx).result, self.engine(), catalog)).unwrap_or_default();
        if self.data(cx).links != links {
            self.data.update(cx, |view, cx| view.change(cx, |data| data.links = links));
        }
    }

    /// Something else has added or deleted rows.
    pub fn rows_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pages.total = None;
        self.catch_up(window, cx);
    }

    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.request(self.page(self.offset(cx), cx), window, cx);
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.update(cx, |data, cx| data.submit(window, cx));
    }

    fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Finished(execution) => match execution.result {
                Ok((results, _)) => {
                    let Some(result) = results.into_iter().next() else { return };
                    let mut data = TableData::of_table(result, &self.info, self.target(), &self.sort)
                        .with_virtual_columns(self.asked_columns);
                    data.filtered_by = Some(self.engine());
                    data.home = self.home();
                    let old = self.data(cx);
                    if old.result.columns == data.result.columns {
                        data.arrange(old.arrangement().clone());
                    }
                    let reloaded = self.shown.as_ref() == Some(&self.requested);
                    self.data.update(cx, |view, cx| view.replace(data, reloaded, cx));
                    self.find_links(cx);
                    self.shown = Some(self.requested.clone());
                    if self.known != self.requested.filter {
                        self.known = self.requested.filter.clone();
                        self.filter.update(cx, |field, cx| field.remember(&self.known, cx));
                    }
                }
                Err(error) => {
                    if let Some(question) = Action::question(self.source.id, &error) {
                        cx.emit(question);
                    }
                    self.error = Some(error.message);
                }
            },
            Event::RunDone => self.done(None, window, cx),
            Event::Applied(Ok(())) => {
                cx.emit(Action::info(tr!("Changes to {name} submitted", name = self.table)));
                cx.emit(Action::DataSaved);
                self.pages.total = None;
                self.data.update(cx, |view, cx| view.change(cx, TableData::accept));
                self.end_task(None, cx);
                // Only the database knows defaults and what triggers have changed.
                self.refresh(self.requested.clone(), window, cx);
            }
            Event::Applied(Err(error)) => self.done(Some(error.message), window, cx),
            Event::Outdated(cells) => {
                self.done(None, window, cx);
                self.data.update(cx, |view, cx| view.ask_about(cells, window, cx));
            }
            Event::Counted(result) => {
                let (total, error) = match result {
                    Ok(total) => (Some(total), None),
                    Err(error) => (None, Some(error.message)),
                };
                self.done(error, window, cx);
                if let Some(last) = total.and_then(|total| self.pages.counted(total, cx)) {
                    self.request(self.page(last, cx), window, cx);
                }
            }
            Event::Exported(result) => {
                self.done(None, window, cx);
                cx.emit(exported(result));
            }
            // Only consoles ask for plans, and only a dialog imports rows.
            Event::Explained { .. }
            | Event::Progress(_)
            | Event::Loading { .. }
            | Event::WorkDone(_)
            | Event::Compared(_)
            | Event::UndoFound(_) => {}
            Event::Transaction { .. }
            | Event::Schema(_)
            | Event::Browsed { .. }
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
            | Event::Weighed(_)
            | Event::Summarized(_)
            | Event::ChoicesFound(_)
            | Event::Disconnected
            | Event::Stopped { .. } => {}
        }
    }

    /// Sorts in the database, as the loaded page is only a part of the table.
    fn sort_by(&mut self, column: usize, adds: bool, window: &mut Window, cx: &mut Context<Self>) {
        // DynamoDB only sorts by the key, and only within one partition.
        if !self.engine().can_sort() {
            return self.data.update(cx, |data, cx| data.sort(column, adds, cx));
        }
        let name = self.data(cx).result.columns[column].name.clone();
        let tab = cx.weak_entity();
        self.data.update(cx, |data, cx| {
            data.before_loading(window, cx, move |window, cx| {
                let _ = tab.update(cx, |tab, cx| {
                    // The arrows have to fit the rows that are on their way.
                    if tab.is_busy() {
                        return;
                    }
                    let mut sort = tab.sort.clone();
                    next_sort(&mut sort, name.clone(), adds);
                    let page = Page { order: edit::order_by(tab.engine(), &sort), ..tab.page(0, cx) };
                    tab.agree(tab.query(&page), window, cx, move |tab, window, cx| {
                        tab.sort = sort.clone();
                        tab.order.update(cx, |field, cx| field.set_text(page.order.clone(), window, cx));
                        tab.load(page.clone(), cx);
                    });
                });
            });
        });
    }

    fn count(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_busy() {
            let sql = edit::count_query(self.engine(), &self.schema, &self.table, &self.condition(&self.requested));
            self.agree(sql.clone(), window, cx, move |tab, _, cx| {
                if !tab.is_busy() {
                    tab.send(Command::Count(sql.clone()), cx);
                }
            });
        }
    }

    fn export(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        match target {
            Target::Clipboard(format) => {
                let data = self.data(cx);
                let columns = data.columns_for(format.is_insert());
                let result = data.result.with_columns(&columns);
                let table = data.exported(&self.table, &columns, settings(cx).export);
                for action in copy_as(&result, format, self.engine(), table) {
                    cx.emit(action);
                }
            }
            Target::Options(options) => cx.emit(Action::ChangeExport(options)),
            Target::Table => {
                let sql = self.query(&self.requested);
                self.agree(sql.clone(), window, cx, move |tab, _, cx| {
                    let (table, sql) = (tab.table.clone(), Some(sql.clone()));
                    let result = CopiedResult::new(table, &tab.data(cx).result, sql, tab.engine());
                    cx.emit(Action::CopyResult { source: tab.source.id, result });
                });
            }
            Target::File(format) => {
                choose_new_file(&format.file_name(&self.table), window, cx, move |tab, path, window, cx| {
                    // No statement can write a virtual column.
                    let virtual_columns = if format.is_insert() { &[][..] } else { &tab.virtual_columns };
                    let (sql, format) = (tab.query_with(virtual_columns, &tab.requested), format.clone());
                    tab.agree(sql.clone(), window, cx, move |tab, _, cx| {
                        if tab.is_busy() {
                            return cx.emit(Action::info(tr!("{name} is still running.", name = tab.table)));
                        }
                        let columns = tab.data(cx).columns_for(format.is_insert());
                        let table = tab.data(cx).exported(&tab.table, &columns, settings(cx).export);
                        let rows = Rows::OfQuery(sql.clone());
                        let (format, path) = (format.clone(), path.clone());
                        tab.send(Command::Export { rows, table, format, path }, cx);
                    });
                })
            }
        }
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn controls(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let (data, idle) = (self.data(cx), !self.is_busy());
        let tab = cx.weak_entity();
        // DynamoDB would have to read the whole table to count its rows, which can cost a lot.
        let can_count = self.engine().can_sort();
        let pager = pager(&self.pages, &data.result, idle, can_count, cx, move |movement, window, cx| {
            let _ = tab.update(cx, |tab, cx| {
                let shown = &tab.data.read(cx).data(cx).result;
                match tab.pages.follow(movement, shown, cx) {
                    Some(offset) => tab.request(tab.page(offset, cx), window, cx),
                    None => tab.count(window, cx),
                }
            });
        });
        let tab = cx.weak_entity();
        let exports = export_menus(self.engine(), data, true, cx, move |target, window, cx| {
            let _ = tab.update(cx, |tab, cx| tab.export(target, window, cx));
        });
        let cancel = tinted_icon_button(IconName::Square, tr!("Cancel"), true, colors.danger, cx);
        let ddl = icon_button(IconName::FileCode, tr!("Show DDL"), true, cx).on_click(cx.listener(|tab, _, _, cx| {
            let kind = ObjectKind::Table(tab.info.kind);
            let object = DbObject { schema: tab.schema.clone(), name: tab.table.clone(), kind };
            cx.emit(Action::ShowDdl { source: tab.source.id, object, column: None });
        }));
        let edits = data.target.is_some().then(|| edit_buttons(&self.data, idle, window, cx));

        bottom_bar(cx)
            .child(pager)
            .child(toolbar_separator(cx))
            .children(edits)
            .child(exports)
            .when(self.is_busy(), |bar| {
                bar.child(spinner(cx)).child(cancel.on_click(cx.listener(|tab, _, _, _| tab.session.cancel())))
            })
            .child(totals(&self.data, cx))
            .children(notes(&self.data, window, cx))
            .when(self.source.read_only, |bar| bar.child(read_only_mark(cx)))
            .child(ddl)
            .child(view_options(&self.data, cx))
            .child(picture_toggles(&self.data, window, cx))
            .child(panel_toggles(&self.data, window, cx))
    }

    /// `WHERE` and `ORDER BY`, written as SQL and applied with Enter. MongoDB takes documents.
    fn filter_bar(&self, cx: &App) -> Div {
        let colors = palette(cx);
        let field = |field: &Entity<ClauseField>| {
            h_flex()
                .flex_1()
                .min_w_0()
                .gap(dp(8.))
                .child(div().text_color(colors.keyword).child(field.read(cx).label()))
                .child(div().flex_1().min_w_0().child(field.clone()))
        };
        toolbar(cx)
            .h(TOOLBAR_HEIGHT)
            .gap(dp(12.))
            .font_family(code_font(cx))
            .text_size(TEXT)
            .child(field(&self.filter))
            .child(field(&self.order))
    }
}

/// A lock, for data sources that must not be changed.
pub fn read_only_mark(cx: &App) -> impl IntoElement + use<> {
    let lock = Icon::new(IconName::Lock).size(dp(14.)).text_color(palette(cx).warning);
    div().id("read-only").tooltip(|window, cx| Tooltip::new(tr!("Read-only")).build(window, cx)).child(lock)
}

impl Render for TableTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let error = self.error.clone().map(|error| error_bar(error, cx));
        v_flex()
            .size_full()
            .child(self.filter_bar(cx))
            .children(error)
            .child(div().flex_1().min_h_0().w_full().child(self.data.clone()))
            .child(self.controls(window, cx))
    }
}
