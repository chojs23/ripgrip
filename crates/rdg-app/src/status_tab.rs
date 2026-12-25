//! How a server is doing: some numbers, and lists such as what is running now.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, Role, SharedString, Subscription, Task, Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{h_flex, v_flex},
    div,
    prelude::{FluentBuilder as _, *},
    px,
};
use rdg_db::{
    DataSource,
    status::{Fact, Measure, ServerStatus, StatusList},
};

use crate::{
    action::{Action, grouped, size_text, time_text},
    backend::{Command, Event, SessionHandle},
    results::ResultView,
    theme::palette,
    widgets::{error_bar, icon_button, small_text, spinner, tab, tinted_icon_button, toggle_button, toolbar},
    workspace::Workspace,
};

const PAUSE: Duration = Duration::from_secs(5);

/// It takes two answers to know how much happens in a second, so the second one comes soon.
const FIRST_PAUSE: Duration = Duration::from_secs(1);

pub struct StatusTab {
    pub source: DataSource,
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
                tab.session = workspace.backend.clone().session(&source, window, cx, Self::on_event);
                tab.source = source;
                (tab.busy, tab.read_at) = (false, None);
                tab.reload(cx);
            } else if tab.waits_for_password {
                tab.reload(cx);
            }
        });
        let mut tab = Self {
            source,
            session,
            facts: Vec::new(),
            read_at: None,
            rates: HashMap::new(),
            lists: Vec::new(),
            shown: 0,
            is_live: true,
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

    pub fn title(&self) -> String {
        format!("{} Status", self.source.title())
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
        let Event::Status(result) = event else { return };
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
        for (index, StatusList { name, rows }) in lists.into_iter().enumerate() {
            let (rows, problem) = match rows {
                Ok(rows) => (rows, None),
                Err(error) => (Default::default(), Some(error.message)),
            };
            match self.lists.get_mut(index) {
                Some(list) => {
                    list.problem = problem;
                    list.rows.update(cx, |view, cx| view.replace(rows, cx));
                }
                None => {
                    let engine = self.source.engine;
                    let rows = cx.new(|cx| ResultView::of_list(name, engine, rows, window, cx));
                    cx.subscribe(&rows, |_, _, action: &Action, cx| cx.emit(action.clone())).detach();
                    self.lists.push(List { name, rows, problem });
                }
            }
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
        let pause = cx.background_executor().timer(pause.saturating_sub(read_at.elapsed()));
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
            Measure::Text(text) => text.clone(),
            Measure::Count(count) => grouped(*count),
            Measure::Bytes(bytes) => size_text(*bytes),
            Measure::Seconds(seconds) => time_text(*seconds),
            Measure::Percent(percent) => format!("{percent:.1}%"),
            Measure::CountOf(count, most) => format!("{} of {}", grouped(*count), grouped(*most)),
            Measure::BytesOf(bytes, most) => format!("{} of {}", size_text(*bytes), size_text(*most)),
            Measure::Total(_) => match self.rates.get(fact.name) {
                Some(rate) if *rate < 10. => format!("{rate:.1}"),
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
        let reload = icon_button(IconName::RefreshCw, "Reload", !self.busy, cx);
        let live = toggle_button(IconName::Timer, "Reload Every 5 Seconds", self.is_live, cx);
        let cancel = tinted_icon_button(IconName::Square, "Cancel", true, colors.danger, cx);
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
            v_flex()
                .id(("fact", index))
                .aria_label(SharedString::from(format!("{}: {text}", fact.name)))
                .test_support()
                .min_w(px(130.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(6.))
                .border_1()
                .border_color(colors.border)
                .child(small_text(fact.name, colors.text_muted))
                .child(text)
        });
        let facts = h_flex().flex_none().flex_wrap().gap(px(8.)).p(px(10.)).children(facts);

        let tabs = self.lists.iter().enumerate().map(|(index, list)| {
            let selected = index == self.shown;
            let tint = if selected { colors.accent } else { colors.text_muted };
            let choose = cx.listener(move |tab, _: &gpui_kit::ClickEvent, _, cx| {
                tab.shown = index;
                cx.notify();
            });
            tab(("list", index).into(), IconName::Table, tint, list.name.into(), selected, cx).on_click(choose)
        });
        let tabs = toolbar(cx).id("lists").role(Role::TabList).border_t_1().children(tabs);
        let list = self.lists.get(self.shown).map(|list| match &list.problem {
            Some(problem) => {
                let text = div().max_w(px(460.)).text_center().child(small_text(problem.clone(), colors.text_muted));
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
