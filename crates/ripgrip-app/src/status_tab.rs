//! How a server is doing: some numbers, and lists such as what is running now.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, Role, Subscription, Task, Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{h_flex, v_flex},
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::{
    DataSource, Engine, Outcome, Result,
    status::{Fact, LOCKS, ListedSession, Measure, ServerStatus, StatusList, Stop},
};

use crate::{
    action::{Action, grouped, size_text, time_text},
    backend::{Command, Event, SessionHandle},
    grid::{GridEvent, GridModel as _},
    journal::Journal,
    language::{self, counted, tr},
    results::ResultView,
    stop_dialog::ask_to_stop,
    table_tab::read_only_mark,
    theme::{SMALL_TEXT, dp, palette},
    widgets::{error_bar, icon_button, small_text, speaks, spinner, tab, tinted_icon_button, toggle_button, toolbar},
    workspace::Workspace,
};

const PAUSE: Duration = Duration::from_secs(5);

/// It takes two answers to know how much happens in a second, so the second one comes soon.
const FIRST_PAUSE: Duration = Duration::from_secs(1);

/// A server needs a moment until a stopped session is gone from the list.
const STOP_PAUSE: Duration = Duration::from_millis(300);

pub struct StatusTab {
    pub source: DataSource,
    workspace: Entity<Workspace>,
    session: SessionHandle,
    facts: Vec<Fact>,
    /// When the facts have arrived.
    read_at: Option<Instant>,
    /// How often something happens in a second, by the name of its fact.
    rates: HashMap<&'static str, f64>,
    lists: Vec<List>,
    shown: usize,
    /// Ask again and again.
    is_live: bool,
    busy: bool,
    error: Option<String>,
    /// The user was asked for a password. The workspace tells when it is there.
    waits_for_password: bool,
    pause: Option<Task<()>>,
    focus: FocusHandle,
    _workspace_changed: Subscription,
}

struct List {
    name: &'static str,
    rows: Entity<ResultView>,
    /// Why there are no rows.
    problem: Option<String>,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<Action> for StatusTab {}

impl Focusable for StatusTab {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl StatusTab {
    pub fn new(workspace: &Entity<Workspace>, source: DataSource, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let backend = workspace.read(cx).backend.clone();
        let session = backend.session(&source, window, cx, Self::on_event);
        let follow = cx.observe_in(workspace, window, |tab, workspace, window, cx| {
            let workspace = workspace.read(cx);
            if let Some(source) = workspace.source(tab.source.id).filter(|source| **source != tab.source).cloned() {
                tab.session = workspace.backend.clone().session_in(tab.journal(), &source, window, cx, Self::on_event);
                tab.source = source;
                (tab.busy, tab.read_at) = (false, None);
                tab.reload(cx);
            } else if tab.waits_for_password {
                tab.reload(cx);
            }
        });
        let is_live = source.engine != Engine::DynamoDb;
        let mut tab = Self {
            source,
            workspace: workspace.clone(),
            session,
            facts: Vec::new(),
            read_at: None,
            rates: HashMap::new(),
            lists: Vec::new(),
            shown: 0,
            // DynamoDB counts its items every six hours, and each look takes a request for each table.
            is_live,
            busy: false,
            error: None,
            waits_for_password: false,
            pause: None,
            focus: cx.focus_handle(),
            _workspace_changed: follow,
        };
        tab.reload(cx);
        tab
    }

    /// What its session has done.
    pub fn journal(&self) -> Entity<Journal> {
        self.session.journal.clone()
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if !self.busy {
            (self.busy, self.error, self.pause) = (true, None, None);
            self.waits_for_password = false;
            self.session.send(Command::ReadStatus);
            cx.notify();
        }
    }

    fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        let result = match event {
            Event::Status(result) => result,
            Event::Stopped { stop, result } => return self.stopped(stop, result, cx),
            // Otherwise it would connect again right away.
            Event::Disconnected => {
                (self.is_live, self.pause) = (false, None);
                return cx.notify();
            }
            _ => return,
        };
        self.busy = false;
        match result {
            Ok(ServerStatus { facts, lists }) => {
                self.count_rates(&facts);
                self.facts = facts;
                self.show_lists(lists, window, cx);
            }
            Err(error) => {
                if let Some(secret) = error.missing_secret() {
                    self.waits_for_password = true;
                    cx.emit(Action::AskPassword(self.source.id, secret));
                }
                self.error = Some(error.message);
            }
        }
        cx.notify();
    }

    fn count_rates(&mut self, facts: &[Fact]) {
        let seconds = self.read_at.replace(Instant::now()).map(|before| before.elapsed().as_secs_f64());
        let total = |facts: &[Fact], name| {
            facts.iter().find_map(|fact| match fact.measure {
                Measure::Total(total) if fact.name == name => Some(total),
                _ => None,
            })
        };
        let rate = |fact: &Fact| {
            // After a restart, the server counts from the start.
            let more = total(facts, fact.name)?.checked_sub(total(&self.facts, fact.name)?)?;
            Some((fact.name, more as f64 / seconds.filter(|seconds| *seconds > 0.)?))
        };
        self.rates = facts.iter().filter_map(rate).collect();
    }

