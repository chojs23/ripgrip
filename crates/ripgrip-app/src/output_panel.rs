//! The panel with all that the open tabs have asked their servers, and what came of it.

use gpui_kit::{
    App, ClickEvent, Context, Entity, EntityId, EventEmitter, FocusHandle, Focusable, Render, Role, SharedString,
    Subscription, Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        Icon, Sizable as _, Size,
        button::{Button, ButtonVariants as _},
        menu::PopupMenuItem,
        v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::Panel;

use crate::{
    action::Action,
    journal::Journal,
    language::tr,
    panel::panel_bar,
    theme::{SMALL_TEXT, TEXT, dp, palette, pixels},
    widgets::{icon_button, opens_menu, tinted_icon_button},
};

/// A tab that has a session.
#[derive(Clone)]
pub struct Entry {
    pub title: SharedString,
    pub icon: IconName,
    pub journal: Entity<Journal>,
    /// Whether the user looks at this tab.
    pub is_in_front: bool,
}

pub struct OutputPanel {
    entries: Vec<Entry>,
    /// The user wants to see this one, also while another tab is in front.
    chosen: Option<EntityId>,
    focus: FocusHandle,
    /// Of the journal in view.
    change: Option<(EntityId, Subscription)>,
}

impl EventEmitter<Action> for OutputPanel {}

impl Focusable for OutputPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl OutputPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self { entries: Vec::new(), chosen: None, focus: cx.focus_handle(), change: None }
    }

    /// These are the tabs from now on.
    pub fn follow(&mut self, entries: Vec<Entry>, cx: &mut Context<Self>) {
        self.entries = entries;
        let shown = self.shown().map(|entry| entry.journal.clone());
        if shown.as_ref().map(Entity::entity_id) != self.change.as_ref().map(|(id, _)| *id) {
            self.change = shown.map(|journal| (journal.entity_id(), cx.observe(&journal, |_, _, cx| cx.notify())));
            cx.notify();
        }
    }

    fn chosen(&self) -> Option<&Entry> {
        self.entries.iter().find(|entry| Some(entry.journal.entity_id()) == self.chosen)
    }

    fn shown(&self) -> Option<&Entry> {
        self.chosen().or_else(|| self.entries.iter().find(|entry| entry.is_in_front))
    }

    fn choose(&mut self, journal: Option<EntityId>, cx: &mut Context<Self>) {
        self.chosen = journal;
        self.follow(self.entries.clone(), cx);
        cx.notify();
    }

    /// Chooses the tab.
    fn picker(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let took = self.shown().and_then(|entry| entry.journal.read(cx).took);
        let took = took.map(|took| tr!("{ms} ms", ms = took.as_millis()));
        let title = self.shown().map_or_else(|| tr!("No Tab").into(), |entry| entry.title.clone());
        let button = Button::new("output-of")
            .ghost()
            .with_size(Size::Size(pixels(dp(26.), cx)))
            .accessibility_label(tr!("Output of {tab}", tab = title))
            .children(self.shown().map(|entry| Icon::new(entry.icon).size(dp(15.))))
            .child(div().max_w(dp(280.)).truncate().child(title))
            .children(took.map(|took| div().text_size(SMALL_TEXT).text_color(palette(cx).text_muted).child(took)))
            .child(Icon::new(IconName::ChevronDown).size(dp(14.)));
        let (panel, entries, chosen) = (cx.weak_entity(), self.entries.clone(), self.chosen().is_some());
        let shown = self.shown().map(|entry| entry.journal.entity_id());
        opens_menu(button, move |menu, _, cx| {
            let choose = |journal: Option<EntityId>| {
                let panel = panel.clone();
                move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    let _ = panel.update(cx, |panel, cx| panel.choose(journal, cx));
                }
            };
            let follow = PopupMenuItem::new(tr!("Follow the Open Tab")).checked(!chosen).on_click(choose(None));
            let menu = menu.scrollable(true).max_h(pixels(dp(480.), cx)).item(follow).separator();
            entries.iter().fold(menu, |menu, entry| {
                let id = entry.journal.entity_id();
                let item = PopupMenuItem::new(entry.title.clone()).icon(Icon::new(entry.icon).size(dp(15.)));
                menu.item(item.checked(chosen && shown == Some(id)).on_click(choose(Some(id))))
            })
        })
    }
}

impl Render for OutputPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let journal = self.shown().map(|entry| entry.journal.clone());
        let lines = journal.as_ref().map(|journal| journal.read(cx).lines.clone());
        let has_lines = lines.as_ref().is_some_and(|lines| !lines.read(cx).is_empty());
        let is_running = journal.as_ref().is_some_and(|journal| journal.read(cx).is_running());
        let stop = tinted_icon_button(IconName::Square, tr!("Cancel Running Statement"), is_running, colors.danger, cx);
        let stop = stop.on_click(move |_, _, cx| {
            if let Some(journal) = &journal {
                journal.read(cx).stop();
            }
        });
        let (ending, cleared) = (lines.clone(), lines.clone());
        let end = icon_button(IconName::ArrowDownToLine, tr!("Scroll to the End"), has_lines, cx).on_click(
            move |_, _, cx| ending.iter().for_each(|lines| lines.update(cx, |lines, cx| lines.scroll_to_end(cx))),
        );
        let clear = icon_button(IconName::Trash, tr!("Clear Output"), has_lines, cx)
            .on_click(move |_, _, cx| cleared.iter().for_each(|lines| lines.update(cx, |lines, cx| lines.clear(cx))));
        let buttons = [
            self.picker(cx).into_any_element(),
            stop.into_any_element(),
            end.into_any_element(),
            clear.into_any_element(),
        ];
        let empty = if lines.is_some() { tr!("Nothing was run yet") } else { tr!("Nothing to show for this tab") };
        let content = match lines.filter(|_| has_lines) {
            Some(lines) => lines.into_any_element(),
            None => div().p(dp(12.)).text_color(colors.text_faint).child(empty).into_any_element(),
        };
        v_flex()
            .id("output-panel")
            .role(Role::Log)
            .aria_label(tr!("Output"))
            .test_support()
            .track_focus(&self.focus)
            .size_full()
            .text_size(TEXT)
            .child(panel_bar(Panel::Output, buttons, cx))
            .child(div().flex_1().min_h_0().child(content))
    }
}
