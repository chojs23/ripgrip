//! Columns and views that only the user knows.

use super::*;

#[test]
fn a_virtual_column_is_worked_out_for_each_row() {
    let mut app = Driver::open_files(&[(
        "shop",
        "CREATE TABLE items (id INTEGER PRIMARY KEY, price INTEGER, amount INTEGER);
         INSERT INTO items VALUES (1, 5, 2), (2, 3, 1), (3, 7, 3);",
    )]);
    app.open_tree_item("shop");
    app.open_tree_item("items");
    app.until_role(Role::ColumnHeader, "amount");
    app.choose_in_menu(Role::TreeItem, "items", "Add Virtual Column…");
    app.until_label("Virtual Column of items");
    app.type_text("total");
    app.key("tab");
    // The space closes the completions.
    app.type_text("price * amount ");
    app.screenshot("virtual column dialog");
    app.key("enter");

    // The tab was open before.
    app.until_role(Role::ColumnHeader, "total");
    assert_eq!(app.copy_cell("total", 2), "21");
    app.choose_below_cell("total", 0, "Filter by", "\"total\" = 10");
    app.until_label("1-1 of 1");
    app.screenshot("virtual column");
    app.key("secondary-q");

    let mut app = Driver::start(app.folder);
    app.until_role(Role::ColumnHeader, "total");
    app.click_role(Role::TreeItem, "items");
    app.key("right");
    app.open_tree_item("columns");
    app.choose_in_menu(Role::TreeItem, "total", "Remove");
    app.until("the column to be gone", |window| window.find_all_by_label("total").is_empty().then_some(()));
}

#[test]
fn a_virtual_view_shows_what_its_query_finds() {
    let mut app = Driver::open_files(&[("shop", SHOP)]);
    app.open_tree_item("shop");
    app.choose_in_menu(Role::TreeItem, "main", "Add Virtual View…");
    app.until_label("Virtual View");
    app.type_text("newest");
    app.key("tab");
    app.type_text("SELECT email FROM customers ORDER BY id DESC ");
    app.screenshot("virtual view dialog");
    app.click("Add");
    app.open_tree_item("newest");
    app.until_role(Role::ColumnHeader, "email");
    app.screenshot("virtual view");
    app.key("secondary-q");

    let mut app = Driver::start(app.folder);
    app.until_role(Role::ColumnHeader, "email");
    assert_eq!(app.tabs(), ["newest"]);
}
