//! Runs a routine of PostgreSQL step by step.

use std::{collections::HashSet, rc::Rc, time::SystemTime};

use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, MouseButton, MouseDownEvent, Subscription, Task,
    Window,
    assets::IconName,
    component::{
        Sizable as _, Size,
        checkbox::Checkbox,
        h_flex,
        input::{InputEvent, InputState},
        resizable::{h_resizable, resizable_panel, v_resizable},
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    px,
};
use ripgrip_db::{
    Column, DataSource, DbObject, Result, ResultSet, Value, ValueKind,
    debugger::{Breakpoint, Ending, Launch, Pause, Step, Subject, Subjects, Variable},
    template,
};
use ripgrip_sql::{Bound, split};

use crate::{
    action::Action,
    backend::{DebugHandle, Order, Report},
    concerns::agree,
    data_view::DataView,
    editor::{Places, SqlEditor},
    journal::Journal,
    language::{self, counted, tr},
    log_lines::LogKind,
    output::{Output, Pane},
    parameters::{Answers, ParameterDialog},
    results::ResultView,
    settings,
    table_data::{Arrangement, TableData},
    theme::{SMALL_TEXT, dp, palette},
    widgets::{
        error_bar, icon_button, small_text, spinner, spoken, text_field, tinted_icon_button, toolbar, toolbar_separator,
    },
    workspace::Workspace,
};

/// What the user can do with the routine of the tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = app, no_json)]
pub enum Debug {
    /// Starts it, or goes on to the next breakpoint.
    Resume,
    StepOver,
    StepInto,
    StepOut,
    RunToCaret,
    Stop,
    ToggleBreakpoint,
}

pub struct DebugTab {
    pub source: DataSource,
    pub object: DbObject,
    workspace: Entity<Workspace>,
    focus: FocusHandle,
    /// The SQL that gets to the routine.
    call: Entity<SqlEditor>,
    /// Shows the routine, or another one that it calls.
    code: Entity<SqlEditor>,
    /// What the calls and the routine say. The connection of the debugger is not a session.
    pub journal: Entity<Journal>,
    pub output: Entity<Output>,
    variables: Entity<DataView>,
    frames: Entity<DataView>,
    /// SQL for a new value of the selected variable.
    value: Entity<InputState>,
    /// The variable that `value` is for.
    selected: Option<Variable>,
    /// `None` until the server has said that it can be debugged.
    subject: Option<Rc<Subject>>,
    /// Those of the routines that it calls, once it has been there.
    others: Subjects,
    /// The routine in `code`.
    shown: Option<u32>,
    breakpoints: HashSet<Breakpoint>,
    rolls_back: bool,
    answers: Answers,
    run: Option<Run>,
    loading: Option<Task<()>>,
    error: Option<String>,
    /// The user was asked for a password. The workspace tells when it is there.
    waits_for_password: bool,
    _subscriptions: Vec<Subscription>,
}

struct Run {
    handle: DebugHandle,
    /// `None` while the routine is running.
    pause: Option<Waiting>,
    is_stopping: bool,
}

struct Waiting {
    pause: Pause,
    /// The one that the user looks at.
    frame: usize,
}

impl EventEmitter<Action> for DebugTab {}

