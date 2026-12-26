//! The panel with all that the open tabs have asked their servers, and what came of it: the log of
//! each tab, and next to it the results of a console.

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, Entity, EntityId, EventEmitter, FocusHandle, Focusable, FontWeight,
    Render, Role, SharedString, Subscription, Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        Icon, Sizable as _, Size,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::PopupMenuItem,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::Panel;

use crate::{
    action::Action,
    journal::Journal,
    language::tr,
    log_lines::LogLines,
    output::{Output, Pane},
    panel,
    theme::{SMALL_TEXT, TEXT, dp, palette, pixels},
    widgets::{icon_button, opens_menu, tab, tinted_icon_button, toolbar},
};

/// A tab that has a session.
#[derive(Clone)]
pub struct Entry {
    pub tab: EntityId,
    pub title: SharedString,
    pub icon: IconName,
    pub journal: Entity<Journal>,
    /// The results of a console. Other tabs show theirs themselves.
    pub output: Option<Entity<Output>>,
    /// Whether the user looks at this tab.
    pub is_in_front: bool,
}

/// Hears about changes of what is in view.
struct Changes {
    journal: EntityId,
    output: Option<EntityId>,
    _subscriptions: Vec<Subscription>,
}

pub struct OutputPanel {
    entries: Vec<Entry>,
    /// The user wants to see this tab, also while another one is in front.
    chosen: Option<EntityId>,
    focus: FocusHandle,
    changes: Option<Changes>,
}

impl EventEmitter<Action> for OutputPanel {}

