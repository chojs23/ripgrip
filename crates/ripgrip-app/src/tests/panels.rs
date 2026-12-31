//! The panels around the tabs.

use super::*;

#[test]
fn panels_move_to_another_side_and_stay_there_after_a_restart() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.choose_in_menu(Role::Button, "Notifications", "Move to the Bottom");
    app.choose_in_menu(Role::Button, "Database Explorer", "Move to the Right");
    app.until("the explorer on the right", |window| {
        let tree = window.find_all_by_role(Role::Tree).into_iter().find(|tree| tree.visible())?;
        (tree.bounds().left() > px(700.)).then_some(())
    });
    // The line above the panel changes its size.
    let panel = app.until_role(Role::List, "Notifications").bounds();
    let edge = gpui_kit::point(panel.center().x, panel.top() - px(3.));
    app.act(|window, cx| window.drag(edge, gpui_kit::point(edge.x, edge.y - px(100.)), cx));
    app.screenshot("panels at other sides");
    let larger = app.until_role(Role::List, "Notifications").bounds();
    assert!((larger.size.height - panel.size.height - px(100.)).abs() < px(8.), "{panel:?} {larger:?}");
    app.key("secondary-q");

    let mut app = Driver::start(app.folder);
    assert_eq!(app.until_role(Role::List, "Notifications").bounds(), larger);
    let tree = app.until_role(Role::Tree, "Database Explorer");
    assert!(tree.bounds().left() > px(700.));

    app.key("secondary-shift-f12");
    app.until("only the tabs", |window| window.find_all_by_role(Role::Tree).is_empty().then_some(()));
    app.key("secondary-shift-f12");
    app.until_role(Role::Tree, "Database Explorer");
    app.until_role(Role::List, "Notifications");
}

#[test]
fn the_tabs_can_be_a_list_on_the_left() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    for name in ["customers", "orders"] {
        app.open_tree_item(name);
        app.until_role(Role::Tab, name);
    }
    app.click("Settings");
    app.click_role(Role::ListItem, "Tabs");
    app.click("Place of the tabs");
    app.click_role(Role::MenuItem, "On the left");
    app.key("escape");
    app.click_role(Role::Tab, "customers");
    app.until_role(Role::ColumnHeader, "vip");
    app.screenshot("tabs on the left");
    let [first, second] = ["customers", "orders"].map(|name| app.until_role(Role::Tab, name).bounds());
    assert_eq!(first.left(), second.left());
    assert!(first.bottom() <= second.top() && second.bottom() < px(200.), "{first:?} {second:?}");
    assert!(app.until_role(Role::TreeItem, "shop").bounds().top() > second.bottom());

    app.act(|window, cx| window.drag(second.center(), first.center(), cx));
    app.until_role(Role::ColumnHeader, "total");
    assert_eq!(app.tabs(), ["orders", "customers"]);
    app.key("secondary-q");

    let mut app = Driver::start(app.folder);
    assert_eq!(app.until_role(Role::Tab, "orders").bounds(), first);
}

#[test]
fn notifications_keep_every_message() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.choose_in_menu(Role::TreeItem, "orders", "Drop…");
    app.click("Drop");
    app.until("the message", |window| window.find_all_by_label("orders dropped").pop());
    app.click_role(Role::Button, "Notifications");
    app.until_role(Role::ListItem, "orders dropped");
    app.screenshot("notifications");
    app.click("Clear All");
    let is_empty = |window: &Window| window.find_all_by_role(Role::ListItem).is_empty().then_some(());
    app.until("no messages", is_empty);
}

#[test]
fn the_structure_of_a_tab_leads_to_its_parts() {
    let mut app =
        Driver::open_editor("SELECT 1;\n\nUPDATE orders SET note = 'x';\n\nDELETE FROM orders WHERE id = 5;|");
    app.key("secondary-7");
    app.click_role(Role::TreeItem, "UPDATE orders SET note = 'x'");
    app.screenshot("structure of a script");
    // The caret is in front of the statement now.
    app.type_text("-- all of them ");
    assert_eq!(
        app.copy_all(),
        "SELECT 1;\n\n-- all of them UPDATE orders SET note = 'x';\n\nDELETE FROM orders WHERE id = 5;"
    );

    app.choose_in_menu(Role::TreeItem, "orders", "Open Data");
    app.until_role(Role::ColumnHeader, "total");
    app.click_role(Role::TreeItem, "status");
    app.screenshot("structure of a table");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "paid");

    // The columns of a table without rows can be gone to as well.
    app.click_field("WHERE");
    app.type_text("id < 0");
    app.key("enter");
    app.until_label("0 rows");
    app.open_tree_item("note");
    app.until_role(Role::ColumnHeader, "note");
}

#[test]
fn the_output_shows_what_the_tab_in_front_has_run() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_role(Role::ColumnHeader, "total");
    app.click_role(Role::Button, "Database Output");
    let line = |starts: &'static str, ends: &'static str| {
        move |window: &Window| {
            let lines = window.find_all_by_role(Role::Label);
            let is_it = |text: &str| text.starts_with(starts) && text.contains(ends);
            lines.into_iter().find(|line| line.visible() && line.label().is_some_and(is_it)).map(|_| ())
        }
    };
    app.until("the statement", line("shop> SELECT", "orders"));
    app.until("the rows", line("500 rows retrieved starting from 1 in ", "fetching: "));
    app.screenshot("output of a table");

    app.open_tree_item("customers");
    app.until("the other statement", line("shop> SELECT", "customers"));
    app.click("Output of customers");
    app.click("orders");
    app.until("the first statement again", line("shop> SELECT", "orders"));
    app.screenshot("output of a chosen tab");
}

