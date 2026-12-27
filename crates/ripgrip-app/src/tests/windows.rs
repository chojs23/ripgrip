//! Tabs in windows of their own.

use super::*;

impl Driver {
    /// Goes on in the window that is next to the main one.
    #[track_caller]
    fn enter_other_window(&mut self) -> AnyWindowHandle {
        let main = self.window;
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.window == main {
            assert!(Instant::now() < deadline, "no other window has opened");
            self.cx.run_until_parked();
            let windows = self.cx.update(|cx| cx.windows());
            self.window = windows.into_iter().find(|window| *window != main).unwrap_or(main);
        }
        main
    }
}

#[test]
fn a_tab_gets_its_own_window_and_comes_back() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    for name in ["customers", "orders"] {
        app.open_tree_item(name);
        app.until_role(Role::Tab, name);
    }
    app.choose_in_menu(Role::Tab, "orders", "Open in New Window");
    app.until_role(Role::ColumnHeader, "vip");
    assert_eq!(app.tabs(), ["customers"]);
    let main = app.enter_other_window();
    app.until_role(Role::ColumnHeader, "total");
    app.screenshot("own window");
    assert_eq!(app.tabs(), ["orders"]);
    app.window = main;
    app.key("secondary-q");

    let mut app = Driver::start(app.folder);
    app.until_role(Role::ColumnHeader, "vip");
    // A table that is open somewhere does not open twice.
    app.open_tree_item("orders");
    assert_eq!(app.tabs(), ["customers"]);
    let main = app.enter_other_window();
    app.until_role(Role::ColumnHeader, "total");

    app.choose_in_menu(Role::Tab, "orders", "Move to Main Window");
    app.window = main;
    app.until_role(Role::ColumnHeader, "total");
    assert_eq!(app.tabs(), ["customers", "orders"]);
    assert_eq!(app.cx.update(|cx| cx.windows()), [main]);
}

#[test]
fn a_tab_is_dragged_out_of_its_window_and_back() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    for name in ["customers", "orders"] {
        app.open_tree_item(name);
        app.until_role(Role::Tab, name);
    }
    let from = app.until_role(Role::Tab, "orders").bounds().center();
    app.act(|window, cx| window.drag(from, gpui_kit::point(px(500.), px(-300.)), cx));
    app.until_role(Role::ColumnHeader, "vip");
    assert_eq!(app.tabs(), ["customers"]);
    let main = app.enter_other_window();
    app.until_role(Role::ColumnHeader, "total");
    assert_eq!(app.tabs(), ["orders"]);

    let from = app.until_role(Role::Tab, "orders").bounds().center();
    let main_place = main.update(&mut app.cx, |_, window, _| window.bounds().center()).unwrap();
    app.act(|window, cx| {
        let to = main_place - window.bounds().origin;
        window.drag(from, to, cx);
    });
    app.window = main;
    app.until_role(Role::ColumnHeader, "total");
    assert_eq!(app.tabs(), ["customers", "orders"]);
}

#[test]
fn a_result_takes_its_edits_and_its_order_to_another_window() {
    let mut app = Driver::open_editor("SELECT * FROM customers|");
    app.key("secondary-enter");
    app.until_label("1-6 of 6");
    app.click_role(Role::ColumnHeader, "vip");
    app.choose_in_header("name", "Add to Sort");
    app.choose_in_cell("city", 1, "Edit as SQL");
    app.key("secondary-a");
    app.type_text("lower(name)");
    app.key("enter");
    app.choose_in_menu(Role::Tab, "customers", "Open in New Tab");
    app.screenshot("edits in a tab");
    app.choose_in_menu(Role::Tab, "customers", "Open in New Window");
    let main = app.enter_other_window();
    app.until_label("1-6 of 6");
    app.screenshot("result in its own window");
    assert_eq!(app.copy_cell("city", 1), "lower(name)");
    app.click("Submit");
    app.until_scalar("SELECT city FROM customers WHERE id = 3", "chloe roux");
    app.until_cell("city", 1, "chloe roux");

    app.choose_in_menu(Role::Tab, "customers", "Move to Main Window");
    app.window = main;
    app.until_role(Role::ColumnHeader, "email");
    assert_eq!(app.copy_cell("city", 1), "chloe roux");
}
