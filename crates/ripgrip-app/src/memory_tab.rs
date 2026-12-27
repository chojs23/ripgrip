//! Which keys of a Redis database take the memory.

use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, Role, Subscription, Window,
    assets::IconName,
    component::{Disableable as _, Sizable as _, button::Button, h_flex, v_flex},
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::{
    DataSource, ResultSet, Value,
    key_memory::{KeyMemory, MOST_KEYS, MemoryList},
    keys::KeyKind,
};

use crate::{
    action::{Action, grouped, size_text},
    backend::{Command, Event, SessionHandle},
    grid::GridModel as _,
    journal::Journal,
    language::{self, counted, tr},
    results::ResultView,
    theme::{SMALL_TEXT, dp, palette},
    widgets::{error_bar, help, icon_button, small_text, spinner, tab, text_button, tinted_icon_button, toolbar},
    workspace::Workspace,
};

pub struct MemoryTab {
    pub source: DataSource,
    session: SessionHandle,
    memory: KeyMemory,
    /// How many keys to measure before asking the user.
    most: u64,
    lists: Vec<(MemoryList, Entity<ResultView>)>,
    shown: usize,
    state: State,
    error: Option<String>,
    /// The user was asked for a password. The workspace tells when it is there.
    waits_for_password: bool,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Measuring,
    /// The user does not want more, but the server still has to answer.
    Stopping,
    Idle,
}

impl EventEmitter<Action> for MemoryTab {}

impl Focusable for MemoryTab {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl MemoryTab {
    pub fn new(workspace: &Entity<Workspace>, source: DataSource, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let session = workspace.read(cx).backend.clone().session(&source, window, cx, Self::on_event);
        let mut subscriptions = vec![cx.observe_in(workspace, window, |tab, workspace, window, cx| {
            let workspace = workspace.read(cx);
            if let Some(source) = workspace.source(tab.source.id).filter(|source| **source != tab.source).cloned() {
                tab.session = workspace.backend.clone().session_in(tab.journal(), &source, window, cx, Self::on_event);
                (tab.source, tab.state) = (source, State::Idle);
                cx.notify();
            }
            if std::mem::take(&mut tab.waits_for_password) {
                tab.measure(cx);
            }
        })];
        let lists = MemoryList::ALL.map(|list| {
            let rows = cx.new(|cx| ResultView::of_list(list.name(), source.engine, window, cx));
            let grid = rows.read(cx).data.read(cx).grid.clone();
            subscriptions.push(cx.subscribe(&rows, |_, _, action: &Action, cx| cx.emit(action.clone())));
            // The button depends on what is selected.
            subscriptions.push(cx.observe(&grid, |_, _, cx| cx.notify()));
            (list, rows)
        });
        let mut tab = Self {
            source,
            session,
            memory: KeyMemory::default(),
            most: MOST_KEYS,
            lists: lists.into(),
            shown: 0,
            state: State::Idle,
            error: None,
            waits_for_password: false,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        tab.measure(cx);
        tab
    }

    /// What its session has done.
    pub fn journal(&self) -> Entity<Journal> {
        self.session.journal.clone()
    }

    pub fn title(&self) -> String {
        tr!("{name} Memory", name = format!("db{}", self.source.database_number()))
    }

    /// Starts over.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if self.state == State::Idle {
            (self.memory, self.most) = (KeyMemory::default(), MOST_KEYS);
            self.measure(cx);
        }
    }

    /// Goes on with the keys that are left.
    fn measure(&mut self, cx: &mut Context<Self>) {
        (self.state, self.error) = (State::Measuring, None);
        self.session.send(Command::MeasureKeys(Box::new(self.memory.clone()), self.most));
        cx.notify();
    }

    fn measure_all(&mut self, cx: &mut Context<Self>) {
        self.most = u64::MAX;
        self.measure(cx);
    }