impl Focusable for DebugTab {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl DebugTab {
    pub fn new(
        workspace: &Entity<Workspace>,
        source: DataSource,
        object: DbObject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let engine = source.engine;
        let call = template::call(engine, workspace.read(cx).catalog(source.id), &object).unwrap_or_default();
        let call = cx.new(|cx| SqlEditor::new(call, source.id, engine, workspace, window, cx));
        let code = cx.new(|cx| SqlEditor::viewer(source.id, engine, workspace, window, cx));
        let [variables, frames] = ["variables", "frames"]
            .map(|name| cx.new(|cx| DataView::new(TableData::default(), engine, name, window, cx)));
        let value = cx.new(|cx| InputState::new(window, cx));
        settings::hint(&value, || tr!("New value, as SQL"), window, cx);
        let _subscriptions = vec![
            cx.subscribe(&call, |_, _, action: &Action, cx| cx.emit(action.clone())),
            cx.subscribe(&code, |_, _, action: &Action, cx| cx.emit(action.clone())),
            cx.subscribe_in(&value, window, |tab, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    tab.set_variable(window, cx);
                }
            }),
            cx.observe_in(&variables, window, |tab, _, window, cx| tab.follow_variable(window, cx)),
            cx.observe_in(&frames, window, |tab, _, window, cx| tab.follow_frame(window, cx)),
            cx.observe_in(workspace, window, |tab, workspace, window, cx| {
                if let Some(source) = workspace.read(cx).source(tab.source.id) {
                    tab.source = source.clone();
                }
                if tab.waits_for_password {
                    tab.load(window, cx);
                }
            }),
        ];
        let mut tab = Self {
            source,
            object,
            workspace: workspace.clone(),
            focus: cx.focus_handle(),
            call,
            code,
            journal: cx.new(Journal::new),
            output: cx.new(|_| Output::default()),
            variables,
            frames,
            value,
            selected: None,
            subject: None,
            others: Subjects::default(),
            shown: None,
            breakpoints: HashSet::new(),
            // A mistake while looking for mistakes should not change the data.
            rolls_back: true,
            answers: Answers::default(),
            run: None,
            loading: None,
            error: None,
            waits_for_password: false,
            _subscriptions,
        };
        tab.load(window, cx);
        tab
    }

    pub fn title(&self) -> String {
        tr!("Debug {name}", name = self.object.name)
    }

    /// Whether a run would end with the tab.
    pub fn is_running(&self) -> bool {
        self.run.is_some()
    }

    /// Reads the text of the routine, which someone may have changed.
    pub fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.run.is_some() {
            return;
        }
        (self.error, self.waits_for_password) = (None, false);
        let job = self.workspace.read(cx).backend.debug_subject(&self.source, &self.object);
        self.loading = Some(cx.spawn_in(window, async move |tab, cx| {
            if let Ok(result) = job.await {
                let _ = tab.update_in(cx, |tab, window, cx| tab.loaded(result, window, cx));
            }
        }));
        cx.notify();
    }

    fn loaded(&mut self, result: Result<Subject>, window: &mut Window, cx: &mut Context<Self>) {
        self.loading = None;
        cx.notify();
        let subject = match result {
            Ok(subject) => subject,
            Err(error) => {
                if let Some(secret) = error.missing_secret() {
                    self.waits_for_password = true;
                    cx.emit(Action::AskPassword(self.source.id, secret));
                }
                return self.error = Some(error.message);
            }
        };
        // Nobody can call it. The user knows what sets the trigger off.
        if subject.is_for_trigger && self.subject.is_none() {
            self.call.update(cx, |call, cx| call.set_text(String::new(), window, cx));
        }
        // The old lines mean something else in a new text.
        self.breakpoints.retain(|place| {
            place.routine != subject.id || subject.stop_near(subject.line_of(*place)) == Some(subject.line_of(*place))
        });
        self.others.clear();
        self.shown = None;
        let place = Breakpoint { routine: subject.id, line: 0 };
        self.subject = Some(Rc::new(subject));
        self.show(place, false, window, cx);
    }

    fn subject(&self, routine: u32) -> Option<&Subject> {
        let own = self.subject.as_deref().filter(|subject| subject.id == routine);
        own.or_else(|| self.others.get(&routine).map(|subject| &**subject))
    }

    /// Shows the text around a place.
    fn show(&mut self, place: Breakpoint, is_current: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(subject) = self.subject(place.routine) else { return };
        let current = is_current.then(|| subject.line_of(place));
        if self.shown != Some(place.routine) {
            let ddl = subject.ddl.clone();
            self.code.update(cx, |code, cx| code.set_text(ddl, window, cx));
            self.shown = Some(place.routine);
        }
        self.mark(current, cx);
    }

    fn mark(&self, current: Option<usize>, cx: &mut Context<Self>) {
        let Some(subject) = self.shown.and_then(|routine| self.subject(routine)) else { return };
        let own = self.breakpoints.iter().filter(|place| place.routine == subject.id);
        let places = Places { breakpoints: own.map(|place| subject.line_of(*place)).collect(), current };
        self.code.update(cx, |code, cx| code.show_places(places, cx));
    }

    /// The line of the shown text where the routine waits.
    fn current_line(&self) -> Option<usize> {
        let Waiting { pause, frame } = self.run.as_ref()?.pause.as_ref()?;
        let place = pause.frames[*frame].place;
        (self.shown == Some(place.routine))
            .then(|| self.subject(place.routine).map(|subject| subject.line_of(place)))?
    }

    // ------------------------------------------------------------------------
    // What the user does
    // ------------------------------------------------------------------------

    pub fn debug(&mut self, command: Debug, window: &mut Window, cx: &mut Context<Self>) {
        let caret = self.code.read(cx).line_at_caret(cx).number;
        match command {
            Debug::Resume if self.run.is_none() => self.start(window, cx),
            Debug::Resume => self.go(Step::Resume, cx),
            Debug::StepOver => self.go(Step::Over, cx),
            Debug::StepInto => self.go(Step::Into, cx),
            Debug::StepOut => self.go(Step::Out, cx),
            Debug::RunToCaret => {
                if let Some(place) = self.stop_near(caret, cx) {
                    self.go(Step::To(place), cx);
                }
            }
            Debug::Stop => self.stop(cx),
            Debug::ToggleBreakpoint => self.toggle_breakpoint(caret, cx),
        }
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.run.is_some() || self.subject.is_none() {
            return;
        }
        let text = self.call.read(cx).text(cx);
        let statements = split(&text, self.source.engine.dialect()).into_iter();
        let statements: Vec<String> = statements.map(|statement| text[statement.range].to_owned()).collect();
        if statements.is_empty() {
            self.error = Some(tr!("Write the SQL that calls the routine").into());
            return cx.notify();
        }
        let tab = cx.weak_entity();
        let on_bound = Rc::new(move |bound: Vec<Bound>, answers: Answers, window: &mut Window, cx: &mut App| {
            let (tab, calls) = (tab.clone(), bound.into_iter().map(|bound| bound.sql).collect::<Vec<_>>());
            // Without parameters this is called while the tab is still busy here.
            window.defer(cx, move |window, cx| {
                let _ = tab.update(cx, |tab, cx| {
                    tab.answers.extend(answers);
                    let run = calls.clone();
                    tab.agree(&calls, window, cx, move |tab, window, cx| tab.launch(run.clone(), window, cx));
                });
            });
        });
        ParameterDialog::open(statements, self.answers.clone(), &self.source, &self.workspace, on_bound, window, cx);
    }

    /// Goes on with what runs this SQL, after a question if its changes stay and the data source asks before them.
    fn agree(
        &mut self,
        sql: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let source = self.source.clone();
        agree(self, if self.rolls_back { &[] } else { sql }, &source, window, cx, then);
    }

    fn launch(&mut self, calls: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(subject) = self.subject.clone().filter(|_| self.run.is_none()) else { return };
        self.output.update(cx, |output, cx| output.clear(cx));
        let (lines, source) = (self.journal.read(cx).lines.clone(), &self.source);
        lines.update(cx, |lines, cx| {
            let title = source.title();
            calls.iter().for_each(|call| lines.add_statement(SystemTime::now(), &title, call, source.engine, cx));
            lines.scroll_to_end(cx);
        });
        cx.emit(Action::ShowOutput);
        let breakpoints = self.breakpoints.iter().copied().collect();
        let launch = Launch { routine: subject.id, calls, breakpoints, rolls_back: self.rolls_back };
        let backend = self.workspace.read(cx).backend.clone();
        let handle = backend.debug(&self.source, launch, window, cx, Self::on_report);
        self.run = Some(Run { handle, pause: None, is_stopping: false });
        self.error = None;
        cx.notify();
    }

    /// Goes on, if the routine waits.
    fn go(&mut self, step: Step, cx: &mut Context<Self>) {
        if let Some(run) = &mut self.run
            && run.pause.take().is_some()
        {
            run.handle.send(Order::Go(step));
            self.error = None;
            self.mark(None, cx);
            cx.notify();
        }
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = &mut self.run {
            run.is_stopping = true;
            run.handle.send(Order::Stop);
            cx.notify();
        }
    }

    /// The first place from this line on where the shown routine can stop.
    fn stop_near(&self, line: usize, cx: &mut Context<Self>) -> Option<Breakpoint> {
        let subject = self.subject(self.shown?)?;
        let place = subject.stop_near(line).map(|line| subject.breakpoint(line));
        if place.is_none() {
            cx.emit(Action::error(tr!("The routine never stops from this line on")));
        }
        place
    }

    fn toggle_breakpoint(&mut self, line: usize, cx: &mut Context<Self>) {
        let Some(place) = self.stop_near(line, cx) else { return };
        let is_on = !self.breakpoints.remove(&place) && self.breakpoints.insert(place);
        if let Some(run) = &self.run {
            run.handle.send(Order::SetBreakpoint(place, is_on));
        }
        self.mark(self.current_line(), cx);
        cx.notify();
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.button == MouseButton::Left
            && let Some(line) = self.code.read(cx).line_beside(event.position, cx)
        {
            // It would select the line.
            cx.stop_propagation();
            self.toggle_breakpoint(line, cx);
        }
    }

    /// Puts the value of the variable that was selected now into the field.
    fn follow_variable(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let row = self.variables.read(cx).grid.read(cx).current(cx).map(|(row, _)| row);
        let shown = self.run.as_ref().and_then(|run| run.pause.as_ref()).map(|waiting| &waiting.pause.variables);
        let variable = row.zip(shown).and_then(|(row, variables)| variables.get(row));
        if self.selected.as_ref() != variable {
            self.selected = variable.cloned();
            let value = variable.map(Variable::sql).unwrap_or_default();
            self.value.update(cx, |field, cx| field.set_value(value, window, cx));
        }
    }

    fn set_variable(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.value.read(cx).value().trim().to_owned();
        let Some(variable) = self.selected.clone().filter(|_| !value.is_empty()) else { return };
        self.agree(&[format!("SELECT {value}")], window, cx, move |tab, _, _| {
            if let Some(run) = &tab.run {
                run.handle.send(Order::SetVariable(variable.clone(), value.clone()));
            }
        });
    }

    /// Shows the frame that was selected now.
    fn follow_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let row = self.frames.read(cx).grid.read(cx).current(cx).map(|(row, _)| row);
        let Some(run) = &mut self.run else { return };
        let Some(waiting) = &mut run.pause else { return };
        if let Some(row) = row.filter(|row| *row != waiting.frame && *row < waiting.pause.frames.len()) {
            waiting.frame = row;
            run.handle.send(Order::Look(row));
            let place = waiting.pause.frames[row].place;
            self.show(place, true, window, cx);
            cx.notify();
        }
    }

    // ------------------------------------------------------------------------
    // What the server says
    // ------------------------------------------------------------------------

    fn on_report(&mut self, report: Report, window: &mut Window, cx: &mut Context<Self>) {
        match report {
            Report::Paused(mut pause, subjects) => {
                self.say(LogKind::Info, &std::mem::take(&mut pause.messages), cx);
                self.others = subjects;
                let (frames, variables) = (self.rows_of_frames(&pause), pause.variables.clone());
                let place = pause.frames[0].place;
                if let Some(run) = &mut self.run {
                    run.pause = Some(Waiting { pause, frame: 0 });
                }
                self.fill(&self.frames, frames, cx);
                self.frames.read(cx).grid.clone().update(cx, |grid, cx| grid.select(0, 0, window, cx));
                self.show(place, true, window, cx);
                self.show_variables(variables, window, cx);
            }
            Report::Variables(variables) => {
                self.error = None;
                self.show_variables(variables, window, cx);
            }
            Report::Refused(error) => self.error = Some(error.message),
            Report::Ended(ending) => self.ended(ending, window, cx),
        }
        cx.notify();
    }

    fn say(&self, kind: LogKind, messages: &[String], cx: &mut Context<Self>) {
        self.journal.read(cx).lines.clone().update(cx, |lines, cx| {
            messages.iter().for_each(|message| lines.add(SystemTime::now(), kind, message, cx));
        });
    }

    fn rows_of_frames(&self, pause: &Pause) -> ResultSet {
        let columns = vec![column("routine", ValueKind::Text), column("line", ValueKind::Number)];
        let row = |frame: &ripgrip_db::debugger::Frame| {
            let line = self.subject(frame.place.routine).map_or(0, |subject| subject.line_of(frame.place));
            vec![Value::Text(frame.name.clone()), Value::Number((line + 1).to_string())]
        };
        ResultSet { columns, rows: pause.frames.iter().map(row).collect(), ..ResultSet::default() }
    }

    fn show_variables(&mut self, variables: Vec<Variable>, window: &mut Window, cx: &mut Context<Self>) {
        let columns = ["name", "value", "type"].map(|name| column(name, ValueKind::Text)).to_vec();
        let row =
            |own: &Variable| [&own.name, &own.value, &own.type_name].map(|text| Value::Text(text.clone())).to_vec();
        let rows = variables.iter().map(row).collect();
        if let Some(waiting) = self.run.as_mut().and_then(|run| run.pause.as_mut()) {
            waiting.pause.variables = variables;
        }
        self.fill(&self.variables, ResultSet { columns, rows, ..ResultSet::default() }, cx);
        self.follow_variable(window, cx);
    }

    fn fill(&self, view: &Entity<DataView>, rows: ResultSet, cx: &mut Context<Self>) {
        view.update(cx, |view, cx| view.replace(TableData::of_query(rows, Arrangement::default()), true, cx));
    }

    fn ended(&mut self, ending: Ending, window: &mut Window, cx: &mut Context<Self>) {
        let was_stopped = self.run.take().is_some_and(|run| run.is_stopping);
        self.say(LogKind::Info, &ending.messages, cx);
        let (kind, text) = match ending.result {
            Err(_) if was_stopped => (LogKind::Info, tr!("Stopped").to_owned()),
            Err(error) => {
                if let Some(secret) = error.missing_secret() {
                    cx.emit(Action::AskPassword(self.source.id, secret));
                }
                (LogKind::Error, error.message)
            }
            Ok(_) if !ending.is_reached => (LogKind::Error, tr!("The SQL did not call the routine").to_owned()),
            Ok(None) => (LogKind::Info, tr!("The routine has ended").to_owned()),
            Ok(Some(result)) => {
                let count = counted(result.rows.len(), "row");
                let (name, engine) = (self.object.name.clone(), self.source.engine);
                let view = cx.new(|cx| ResultView::new(name, String::new(), false, engine, result, window, cx));
                let owner = vec![cx.subscribe(&view, |_, _, action: &Action, cx| cx.emit(action.clone()))];
                view.update(cx, |view, _| view.belong_to(owner));
                self.output.update(cx, |output, cx| output.add(Pane::Result(view), None, cx));
                (LogKind::Info, tr!("The routine has ended with {rows}", rows = count))
            }
        };
        self.say(kind, &[text], cx);
        for view in [&self.frames, &self.variables] {
            self.fill(view, ResultSet::default(), cx);
        }
        if let Some(subject) = &self.subject {
            self.show(Breakpoint { routine: subject.id, line: 0 }, false, window, cx);
        }
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let is_waiting = self.run.as_ref().is_some_and(|run| run.pause.is_some() && !run.is_stopping);
        let button = |icon, label, enabled, command, cx: &mut Context<Self>| {
            icon_button(icon, label, enabled, cx)
                .on_click(cx.listener(move |tab, _, window, cx| tab.debug(command, window, cx)))
        };
        let start = match &self.run {
            None => {
                let can_start = self.subject.is_some() && !self.source.read_only;
                button(IconName::BugPlay, tr!("Start Debugging"), can_start, Debug::Resume, cx)
            }
            Some(_) => button(IconName::Play, tr!("Resume"), is_waiting, Debug::Resume, cx),
        };
        let can_stop = self.run.as_ref().is_some_and(|run| !run.is_stopping);
        let stop = tinted_icon_button(IconName::Square, tr!("Stop Debugging"), can_stop, colors.danger, cx)
            .on_click(cx.listener(|tab, _, _, cx| tab.stop(cx)));
        let state = match &self.run {
            None => None,
            Some(run) if run.is_stopping => Some(tr!("Stopping…").to_owned()),
            Some(run) => Some(match (&run.pause, self.current_line()) {
                (Some(_), Some(line)) => tr!("Waits in line {line}", line = line + 1),
                _ => tr!("Running…").to_owned(),
            }),
        };
        let undo = Checkbox::new("rolls-back")
            .label(tr!("Undo the changes at the end"))
            .checked(self.rolls_back)
            .on_change(cx.listener(|tab, on: &bool, _, cx| {
                tab.rolls_back = *on;
                cx.notify();
            }));
        let is_busy = self.loading.is_some() || self.run.is_some() && !is_waiting;
        toolbar(cx)
            .child(start)
            .child(button(IconName::RedoDot, tr!("Step Over"), is_waiting, Debug::StepOver, cx))
            .child(button(IconName::ArrowDownToDot, tr!("Step Into"), is_waiting, Debug::StepInto, cx))
            .child(button(IconName::ArrowUpFromDot, tr!("Step Out"), is_waiting, Debug::StepOut, cx))
            .child(button(IconName::TextCursorInput, tr!("Run to Caret"), is_waiting, Debug::RunToCaret, cx))
            .child(stop)
            .child(toolbar_separator(cx))
            .child(button(
                IconName::CircleDot,
                tr!("Toggle Breakpoint"),
                self.subject.is_some(),
                Debug::ToggleBreakpoint,
                cx,
            ))
            .child(toolbar_separator(cx))
            .when(self.run.is_none(), |bar| bar.child(undo))
            .children(state.map(|state| small_text(state, colors.text_muted)))
            .when(is_busy, |bar| bar.child(spinner(cx)))
            .child(div().flex_1())
            .child(small_text(self.source.title(), colors.text_muted))
    }

    fn sides(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let titled = |title, view: &Entity<DataView>| {
            v_flex()
                .size_full()
                .child(toolbar(cx).child(small_text(title, colors.text_muted)))
                .child(div().flex_1().min_h_0().child(view.clone()))
        };
        let field = self.selected.as_ref().map(|variable| {
            let label = tr!("New value of {name}", name = variable.name);
            let set = icon_button(IconName::Check, tr!("Set Value"), true, cx)
                .on_click(cx.listener(|tab, _, window, cx| tab.set_variable(window, cx)));
            toolbar(cx)
                .border_t_1()
                .border_b_0()
                .child(small_text(variable.name.clone(), colors.text_muted))
                .child(div().flex_1().min_w_0().child(text_field(&self.value).aria_label(label).with_size(Size::Small)))
                .child(set)
        });
        let variables = titled(tr!("Variables"), &self.variables).children(field);
        let frames = titled(tr!("Call Stack"), &self.frames);
        let panels = v_resizable("debug-sides")
            .child(resizable_panel().size_range(px(120.)..px(2000.)).child(variables))
            .child(resizable_panel().size(px(150.)).size_range(px(80.)..px(1000.)).child(frames));
        let side = div().size_full().border_l_1().border_color(colors.border);
        if self.run.is_some() {
            return side.child(panels);
        }
        let hint = tr!("Click beside a line to set a breakpoint");
        let hint = div()
            .max_w(dp(240.))
            .text_center()
            .text_size(SMALL_TEXT)
            .text_color(colors.text_faint)
            .whitespace_normal()
            .child(spoken(hint));
        side.child(h_flex().size_full().justify_center().child(hint))
    }
}

