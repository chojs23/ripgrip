//! All messages of this run, also those that the status bar no longer shows.

use std::time::{Duration, SystemTime};

use gpui_kit::{
    App, ClickEvent, Context, ElementId, Entity, EventEmitter, FocusHandle, Focusable, Hsla, IntoElement, Render, Role,
    SharedString, Subscription, Task, Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{Disableable as _, Icon, Sizable as _, button::Button, h_flex, v_flex},
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::Panel;

use crate::{
    action::{Action, Status},
    backend::Command,
    console_session::{ConsoleSession, Sessions},
    language::{time_span, tr},
    panel::panel_bar,
    statement_list::ago,
    theme::{SMALL_TEXT, TEXT, dp, palette},
    widgets::{Control, icon_button, small_text, spoken},
};

const MAX_NOTICES: usize = 200;
/// How often the times are drawn again.
const TICK: Duration = Duration::from_secs(30);

struct Notice {
    status: Status,
    at: SystemTime,
}

pub struct Notifications {
    /// The last one comes first.
    list: Vec<Notice>,
    /// Those that have come while the panel was closed.
    unread: usize,
    focus: FocusHandle,
    _ticker: Task<()>,
    _sessions_changed: Subscription,
}

impl EventEmitter<Action> for Notifications {}

impl Focusable for Notifications {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Notifications {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let ticker = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        });
        let sessions_changed = cx.observe_global::<Sessions>(|_, cx| cx.notify());
        let (list, focus) = (Vec::new(), cx.focus_handle());
        Self { list, unread: 0, focus, _ticker: ticker, _sessions_changed: sessions_changed }
    }

    pub fn add(&mut self, status: Status, cx: &mut Context<Self>) {
        self.list.insert(0, Notice { status, at: SystemTime::now() });
        self.list.truncate(MAX_NOTICES);
        self.unread = (self.unread + 1).min(MAX_NOTICES);
        cx.notify();
    }

    /// Whether there is something new, and whether an error is among it.
    pub fn unread(&self) -> Option<bool> {
        let new = &self.list[..self.unread.min(self.list.len())];
        (!new.is_empty()).then(|| new.iter().any(|notice| notice.status.is_error))
    }

    /// Is there for as long as the transaction, so it is not in the list.
    fn open_transaction(session: &Entity<ConsoleSession>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let open = session.read(cx);
        let title = SharedString::from(open.transaction_title(cx));
        let (time, is_busy, origin) = (time_span(open.open_for(cx).unwrap_or_default()), open.is_busy, open.origin());
        let show = || {
            cx.listener(move |_, _: &ClickEvent, _, cx| {
                if let Some(origin) = origin {
                    cx.emit(Action::GoTo(origin));
                }
            })
        };
        let end = |label: &'static str, command: fn() -> Command| {
            // A button must not keep the transaction of a closed console.
            let session = session.downgrade();
            Button::new(label).label(label).small().disabled(is_busy).on_click(move |_, _, cx| {
                let _ = session.update(cx, |session, _| session.end_transaction(command()));
            })
        };
        let buttons = h_flex()
            .flex_wrap()
            .gap(dp(6.))
            .mt(dp(4.))
            .child(end(tr!("Commit"), || Command::Commit))
            .child(end(tr!("Roll Back"), || Command::Rollback))
            .child(Button::new("show").label(tr!("Show")).small().on_click(show()));
        let texts = v_flex()
            .id("texts")
            .gap(dp(2.))
            .cursor_pointer()
            .on_click(show())
            .child(title.clone())
            .child(small_text(tr!("Open for {time}", time), colors.text_faint));
        line(("transaction", session.entity_id()).into(), title, IconName::TriangleAlert, colors.warning, cx)
            .child(v_flex().flex_1().min_w_0().child(texts).child(buttons))
    }

    fn notice(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let Notice { status, at } = &self.list[index];
        let (icon, tint) = match status.is_error {
            true => (IconName::CircleX, colors.danger),
            false => (IconName::Info, colors.text_muted),
        };
        let text = SharedString::from(&status.text);
        let copied = status.text.clone();
        let copy = icon_button(IconName::Copy, tr!("Copy"), true, cx)
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(Action::Copy(copied.clone()))));
        let seconds = at.elapsed().map_or(0, |time| time.as_secs());
        line(index.into(), text.clone(), icon, tint, cx)
            .group("notice")
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(dp(2.))
                    .child(div().when(status.is_error, |text| text.text_color(colors.danger)).child(text))
                    .child(div().text_size(SMALL_TEXT).text_color(colors.text_faint).child(ago(seconds))),
            )
            .child(div().flex_none().invisible().group_hover("notice", |style| style.visible()).child(copy))
    }
}

/// A line of the list, with nothing but its icon yet.
fn line(id: ElementId, label: SharedString, icon: IconName, tint: Hsla, cx: &App) -> impl Control + use<> {
    h_flex()
        .id(id)
        .role(Role::ListItem)
        .aria_label(label)
        .test_support()
        .items_start()
        .gap(dp(8.))
        .px(dp(12.))
        .py(dp(8.))
        .border_b_1()
        .border_color(palette(cx).border)
        .child(Icon::new(icon).size(dp(15.)).mt(dp(2.)).flex_none().text_color(tint))
}

impl Render for Notifications {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.unread = 0;
        let colors = palette(cx);
        let clear = icon_button(IconName::ListX, tr!("Clear All"), !self.list.is_empty(), cx).on_click(cx.listener(
            |this, _, _, cx| {
                this.list.clear();
                cx.notify();
            },
        ));
        let open = ConsoleSession::forgotten(cx);
        let open = open.iter().map(|session| Self::open_transaction(session, cx).into_any_element());
        let mut rows: Vec<_> = open.collect();
        rows.extend((0..self.list.len()).map(|index| self.notice(index, cx).into_any_element()));
        let empty = spoken(tr!("No messages yet")).p(dp(12.)).text_color(colors.text_faint);
        v_flex()
            .id("notifications")
            .role(Role::List)
            .aria_label(tr!("Notifications"))
            .test_support()
            .track_focus(&self.focus)
            .size_full()
            .text_size(TEXT)
            .child(panel_bar(Panel::Notifications, [clear.into_any_element()], cx))
            .child(
                div()
                    .id("list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .map(|list| if rows.is_empty() { list.child(empty) } else { list.children(rows) }),
            )
    }
}
