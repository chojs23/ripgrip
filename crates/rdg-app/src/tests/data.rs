//! The table of rows, in a table tab and in the results of a console.

use super::*;

impl Driver {
    /// Chooses something in a submenu of the menu of a cell.
    #[track_caller]
    fn choose_below_cell(&mut self, column: &str, row: usize, menu: &str, item: &str) {
        self.choose_in_cell(column, row, menu);
        self.click_role(Role::MenuItem, item);
    }
}

#[test]
fn rows_of_a_table_are_filtered_by_the_value_of_a_cell() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_label("1-500 of 500+");
    app.choose_below_cell("status", 0, "Filter by", "\"status\" = 'paid'");
    app.until_label("1-400 of 400");
    app.choose_below_cell("total", 1, "Filter by", "\"total\" <= 5");
    app.until_label("1-2 of 2");
}

#[test]
fn a_column_shows_only_the_values_that_the_user_has_chosen() {
    let mut app = Driver::open_editor("SELECT status, count(*) AS orders FROM orders GROUP BY status ORDER BY status|");
    app.key("secondary-enter");
    app.until_label("1-3 of 3");
    app.choose_in_menu(Role::ColumnHeader, "status", "Filter…");
    app.until_label("Filter status");
    app.type_text("d");
    app.screenshot("filter of a column");
    app.click_role(Role::CheckBox, "paid");
    app.key("enter");
    app.until_label("1 of 3 rows shown");
    app.click_cell("status", 0, 1);
    assert_eq!(app.copy_all(), "done\t400");
    app.screenshot("filtered column");

    app.click("1 of 3 rows shown");
    app.until("all rows", |window| window.try_find_by_label("1 of 3 rows shown").is_none().then_some(()));
    app.choose_below_cell("status", 0, "Filter by", "status ≠ done");
    app.until_label("2 of 3 rows shown");
}

#[test]
fn rows_and_columns_change_places() {
    let mut app = Driver::open_editor("SELECT * FROM customers WHERE id < 4|");
    app.key("secondary-enter");
    app.until_label("1-3 of 3");
    app.click("Data Options");
    app.click_role(Role::MenuItem, "Transpose");
    app.click_role(Role::Cell, "Ada Park");
    app.key("down");
    app.key("shift-right");
    app.screenshot("transposed");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "ada@example.com\tben@example.com");
    app.key("secondary-a");
    app.key("secondary-c");
    assert_eq!(app.clipboard().lines().next(), Some("1\t2\t3"));

    app.run_command("Execute");
    app.until_label("1-3 of 3");
    app.click_role(Role::Cell, "Ada Park");
    app.key("up");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "1");
}

#[test]
fn rows_are_loaded_again_from_time_to_time() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_label("1-6 of 6");
    app.click("Data Options");
    app.click_role(Role::MenuItem, "Refresh Automatically");
    app.click_role(Role::MenuItem, "Every 5 s");
    app.until_label("Every 5 s");
    app.screenshot("refreshing");
    let database = rusqlite::Connection::open(app.folder.path().join("shop.db")).unwrap();
    database.execute("DELETE FROM customers WHERE id = 6", ()).unwrap();
    app.cx.advance_clock(Duration::from_secs(5));
    app.until_label("1-5 of 5");
}
