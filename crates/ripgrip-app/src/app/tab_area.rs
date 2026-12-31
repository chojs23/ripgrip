//! Draws the groups of tabs, and lets the user drag tabs between them.

use std::collections::HashMap;

use gpui_kit::{
    Action, AnyElement, App, Axis, ClickEvent, Context, Div, DragMoveEvent, EntityId, Modifiers, SharedString,
    WeakEntity, Window,
    assets::IconName,
    base::Side,
    component::{
        Icon,
        button::Button,
        h_flex,
        menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem},
        tooltip::Tooltip,
        v_flex,
    },
    div,
    prelude::*,
    relative,
};

use ripgrip_db::TabsPlace;

use crate::{
    app::{
        MainWindow, TAB_BAR_HEIGHT,
        commands::{
            ChangeWindow, CloseAllTabs, CloseOtherTabs, CloseTab, CopyPath, HideAllPanels, MoveToNextSplit, NewConsole,
            PinTab, ReopenTab, SelectInExplorer, ShowInFileManager, SplitAndMoveDown, SplitAndMoveRight, SplitDown,
            SplitRight,
        },
        groups::{Group, GroupId, Layout, OpenTab, Split, Which},
        tab::{Tab, titles},
    },
    language::tr,
    settings::settings,
    theme::{SMALL_TEXT, dp, palette, pixels},
    widgets::{self, TabElement, closable_tab, divider, icon_button, opens_menu, pinned_tab, surface, toolbar},
};

type Titles = HashMap<EntityId, SharedString>;

/// A tab that the user holds with the mouse.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Held {
    pub tab: EntityId,
    /// It also stays where it is, as the key for this is down.
    stays: bool,
}

/// Where the user lets go of it.
#[derive(Clone, Copy)]
enum Place {
    /// In front of the tab with this index.
    Among(GroupId, usize),
    /// In a new group on this side of another one.
    Beside(GroupId, Axis, bool),
}

/// The key that copies files too, while they are dragged.
fn is_copying(modifiers: Modifiers) -> bool {
    if cfg!(target_os = "macos") { modifiers.alt } else { modifiers.control }
}

impl MainWindow {
    pub(super) fn tab_area(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.tabs.active().is_none() {
            return surface(self.welcome(cx), cx).into_any_element();
        }
        self.layout(&self.tabs.layout, &self.titles(cx), cx)
    }

    fn titles(&self, cx: &App) -> Titles {
        let views: Vec<&Tab> = self.tabs.iter().collect();
        views.iter().map(|tab| tab.id()).zip(titles(&views, cx)).collect()
    }

    fn layout(&self, layout: &Layout, titles: &Titles, cx: &mut Context<Self>) -> AnyElement {
        match layout {
            Layout::Group(group) => self.group(group, titles, cx),
            Layout::Split(split) => self.split(split, titles, cx),
        }
    }

    fn split(&self, split: &Split, titles: &Titles, cx: &mut Context<Self>) -> AnyElement {
        let (id, axis) = (split.id, split.axis);
        let [first, second] = split.parts.each_ref().map(|part| self.layout(part, titles, cx));
        let part = || div().min_w_0().min_h_0().overflow_hidden();
        let edge = divider("edge", axis, DraggedEdge(id), cx);
        let resize = cx.listener(move |app, event: &DragMoveEvent<DraggedEdge>, _, cx| {
            if event.drag(cx).0 != id {
                return;
            }
            let from_start = event.event.position - event.bounds.origin;
            let share = match axis {
                Axis::Horizontal => from_start.x / event.bounds.size.width,
                Axis::Vertical => from_start.y / event.bounds.size.height,
            };
            app.tabs.resize(id, share);
            cx.notify();
        });
        div()
            .id(("split", id))
            .size_full()
            .flex()
            .when(axis == Axis::Vertical, |split| split.flex_col())
            .on_drag_move(resize)
            .child(part().flex_none().flex_basis(relative(split.share)).child(first))
            .child(edge)
            .child(part().flex_1().child(second))
            .into_any_element()
    }

