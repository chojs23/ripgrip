//! Shows the messages that go through channels of Redis, and sends some.

use std::collections::VecDeque;

use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, Subscription, Window,
    assets::IconName,
    component::{
        Sizable as _, Size, h_flex,
        input::{InputEvent, InputState},
        resizable::{h_resizable, resizable_panel},
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    px,
};
use ripgrip_db::{
    Column, DataSource, DbError, ResultSet, Value, ValueKind,
    channels::{Heard, Message, read_names, typed_name},
};
use ripgrip_sql::redis_quote;

use crate::{
    action::Action,
    backend::{Command, Event, SessionHandle},
    concerns::agree,
    data_view::{DataEvent, DataView},
    grid::GridModel as _,
    journal::Journal,
    language::{self, counted, tr},
    results::ResultView,
    settings,
    table_data::TableData,
    table_tab::read_only_mark,
    theme::{dp, palette},
    widgets::{
        error_bar, icon_button, small_text, spinner, text_field, tinted_icon_button, toggle_button, toolbar,
        toolbar_separator,
    },
    workspace::Workspace,
};

/// Older messages than these are dropped, as a busy channel would fill the memory.
const MAX_MESSAGES: usize = 5000;

pub struct ChannelsTab {
    pub source: DataSource,
    workspace: Entity<Workspace>,
    /// What to listen to.
    names: Entity<InputState>,
    listening: Listening,
    /// The newest come first, each with its number.
    messages: VecDeque<(u64, Message)>,
    /// How many have come, with those that are dropped.
    count: u64,
    list: Entity<ResultView>,
    /// New messages wait until the user has looked at those on the screen.
    is_held: bool,
    /// Does everything else, as a session that listens can do nothing more.
    session: SessionHandle,
    channels: Entity<DataView>,
    busy: bool,
    /// Where to send a message.
    channel: Entity<InputState>,
    text: Entity<InputState>,
    error: Option<String>,
    /// The user was asked for a password. The workspace tells when it is there.
    waits_for_password: bool,
    _subscriptions: [Subscription; 8],
}

enum Listening {
    No,
    /// The server has not agreed yet.
    Starting(SessionHandle),
    /// To so many channels and patterns. The handle keeps the connection open.
    To(usize, SessionHandle),
}

impl EventEmitter<Action> for ChannelsTab {}

impl Focusable for ChannelsTab {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.names.focus_handle(cx)
    }
}