    fn show_lists(&mut self, lists: Vec<StatusList>, window: &mut Window, cx: &mut Context<Self>) {
        for (index, StatusList { name, rows, stops }) in lists.into_iter().enumerate() {
            if self.lists.len() == index {
                let rows = cx.new(|cx| ResultView::of_list(name, self.source.engine, window, cx));
                let grid = rows.read(cx).data.read(cx).grid.clone();
                let subscriptions = [
                    cx.subscribe(&rows, |_, _, action: &Action, cx| cx.emit(action.clone())),
                    // The buttons depend on what is selected.
                    cx.observe(&grid, |_, _, cx| cx.notify()),
                    cx.subscribe_in(&grid, window, |tab, _, event: &GridEvent, window, cx| {
                        if let GridEvent::Stop(stop) = event {
                            tab.ask_to_stop(*stop, window, cx);
                        }
                    }),
                ];
                self.lists.push(List { name, rows, problem: None, _subscriptions: subscriptions });
            }
            let stops = if self.source.read_only { &[] } else { stops };
            let (rows, problem) = match rows {
                Ok(rows) if name == LOCKS && rows.rows.is_empty() => {
                    (rows, Some(tr!("No session waits for a lock now").into()))
                }
                Ok(rows) => (rows, None),
                Err(error) => (Default::default(), Some(error.message)),
            };
            self.lists[index].problem = problem;
            self.lists[index].rows.update(cx, |view, cx| view.renew(rows, stops, cx));
        }
    }

    /// What can be done with the rows of the visible list.
    fn stops(&self, cx: &App) -> &'static [Stop] {
        let list = self.lists.get(self.shown).filter(|list| list.problem.is_none());
        list.map_or(&[], |list| list.rows.read(cx).data.read(cx).data(cx).stops())
    }

    /// The selected sessions that this can be done with.
    fn chosen(&self, stop: Stop, cx: &App) -> Vec<ListedSession> {
        if !self.stops(cx).contains(&stop) {
            return Vec::new();
        }
        let view = self.lists[self.shown].rows.read(cx).data.read(cx);
        let (data, rows) = (view.data(cx), view.grid.read(cx).selected_rows(cx));
        let read = |row| ListedSession::read(self.source.engine, data.columns(), |column| data.value(row, column));
        let sessions = rows.into_iter().flatten().filter_map(read);
        sessions.filter(|session| stop == Stop::Session || session.is_running).collect()
    }

    fn ask_to_stop(&mut self, stop: Stop, window: &mut Window, cx: &mut Context<Self>) {
        let sessions = self.chosen(stop, cx);
        if sessions.is_empty() {
            let reason = match stop {
                Stop::Query => tr!("This session runs nothing now"),
                Stop::Session => tr!("Sessions of the server cannot be stopped"),
            };
            return cx.emit(Action::info(reason));
        }
        let tab = cx.weak_entity();
        let (source, workspace) = (self.source.clone(), self.workspace.clone());
        ask_to_stop(&sessions.clone(), stop, &source, &workspace, window, cx, move |_, cx| {
            // The connection that has read the list also has to do this. A new one could lead to
            // another server of a cluster.
            let command = Command::Stop { sessions: sessions.clone(), stop };
            let _ = tab.update(cx, |tab, _| tab.session.send(command));
        });
    }

    fn stopped(&mut self, stop: Stop, result: Result<Outcome>, cx: &mut Context<Self>) {
        cx.emit(match result {
            Ok(Outcome { count, warning }) => {
                let text = match (stop, count) {
                    (Stop::Query, 1) => tr!("Query stopped").into(),
                    (Stop::Query, _) => tr!("{count} queries stopped", count),
                    (Stop::Session, _) => tr!("{sessions} disconnected", sessions = counted(count, "session")),
                };
                match warning {
                    Some(warning) => Action::error(format!("{text}. {}", language::message(&warning))),
                    None => Action::info(text),
                }
            }
            Err(error) => Action::error(error.message),
        });
        if !self.busy {
            self.wait(STOP_PAUSE, cx);
        }
    }

    /// Asks again after a while. Only a visible tab gets here, so one behind others leaves the
    /// server alone. So does one with an error: it would also ask for a password every time.
    fn go_on(&mut self, cx: &mut Context<Self>) {
        let Some(read_at) = self.read_at.filter(|_| !self.busy && self.pause.is_none() && self.error.is_none()) else {
            return;
        };
        let counts = self.facts.iter().any(|fact| matches!(fact.measure, Measure::Total(_)));
        let is_first = counts && self.rates.is_empty();
        if !is_first && !self.is_live {
            return;
        }
        let pause = if is_first { FIRST_PAUSE } else { PAUSE };
        self.wait(pause.saturating_sub(read_at.elapsed()), cx);
    }

