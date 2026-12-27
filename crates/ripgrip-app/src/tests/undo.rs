//! Puts back what statements have changed.

use super::*;

#[test]
fn the_rows_that_a_statement_has_changed_are_put_back() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.key("secondary-shift-l");
    app.until_label("SQL");
    let cities = "SELECT group_concat(id || ifnull(city, '')) FROM customers";
    let before = app.scalar(cities);
    for (sql, after) in [
        ("UPDATE customers SET city = 'Oslo' WHERE id < 4", "1Oslo,2Oslo,3Oslo,4Utrecht,5Osaka,6"),
        ("DELETE FROM customers WHERE id = 6", "1Oslo,2Oslo,3Oslo,4Utrecht,5Osaka"),
        ("UPDATE customers SET city = 'Rome' WHERE id = 1", "1Rome,2Oslo,3Oslo,4Utrecht,5Osaka"),
    ] {
        app.key("secondary-a");
        app.type_text(sql);
        app.key("secondary-enter");
        app.until_scalar(cities, after);
    }
    app.screenshot("undo output");

    app.run_command("Undo Executed Changes");
    app.until_label("Undo Executed Changes of shop");
    app.screenshot("undo list");
    app.type_text("oslo");
    app.key("enter");
    app.until_label("2 changed");
    app.click("1 row changed again since then. Put them back too");
    app.until_label("3 changed");
    app.screenshot("undo rows");
    app.click("Submit");
    app.until_label("The rows are as they were before");
    app.screenshot("undo done");

    app.choose_in_menu(Role::TreeItem, "shop", "Undo Executed Changes…");
    app.type_text("delete");
    app.key("enter");
    app.until_label("1 new");
    app.screenshot("undo delete");
    app.click("Submit");
    app.until_scalar(cities, &before);
}