impl ChannelsTab {
    pub fn new(workspace: &Entity<Workspace>, source: DataSource, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let backend = workspace.read(cx).backend.clone();
        let [names, channel, text] = [(); 3].map(|()| cx.new(|cx| InputState::new(window, cx)));
        settings::hint(&names, || tr!("Channels or patterns, such as news orders:*"), window, cx);
        settings::hint(&channel, || tr!("Channel"), window, cx);
        settings::hint(&text, || tr!("Message"), window, cx);
        let list = cx.new(|cx| ResultView::of_list("messages", source.engine, window, cx));
        let channels = cx.new(|cx| DataView::new(TableData::default(), source.engine, "channels", window, cx));
        let _subscriptions = [
            cx.subscribe_in(&names, window, |tab, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    tab.listen(window, cx);
                }
            }),
            cx.subscribe(&channel, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe_in(&text, window, |tab, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    tab.publish(window, cx);
                }
            }),
            cx.subscribe(&list, |_, _, action: &Action, cx| cx.emit(action.clone())),
            cx.subscribe(&channels, |_, view, event: &DataEvent, cx| match event {
                &DataEvent::Sort { column, adds } => view.update(cx, |data, cx| data.sort(column, adds, cx)),
                DataEvent::Tell(status) => cx.emit(Action::Status(status.clone())),
                // Nothing else can be done with these rows.
                _ => {}
            }),
            // The buttons depend on what is selected.
            cx.observe(&channels, |_, _, cx| cx.notify()),
            cx.observe(&list, |_, _, cx| cx.notify()),
            cx.observe_in(workspace, window, |tab, workspace, window, cx| {
                let workspace = workspace.read(cx);
                if let Some(source) = workspace.source(tab.source.id).filter(|source| **source != tab.source).cloned() {
                    tab.session =
                        workspace.backend.clone().session_in(tab.journal(), &source, window, cx, Self::on_event);
                    (tab.source, tab.busy) = (source, false);
                    // It may be another server now.
                    tab.listening = Listening::No;
                    tab.reload(cx);
                } else if tab.waits_for_password {
                    tab.reload(cx);
                }
            }),
        ];
        let mut tab = Self {
            session: backend.session(&source, window, cx, Self::on_event),
            source,
            workspace: workspace.clone(),
            names,
            listening: Listening::No,
            messages: VecDeque::new(),
            count: 0,
            list,
            is_held: false,
            channels,
            busy: false,
            channel,
            text,
            error: None,
            waits_for_password: false,
            _subscriptions,
        };
        tab.reload(cx);
        tab
    }

    /// Asks which channels there are.
    /// What its sessions have done.
    pub fn journal(&self) -> Entity<Journal> {
        self.session.journal.clone()
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if !self.busy {
            (self.busy, self.error, self.waits_for_password) = (true, None, false);
            self.session.send(Command::ReadChannels);
            cx.notify();
        }
    }

    /// Listens to what the field says now, and no longer to anything else.
    pub fn listen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let names = match read_names(&self.names.read(cx).value()) {
            Ok(names) if names.is_empty() => return self.names.focus_handle(cx).focus(window, cx),
            Ok(names) => names,
            Err(problem) => return self.error = Some(problem),
        };
        let backend = self.workspace.read(cx).backend.clone();
        let session = backend.session_in(self.journal(), &self.source, window, cx, Self::on_event);
        session.send(Command::Listen(names));
        (self.listening, self.error) = (Listening::Starting(session), None);
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        self.listening = Listening::No;
        cx.notify();
    }

    /// Adds the selected channels to those that the tab listens to.
    fn listen_to_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let old = self.names.read(cx).value().trim().to_owned();
        let known: Vec<_> = read_names(&old).unwrap_or_default().iter().map(|name| redis_quote(name)).collect();
        let view = self.channels.read(cx);
        let rows = view.grid.read(cx).selected_rows(cx).into_iter().flatten();
        let chosen = rows.map(|row| typed_name(&view.data(cx).value(row, 0).clone().into_bytes()));
        let new = chosen.filter(|name| !known.contains(name));
        let names = Some(old).filter(|old| !old.is_empty()).into_iter().chain(new).collect::<Vec<_>>().join(" ");
        self.names.update(cx, |field, cx| field.set_value(names, window, cx));
        self.listen(window, cx);
    }

    fn publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let channel = self.channel.read(cx).value().trim().to_owned();
        if channel.is_empty() || self.source.read_only {
            return;
        }
        let (text, source) = (self.text.read(cx).value().to_string(), self.source.clone());
        let [name, message] = [&channel, &text].map(|word| redis_quote(word.as_bytes()));
        agree(self, &[format!("PUBLISH {name} {message}")], &source, window, cx, move |tab, _, _| {
            tab.session.send(Command::Publish { channel: channel.clone().into_bytes(), text: text.clone() });
        });
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.messages.clear();
        self.count = 0;
        self.show(cx);
    }

    fn toggle_held(&mut self, cx: &mut Context<Self>) {
        self.is_held = !self.is_held;
        self.show(cx);
    }

    fn on_event(&mut self, event: Event, _: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Heard(heard) => self.heard(heard, cx),
            Event::ListeningEnded(error) => {
                self.listening = Listening::No;
                self.failed(error, cx);
            }
            Event::Channels(result) => {
                self.busy = false;
                match result {
                    Ok(rows) => self.channels.update(cx, |view, cx| {
                        let old = view.data(cx).arrangement().clone();
                        view.replace(TableData::of_query(rows, old), true, cx);
                    }),
                    Err(error) => self.failed(error, cx),
                }
            }
            Event::Published(Ok(0)) => {
                cx.emit(Action::info(tr!("Sent. Nobody is listening")));
            }
            Event::Published(Ok(count)) => {
                cx.emit(Action::info(tr!("Sent to {listeners}", listeners = counted(count, "listener"))));
            }
            Event::Published(Err(error)) => self.failed(error, cx),
            // These sessions do nothing else.
            _ => {}
        }
        cx.notify();
    }

    fn failed(&mut self, error: DbError, cx: &mut Context<Self>) {
        if let Some(secret) = error.missing_secret() {
            self.waits_for_password = true;
            cx.emit(Action::AskPassword(self.source.id, secret));
        }
        self.error = Some(error.message);
    }

    fn heard(&mut self, heard: Vec<Heard>, cx: &mut Context<Self>) {
        let before = self.count;
        for heard in heard {
            match heard {
                Heard::Subscribed => {
                    self.listening = match std::mem::replace(&mut self.listening, Listening::No) {
                        Listening::Starting(session) => Listening::To(1, session),
                        Listening::To(count, session) => Listening::To(count + 1, session),
                        Listening::No => Listening::No,
                    };
                }
                Heard::Message(message) => {
                    self.count += 1;
                    self.messages.push_front((self.count, message));
                }
            }
        }
        self.messages.truncate(MAX_MESSAGES);
        if self.count > before && !self.is_held {
            self.show(cx);
        }
    }

    /// Puts the messages into the list.
    fn show(&mut self, cx: &mut Context<Self>) {
        let column = |name: &str, type_name: &str, kind| {
            let (name, type_name) = (name.to_owned(), type_name.to_owned());
            Column { name, type_name, kind, origin: None }
        };
        let columns = vec![
            column("number", "number", ValueKind::Number),
            column("time", "string", ValueKind::Text),
            column("channel", "string", ValueKind::Text),
            column("message", "string", ValueKind::Text),
        ];
        let row = |(number, message): &(u64, Message)| {
            let Message { time, channel, text } = message.clone();
            vec![Value::Number(number.to_string()), Value::Text(time), channel, text]
        };
        let rows = self.messages.iter().map(row).collect();
        self.list.update(cx, |list, cx| list.follow(ResultSet { columns, rows, ..ResultSet::default() }, cx));
        cx.notify();
    }
}

