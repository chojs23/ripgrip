//! Work that goes on while the user does something else.

use gpui_kit::SystemNotificationResponse;
use ripgrip_db::Settings;

use super::*;
use crate::{app::answer, console_session::ConsoleSession, tasks::Origin};

#[test]
fn work_goes_on_without_its_dialog_until_it_is_stopped() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "customers");
    let endless = "WITH RECURSIVE n (x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n) SELECT count(*) FROM n";
    let path = app.folder.path().join("endless.sql");
    std::fs::write(&path, format!("UPDATE customers SET name = ({endless});")).unwrap();
    let source = Store::new(app.folder.path()).load_sources().unwrap()[0].id;
    let main = app.main.clone();
    app.act(|window, cx| main.update(cx, |main, cx| main.run_files(vec![path], Some((source, None)), window, cx)));
    app.agree_to_run();
    app.click("Run in Background");
    // The app can be used in the meantime.
    app.open_tree_item("orders");
    app.until_role(Role::ColumnHeader, "total");
    app.key("secondary-q");
    app.until_role(Role::Button, "Quit");
    app.key("escape");
    app.click_role(Role::Button, "Run endless.sql in shop");
    app.until_role(Role::Button, "Stop");
    app.screenshot("tasks");
    app.click_role(Role::Button, "Stop");
    app.click_role(Role::Button, "Notifications");
    app.until_label("Run endless.sql in shop: Line 1: Cancelled\nNothing was run before that.");
    app.screenshot("task stopped");
}

#[test]
fn a_notification_of_the_system_leads_to_the_tab() {
    let folder = Driver::open().folder;
    Store::new(folder.path()).save_settings(&Settings { tell_after: Some(0), ..Settings::default() }).unwrap();
    let mut app = Driver::start_behind(folder, MemorySecrets::default());
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_role(Role::ColumnHeader, "total");
    let main = app.main.clone();
    let tab = app.act(|_, cx| main.read(cx).open_table_tab().unwrap().entity_id());
    app.open_tree_item("customers");
    app.until_role(Role::ColumnHeader, "email");
    let response = SystemNotificationResponse { tag: Origin::Tab(tab).tag(), action_id: None };
    app.act(|_, cx| answer(&response, cx));
    app.until_role(Role::ColumnHeader, "total");
}

#[test]
fn the_system_tells_about_a_transaction_that_was_left_open() {
    let mut app = Driver::start_behind(Driver::folder_with(&[("shop", SHOP)]), MemorySecrets::default());
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("BEGIN");
    app.key("secondary-enter");
    app.until_ready("Commit");
    app.open_tree_item("orders");
    app.until_role(Role::ColumnHeader, "total");
    app.cx.advance_clock(Duration::from_secs(300));
    let origin = app.act(|_, cx| ConsoleSession::forgotten(cx)[0].read(cx).origin()).unwrap();
    let response = SystemNotificationResponse { tag: origin.tag(), action_id: None };
    app.act(|_, cx| answer(&response, cx));
    app.until_label("Tx: Auto");
}

#[test]
fn the_log_has_what_the_app_runs_for_itself_too() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_role(Role::ColumnHeader, "city");
    app.run_command("SQL Log");
    app.until_label("SQL Log");
    app.screenshot("log");
    app.type_text("sqlite_master");
    app.key("enter");
    assert!(app.clipboard().contains("sqlite_master"), "{}", app.clipboard());
}
