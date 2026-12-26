//! Draws the groups of tabs, and lets the user drag tabs between them.

use std::collections::HashMap;

use gpui_kit::{
    Action, AnyElement, App, Axis, ClickEvent, Context, DragMoveEvent, Empty, EntityId, SharedString, WeakEntity,
    Window,
    assets::IconName,
    base::Side,
    component::{
        Icon, h_flex,
        menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem},
        resizable::{resizable_panel, v_resizable},
        tooltip::Tooltip,
        v_flex,
    },
    div,
    prelude::*,
    px, relative,
};

use crate::{
    app::{
        MainWindow, TAB_BAR_HEIGHT,
        commands::{
            ChangeWindow, CloseAllTabs, CloseOtherTabs, CloseTab, CopyPath, MoveToNextSplit, PinTab, ReopenTab,
            SelectInExplorer, ShowInFileManager, SplitDown, SplitRight,
        },
        groups::{Group, GroupId, Layout, OpenTab, Split, Which},
        tab::{Tab, titles},
    },
    language::tr,
    theme::{ISLAND_GAP, dp, palette, pixels},
    widgets::{self, closable_tab, icon_button, island, opens_menu, pinned_tab, toolbar},
};

type Titles = HashMap<EntityId, SharedString>;

impl MainWindow {
    pub(super) fn tab_area(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.tabs.active().is_none() {
            return div().size_full().child(island(self.welcome(cx), cx)).into_any_element();
        }
        let views: Vec<&Tab> = self.tabs.iter().collect();
        let titles = views.iter().map(|tab| tab.id()).zip(titles(&views, cx)).collect();
        self.layout(&self.tabs.layout, &titles, cx)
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
        let edge = div()
            .id("edge")
            .flex_none()
            .map(|edge| match axis {
                Axis::Horizontal => edge.w(ISLAND_GAP).h_full().cursor_col_resize(),
                Axis::Vertical => edge.h(ISLAND_GAP).w_full().cursor_row_resize(),
            })
            .on_drag(DraggedEdge(id), |_, _, _, cx| cx.new(|_| Empty));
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
        // The result area is an island of its own below the editor.
        let output = tab.panel(cx);
        let content = v_flex()
            .size_full()
            .child(self.tab_bar(group, titles, cx))
            .child(div().flex_1().min_h_0().child(tab.view()));
        let content = match output {
            None => island(content, cx).into_any_element(),
            Some(output) => {
                let output = div().size_full().pt(ISLAND_GAP).child(island(output, cx));
                // The debugger says less than a query, and needs its room for the text.
                let (id, height) = match tab {
                    Tab::Debug(_) => ("debug-output", px(170.)),
                    _ => ("editor-split", px(340.)),
                };
                v_resizable(id)
                    .child(resizable_panel().size_range(px(160.)..px(4000.)).child(island(content, cx)))
                    .child(resizable_panel().size(height).size_range(px(120.)..px(2000.)).child(output))
                    .into_any_element()
            }
        };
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
            .child(content)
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
            group.list.iter().enumerate().map(|(index, tab)| self.tab(group, index, tab, titles, cx)).collect();
        let list = h_flex()
            .id("tabs")
            .flex_1()
            .min_w_0()
            .h_full()
            .gap(dp(4.))
            .overflow_x_scroll()
            .track_scroll(&group.scroll)
            .on_drop(cx.listener(move |app, dragged: &DraggedTab, window, cx| {
                app.move_tab(dragged.id, id, usize::MAX, window, cx);
            }))
            .children(tabs);
        toolbar(cx).h(TAB_BAR_HEIGHT).child(list).child(self.all_tabs(group, titles, cx))
    }

