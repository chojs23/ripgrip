//! What the values of a column are like.

use super::*;

#[test]
fn a_column_is_summarized_in_all_rows_of_the_table() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_cell("status", 0, "paid");
    app.choose_in_header("total", "Column Summary…");
    app.until_label("Average: 750.625");
    app.until_label("0 – 50: 39 rows");
    app.screenshot("summary of numbers");
    app.click("Close");

    app.choose_in_header("note", "Column Summary…");
    app.until_label("NULL: 900 (75%)");
    app.screenshot("summary of texts");
    // A value leads to its rows.
    app.click("gift wrap: 300 (25%)");
    app.until_label("1-300 of 300");
}

#[test]
fn a_column_of_a_result_is_summarized_in_the_loaded_rows() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("SELECT upper(status) AS state FROM orders WHERE id <= 90");
    app.key("secondary-enter");
    app.choose_in_header("state", "Column Summary…");
    app.until_label("Different Values: 3");
    app.click("PAID: 30 (33.3%)");
    app.until_label("30 of 90 rows shown");
}
