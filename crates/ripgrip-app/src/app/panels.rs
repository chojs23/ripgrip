//! The panels around the tabs of the main window, and the button in the title bar for each.
//!
//! The user can hide each of them, move it to another side and change its size. All of that is
//! the same after a restart.

use std::mem;

use gpui_kit::{
    AnyElement, App, Axis, ClickEvent, Context, Div, DragMoveEvent, Entity, Focusable as _, SharedString, Stateful,
    Window,
    component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem},
    component::{h_flex, v_flex},
    div,
    prelude::{FluentBuilder as _, *},
    relative,
};
use ripgrip_db::{Panel, Side};

use crate::{
    app::{
        MainWindow,
        commands::{
            HideAllPanels, HidePanel, ShowNotifications, ShowOutput, ShowProblems, ShowStructure, ToggleExplorer,
        },
        outline::Outline,
        tab::{self, Tab},
    },
    console_session::ConsoleSession,
    editor::Level,
    keys::bind,
    language::tr,
    output_panel::Entry,
    panel,
    theme::{dp, palette, pixels},
    widgets::{divider, surface, toggle_button},
};

const PANEL: &str = "Panel";

/// Goes back to the tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = panels, no_json)]
struct LeavePanel;

pub fn bind_keys(cx: &mut App) {
    bind("escape", LeavePanel, Some(PANEL), cx);
}

/// A panel can get this small.
const MIN_SIZE: f32 = 120.;
/// What is always left for the tabs.
const TAB_AREA: f32 = 240.;

impl MainWindow {
    // ------------------------------------------------------------------------
    // Showing and hiding
    // ------------------------------------------------------------------------

    pub(super) fn show_panel(&mut self, panel: Panel, show: bool, window: &mut Window, cx: &mut Context<Self>) {
        match show {
            true => self.panels.open(panel),
            false => self.panels.close(panel),
        }
        self.after_panels(window, cx);
    }