    fn tab(&self, group: &Group, index: usize, tab: &OpenTab, titles: &Titles, cx: &mut Context<Self>) -> AnyElement {
        let (view, colors) = (&tab.view, palette(cx));
        let (id, group_id) = (view.id(), group.id);
        let title = titles.get(&id).cloned().unwrap_or_default();
        let selected = index == group.active;
        let is_current = group_id == self.tabs.current().id;
        let shown = if view.is_unsaved_file(cx) { format!("{title} •").into() } else { title.clone() };
        let [.., full_name] = view.names(cx);
        let dragged = DraggedTab { id, title: title.clone() };
        let drop_edge = colors.accent;
        let element = widgets::tab(
            ("tab", index).into(),
            view.icon(cx),
            view.tint(self.workspace.read(cx), &colors, cx),
            shown,
            selected,
            cx,
        )
        .when(selected && !is_current, |tab| {
            tab.bg(colors.selected_inactive).border_color(gpui_kit::transparent_black())
        })
        .when(tab.preview, |tab| tab.border_dashed().border_color(colors.tab_edge))
        .on_click(cx.listener(move |app, event: &ClickEvent, window, cx| {
            if let Some(tab) = app.tabs.tab_mut(id) {
                tab.preview &= event.click_count() < 2;
            }
            app.activate(id, window, cx);
        }))
        .tooltip(move |window, cx| Tooltip::new(full_name.clone()).build(window, cx))
        .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
        .drag_over::<DraggedTab>(move |style, _, _, _| style.border_color(drop_edge))
        .on_drop(cx.listener(move |app, dragged: &DraggedTab, window, cx| {
            app.move_tab(dragged.id, group_id, index, window, cx);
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
        let light = palette(cx).accent.opacity(0.2);
        let place = |[left, top, width, height]: [f32; 4]| {
            div().absolute().left(relative(left)).top(relative(top)).w(relative(width)).h(relative(height))
        };
        let zones = zones.map(|(name, zone, taken, split)| {
            let [left, top, width, height] = zone;
            let taken = [(taken[0] - left) / width, (taken[1] - top) / height, taken[2] / width, taken[3] / height];
            let drop = cx.listener(move |app, dragged: &DraggedTab, window, cx| match split {
                Some((axis, before)) => app.split_off(dragged.id, group, axis, before, window, cx),
                None if app.tabs.group_of(dragged.id).is_some_and(|from| from.id == group) => {}
                None => app.move_tab(dragged.id, group, usize::MAX, window, cx),
            });
            place(zone)
                .id(name)
                .group(name)
                .on_drop(drop)
                .child(place(taken).id("taken").group_drag_over::<DraggedTab>(name, move |style| style.bg(light)))
        });
        div().absolute().inset_0().top(TAB_BAR_HEIGHT).children(zones)
    }
}

/// The line between the parts of a split, on its way to another place.
struct DraggedEdge(usize);

/// A tab on its way to another place, which follows the pointer.
#[derive(Clone)]
struct DraggedTab {
    id: EntityId,
    title: SharedString,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        widgets::dragged_label(self.title.clone(), cx)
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
    let (has_others, is_split) = (group.list.len() > 1, tabs.is_split());
    menu.item(item(tr!("Reopen Closed Tab"), Box::new(ReopenTab), tabs.has_closed(), |app, _, _, window, cx| {
        app.reopen_tab(window, cx)
    }))
    .separator()
    .item(item(pin, Box::new(PinTab), true, |app, tab, _, _, cx| app.toggle_pin(tab, cx)))
    .separator()
    .item(item(tr!("Split and Move Right"), Box::new(SplitRight), has_others, |app, tab, group, window, cx| {
        app.split_off(tab, group, Axis::Horizontal, false, window, cx);
    }))
    .item(item(tr!("Split and Move Down"), Box::new(SplitDown), has_others, |app, tab, group, window, cx| {
        app.split_off(tab, group, Axis::Vertical, false, window, cx);
    }))
    .item(item(tr!("Move to Opposite Group"), Box::new(MoveToNextSplit), is_split, |app, tab, _, window, cx| {
        app.move_to_next_group(tab, window, cx);
    }))
    .item(item(change_window, Box::new(ChangeWindow), can_be_opened_again, |app, tab, _, window, cx| {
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