    fn group(&self, group: &Group, titles: &Titles, cx: &mut Context<Self>) -> AnyElement {
        let Some(tab) = group.active() else { return div().into_any_element() };
        let has_bar = settings(cx).tabs_place == TabsPlace::Top;
        let content = v_flex()
            .size_full()
            .when(has_bar, |content| content.child(self.tab_bar(group, titles, cx)))
            .child(div().flex_1().min_h_0().child(tab.view()));
        let id = group.id;
        div()
            .id(("group", id))
            .relative()
            .size_full()
            // Commands are for the group that the user has touched last.
            .capture_any_mouse_down(cx.listener(move |app, _, _, cx| {
                app.tabs.enter(id);
                app.visit(cx);
                cx.notify();
            }))
            .child(surface(content, cx))
            .child(self.wheel_zoom(cx))
            .when(cx.has_active_drag(), |area| area.child(self.drop_zones(id, cx)))
            .into_any_element()
    }

    // ------------------------------------------------------------------------
    // The bar
    // ------------------------------------------------------------------------

    fn tab_bar(&self, group: &Group, titles: &Titles, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let id = group.id;
        let tabs: Vec<AnyElement> =
            group.list.iter().enumerate().map(|(index, tab)| self.top_tab(group, index, tab, titles, cx)).collect();
        let list = h_flex()
            .id("tabs")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_x_scroll()
            .track_scroll(&group.scroll)
            .on_drop(cx.listener(move |app, dragged: &DraggedTab, window, cx| {
                app.drop_tab(dragged.id, Place::Among(id, usize::MAX), window, cx);
            }))
            .children(tabs)
            .child(div().id("no-tab").flex_1().min_w(dp(16.)).h_full().on_click(cx.listener(
                |app, event: &ClickEvent, window, cx| {
                    if event.click_count() == 2 {
                        app.on_new_console(&NewConsole, window, cx);
                    }
                },
            )));
        let bar = toolbar(cx).h(TAB_BAR_HEIGHT).p_0().pr(dp(8.)).border_b_0().bg(palette(cx).frame);
        bar.child(list).child(Self::add_button(cx)).child(self.all_tabs(group, titles, cx))
    }

    fn add_button(cx: &mut Context<Self>) -> Button {
        icon_button(IconName::Plus, tr!("New Query Console"), true, cx)
            .on_click(cx.listener(|app, _, window, cx| app.on_new_console(&NewConsole, window, cx)))
    }

    /// A tab that goes over into what it shows, below it.
    fn top_tab(
        &self,
        group: &Group,
        index: usize,
        tab: &OpenTab,
        titles: &Titles,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (colors, selected) = (palette(cx), index == group.active);
        let is_current = group.id == self.tabs.current().id;
        let line = match (selected, is_current) {
            (true, true) => Some(colors.tab_line),
            (true, false) => Some(colors.control_edge),
            (false, _) => tab.preview.then_some(colors.control_edge),
        };
        // The next click takes over a tab with a broken line.
        let line = line.map(|color| {
            let line = div().absolute().top_0().left_0().w_full().border_t_2().border_color(color);
            line.when(tab.preview, |line| line.border_dashed())
        });
        self.tab(group, index, tab, titles, cx, |tab| {
            tab.border_r_1().border_color(colors.border).when(selected, |tab| tab.bg(colors.surface)).children(line)
        })
    }

    /// The tabs of all groups, one below the other, if the user wants them beside the explorer.
    pub(super) fn tab_list(&self, cx: &mut Context<Self>) -> Option<Div> {
        if settings(cx).tabs_place == TabsPlace::Top || self.tabs.active().is_none() {
            return None;
        }
        let colors = palette(cx);
        let titles = self.titles(cx);
        let mut groups = Vec::new();
        for (place, group) in self.tabs.groups().into_iter().enumerate() {
            let id = group.id;
            let tabs: Vec<AnyElement> = group
                .list
                .iter()
                .enumerate()
                .map(|(index, tab)| self.list_tab(group, index, tab, &titles, cx))
                .collect();
            let list = v_flex()
                .id(("tab-list", id))
                .min_h_0()
                .gap(dp(2.))
                .py(dp(4.))
                .overflow_y_scroll()
                .track_scroll(&group.scroll)
                .when(place > 0, |list| list.border_t_1().border_color(colors.border))
                .on_drop(cx.listener(move |app, dragged: &DraggedTab, window, cx| {
                    app.drop_tab(dragged.id, Place::Among(id, usize::MAX), window, cx);
                }))
                .children(tabs);
            groups.push(list);
        }
        let title = div().flex_1().text_size(SMALL_TEXT).text_color(colors.text_muted).child(tr!("Open Tabs"));
        let head = h_flex().flex_none().h(dp(32.)).pl(dp(16.)).pr(dp(8.)).child(title).child(Self::add_button(cx));
        Some(v_flex().min_h_0().child(head).children(groups))
    }

