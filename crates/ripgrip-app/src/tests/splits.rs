//! Tabs side by side.

use super::*;

impl Driver {
    /// The left edge of an element, to tell which part of a split it is in.
    #[track_caller]
    fn left_of(&mut self, role: Role, label: &str) -> f32 {
        self.until_role(role, label).bounds().left().into()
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
