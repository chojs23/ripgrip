//! A result of a query in a tab of its own, which stays while its console goes on. It starts with the rows that the
//! console has read. Only what the user asks for after that goes to the database, in a session of its own.

use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, SharedString, Subscription, Window,
    assets::IconName,
    component::{tooltip::Tooltip, v_flex},
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::{DataSource, ResultSet, may_change};

use crate::{
    action::Action,
    backend::{Command, Event, SessionHandle},
    journal::Journal,
    language::{counted, tr},
    pick_dialog::one_line,
    results::{ResultRequest, ResultView, answer, exported},
    table_tab::read_only_mark,
    tasks::{LongTask, Origin},
    theme::{TEXT, code_font, dp, palette},
    widgets::{icon_button, small_text, spinner, spoken, tinted_icon_button, toolbar},
    workspace::Workspace,
};

pub struct ResultTab {
    pub source: DataSource,
    /// The one that the result had in its console.
    name: SharedString,
    pub result: Entity<ResultView>,
    /// The schema and the name of the virtual view that has the query.
    pub view: Option<(String, String)>,
    workspace: Entity<Workspace>,
    session: SessionHandle,
    /// New settings that wait until the running statement is done.
    next_source: Option<DataSource>,
    /// What the session works on.
    task: Option<Entity<LongTask>>,
    _workspace_changed: Subscription,
}

impl EventEmitter<Action> for ResultTab {}

impl Focusable for ResultTab {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.result.read(cx).data.focus_handle(cx)
    }
}

impl ResultTab {
    /// Becomes the owner of the result.
    pub fn new(
        workspace: &Entity<Workspace>,
        source: DataSource,
        name: SharedString,
        result: Entity<ResultView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let owner = vec![
            cx.subscribe_in(&result, window, Self::on_request),
            cx.subscribe(&result, |_, _, action: &Action, cx| cx.emit(action.clone())),
        ];
        result.update(cx, |result, cx| {
            result.belong_to(owner);
            result.set_busy(false, cx);
            result.data.update(cx, |data, cx| {
                data.set_source(workspace, source.id);
                data.keep_colors(workspace, source.id, cx);
            });
        });
        let workspace_changed = cx.observe_in(workspace, window, |tab, workspace, window, cx| {
            if let Some(source) = workspace.read(cx).source(tab.source.id).filter(|source| **source != tab.source) {
                tab.next_source = Some(source.clone());
                tab.use_next_source(window, cx);
            }
            tab.follow_view(window, cx);
            tab.find_target(cx);
        });
        let backend = workspace.read(cx).backend.clone();
        // It connects with its first command.
        let session = backend.session(&source, window, cx, Self::on_event);
        session.send(Command::SetSchema(result.read(cx).schema.clone()));
        let tab = Self {
            session,
            workspace: workspace.clone(),
            source,
            name,
            result,
            view: None,
            next_source: None,
            task: None,
            _workspace_changed: workspace_changed,
        };
        tab.find_target(cx);
        tab
    }

    /// The rows of a virtual view, given with its schema and name.
    pub fn of_view(
        workspace: &Entity<Workspace>,
        source: DataSource,
        (schema, name): (String, String),
        sql: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let result = cx.new(|cx| {
            let rows = ResultSet::default();
            let mut result = ResultView::new(name.clone(), sql, true, source.engine, rows, window, cx);
            result.schema = Some(schema.clone());
            result
        });
        let tab = Self::new(workspace, source, name.clone().into(), result, window, cx);
        let mut tab = Self { view: Some((schema, name)), ..tab };
        tab.start_view(cx);
        tab
    }

    /// The same tab for another window.
    pub fn again(old: &Entity<Self>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Self { workspace, source, name, result, view, .. } = old.read(cx);
        let (workspace, source, name, result) = (workspace.clone(), source.clone(), name.clone(), result.clone());
        let view = view.clone();
        let result = cx.new(|cx| ResultView::again(&result, window, cx));
        Self { view, ..Self::new(&workspace, source, name, result, window, cx) }
    }

    pub fn title(&self) -> String {
        self.name.to_string()
    }

    /// What its session has done.
    pub fn journal(&self) -> Entity<Journal> {
        self.session.journal.clone()
    }

    /// Why closing this tab would lose something.
    pub fn unsaved(&self, cx: &App) -> Option<String> {
        let count = self.result.read(cx).data.read(cx).unsaved(cx);
        (count > 0)
            .then(|| tr!("{name}: {changes} not submitted.", name = self.name, changes = counted(count, "change")))
    }

