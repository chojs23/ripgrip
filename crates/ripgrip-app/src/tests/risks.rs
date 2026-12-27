//! Questions before a change.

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

#[test]
fn a_data_source_can_ask_before_each_change() {
    let mut app = Driver::open();
    app.choose_in_menu(Role::TreeItem, "shop", "Properties…");
    app.click_role(Role::Tab, "Options");
    app.click_role(Role::CheckBox, "Ask before changes");
    app.screenshot("ask option");
    app.click("OK");
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");

    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("SELECT name AS found FROM customers; UPDATE customers SET city = 'Porto' WHERE id = 1");
    app.key("home");
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "found");
    app.key("end");
    app.key("secondary-enter");
    app.until_label("Run This on shop?");
    app.until_label("UPDATE customers SET city = 'Porto' WHERE id = 1");
    app.screenshot("ask console");
    let city = "SELECT city FROM customers WHERE id = 1";
    // The key that runs a statement does not answer the question.
    app.key("secondary-enter");
    app.click("Cancel");
    assert_eq!(app.scalar(city), "Seoul");
    app.key("secondary-enter");
    app.click("Run");
    app.until_scalar(city, "Porto");

    app.open_tree_item("customers");
    app.click_cell("city", 0, 2);
    app.key("secondary-a");
    app.type_text("Faro");
    app.key("enter");
    app.click("Submit");
    app.until_label("Submit to shop?");
    app.until_label("1 row will change.");
    app.screenshot("ask submit");
    assert_eq!(app.scalar(city), "Porto");
    app.click("Submit");
    app.until_label("Changes to customers submitted");
    assert_eq!(app.scalar(city), "Faro");

    // Whoever has read the statements is not asked again.
    app.click_cell("city", 0, 2);
    app.key("secondary-a");
    app.type_text("Lagos");
    app.key("enter");
    app.click("Preview Pending Changes");
    app.click("Submit");
    app.until_scalar(city, "Lagos");
}

fn ask_before_changes(app: &mut Driver, source: &str) {
    app.choose_in_menu(Role::TreeItem, source, "Properties…");
    app.click_role(Role::Tab, "Options");
    app.click_role(Role::CheckBox, "Ask before changes");
    app.click("OK");
}

#[test]
fn a_comparison_asks_for_the_data_source_that_it_changes() {
    let mut app = Driver::open_files(&[
        ("shop", SHOP),
        ("staging", &format!("{SHOP} UPDATE customers SET city = 'Busan' WHERE id = 1;")),
    ]);
    ask_before_changes(&mut app, "staging");
    app.open_tree_item("shop");
    app.choose_in_menu(Role::TreeItem, "customers", "Compare Data…");
    app.click("Data source to match");
    app.click_role(Role::MenuItem, "staging");
    app.click("Swap");
    app.click("Compare");
    app.until_label("1 changed");
    app.click("Submit");
    app.until_label("Submit to staging?");
    app.click("Cancel");
    app.click("Swap");
    app.click("Compare");
    app.until_label("1 changed");
    app.click("Submit");
    app.until_scalar("SELECT city FROM customers WHERE id = 1", "Busan");
}

#[test]
#[ignore = "needs the servers of compose.yaml"]
fn a_call_that_may_change_something_asks_each_time_it_runs() {
    let mut app = Driver::open_postgres();
    ask_before_changes(&mut app, "server");
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("CREATE FUNCTION pg_temp.visit(int) RETURNS int LANGUAGE sql AS 'SELECT $1 + 40'");
    app.key("secondary-enter");
    app.click("Run");
    app.until("the question to go", |window| window.find_all_by_label("Run This on server?").is_empty().then_some(()));

    app.click_role(Role::MultilineTextInput, "SQL");
    app.key("secondary-a");
    app.type_text("SELECT :visits AS visits");
    app.key("secondary-enter");
    app.until_label("Parameters");
    app.type_text("pg_temp.visit(2)");
    app.click_role(Role::CheckBox, "SQL");
    app.click("Run");
    app.until_label("Run This on server?");
    app.until_label("SELECT pg_temp.visit(2) AS visits");
    app.screenshot("ask with the values");
    app.click("Run");
    app.until_cell("visits", 0, "42");

    app.click("Reload Page");
    app.until_label("Run This on server?");
    app.screenshot("ask to run again");
    app.click("Run");
    app.until_label("1-1 of 1");
}

#[test]
#[ignore = "needs the servers of compose.yaml"]
fn values_that_the_database_makes_up_are_loaded_before_the_next_edit() {
    let mut app = Driver::open_postgres();
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text(
        "CREATE TABLE IF NOT EXISTS risky_prices (id int PRIMARY KEY, price int);
        INSERT INTO risky_prices VALUES (1, 100) ON CONFLICT DO NOTHING; SELECT 1 AS ready",
    );
    app.key("secondary-a");
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "ready");
    app.until_role(Role::TreeItem, "risky_prices");
    ask_before_changes(&mut app, "server");

    app.click_role(Role::MultilineTextInput, "SQL");
    app.key("secondary-a");
    app.type_text("SELECT * FROM risky_prices FOR UPDATE");
    app.key("secondary-enter");
    app.click("Run");
    app.until_label("1-1 of 1");
    app.choose_in_cell("price", 0, "Edit as SQL");
    app.type_text(" * 2");
    app.key("enter");
    app.click("Submit");
    app.until_label("Submit to server?");
    // The result is drawn after the question, so its button comes last.
    let agree = app.until("the button", |window| window.find_all_by_label("Submit").into_iter().next());
    app.click_element(&agree, 1);
    app.until_label("Not refreshed, as this may change something each time");
    app.screenshot("submitted without a reload");
    app.click_cell("price", 0, 1);
    app.type_text("7");
    app.key("enter");
    app.click("Submit");
    app.until_label("These rows are out of date. Reload them first.");
}
