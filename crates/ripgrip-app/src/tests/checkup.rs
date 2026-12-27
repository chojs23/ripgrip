//! Looks for missing and needless indexes.

use super::*;

#[test]
fn a_check_finds_missing_and_needless_indexes_and_fixes_them() {
    let shop = "CREATE TABLE customers (id INTEGER PRIMARY KEY, city TEXT, name TEXT);
        CREATE INDEX customers_city ON customers (city);
        CREATE INDEX customers_city_name ON customers (city, name);
        CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER REFERENCES customers (id));
        CREATE TABLE visits (day TEXT)";
    let mut app = Driver::open_files(&[("shop", shop)]);
    app.choose_in_menu(Role::TreeItem, "shop", "Check Database");
    app.click_role(Role::Tab, "Missing Indexes 1");
    app.until_cell("refers to", 0, "customers");
    app.screenshot("checkup");
    app.click("Create Index…");
    app.until_label("Cancel");
    app.screenshot("checkup create");
    app.click_role(Role::Button, "Create");
    app.until_role(Role::Tab, "Missing Indexes");
    app.until_label("Nothing found");

    app.click_role(Role::Tab, "Duplicates 1");
    app.until_cell("covered by", 0, "customers_city_name");
    app.click("Drop Index…");
    app.click_role(Role::Button, "Drop");
    app.until_role(Role::Tab, "Duplicates");
    app.click_role(Role::Tab, "No Primary Key 1");
    app.until_cell("table", 0, "visits");
    let indexes = "SELECT group_concat(name) FROM (SELECT name FROM sqlite_master WHERE type = 'index' ORDER BY name)";
    assert_eq!(app.scalar(indexes), "customers_city_name,orders_customer_id_idx");
}