    fn list_tab(
        &self,
        group: &Group,
        index: usize,
        tab: &OpenTab,
        titles: &Titles,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (colors, selected) = (palette(cx), index == group.active);
        let is_current = group.id == self.tabs.current().id;
        self.tab(group, index, tab, titles, cx, |element| {
            let element = element.h(dp(28.)).mx(dp(8.)).px(dp(8.)).rounded(dp(6.)).border_1();
            match selected {
                true if is_current => element.bg(colors.surface).border_color(colors.tab_line),
                true => element.bg(colors.surface).border_color(colors.border),
                false => element.border_color(gpui_kit::transparent_black()),
            }
            .when(tab.preview, |element| element.border_dashed().border_color(colors.tab_line))
        })
    }

    fn tab(
        &self,
        group: &Group,
        index: usize,
        tab: &OpenTab,
        titles: &Titles,
        cx: &mut Context<Self>,
        style: impl FnOnce(TabElement) -> TabElement,
    ) -> AnyElement {
        let (view, colors) = (&tab.view, palette(cx));
        let (id, group_id) = (view.id(), group.id);
        let title = titles.get(&id).cloned().unwrap_or_default();
        let selected = index == group.active;
        let shown = if view.is_unsaved_file(cx) { format!("{title} •").into() } else { title.clone() };
        let [.., full_name] = view.names(cx);
        let dragged = DraggedTab { id, title: title.clone() };
        let light = colors.accent.opacity(0.2);
        let element = widgets::tab(
            ("tab", index).into(),
            view.icon(cx),
            view.tint(self.workspace.read(cx), &colors, cx),
            shown,
            selected,
            cx,
        );
        let element = style(element)
            .on_click(cx.listener(move |app, event: &ClickEvent, window, cx| {
                // The first click may have closed the tab that was here before.
                let is_double = event.click_count() == 2 && app.clicked_tab == Some(id);
                app.clicked_tab = Some(id);
                let was_preview = app.tabs.tab_mut(id).is_some_and(|tab| {
                    let was_preview = tab.preview;
                    tab.preview &= !is_double;
                    was_preview
                });
                app.activate(id, window, cx);
                // The panels are in the main window.
                if is_double && !was_preview && app.is_main {
                    app.on_hide_all_panels(&HideAllPanels, window, cx);
                }
            }))
            .tooltip(move |window, cx| Tooltip::new(full_name.clone()).build(window, cx))
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            .drag_over::<DraggedTab>(move |style, _, _, _| style.bg(light))
            .on_drop(cx.listener(move |app, dragged: &DraggedTab, window, cx| {
                app.drop_tab(dragged.id, Place::Among(group_id, index), window, cx);
            }));
        let app = cx.weak_entity();
        let element = match tab.pinned {
            true => pinned_tab(element, &title, cx, cx.listener(move |app, _, _, cx| app.toggle_pin(id, cx))),
            false => closable_tab(element, &title, selected, cx, move |window, cx| {
                let _ = app.update(cx, |app, cx| app.request_close(Which::This, id, window, cx));
            }),
        };
        let app = cx.weak_entity();
        element.context_menu(move |menu, _, cx| tab_menu(menu, id, &app, cx)).into_any_element()
    }

