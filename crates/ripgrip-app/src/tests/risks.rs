//! Questions before a change of the structure.

use super::*;

#[test]
fn a_change_that_loses_data_asks_first() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("CREATE TABLE draft (id INT); DROP TABLE draft; DROP TABLE orders");
    app.key("secondary-a");
    app.key("secondary-enter");
    app.until_label("Run This SQL?");
    app.until_label("Drops orders with all its rows.");
    app.screenshot("risky change");
    app.click("Cancel");
    let count = "SELECT count(*) FROM sqlite_master WHERE name = 'orders'";
    assert_eq!(app.scalar(count), "1");
    app.key("secondary-enter");
    app.click("Run");
    app.until_scalar(count, "0");
}