fn column(name: &str, kind: ValueKind) -> Column {
    Column { name: name.to_owned(), type_name: String::new(), kind, origin: None }
}

impl Render for DebugTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let hint = match self.subject.as_ref().is_some_and(|subject| subject.is_for_trigger) {
            true => tr!("SQL that fires the trigger"),
            false => tr!("SQL that calls the routine"),
        };
        let call = v_flex()
            .flex_none()
            .border_b_1()
            .border_color(colors.border)
            .child(div().px(dp(10.)).pt(dp(6.)).child(small_text(hint, colors.text_muted)))
            .child(div().h(dp(76.)).child(self.call.clone()));
        let code = div().size_full().capture_any_mouse_down(cx.listener(Self::on_mouse_down)).child(self.code.clone());
        let code = v_flex().size_full().child(call).child(div().flex_1().min_h_0().child(code));
        let panels = h_resizable("debug-split")
            .child(resizable_panel().size_range(px(260.)..px(4000.)).child(code))
            .child(resizable_panel().size(px(340.)).size_range(px(180.)..px(1200.)).child(self.sides(cx)));
        let error = self.error.as_deref().map(|error| error_bar(language::message(error).into_owned(), cx));
        v_flex()
            .track_focus(&self.focus)
            .size_full()
            .child(self.bar(cx))
            .children(error)
            .child(div().flex_1().min_h_0().w_full().child(panels))
    }
}