    fn on_event(&mut self, event: Event, _: &mut Window, cx: &mut Context<Self>) {
        let Event::KeysMeasured(result) = event else { return };
        let was = std::mem::replace(&mut self.state, State::Idle);
        match result {
            Ok(memory) => {
                self.memory = *memory;
                for (list, rows) in &self.lists {
                    let table = table(*list, &self.memory);
                    rows.update(cx, |view, cx| view.renew(table, &[], cx));
                }
                if was == State::Measuring && !self.memory.is_complete && self.memory.all.keys < self.most {
                    self.measure(cx);
                }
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

    /// The keys that the current row is about.
    fn chosen(&self, cx: &App) -> Option<Action> {
        let (list, rows) = &self.lists[self.shown];
        let view = rows.read(cx).data.read(cx);
        let (row, _) = view.grid.read(cx).current(cx)?;
        let Value::Text(name) = view.data(cx).value(row, 0).clone() else { return None };
        let (pattern, kind) = match list {
            MemoryList::Largest => (ripgrip_db::key_memory::literal(&name), None),
            MemoryList::Names => (name, None),
            MemoryList::Types => (String::new(), Some(KeyKind::from_type_name(&name)?)),
            // Redis cannot look for these.
            MemoryList::Expiry => return None,
        };
        Some(Action::FindKeys { source: self.source.id, pattern, kind })
    }

    fn progress(&self) -> String {
        let KeyMemory { all, total, is_complete, .. } = &self.memory;
        // Keys come and go meanwhile.
        match *is_complete || all.keys >= *total {
            true => counted(grouped(all.keys), "key"),
            false => tr!("{count} of {keys}", count = grouped(all.keys), keys = counted(grouped(*total), "key")),
        }
    }
}

fn table(list: MemoryList, memory: &KeyMemory) -> ResultSet {
    let mut table = list.table(memory);
    if list == MemoryList::Expiry {
        for cell in table.rows.iter_mut().filter_map(|row| row.first_mut()) {
            if let Value::Text(text) = cell {
                *text = language::message(text).into_owned();
            }
        }
    }
    table
}

impl Render for MemoryTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let is_idle = self.state == State::Idle;
        let has_more = self.memory.all.keys > 0 && !self.memory.is_complete;
        let tabs = self.lists.iter().enumerate().map(|(index, (list, _))| {
            let selected = index == self.shown;
            let icon = match list {
                MemoryList::Largest => IconName::KeyRound,
                MemoryList::Names => IconName::FolderTree,
                MemoryList::Types => IconName::Shapes,
                MemoryList::Expiry => IconName::Clock,
            };
            let tint = if selected { colors.accent } else { colors.text_muted };
            let name = language::message(list.name()).into_owned();
            tab(("list", index).into(), icon, tint, name.into(), selected, cx).on_click(cx.listener(
                move |tab, _, _, cx| {
                    tab.shown = index;
                    cx.notify();
                },
            ))
        });
        let tabs = h_flex().id("lists").role(Role::TabList).gap(dp(4.)).children(tabs);
        let explanation = match self.lists[self.shown].0 {
            MemoryList::Names => {
                Some(tr!("* stands for numbers, dates and ids, and for parts with many different names"))
            }
            MemoryList::Largest => Some(tr!("The server estimates the size of keys with many elements")),
            MemoryList::Types | MemoryList::Expiry => None,
        };
        let reload = icon_button(IconName::RefreshCw, tr!("Reload"), is_idle, cx);
        let stop = tinted_icon_button(IconName::Square, tr!("Cancel"), true, colors.danger, cx);
        let stop = stop.on_click(cx.listener(|tab, _, _, cx| {
            tab.state = State::Stopping;
            cx.notify();
        }));
        let read_all = text_button("read-all", tr!("Read All Keys"), colors.link).text_size(SMALL_TEXT);
        let read_all = read_all.on_click(cx.listener(|tab, _, _, cx| tab.measure_all(cx)));
        let chosen = self.chosen(cx);
        let show = (self.lists[self.shown].0 != MemoryList::Expiry).then(|| {
            Button::new("show-keys").label(tr!("Show Keys")).small().disabled(chosen.is_none()).on_click(cx.listener(
                move |_, _, _, cx| {
                    if let Some(action) = &chosen {
                        cx.emit(action.clone());
                    }
                },
            ))
        });
        let bar = toolbar(cx)
            .child(reload.on_click(cx.listener(|tab, _, _, cx| tab.reload(cx))))
            .when(self.state == State::Measuring, |bar| bar.child(stop))
            .when(!is_idle, |bar| bar.child(spinner(cx)))
            .child(tabs)
            .children(explanation.map(|text| help(text, cx)))
            .child(div().flex_1())
            .child(small_text(self.progress(), colors.text_muted))
            .when(is_idle && has_more, |bar| bar.child(read_all))
            .child(small_text(size_text(self.memory.all.bytes), colors.text))
            .children(show);
        let is_empty = is_idle && self.error.is_none() && self.memory.is_complete && self.memory.all.keys == 0;
        let content = match is_empty {
            true => {
                let text = small_text(tr!("No keys"), colors.text_muted);
                h_flex().size_full().justify_center().child(text).into_any_element()
            }
            false => self.lists[self.shown].1.clone().into_any_element(),
        };
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .child(bar)
            .children(self.error.clone().map(|error| error_bar(language::message(&error).into_owned(), cx)))
            .child(div().flex_1().min_h_0().w_full().child(content))
    }
}