#[test]
fn a_console_has_its_log_and_its_results_in_one_panel() {
    let mut app = Driver::open_editor("SELECT id, status FROM orders;|");
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "status");
    assert_eq!(app.tabs(), ["console", "Output", "orders"]);
    app.screenshot("results in the output panel");

    app.click_role(Role::Tab, "Output");
    app.until("the rows", |window| {
        let lines = window.find_all_by_role(Role::Label);
        let is_it = |text: &str| text.starts_with("500 rows retrieved starting from 1 in ");
        let lines: Vec<_> = lines.into_iter().filter(|line| line.label().is_some_and(is_it)).collect();
        (lines.len() == 1).then_some(())
    });
    app.screenshot("log in the output panel");

    app.click("Hide");
    app.until("the panel is gone", |window| {
        window.find_all_by_role(Role::Tab).iter().all(|tab| tab.label() != Some("Output")).then_some(())
    });
    app.click_role(Role::Button, "Database Output");
    app.until_role(Role::Tab, "orders");
}

#[test]
fn problems_are_listed_and_lead_to_their_place() {
    let mut app = Driver::open_editor("SELECT id FROM orders;\nSELECT nme FROM customers;|");
    app.key("secondary-6");
    let problem = app.until("the problem", |window| {
        let lines = window.find_all_by_role(Role::TreeItem);
        lines.into_iter().find(|line| line.label().is_some_and(|label| label.contains("nme")))
    });
    app.screenshot("problems");
    app.key("escape");
    app.key("end");
    app.key("secondary-6");
    app.click_element(&problem, 1);
    app.type_text("na");
    app.key("delete");
    app.until("no problems", |window| {
        let lines = window.find_all_by_role(Role::TreeItem);
        (!lines.iter().any(|line| line.label().is_some_and(|label| label.contains("nme")))).then_some(())
    });
    assert_eq!(app.copy_all(), "SELECT id FROM orders;\nSELECT name FROM customers;");
}

#[test]
fn the_status_bar_tells_where_the_user_is() {
    let mut app = Driver::open_editor("SELECT id\nFROM ord|ers");
    app.until_role(Role::Button, "2:9");
    app.key("alt-up");
    app.until_role(Role::Button, "2:12 (6 characters)");
    app.screenshot("status bar of a console");
    app.click_role(Role::Button, "2:12 (6 characters)");
    app.until_label("Go to Line");
    app.type_text("1:3");
    app.key("enter");
    app.until_role(Role::Button, "1:3");

    app.open_tree_item("orders");
    app.until_role(Role::ColumnHeader, "total");
    app.screenshot("status bar of a table");
    app.click_role(Role::Link, "main");
    app.until("the schema in the explorer", |window| {
        let nodes = window.find_all_by_role(Role::TreeItem);
        nodes.iter().any(|node| node.label() == Some("main") && node.selected() == Some(true)).then_some(())
    });
}

#[test]
fn the_tabs_can_have_all_the_room() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    let usual = app.until_role(Role::ColumnHeader, "total").bounds().size.height;
    app.run_command("Focus Mode");
    app.until("no panel", |window| window.find_all_by_role(Role::TreeItem).is_empty().then_some(()));
    app.screenshot("focus mode");
    app.click("Leave Focus Mode");
    app.until_role(Role::TreeItem, "orders");

    app.run_command("Presentation Mode");
    let larger = app.until_role(Role::ColumnHeader, "total").bounds().size.height;
    assert!(larger > usual * 1.4);
    app.screenshot("presentation mode");
    assert!(app.act(|window, _| window.is_fullscreen()));
    app.click("Leave Presentation Mode");
    app.until_role(Role::TreeItem, "orders");
    assert!(!app.act(|window, _| window.is_fullscreen()));
}

/// Zooming makes less of everything fit into the window, as a small window does.
#[test]
fn a_panel_leaves_room_for_the_tabs() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.key("secondary-shift-l");
    app.type_text("SELECT 1");
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "1");
    for _ in 0..10 {
        app.run_command("Zoom In");
    }
    let editor = app.until_role(Role::MultilineTextInput, "SQL").bounds().size.height;
    let zoom = app.act(|_, cx| crate::settings::settings(cx).zoom);
    assert!(editor > px(100.) * (zoom as f32 / 100.), "{editor} at {zoom}%");
}

#[test]
fn a_bookmark_leads_back_to_its_line() {
    let toggle = if cfg!(target_os = "macos") { "f3" } else { "ctrl-f2" };
    let mut app = Driver::open_editor("SELECT 1;\nSELECT 2|;\nSELECT 3;");
    app.key(toggle);
    app.key("up");
    app.key("home");
    app.type_text("-- first\n");
    app.key("secondary-2");
    app.until_role(Role::TreeItem, "SELECT 2;");
    app.key("f2");
    app.type_text("the second");
    app.key("enter");
    app.until_role(Role::TreeItem, "the second");
    app.screenshot("bookmarks");

    // It is still there after a restart, and opens its console.
    app.key("secondary-w");
    app.key("secondary-q");
    let mut app = Driver::start(app.folder);
    app.click_role(Role::TreeItem, "the second");
    app.until_role(Role::Button, "3:1");
    app.key(toggle);
    app.until("no bookmark", |window| window.find_all_by_label("the second").is_empty().then_some(()));
}
