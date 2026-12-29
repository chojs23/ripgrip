//! Queries over the tables of several data sources.

use super::*;

#[test]
fn a_console_joins_the_tables_of_two_data_sources() {
    let levels = "CREATE TABLE levels (customer INTEGER, level TEXT);
                  INSERT INTO levels VALUES (2, 'gold'), (4, 'silver')";
    let mut app = Driver::open_files(&[("crm", levels), ("shop", SHOP)]);
    app.click("New Data Source or Folder");
    app.click_role(Role::MenuItem, "Several Data Sources");
    app.until_label("Data Sources");
    app.screenshot("joined dialog");
    app.click_role(Role::Button, "OK");
    app.choose_in_menu(Role::TreeItem, "all", "New Query Console");
    app.until_role(Role::Tab, "console");

    // The first dot loads the structure of that data source.
    app.type_text("SELECT c.name, l.level FROM shop.customers c JOIN crm.");
    app.until("levels", |window| window.find_all_by_label("levels").into_iter().filter(|e| e.visible()).nth(1));
    app.screenshot("joined completion");
    app.key("enter");
    app.type_text(" l ON l.customer = c.id ORDER BY c.id");
    app.key("secondary-enter");
    app.until_cell("level", 0, "gold");
    app.screenshot("joined result");

    // The table opens where it really is.
    app.click("SQL");
    app.key("secondary-a");
    app.key("right");
    app.run_command("Open Data");
    app.until_label("1-6 of 6");
    app.screenshot("joined origin");
    assert_eq!(app.tabs(), ["console", "customers", "Output"]);
}
