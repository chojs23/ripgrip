//! Foreign keys that only the user knows.

use super::*;

const KEY: &str = "orders_customer_id_fk";

#[test]
fn a_foreign_key_that_the_database_does_not_have_is_added_and_followed() {
    let mut app = Driver::open_files(&[("shop", &SHOP.replace(" REFERENCES customers(id)", ""))]);
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_role(Role::ColumnHeader, "customer_id");
    app.choose_in_menu(Role::TreeItem, "orders", "Add Virtual Foreign Key…");
    app.until_label("Virtual Foreign Key of orders");
    app.screenshot("virtual key dialog");
    app.key("enter");
    app.until_label(&format!("{KEY} created"));

    // The tab was open before.
    app.click_cell("customer_id", 1, 1);
    app.key("f4");
    app.until_role(Role::ColumnHeader, "email");
    assert_eq!(app.copy_cell("email", 0), "chloe@example.com");
    app.key("secondary-q");

    let mut app = Driver::start(app.folder);
    app.choose_in_menu(Role::TreeItem, "main", "Show Diagram");
    app.until_label("2 tables, 1 foreign key");
    app.click_role(Role::TreeItem, "orders");
    app.key("right");
    app.open_tree_item("foreign keys");
    app.until_role(Role::TreeItem, KEY);
    app.screenshot("virtual key");
    app.choose_in_menu(Role::TreeItem, KEY, "Remove");
    app.until_label("2 tables, 0 foreign keys");
}