impl Render for ChannelsTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let state = match &self.listening {
            Listening::No => None,
            Listening::Starting(_) => Some(tr!("Connecting…").to_owned()),
            Listening::To(count, _) => Some(tr!("Listening to {channels}", channels = counted(count, "channel"))),
        };
        let button = match state {
            None => icon_button(IconName::Play, tr!("Listen"), true, cx)
                .on_click(cx.listener(|tab, _, window, cx| tab.listen(window, cx))),
            Some(_) => tinted_icon_button(IconName::Square, tr!("Stop Listening"), true, colors.danger, cx)
                .on_click(cx.listener(|tab, _, _, cx| tab.stop(cx))),
        };
        let names = text_field(&self.names).aria_label(tr!("Channels to listen to")).with_size(Size::Small);
        let held = toggle_button(IconName::Pause, tr!("Hold New Messages"), self.is_held, cx);
        let clear = icon_button(IconName::Eraser, tr!("Clear Messages"), !self.messages.is_empty(), cx);
        let bar = toolbar(cx)
            .child(div().flex_1().min_w_0().child(names))
            .child(button)
            .children(state.map(|state| small_text(state, colors.text_muted)))
            .child(toolbar_separator(cx))
            .child(held.on_click(cx.listener(|tab, _, _, cx| tab.toggle_held(cx))))
            .child(clear.on_click(cx.listener(|tab, _, _, cx| tab.clear(cx))))
            .when(self.source.read_only, |bar| bar.child(read_only_mark(cx)));

        let has_selection = self.channels.read(cx).grid.read(cx).current(cx).is_some();
        let reload = icon_button(IconName::RefreshCw, tr!("Reload Channels"), !self.busy, cx);
        let add = icon_button(IconName::Plus, tr!("Listen to Selected Channels"), has_selection, cx);
        let channels = toolbar(cx)
            .child(reload.on_click(cx.listener(|tab, _, _, cx| tab.reload(cx))))
            .child(add.on_click(cx.listener(|tab, _, window, cx| tab.listen_to_selected(window, cx))))
            .child(div().flex_1().child(small_text(tr!("Active Channels"), colors.text_muted)))
            .when(self.busy, |bar| bar.child(spinner(cx)));
        let channels = v_flex()
            .size_full()
            .border_r_1()
            .border_color(colors.border)
            .child(channels)
            .child(div().flex_1().min_h_0().child(self.channels.clone()));

        let messages = match self.messages.is_empty() {
            true => {
                let hint = small_text(tr!("No messages"), colors.text_faint);
                h_flex().size_full().justify_center().child(hint).into_any_element()
            }
            false => self.list.clone().into_any_element(),
        };
        let panels = h_resizable("channels-split")
            .child(resizable_panel().size(px(260.)).size_range(px(160.)..px(1000.)).child(channels))
            .child(resizable_panel().size_range(px(260.)..px(4000.)).child(messages));

        let publish = (!self.source.read_only).then(|| {
            let is_ready = !self.channel.read(cx).value().trim().is_empty();
            let channel = text_field(&self.channel).aria_label(tr!("Channel")).with_size(Size::Small);
            let text = text_field(&self.text).aria_label(tr!("Message")).with_size(Size::Small);
            let send = icon_button(IconName::Send, tr!("Send"), is_ready, cx)
                .on_click(cx.listener(|tab, _, window, cx| tab.publish(window, cx)));
            toolbar(cx)
                .border_t_1()
                .border_b_0()
                .child(div().w(dp(180.)).flex_none().child(channel))
                .child(div().flex_1().min_w_0().child(text))
                .child(send)
        });
        let error = self.error.as_deref().map(|error| error_bar(language::message(error).into_owned(), cx));
        v_flex()
            .size_full()
            .child(bar)
            .children(error)
            .child(div().flex_1().min_h_0().w_full().child(panels))
            .children(publish)
    }
}