impl Focusable for OutputPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl OutputPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self { entries: Vec::new(), chosen: None, focus: cx.focus_handle(), changes: None }
    }

    /// These are the tabs from now on.
    pub fn follow(&mut self, entries: Vec<Entry>, cx: &mut Context<Self>) {
        self.entries = entries;
        let shown = self.shown().cloned();
        // Two consoles can share a journal, and a console can go on with another one.
        let ids = shown.as_ref().map(|entry| {
            let output = entry.output.as_ref().map(Entity::entity_id);
            (entry.journal.entity_id(), output)
        });
        if ids != self.changes.as_ref().map(|changes| (changes.journal, changes.output)) {
            self.changes = shown.zip(ids).map(|(entry, (journal, output))| {
                let mut subscriptions = vec![cx.observe(&entry.journal, |_, _, cx| cx.notify())];
                subscriptions.extend(entry.output.iter().map(|output| cx.observe(output, |_, _, cx| cx.notify())));
                Changes { journal, output, _subscriptions: subscriptions }
            });
            cx.notify();
        }
    }

    /// Shows the tab in front again.
    pub fn follow_tabs(&mut self, cx: &mut Context<Self>) {
        self.choose(None, cx);
    }

    /// Goes to the result if there is one, so that the keys of a table work.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.shown().and_then(|entry| entry.output.as_ref()?.read(cx).shown_result());
        let focus = result.map(|result| result.read(cx).data.focus_handle(cx));
        focus.as_ref().unwrap_or(&self.focus).focus(window, cx);
    }

    fn chosen(&self) -> Option<&Entry> {
        self.entries.iter().find(|entry| Some(entry.tab) == self.chosen)
    }

    fn shown(&self) -> Option<&Entry> {
        self.chosen().or_else(|| self.entries.iter().find(|entry| entry.is_in_front))
    }

    fn choose(&mut self, tab: Option<EntityId>, cx: &mut Context<Self>) {
        self.chosen = tab;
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
            .child(div().max_w(dp(280.)).truncate().text_size(TEXT).child(title))
            .children(took.map(|took| div().text_size(SMALL_TEXT).text_color(palette(cx).text_muted).child(took)))
            .child(Icon::new(IconName::ChevronDown).size(dp(14.)));
        let (panel, entries, chosen) = (cx.weak_entity(), self.entries.clone(), self.chosen().is_some());
        let shown = self.shown().map(|entry| entry.tab);
        opens_menu(button, move |menu, _, cx| {
            let choose = |tab: Option<EntityId>| {
                let panel = panel.clone();
                move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    let _ = panel.update(cx, |panel, cx| panel.choose(tab, cx));
                }
            };
            let follow = PopupMenuItem::new(tr!("Follow the Open Tab")).checked(!chosen).on_click(choose(None));
            let menu = menu.scrollable(true).max_h(pixels(dp(480.), cx)).item(follow).separator();
            entries.iter().fold(menu, |menu, entry| {
                let id = entry.tab;
                let item = PopupMenuItem::new(entry.title.clone()).icon(Icon::new(entry.icon).size(dp(15.)));
                menu.item(item.checked(chosen && shown == Some(id)).on_click(choose(Some(id))))
            })
        })
    }

    /// The log and the results of the tab, and which tab that is.
    fn bar(&self, shown: Option<Entry>, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let title = div().flex_none().pl(dp(4.)).pr(dp(6.)).font_weight(FontWeight::SEMIBOLD);
        let tabs = h_flex().id("results").flex_1().min_w_0().gap(dp(4.)).overflow_x_scroll();
        let tabs = tabs.when_some(shown.clone(), |tabs, Entry { output, .. }| {
            let is_log = output.as_ref().is_none_or(|output| output.read(cx).shown().is_none());
            let log = tab("log".into(), IconName::SquareTerminal, colors.text_muted, tr!("Output").into(), is_log, cx);
            let results = output.as_ref().map(|output| output.update(cx, |output, cx| output.tabs(cx)));
            let show_log = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                output.iter().for_each(|output| output.update(cx, |output, cx| output.show_log(cx)));
            };
            tabs.child(log.on_click(show_log)).children(results.into_iter().flatten())
        });
        let journal = shown.map(|entry| entry.journal);
        let is_running = journal.as_ref().is_some_and(|journal| journal.read(cx).is_running());
        let stop = tinted_icon_button(IconName::Square, tr!("Cancel Running Statement"), is_running, colors.danger, cx);
        let stop = stop.on_click(move |_, _, cx| {
            if let Some(journal) = &journal {
                journal.read(cx).stop();
            }
        });
        toolbar(cx)
            .flex_nowrap()
            .child(title.child(panel::title(Panel::Output)))
            .child(tabs)
            .child(self.picker(cx))
            .child(stop)
            .child(panel::hide_button(Panel::Output, cx))
    }

    fn log(lines: Entity<LogLines>, cx: &mut Context<Self>) -> AnyElement {
        if lines.read(cx).is_empty() {
            return Self::hint(tr!("Nothing was run yet"), cx);
        }
        let (ending, cleared) = (lines.clone(), lines.clone());
        let end = icon_button(IconName::ArrowDownToLine, tr!("Scroll to the End"), true, cx)
            .on_click(move |_, _, cx| ending.update(cx, |lines, cx| lines.scroll_to_end(cx)));
        let clear = icon_button(IconName::Trash, tr!("Clear Output"), true, cx)
            .on_click(move |_, _, cx| cleared.update(cx, |lines, cx| lines.clear(cx)));
        let buttons = v_flex().flex_none().h_full().p(dp(4.)).gap(dp(2.)).border_l_1().border_color(palette(cx).border);
        h_flex()
            .size_full()
            .child(div().flex_1().min_w_0().h_full().child(lines))
            .child(buttons.child(end).child(clear))
            .into_any_element()
    }

    fn hint(text: &'static str, cx: &App) -> AnyElement {
        div().p(dp(12.)).text_color(palette(cx).text_faint).child(text).into_any_element()
    }
}

impl Render for OutputPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.shown().cloned();
        let pane = shown.as_ref().and_then(|entry| entry.output.as_ref()?.read(cx).shown().cloned());
        let content = match (pane, &shown) {
            (Some(Pane::Result(result)), _) => result.into_any_element(),
            (Some(Pane::Plan(plan)), _) => plan.into_any_element(),
            (None, Some(entry)) => Self::log(entry.journal.read(cx).lines.clone(), cx),
            (None, None) => Self::hint(tr!("Nothing to show for this tab"), cx),
        };
        v_flex()
            .id("output-panel")
            .role(Role::Log)
            .aria_label(panel::title(Panel::Output))
            .test_support()
            .track_focus(&self.focus)
            .size_full()
            .text_size(TEXT)
            .child(self.bar(shown, cx))
            .child(div().flex_1().min_h_0().child(content))
    }
}
