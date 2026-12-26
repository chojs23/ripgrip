//! Running SQL in a console, and what becomes of the results.

use super::*;

#[test]
fn a_pinned_result_stays_next_to_new_ones() {
    let mut app = Driver::open_editor("-- Everyone\nSELECT * FROM customers;\n\nSELECT * FROM or|ders");
    app.key("secondary-a");
    app.key("secondary-enter");
    app.until_role(Role::Tab, "orders");
    app.choose_in_menu(Role::Tab, "Everyone", "Pin Tab");
    app.choose_in_menu(Role::Tab, "Everyone", "Rename…");
    app.key("secondary-a");
    app.type_text("Before");
    app.key("enter");
    app.until_role(Role::Tab, "Before");

    app.run_command("Execute");
    app.until_role(Role::Tab, "Everyone");
    app.until_role(Role::Tab, "orders");
    assert_eq!(app.tabs(), ["console", "Output", "Before", "Everyone", "orders"]);
    app.screenshot("pinned result");
    app.choose_in_menu(Role::Tab, "Before", "Close Others");
    app.click_role(Role::Tab, "Before");
    app.until_label("1-6 of 6");
    assert_eq!(app.tabs(), ["console", "Output", "Before"]);
}

#[test]
fn a_part_of_the_sql_can_be_picked_to_run() {
    let mut app = Driver::open_editor(
        "SELECT 1 AS one;\n\nSELECT count(*) AS big FROM (SELECT * FROM orders WHERE| total > 1000);\n\nSELECT 3 AS three",
    );
    app.run_command("Choose What to Execute");
    app.until_label("to the end: 2 statements");
    app.screenshot("choose what to execute");
    app.click_role(Role::ListItem, "SELECT * FROM orders WHERE total > 1000");
    app.until_label("1-400 of 400");

    app.click("Settings");
    app.click_role(Role::ListItem, "SQL Editor");
    app.click("Without a selection, Execute runs");
    app.click_role(Role::MenuItem, "From the caret to the end");
    app.key("escape");
    app.run_command("Execute or Submit");
    app.until_label("three");
    assert_eq!(app.tabs(), ["console", "Output", "orders", "result"]);
}

#[test]
fn the_rows_of_a_query_become_a_table_of_another_data_source() {
    let mut app = Driver::open_files(&[("archive", "CREATE TABLE notes (id INTEGER)"), ("shop", SHOP)]);
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.choose_in_menu(Role::TreeItem, "shop", "New Query Console");
    app.type_text("SELECT id, total * 2 AS twice, note AS id FROM orders");
    app.key("secondary-enter");
    app.until_label("1-500 of 500+");
    app.click("Export All Rows");
    app.click_role(Role::MenuItem, "Table of a Data Source…");
    app.until_label("All rows of the query. Only 500 rows loaded");
    app.click("Target data source");
    app.click_role(Role::MenuItem, "archive");
    app.screenshot("copy rows");
    app.click("Copy");
    app.until_label("1200 rows copied into orders");
    let archive = rusqlite::Connection::open(app.folder.path().join("archive.db")).unwrap();
    let found = |row: &rusqlite::Row| Ok((row.get(0)?, row.get(1)?, row.get(2)?));
    let row = archive.query_row("SELECT count(*), max(twice), max(id_2) FROM orders", [], found).unwrap();
    assert_eq!(row, (1200, 3000.0, "gift wrap".to_owned()));
}
