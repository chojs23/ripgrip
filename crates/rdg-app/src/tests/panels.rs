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