    /// A list of the tabs, for when they do not fit into the bar.
    fn all_tabs(&self, group: &Group, titles: &Titles, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let app = cx.weak_entity();
        let item = |(index, tab): (usize, &OpenTab)| {
            let id = tab.view.id();
            (id, titles.get(&id).cloned().unwrap_or_default(), tab.view.icon(cx), index == group.active)
        };
        let tabs: Vec<_> = group.list.iter().enumerate().map(item).collect();
        let button = icon_button(IconName::ChevronDown, tr!("All Tabs"), true, cx);
        opens_menu(button, move |menu, _, cx| {
            let menu = menu.scrollable(true).max_h(pixels(dp(480.), cx)).check_side(Side::Right);
            tabs.iter().fold(menu, |menu, (id, title, icon, is_active)| {
                let (app, id) = (app.clone(), *id);
                let go = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let _ = app.update(cx, |app, cx| app.activate(id, window, cx));
                };
                let icon = Icon::new(*icon).size(dp(15.));
                menu.item(PopupMenuItem::new(title.clone()).icon(icon).checked(*is_active).on_click(go))
            })
        })
    }

    // ------------------------------------------------------------------------
    // Dragging
    // ------------------------------------------------------------------------

    pub(super) fn on_tab_dragged(
        &mut self,
        event: &DragMoveEvent<DraggedTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let held = Some(Held { tab: event.drag(cx).id, stays: is_copying(window.modifiers()) });
        if self.held != held {
            self.held = held;
            cx.notify();
        }
    }

    fn drop_tab(&mut self, tab: EntityId, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        let own = self.tabs.group_of(tab).map(|group| group.id);
        let stays = is_copying(window.modifiers());
        match place {
            Place::Beside(group, axis, before) if stays => self.split_same(tab, group, axis, before, window, cx),
            Place::Beside(group, axis, before) => self.split_off(tab, group, axis, before, window, cx),
            // Next to itself, a tab would be of no use.
            Place::Among(group, index) if stays && own != Some(group) => self.copy_tab(tab, group, index, window, cx),
            Place::Among(group, index) => self.move_tab(tab, group, index, window, cx),
        }
    }

    /// Where a tab can be dropped below the bar of a group: in the middle to join it, or at an
    /// edge to split it. The place that the tab would take lights up.
    fn drop_zones(&self, group: GroupId, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        // The areas are left, top, width and height, as parts of the whole.
        let zones = [
            ("drop-left", [0., 0., 0.25, 1.], [0., 0., 0.5, 1.], Some((Axis::Horizontal, true))),
            ("drop-right", [0.75, 0., 0.25, 1.], [0.5, 0., 0.5, 1.], Some((Axis::Horizontal, false))),
            ("drop-above", [0.25, 0., 0.5, 0.25], [0., 0., 1., 0.5], Some((Axis::Vertical, true))),
            ("drop-below", [0.25, 0.75, 0.5, 0.25], [0., 0.5, 1., 0.5], Some((Axis::Vertical, false))),
            ("drop-here", [0.25, 0.25, 0.5, 0.5], [0., 0., 1., 1.], None),
        ];
        // The only tab of a group cannot leave it for a place beside it.
        let stuck = self.held.filter(|held| !held.stays).is_some_and(|held| {
            self.tabs.group(group).is_some_and(|group| group.list.len() == 1 && group.position(held.tab).is_some())
        });
        let light = palette(cx).accent.opacity(if stuck { 0. } else { 0.2 });
        let place = |[left, top, width, height]: [f32; 4]| {
            div().absolute().left(relative(left)).top(relative(top)).w(relative(width)).h(relative(height))
        };
        let zones = zones.map(|(name, zone, taken, split)| {
            let [left, top, width, height] = zone;
            let taken = [(taken[0] - left) / width, (taken[1] - top) / height, taken[2] / width, taken[3] / height];
            let drop = cx.listener(move |app, dragged: &DraggedTab, window, cx| match split {
                Some((axis, before)) => app.drop_tab(dragged.id, Place::Beside(group, axis, before), window, cx),
                None if app.tabs.group_of(dragged.id).is_some_and(|from| from.id == group) => {}
                None => app.drop_tab(dragged.id, Place::Among(group, usize::MAX), window, cx),
            });
            place(zone).id(name).group(name).on_drop(drop).child(
                // GPUI only looks at the group of an element that takes part in the hit test itself,
                // which `drag_over` makes it do.
                place(taken)
                    .id("taken")
                    .drag_over::<DraggedTab>(|style, _, _, _| style)
                    .group_drag_over::<DraggedTab>(name, move |style| style.bg(light)),
            )
        });
        let has_bar = settings(cx).tabs_place == TabsPlace::Top;
        div().absolute().inset_0().when(has_bar, |zone| zone.top(TAB_BAR_HEIGHT)).children(zones)
    }
}

/// The line between the parts of a split, on its way to another place.
struct DraggedEdge(usize);

/// A tab on its way to another place, which follows the pointer.
#[derive(Clone)]
pub(super) struct DraggedTab {
    id: EntityId,
    title: SharedString,
}

impl Render for DraggedTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.title.clone();
        widgets::dragged_label(if is_copying(window.modifiers()) { format!("+ {title}").into() } else { title }, cx)
    }
}

type TabCommand = fn(&mut MainWindow, EntityId, GroupId, &mut Window, &mut Context<MainWindow>);