    fn wait(&mut self, pause: Duration, cx: &mut Context<Self>) {
        let pause = cx.background_executor().timer(pause);
        self.pause = Some(cx.spawn(async move |tab, cx| {
            pause.await;
            let _ = tab.update(cx, |tab, cx| tab.reload(cx));
        }));
    }

    fn toggle_live(&mut self, cx: &mut Context<Self>) {
        self.is_live = !self.is_live;
        self.pause = None;
        cx.notify();
    }

    fn text(&self, fact: &Fact) -> String {
        match &fact.measure {
            Measure::Text(text) => language::message(text).into_owned(),
            Measure::Count(count) => grouped(*count),
            Measure::Bytes(bytes) => size_text(*bytes),
            Measure::Seconds(seconds) => time_text(*seconds),
            Measure::Percent(percent) => format!("{}%", language::tenths(*percent)),
            Measure::CountOf(count, most) => {
                tr!("{part} of {all}", part = grouped(*count), all = grouped(*most))
            }
            Measure::BytesOf(bytes, most) => {
                tr!("{part} of {all}", part = size_text(*bytes), all = size_text(*most))
            }
            Measure::Total(_) => match self.rates.get(fact.name) {
                Some(rate) if *rate < 10. => language::tenths(*rate),
                Some(rate) => grouped(rate.round() as u64),
                None => "…".into(),
            },
        }
    }
}

impl Render for StatusTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.go_on(cx);
        let colors = palette(cx);
        let reload = icon_button(IconName::RefreshCw, tr!("Reload"), !self.busy, cx);
        let live = toggle_button(IconName::Timer, tr!("Reload Every 5 Seconds"), self.is_live, cx);
        let cancel = tinted_icon_button(IconName::Square, tr!("Cancel"), true, colors.danger, cx);
        let bar = toolbar(cx)
            .child(reload.on_click(cx.listener(|tab, _, _, cx| tab.reload(cx))))
            .child(live.on_click(cx.listener(|tab, _, _, cx| tab.toggle_live(cx))))
            .when(self.busy, |bar| {
                bar.child(cancel.on_click(cx.listener(|tab, _, _, _| tab.session.cancel()))).child(spinner(cx))
            })
            .child(div().flex_1())
            .child(small_text(self.source.title(), colors.text_muted));

        let facts = self.facts.iter().enumerate().map(|(index, fact)| {
            let text = self.text(fact);
            let name = language::message(fact.name).into_owned();
            speaks(v_flex().id(("fact", index)), format!("{name}: {text}"))
                .test_support()
                .min_w(dp(130.))
                .px(dp(10.))
                .py(dp(6.))
                .rounded(dp(6.))
                .border_1()
                .border_color(colors.border)
                .child(div().text_size(SMALL_TEXT).text_color(colors.text_muted).child(name))
                .child(text)
        });
        let facts = h_flex().flex_none().flex_wrap().gap(dp(8.)).p(dp(10.)).children(facts);

        let tabs = self.lists.iter().enumerate().map(|(index, list)| {
            let selected = index == self.shown;
            // Somebody waits, which is worth a look even while another list is in front.
            let (icon, tint) = match list.name {
                LOCKS if list.problem.is_none() => (IconName::Lock, colors.warning),
                LOCKS => (IconName::Lock, colors.text_muted),
                _ => (IconName::Table, if selected { colors.accent } else { colors.text_muted }),
            };
            let choose = cx.listener(move |tab, _: &gpui_kit::ClickEvent, _, cx| {
                tab.shown = index;
                cx.notify();
            });
            tab(("list", index).into(), icon, tint, language::message(list.name).into_owned().into(), selected, cx)
                .on_click(choose)
        });
        let tabs = h_flex().id("lists").role(Role::TabList).flex_1().gap(dp(4.)).children(tabs);
        let stops = self.stops(cx).iter().map(|stop| {
            let (icon, label) = match stop {
                Stop::Query => (IconName::Ban, tr!("Stop Query")),
                Stop::Session => (IconName::Unplug, tr!("Disconnect Session")),
            };
            let button = icon_button(icon, label, !self.chosen(*stop, cx).is_empty(), cx);
            button.on_click(cx.listener(|tab, _, window, cx| tab.ask_to_stop(*stop, window, cx)))
        });
        let stops = h_flex().gap(dp(4.)).children(stops);
        let lock = self.source.read_only.then(|| read_only_mark(cx));
        let tabs = toolbar(cx).border_t_1().child(tabs).child(stops).children(lock);
        let list = self.lists.get(self.shown).map(|list| match &list.problem {
            Some(problem) => {
                let text = div().max_w(dp(460.)).text_center().child(small_text(problem.clone(), colors.text_muted));
                h_flex().size_full().justify_center().child(text).into_any_element()
            }
            None => list.rows.clone().into_any_element(),
        });
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .child(bar)
            .children(self.error.clone().map(|error| error_bar(error, cx)))
            .child(facts)
            .when(!self.lists.is_empty(), |tab| tab.child(tabs))
            .child(div().flex_1().min_h_0().w_full().children(list))
    }
}