    pub fn is_busy(&self) -> bool {
        self.task.is_some()
    }

    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.result.update(cx, |result, cx| result.reload(window, cx));
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.result.read(cx).data.clone();
        data.update(cx, |data, cx| data.submit(window, cx));
    }

    /// Loads the rows. What may change something waits for the user, as a tab also opens with the app.
    fn start_view(&mut self, cx: &mut Context<Self>) {
        let result = self.result.read(cx);
        if may_change(&result.sql, self.source.engine) {
            let problem = tr!("Not loaded, as this may change something each time").into();
            return self.result.update(cx, |result, cx| result.set_error(Some(problem), cx));
        }
        let command = result.page(0, true, cx);
        self.start(command, cx);
    }

    /// The user can have changed the query of the view.
    fn follow_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((schema, name)) = &self.view else { return };
        let sql = self.workspace.read(cx).virtual_view(self.source.id, schema, name).map(str::to_owned);
        if let Some(sql) = sql.filter(|sql| *sql != self.result.read(cx).sql) {
            self.result.update(cx, |result, cx| {
                result.change_query(sql);
                result.reload(window, cx);
            });
        }
    }

    /// The view has another schema or name now.
    pub fn move_view(&mut self, schema: String, name: String, cx: &mut Context<Self>) {
        self.name = name.clone().into();
        self.result.update(cx, |result, _| {
            (result.title, result.schema) = (name.clone(), Some(schema.clone()));
        });
        self.session.send(Command::SetSchema(Some(schema.clone())));
        self.view = Some((schema, name));
        cx.notify();
    }

    /// Finds out whether the rows can be edited, which changes with what is known about the database.
    fn find_target(&self, cx: &mut Context<Self>) {
        let catalog = self.workspace.read(cx).shared_catalog(self.source.id);
        self.result.update(cx, |result, cx| result.find_target(&self.source, catalog.as_deref(), cx));
    }

    fn use_next_source(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        if let Some(source) = self.next_source.take() {
            let backend = self.workspace.read(cx).backend.clone();
            self.session = backend.session_in(self.journal(), &source, window, cx, Self::on_event);
            self.session.send(Command::SetSchema(self.result.read(cx).schema.clone()));
            let old = std::mem::replace(&mut self.source, source);
            let data = self.result.read(cx).data.clone();
            data.update(cx, |data, cx| data.follow_source(&old, &self.source, cx));
            self.find_target(cx);
            cx.notify();
        }
    }

    // ------------------------------------------------------------------------
    // The session
    // ------------------------------------------------------------------------

    fn on_request(
        &mut self,
        result: &Entity<ResultView>,
        request: &ResultRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let command = answer(result, request, &self.source, &self.workspace, window, cx);
        if let Some(command) = command.filter(|_| !self.is_busy()) {
            self.start(command, cx);
        }
    }

    fn start(&mut self, command: Command, cx: &mut Context<Self>) {
        let tab = cx.weak_entity();
        let stop = move |cx: &mut App| {
            let _ = tab.update(cx, |tab, _| tab.session.cancel());
        };
        let title = format!("{} [{}]", self.name, self.source.title());
        self.task = Some(LongTask::start(title, Origin::Tab(cx.entity_id()), stop, cx));
        self.result.update(cx, |result, cx| {
            result.set_error(None, cx);
            result.set_busy(true, cx);
            result.lock(matches!(command, Command::Run { .. } | Command::Apply { .. }), cx);
        });
        self.session.send(command);
        cx.notify();
    }

    fn done(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(task) = self.task.take() {
            let error = self.result.read(cx).error().map(str::to_owned);
            LongTask::end(&task, error.as_deref(), cx);
        }
        self.result.update(cx, |result, cx| {
            result.set_busy(false, cx);
            result.lock(false, cx);
        });
        self.use_next_source(window, cx);
        cx.notify();
    }

    fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Finished(execution) => match execution.result {
                Ok((results, _)) => {
                    let Some(rows) = results.into_iter().next() else { return };
                    self.result.update(cx, |result, cx| result.replace(rows, cx));
                    self.find_target(cx);
                }
                Err(error) => {
                    if let Some(question) = Action::question(self.source.id, &error) {
                        cx.emit(question);
                    }
                    self.result.update(cx, |result, cx| result.set_error(Some(error.message), cx));
                }
            },
            Event::RunDone => self.done(window, cx),
            Event::Applied(result) => {
                let reload = self.result.update(cx, |view, cx| view.submitted(result, cx));
                self.done(window, cx);
                if let Some(command) = reload {
                    self.start(command, cx);
                }
            }
            Event::Outdated(cells) => {
                self.done(window, cx);
                self.result.update(cx, |view, cx| view.ask_about(cells, window, cx));
            }
            Event::Exported(result) => {
                self.done(window, cx);
                cx.emit(exported(result));
            }
            Event::Counted(total) => {
                self.done(window, cx);
                self.result.update(cx, |result, cx| result.counted(total, cx));
            }
            Event::Loading { table, rows } => {
                if let Some(task) = &self.task {
                    LongTask::set_progress(task, tr!("{table}: {rows}", table, rows = counted(rows, "row")), cx);
                }
            }
            // A result asks for nothing else.
            _ => {}
        }
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    /// Tells which query it is. The rows of a routine have none.
    fn head(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let sql: SharedString = self.result.read(cx).sql.clone().into();
        let shown = (!sql.is_empty()).then(|| {
            let sql = sql.clone();
            let line = spoken(one_line(&sql)).truncate().font_family(code_font(cx)).text_size(TEXT);
            line.tooltip(move |window, cx| Tooltip::new(sql.clone()).max_w(dp(480.)).build(window, cx))
        });
        let to_console = (!sql.is_empty()).then(|| {
            icon_button(IconName::SquareTerminal, tr!("Open in Console"), true, cx).on_click(cx.listener(
                move |tab, _, _, cx| cx.emit(Action::NewQuery { source: tab.source.id, sql: sql.to_string() }),
            ))
        });
        let cancel = tinted_icon_button(IconName::Square, tr!("Cancel"), true, colors.danger, cx);
        toolbar(cx)
            .flex_nowrap()
            .gap_x(dp(8.))
            .child(div().flex_1().min_w_0().pl(dp(4.)).children(shown))
            .when(self.is_busy(), |bar| {
                bar.child(spinner(cx)).child(cancel.on_click(cx.listener(|tab, _, _, _| tab.session.cancel())))
            })
            .when(self.source.read_only, |bar| bar.child(read_only_mark(cx)))
            .child(small_text(self.source.title(), colors.text_muted))
            .children(to_console)
    }
}

impl Render for ResultTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex().size_full().child(self.head(cx)).child(div().flex_1().min_h_0().w_full().child(self.result.clone()))
    }
}