fn tab_menu(menu: PopupMenu, tab: EntityId, app: &WeakEntity<MainWindow>, cx: &App) -> PopupMenu {
    let Some(entity) = app.upgrade() else { return menu };
    let tabs = &entity.read(cx).tabs;
    let Some(group) = tabs.group_of(tab) else { return menu };
    let (group_id, is_pinned) = (group.id, group.list.iter().any(|open| open.pinned && open.view.id() == tab));
    // The keys do the same with the tab in front.
    let item = |label: &'static str, key: Box<dyn Action>, enabled: bool, run: TabCommand| {
        let app = app.clone();
        PopupMenuItem::new(label).action(key).disabled(!enabled).on_click(move |_, window, cx| {
            let _ = app.update(cx, |app, cx| run(app, tab, group_id, window, cx));
        })
    };
    let menu = Which::ALL.into_iter().fold(menu.action_context(entity.read(cx).focus.clone()), |menu, which| {
        let app = app.clone();
        let key: Option<Box<dyn Action>> = match which {
            Which::This => Some(Box::new(CloseTab)),
            Which::Others => Some(Box::new(CloseOtherTabs)),
            Which::All => Some(Box::new(CloseAllTabs)),
            Which::Left | Which::Right | Which::Unmodified => None,
        };
        let close = PopupMenuItem::new(which.label()).disabled(group.to_close(which, tab, cx).is_empty());
        let close = close.when_some(key, PopupMenuItem::action);
        menu.item(close.on_click(move |_, window, cx| {
            let _ = app.update(cx, |app, cx| app.request_close(which, tab, window, cx));
        }))
    });
    let pin = if is_pinned { tr!("Unpin Tab") } else { tr!("Pin Tab") };
    let is_main = entity.read(cx).is_main;
    let change_window = if is_main { tr!("Open in New Window") } else { tr!("Move to Main Window") };
    let has_path = tabs.iter().any(|open| open.id() == tab && entity.read(cx).path_of(open, cx).is_some());
    let can_be_opened_again = tabs.iter().any(|open| open.id() == tab && open.saved(cx).is_some());
    let can_change_window = tabs.iter().any(|open| open.id() == tab && open.can_change_window(cx));
    let (has_others, is_split) = (group.list.len() > 1, tabs.is_split());
    menu.item(item(tr!("Reopen Closed Tab"), Box::new(ReopenTab), tabs.has_closed(), |app, _, _, window, cx| {
        app.reopen_tab(window, cx)
    }))
    .separator()
    .item(item(pin, Box::new(PinTab), true, |app, tab, _, _, cx| app.toggle_pin(tab, cx)))
    .separator()
    .item(item(tr!("Split Right"), Box::new(SplitRight), can_be_opened_again, |app, tab, group, window, cx| {
        app.split_same(tab, group, Axis::Horizontal, false, window, cx);
    }))
    .item(item(tr!("Split Down"), Box::new(SplitDown), can_be_opened_again, |app, tab, group, window, cx| {
        app.split_same(tab, group, Axis::Vertical, false, window, cx);
    }))
    .item(item(tr!("Split and Move Right"), Box::new(SplitAndMoveRight), has_others, |app, tab, group, window, cx| {
        app.split_off(tab, group, Axis::Horizontal, false, window, cx);
    }))
    .item(item(tr!("Split and Move Down"), Box::new(SplitAndMoveDown), has_others, |app, tab, group, window, cx| {
        app.split_off(tab, group, Axis::Vertical, false, window, cx);
    }))
    .item(item(tr!("Move to Opposite Group"), Box::new(MoveToNextSplit), is_split, |app, tab, _, window, cx| {
        app.move_to_next_group(tab, window, cx);
    }))
    .item(item(change_window, Box::new(ChangeWindow), can_change_window, |app, tab, _, window, cx| {
        app.change_window(tab, window, cx)
    }))
    .separator()
    .item(item(tr!("Copy Path"), Box::new(CopyPath), has_path, |app, tab, _, _, cx| {
        if let Some(tab) = app.tabs.iter().find(|open| open.id() == tab) {
            app.copy_path(tab, cx);
        }
    }))
    .item(item(tr!("Show in File Manager"), Box::new(ShowInFileManager), has_path, |app, tab, _, _, cx| {
        if let Some(tab) = app.tabs.iter().find(|open| open.id() == tab) {
            app.show_in_file_manager(tab, cx);
        }
    }))
    .item(item(tr!("Select in Explorer"), Box::new(SelectInExplorer), true, |app, tab, _, _, cx| {
        if let Some(tab) = app.tabs.iter().find(|open| open.id() == tab) {
            app.select_in_explorer(tab, false, cx);
        }
    }))
}
