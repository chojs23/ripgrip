//! Tabs side by side.

use gpui_kit::{InputEvent as _, Modifiers, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point};

use super::*;

impl Driver {
    /// Drags with the key that leaves a tab where it is, too.
    fn drag_a_copy(&mut self, from: Point<Pixels>, to: Point<Pixels>) {
        let modifiers = if cfg!(target_os = "macos") { Modifiers::alt() } else { Modifiers::control() };
        let (button, click_count) = (MouseButton::Left, 1);
        self.act(|window, cx| {
            let down = MouseDownEvent { button, position: from, modifiers, click_count, ..Default::default() };
            window.dispatch_event(down.to_platform_input(), cx);
            window.render_frame(cx);
            for position in [from + gpui_kit::point(px(9.), px(9.)), to, to] {
                let step = MouseMoveEvent { position, pressed_button: Some(button), modifiers };
                window.dispatch_event(step.to_platform_input(), cx);
                window.render_frame(cx);
            }
        });
        self.screenshot("dragging a copy");
        self.act(|window, cx| {
            let up = MouseUpEvent { button, position: to, modifiers, click_count };
            window.dispatch_event(up.to_platform_input(), cx);
            window.render_frame(cx);
        });
    }

    /// The left edge of an element, to tell which part of a split it is in.
    #[track_caller]
    fn left_of(&mut self, role: Role, label: &str) -> f32 {
        self.until_role(role, label).bounds().left().into()
    }

    /// The editors of the same console from left to right, once each has this text.
    #[track_caller]
    fn until_both(&mut self, text: &str) -> [ElementSnapshot; 2] {
        self.until(text, |window| {
            let editors = window.find_all_by_role(Role::MultilineTextInput).into_iter();
            let mut editors: Vec<_> = editors.filter(|e| e.visible() && e.value() == Some(text)).collect();
            editors.sort_by(|a, b| f32::from(a.bounds().left()).total_cmp(&b.bounds().left().into()));
            editors.try_into().ok()
        })
    }
}

#[test]
fn a_console_and_a_table_are_side_by_side_also_after_a_restart() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.choose_in_menu(Role::TreeItem, "orders", "Open in Right Split");
    app.until_role(Role::ColumnHeader, "total");
    app.screenshot("split");
    assert_eq!(app.tabs(), ["console", "orders"]);
    assert!(app.left_of(Role::MultilineTextInput, "SQL") < app.left_of(Role::ColumnHeader, "id"));

    // The commands are for the part that the user works in.
    app.click_role(Role::MultilineTextInput, "SQL");
    app.type_text("SELECT 40 + 2 AS answer");
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "answer");
    app.screenshot("split with result");
    app.key("secondary-q");

    let mut app = Driver::start(app.folder);
    app.until_role(Role::ColumnHeader, "total");
    app.until_label("SQL");
    app.screenshot("split after a restart");
    app.click("Window");
    app.click_role(Role::MenuItem, "Split");
    app.click_role(Role::MenuItem, "Unsplit");
    app.until_role(Role::Tab, "orders");
    assert_eq!(app.tabs(), ["console", "orders", "Output"]);
    let bar = app.until_role(Role::Tab, "orders").bounds().center().y;
    assert_eq!(app.until_role(Role::Tab, "console").bounds().center().y, bar);
}

#[test]
fn a_tab_is_dragged_to_an_edge_and_back() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    for name in ["customers", "orders"] {
        app.open_tree_item(name);
        app.until_role(Role::Tab, name);
    }
    app.until_role(Role::ColumnHeader, "total");
    let from = app.until_role(Role::Tab, "orders").bounds().center();
    app.act(|window, cx| window.drag(from, gpui_kit::point(px(1200.), px(400.)), cx));
    app.until_role(Role::ColumnHeader, "vip");
    app.until_role(Role::ColumnHeader, "total");
    app.screenshot("dragged to the right");
    assert!(app.left_of(Role::Tab, "orders") - app.left_of(Role::Tab, "customers") > 300.);

    let from = app.until_role(Role::Tab, "orders").bounds().center();
    let to = app.until_role(Role::Tab, "customers").bounds().center();
    app.act(|window, cx| window.drag(from, to, cx));
    app.until_role(Role::ColumnHeader, "total");
    assert_eq!(app.tabs(), ["orders", "customers"]);
}

#[test]
fn a_tab_is_dragged_to_an_edge_and_stays_too() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_role(Role::ColumnHeader, "vip");
    let tab = app.until_role(Role::Tab, "customers").bounds().center();
    app.drag_a_copy(tab, gpui_kit::point(px(1200.), px(400.)));
    app.until("both tables", |window| (window.find_all_by_label("vip").len() == 2).then_some(()));
    assert_eq!(app.tabs(), ["customers", "customers"]);
}

#[test]
fn a_double_click_on_a_tab_leaves_all_the_room_to_it() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_role(Role::ColumnHeader, "vip");
    let left = app.left_of(Role::Tab, "customers");
    for is_wide in [true, false] {
        let tab = app.until_role(Role::Tab, "customers");
        app.click_element(&tab, 2);
        assert_eq!(app.left_of(Role::Tab, "customers") < left, is_wide);
    }
}

#[test]
fn a_double_click_next_to_the_tabs_opens_a_console() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    let tab = app.until_role(Role::Tab, "customers").bounds();
    let beside = gpui_kit::point(tab.right() + px(200.), tab.center().y);
    app.act(|window, cx| press_at(window, MouseButton::Left, beside, 2, cx));
    app.until_label("SQL");
    assert_eq!(app.tabs(), ["customers", "console"]);
}

#[test]
fn a_console_is_open_on_both_sides_of_a_split() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("SELECT 1 AS one;");
    app.choose_in_menu(Role::Tab, "console", "Split Right");
    app.key("enter");
    app.type_text("SELECT 40 + 2 AS answer");
    let [left, _] = app.until_both("SELECT 1 AS one;\nSELECT 40 + 2 AS answer");
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "answer");

    // Each side has a caret of its own, and Undo is about the edits of both.
    app.click_element(&left, 1);
    app.key("up");
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "one");
    app.key("secondary-z");
    app.until_both("SELECT 1 AS one;\n");
    app.key("secondary-shift-z");
    app.until_both("SELECT 1 AS one;\nSELECT 40 + 2 AS answer");
    app.screenshot("console on both sides");
    app.key("secondary-q");

    let mut app = Driver::start(app.folder);
    app.until_both("SELECT 1 AS one;\nSELECT 40 + 2 AS answer");
    app.key("secondary-w");
    assert_eq!(app.tabs(), ["console", "Output"]);
}

#[test]
fn a_change_of_a_table_shows_on_both_sides_of_a_split() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_role(Role::ColumnHeader, "vip");
    app.choose_in_menu(Role::Tab, "customers", "Split Down");
    app.until("both tables", |window| (window.find_all_by_label("vip").len() == 2).then_some(()));
    app.click_cell("city", 0, 2);
    app.key("secondary-a");
    app.type_text("Busan");
    app.key("enter");
    app.key("secondary-enter");
    app.until("the new city on both sides", |window| {
        let cells = window.find_all_by_role(Role::Cell).into_iter();
        (cells.filter(|cell| cell.label().or(cell.value()) == Some("Busan")).count() == 2).then_some(())
    });
    app.screenshot("table on both sides");
}
