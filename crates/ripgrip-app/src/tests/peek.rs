//! The rows behind a foreign key, in a window below the cell.

use super::*;

#[test]
fn the_customer_of_an_order_is_seen_without_leaving_the_orders() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.click_cell("customer_id", 1, 1);
    app.key("f1");
    app.until_role(Role::Cell, "Chloe Roux");
    app.screenshot("peek at one row");
    app.key("down");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "Chloe Roux");

    app.click("Go to Referenced Row");
    app.until_role(Role::ColumnHeader, "email");
    assert_eq!(app.copy_cell("email", 0), "chloe@example.com");
}

#[test]
fn the_window_goes_on_from_the_orders_of_a_customer_and_back() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_label("1-6 of 6");
    app.choose_in_cell("name", 2, "Preview Referenced Rows");
    app.until_label("First 10 rows");
    app.screenshot("peek at several rows");
    app.key("right");
    app.key("f1");
    app.until_role(Role::Cell, "Lyon");
    app.click("Back");
    app.until_label("First 10 rows");

    app.key("escape");
    app.key("right");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "chloe@example.com");
}