    /// A panel that is gone cannot keep the focus.
    pub(super) fn after_panels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_gone = |panel: &Panel| !self.panels.is_open(*panel) && self.is_in_panel(*panel, window, cx);
        if Panel::ALL.iter().any(is_gone) {
            self.focus_tab(window, cx);
        }
        cx.notify();
    }

    fn is_in_panel(&self, panel: Panel, window: &Window, cx: &App) -> bool {
        match panel {
            Panel::Explorer => self.explorer.read(cx).contains_focus(window, cx),
            Panel::Files => self.files.focus_handle(cx).contains_focused(window, cx),
            Panel::Bookmarks => self.bookmarks.focus_handle(cx).contains_focused(window, cx),
            Panel::Structure => self.structure.focus_handle(cx).contains_focused(window, cx),
            Panel::Output => self.output.focus_handle(cx).contains_focused(window, cx),
            Panel::Problems => self.problems.focus_handle(cx).contains_focused(window, cx),
            Panel::Notifications => self.notifications.focus_handle(cx).contains_focused(window, cx),
        }
    }

    pub(super) fn focus_panel(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        match panel {
            Panel::Explorer => self.explorer.update(cx, |explorer, cx| explorer.focus(window, cx)),
            Panel::Files => self.files.focus_handle(cx).focus(window, cx),
            Panel::Bookmarks => self.bookmarks.focus_handle(cx).focus(window, cx),
            Panel::Structure => self.structure.focus_handle(cx).focus(window, cx),
            Panel::Output => {
                self.tell_output(cx);
                self.output.update(cx, |output, cx| output.focus(window, cx));
            }
            Panel::Problems => self.problems.focus_handle(cx).focus(window, cx),
            Panel::Notifications => self.notifications.focus_handle(cx).focus(window, cx),
        }
    }

    /// Goes to a panel, or hides it if the user is already there.
    pub(super) fn toggle_panel(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        // The only panel that each window has for itself.
        if !self.is_main && panel != Panel::Output {
            return self.go_to_panel(panel, None, cx);
        }
        let show = !self.panels.is_open(panel) || !self.is_in_panel(panel, window, cx);
        self.show_panel(panel, show, window, cx);
        if show {
            self.focus_panel(panel, window, cx);
        }
    }

    pub(super) fn on_toggle_explorer(&mut self, _: &ToggleExplorer, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_panel(Panel::Explorer, window, cx);
    }

    pub(super) fn on_structure(&mut self, _: &ShowStructure, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_panel(Panel::Structure, window, cx);
    }

    pub(super) fn on_output(&mut self, _: &ShowOutput, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_panel(Panel::Output, window, cx);
    }

    pub(super) fn on_problems(&mut self, _: &ShowProblems, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_panel(Panel::Problems, window, cx);
    }

    pub(super) fn on_notifications(&mut self, _: &ShowNotifications, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_panel(Panel::Notifications, window, cx);
    }

    /// Hides the panel that the user is in.
    pub(super) fn on_hide_panel(&mut self, _: &HidePanel, window: &mut Window, cx: &mut Context<Self>) {
        let inside = Panel::ALL.into_iter().find(|panel| self.is_in_panel(*panel, window, cx));
        if let Some(panel) = inside {
            self.show_panel(panel, false, window, cx);
        }
    }

    /// Leaves all the room to the tabs, or brings back what was there before.
    pub(super) fn on_hide_all_panels(&mut self, _: &HideAllPanels, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.panels.open_panels();
        if open.is_empty() {
            let hidden = mem::take(&mut self.hidden_panels);
            let back = if hidden.is_empty() { vec![Panel::Explorer] } else { hidden };
            back.into_iter().for_each(|panel| self.panels.open(panel));
        } else {
            open.iter().for_each(|panel| self.panels.close(*panel));
            self.hidden_panels = open;
        }
        self.after_panels(window, cx);
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    /// The tabs and everything around them.
    pub(super) fn with_panels(&self, tabs: AnyElement, cx: &mut Context<Self>) -> Stateful<Div> {
        let middle = v_flex()
            .flex_1()
            .h_full()
            .min_w(dp(TAB_AREA))
            .child(div().flex_1().min_h(dp(TAB_AREA)).child(tabs))
            .children(self.panel_at(Side::Bottom, cx));
        // Only the results of its consoles have a place in another window.
        let [left, right] = match self.is_main {
            true => [Side::Left, Side::Right].map(|side| self.panel_at(side, cx)),
            false => [self.tab_list(cx).map(|list| self.beside(Side::Left, list.into_any_element(), cx)), None],
        };
        self.area_of_panels(cx).children(left).child(middle).children(right)
    }

    /// Where the edges of the panels can be dragged.
    fn area_of_panels(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let resize = cx.listener(|app, event: &DragMoveEvent<DraggedEdge>, _, cx| {
            let (side, area, at) = (event.drag(cx).0, event.bounds, event.event.position);
            let (size, whole) = match side {
                Side::Left => (at.x - area.left(), area.size.width),
                Side::Right => (area.right() - at.x, area.size.width),
                Side::Bottom => (area.bottom() - at.y, area.size.height),
            };
            let unit = pixels(dp(1.), cx);
            let most = (whole / unit - TAB_AREA).max(MIN_SIZE);
            app.panels.resize(side, (size / unit).clamp(MIN_SIZE, most));
            cx.notify();
        });
        div().id("panels").flex().flex_1().min_w_0().h_full().on_drag_move(resize)
    }

    /// The open panel of a side, with the edge that changes its size.
    fn panel_at(&self, side: Side, cx: &mut Context<Self>) -> Option<Div> {
        let list = if side == Side::Left { self.tab_list(cx) } else { None };
        let view = match self.panels.open_at(side).map(|panel| self.panel(panel, cx)) {
            Some(view) if side == Side::Bottom => surface(view, cx),
            Some(view) => {
                let view = div().flex_1().min_h_0().child(view);
                match list {
                    // Many tabs must not push the panel away.
                    Some(list) => {
                        let list = list.max_h(relative(0.45)).border_b_1().border_color(palette(cx).border);
                        v_flex().size_full().child(list).child(view)
                    }
                    None => v_flex().size_full().child(view),
                }
            }
            None => list?.size_full(),
        };
        Some(self.beside(side, view.into_any_element(), cx))
    }

    fn panel(&self, panel: Panel, cx: &mut Context<Self>) -> AnyElement {
        match panel {
            Panel::Explorer => self.explorer.clone().into_any_element(),
            Panel::Files => self.files.clone().into_any_element(),
            Panel::Bookmarks => self.bookmarks.clone().into_any_element(),
            Panel::Structure => self.outline(&self.structure, cx),
            Panel::Output => self.output.clone().into_any_element(),
            Panel::Problems => self.outline(&self.problems, cx),
            Panel::Notifications => self.notifications.clone().into_any_element(),
        }
    }

    /// Puts something at a side of the tabs, with the line that changes its size.
    fn beside(&self, side: Side, content: AnyElement, cx: &mut Context<Self>) -> Div {
        let axis = if side == Side::Bottom { Axis::Vertical } else { Axis::Horizontal };
        let edge = divider(("panel-edge", side as usize), axis, DraggedEdge(side), cx);
        let content = v_flex()
            .key_context(PANEL)
            .on_action(cx.listener(|app, _: &LeavePanel, window, cx| app.focus_tab(window, cx)))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(content);
        // In a small window, a panel gives way to the tabs.
        let area = div().flex().flex_basis(dp(self.panels.size(side))).min_w_0().min_h_0();
        match side {
            Side::Left => area.h_full().child(content).child(edge),
            Side::Right => area.h_full().child(edge).child(content),
            Side::Bottom => area.w_full().flex_col().child(edge).child(content),
        }
    }

    /// A panel about the tab in front.
    fn outline(&self, outline: &Entity<Outline>, cx: &mut Context<Self>) -> AnyElement {
        outline.update(cx, |outline, cx| outline.follow(self.tabs.active(), cx));
        outline.clone().into_any_element()
    }

    /// Tells the output panel which tabs there are. While it is hidden it knows none of them, as it
    /// would keep the results of a closed console in memory.
    pub(super) fn tell_output(&self, cx: &mut Context<Self>) {
        if !self.panels.is_open(Panel::Output) {
            return self.output.update(cx, |output, cx| output.follow(Vec::new(), cx));
        }
        let tabs: Vec<_> = self.tabs.iter().collect();
        let in_front = self.tabs.active_id();
        let entry = |(tab, title): (&&Tab, SharedString)| {
            let (journal, output) = (tab.journal(cx)?, tab.output(cx));
            let (icon, is_in_front) = (tab.icon(cx), Some(tab.id()) == in_front);
            Some(Entry { tab: tab.id(), title, icon, journal, output, is_in_front })
        };
        let mut entries: Vec<Entry> = Vec::new();
        for entry in tabs.iter().zip(tab::titles(&tabs, cx)).filter_map(entry) {
            // Both sides of a split can show the same console, which has one output.
            match entries.iter_mut().find(|other| entry.output.is_some() && other.output == entry.output) {
                Some(other) => other.is_in_front |= entry.is_in_front,
                None => entries.push(entry),
            }
        }
        self.output.update(cx, |output, cx| output.follow(entries, cx));
    }

    /// The buttons that show and hide the panels of these sides.
    pub(super) fn panel_buttons(&self, sides: &[Side], cx: &mut Context<Self>) -> Div {
        let panels = sides.iter().flat_map(|side| {
            Panel::ALL.into_iter().filter(|panel| self.panels.side(*panel) == *side).collect::<Vec<_>>()
        });
        h_flex().gap(dp(2.)).children(panels.map(|panel| self.panel_button(panel, cx)).collect::<Vec<_>>())
    }

    fn panel_button(&self, panel: Panel, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let is_open = self.panels.is_open(panel);
        let button = toggle_button(panel::icon(panel), panel::title(panel), is_open, cx)
            .when(is_open, |button| button.bg(colors.selected))
            .on_click(cx.listener(move |app, _, window, cx| app.show_panel(panel, !is_open, window, cx)));
        let mark = match panel {
            _ if is_open => None,
            Panel::Explorer | Panel::Files | Panel::Bookmarks | Panel::Structure | Panel::Output => None,
            Panel::Problems => self.tabs.active().and_then(|tab| tab.editor(cx)).and_then(|editor| {
                match editor.read(cx).worst_finding()? {
                    Level::Hint => None,
                    level => Some(level.look(&colors).1),
                }
            }),
            Panel::Notifications => match self.notifications.read(cx).unread() {
                Some(true) => Some(colors.danger),
                _ if !ConsoleSession::forgotten(cx).is_empty() => Some(colors.warning),
                new => new.map(|_| colors.accent),
            },
        };
        let mark = mark.map(|color| div().absolute().top(dp(3.)).right(dp(3.)).size(dp(6.)).rounded_full().bg(color));
        let (app, side) = (cx.weak_entity(), self.panels.side(panel));
        div().id(panel::title(panel)).relative().child(button).children(mark).context_menu(move |menu, _, _| {
            let places = [
                (Side::Left, tr!("Move to the Left")),
                (Side::Right, tr!("Move to the Right")),
                (Side::Bottom, tr!("Move to the Bottom")),
            ];
            places.into_iter().fold(menu, |menu: PopupMenu, (to, label)| {
                let app = app.clone();
                let go = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let _ = app.update(cx, |app, cx| {
                        app.panels.move_to(panel, to);
                        app.after_panels(window, cx);
                    });
                };
                menu.item(PopupMenuItem::new(label).checked(to == side).on_click(go))
            })
        })
    }
}

/// The line between a panel and the tabs, on its way to another place.
struct DraggedEdge(Side);
