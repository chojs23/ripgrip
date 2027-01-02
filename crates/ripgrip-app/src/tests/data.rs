//! The table of rows, in a table tab and in the results of a console.

use ripgrip_db::{Credentials, Session, Tunnels, Window as Rows};

use super::*;

impl Driver {
    /// Chooses something in a submenu of the menu of a cell.
    #[track_caller]
    pub fn choose_below_cell(&mut self, column: &str, row: usize, menu: &str, item: &str) {
        self.choose_in_cell(column, row, menu);
        self.click_role(Role::MenuItem, item);
    }

    /// Clicks on the header of a column while these keys are down, and waits for the rows.
    #[track_caller]
    pub fn sort_by(&mut self, column: &str, keys: Modifiers) {
        let header = self.until_role(Role::ColumnHeader, column).path().last().expect("an ID").clone();
        self.act(|window, cx| window.click_with_modifiers(header, keys, cx));
        self.until("the rows", |window| window.find_all_by_label("Cancel").is_empty().then_some(()));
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
fn the_last_page_is_found_in_tables_and_results() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_label("1-500 of 500+");
    app.click("Last Page");
    app.until_label("1001-1200 of 1200");
    app.click("1001-1200 of 1200");
    app.until_role(Role::MenuItem, "Count All Rows");
    app.screenshot("page sizes");
    app.click_role(Role::MenuItem, "100");
    app.until_label("1001-1100 of 1200");

    app.run_command("New Query Console");
    app.until_role(Role::Tab, "console");
    app.type_text("SELECT id, id FROM orders");
    app.key("secondary-enter");
    app.until_label("1-500 of 500+");
    app.click("Last Page");
    app.until_label("1001-1200 of 1200");
    app.click("1001-1200 of 1200");
    app.click_role(Role::MenuItem, "Other…");
    app.type_text("700");
    app.key("enter");
    app.until_label("701-1200 of 1200");
}

#[test]
fn a_filter_waits_for_enter_while_edits_are_submitted() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_label("1-500 of 500+");
    app.click("Next Page");
    app.until_label("501-1000 of 1000+");
    app.click_cell("note", 0, 1);
    app.type_text("late");
    app.key("enter");
    app.click_field("WHERE");
    app.type_text("note = 'late'");
    app.click("Submit");
    app.until_label("Changes to orders submitted");
    app.until_label("501-1000 of 1000+");
    app.click("Reload Page");
    app.until_label("1-1 of 1");
}

#[test]
fn an_edit_asks_before_it_replaces_what_somebody_else_has_written() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_label("1-500 of 500+");
    let id = app.copy_cell("id", 0);
    let note = format!("SELECT note FROM orders WHERE id = {id}");
    let write = |app: &Driver, note: &str| {
        let shop = rusqlite::Connection::open(app.folder.path().join("shop.db")).unwrap();
        shop.execute("UPDATE orders SET note = ?1 WHERE id = ?2", [note, &id]).unwrap();
    };
    app.click_cell("note", 0, 1);
    app.type_text("mine");
    app.key("enter");
    write(&app, "theirs");
    app.click("Submit");
    app.until_label("Newer Values in orders");
    app.until_label("theirs");
    app.screenshot("newer values");
    app.key("enter");
    assert_eq!(app.scalar(&note), "theirs");

    app.click("Submit");
    app.click("Save Anyway");
    app.until_label("Changes to orders submitted");
    assert_eq!(app.scalar(&note), "mine");

    app.until_ready("Reload Page");
    app.click_cell("note", 0, 1);
    app.type_text("mine again");
    app.key("enter");
    write(&app, "theirs again");
    app.click("Submit");
    app.click("Load New Values");
    assert_eq!(app.copy_cell("note", 0), "theirs again");
    app.key("secondary-z");
    assert_eq!(app.copy_cell("note", 0), "mine again");
    app.key("secondary-shift-z");
    assert_eq!(app.copy_cell("note", 0), "theirs again");
    assert_eq!(app.scalar(&note), "theirs again");
}

#[test]
fn a_table_is_sorted_by_several_columns() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_label("1-500 of 500+");
    app.sort_by("status", Modifiers::none());
    app.sort_by("total", Modifiers::shift());
    app.sort_by("total", Modifiers::shift());
    app.screenshot("sorted by two columns");
    assert_eq!([app.copy_cell("id", 0), app.copy_cell("id", 1)], ["1199", "1196"]);
    app.click_field("ORDER BY");
    assert_eq!(app.copy_all(), "\"status\", \"total\" DESC");
}

#[test]
fn a_result_is_sorted_by_several_columns() {
    let mut app = Driver::open_editor("SELECT id, status FROM orders WHERE id < 7 ORDER BY id|");
    app.key("secondary-enter");
    app.until_label("1-6 of 6");
    app.sort_by("status", Modifiers::none());
    app.choose_in_header("id", "Add to Sort");
    app.sort_by("id", Modifiers::shift());
    app.click_cell("id", 0, 1);
    app.screenshot("result sorted by two columns");
    assert_eq!(app.copy_all(), "5\tdone\n2\tdone\n6\tnew\n3\tnew\n4\tpaid\n1\tpaid");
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
fn cells_of_a_spreadsheet_are_pasted_into_a_table() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_label("1-6 of 6");
    app.click_cell("name", 5, 1);
    app.paste("Finn Berg\tfinn@example.com\t\"Bergen,\n\"\"west\"\"\"\r\nGio Neri\tgio@example.com\tBari\r\n");
    app.until_label("6 cells pasted");
    app.screenshot("pasted cells");
    app.click("Submit");
    let last = "SELECT group_concat(id || name || email || city, ';') FROM customers WHERE id > 5";
    app.until_scalar(last, "6Finn Bergfinn@example.comBergen,\n\"west\";7Gio Nerigio@example.comBari");
    app.until_label("1-7 of 7");

    // A NULL stays one on the way to other cells, and fills what is selected.
    app.click_cell("city", 1, 1);
    app.key("secondary-c");
    app.click_cell("email", 0, 1);
    app.key("shift-down");
    app.key("secondary-v");
    app.until_label("2 cells pasted");
    app.click("Submit");
    app.until_scalar("SELECT group_concat(id) FROM customers WHERE email IS NULL", "1,2,4");
}

#[test]
fn the_customer_of_an_order_is_picked_by_name() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_label("1-500 of 500+");
    app.click_cell("customer_id", 0, 1);
    app.key("shift-down");
    app.key("alt-down");
    app.until_role(Role::ListItem, "2 Ben Ortiz");
    app.screenshot("choices of a foreign key");
    app.type_text("chlo");
    app.until("no other customer", |window| window.try_find_by_label("2 Ben Ortiz").is_none().then_some(()));
    app.key("enter");
    app.screenshot("picked customer");
    app.click("Submit");
    app.until_scalar("SELECT group_concat(customer_id) FROM orders WHERE id < 5", "3,3,4,5");
}

#[test]
fn a_row_of_a_large_table_is_picked_with_its_whole_key() {
    let rooms = "CREATE TABLE rooms (house TEXT, number INTEGER, name TEXT, PRIMARY KEY (house, number));
         CREATE TABLE visits (id INTEGER PRIMARY KEY, house TEXT, number INTEGER,
             FOREIGN KEY (house, number) REFERENCES rooms (house, number));
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 900)
         INSERT INTO rooms SELECT CASE i % 2 WHEN 0 THEN 'east' ELSE 'west' END, i, 'Room ' || i FROM n;
         INSERT INTO visits (id) VALUES (1), (2);";
    let mut app = Driver::open_files(&[("shop", rooms)]);
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "visits");
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("SELECT number, house, id FROM visits");
    app.key("secondary-enter");
    app.until_label("1-2 of 2");
    app.click_cell("number", 1, 1);
    app.click_role(Role::Button, "Choose Value");
    app.until_label("First 200 rows");
    app.type_text("WEST 87");
    app.cx.advance_clock(Duration::from_secs(1));
    app.until_role(Role::ListItem, "west, 787 Room 787");
    app.screenshot("choices of a long key");
    app.click_role(Role::ListItem, "west, 787 Room 787");
    app.click("Submit");
    app.until_scalar("SELECT group_concat(id || ifnull(house || number, '')) FROM visits", "1,2west787");
}

#[test]
fn true_false_and_null_are_picked_from_the_menu_of_a_cell() {
    let tasks = "CREATE TABLE tasks (id INTEGER PRIMARY KEY, done BOOLEAN, seen BOOLEAN);
         INSERT INTO tasks VALUES (1, 0, 0), (2, 0, 0)";
    let mut app = Driver::open_files(&[("shop", tasks)]);
    app.open_tree_item("shop");
    app.open_tree_item("tasks");
    app.until_label("1-2 of 2");
    app.choose_in_cell("done", 0, "Choose Value");
    app.type_text("tr");
    app.key("enter");
    app.choose_in_cell("seen", 1, "Choose Value");
    app.key("ctrl-p");
    app.key("ctrl-p");
    app.screenshot("choices of a boolean");
    app.key("enter");
    app.click("Submit");
    app.until_scalar("SELECT group_concat(done || ifnull(seen, 'null'), ';') FROM tasks", "10;0null");
}

#[test]
fn changes_of_rows_are_taken_back_and_done_again() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_label("1-6 of 6");
    app.click_cell("city", 1, 1);
    app.paste("Porto\r\nOslo");
    app.until_label("2 cells pasted");
    app.click_cell("name", 5, 1);
    app.click("Delete Rows");
    app.click("Add Row");
    app.type_text("Finn Berg");
    app.key("enter");

    app.key("secondary-z");
    app.key("secondary-z");
    assert_eq!(app.copy_all().lines().count(), 6);
    app.key("secondary-z");
    app.screenshot("undone delete");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "6\tTest User\ttest@example.com\t\t0");
    app.click("Preview Pending Changes");
    let sql = app.until_role(Role::MultilineTextInput, "Pending Changes").value().unwrap_or_default().to_owned();
    let updates = ["'Porto' WHERE \"id\" = 2;", "'Oslo' WHERE \"id\" = 3;"];
    assert_eq!(sql, updates.map(|end| format!(r#"UPDATE "main"."customers" SET "city" = {end}"#)).join("\n"));
    app.key("escape");
    app.until("no dialog", |window| window.try_find_by_label("Pending Changes").is_none().then_some(()));
    app.key("secondary-z");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "\nLyon");

    app.key("secondary-shift-z");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "Porto\nOslo");
    (0..3).for_each(|_| app.key("secondary-shift-z"));
    app.screenshot("done again");
    app.key("secondary-enter");
    let rows = "SELECT group_concat(name || ' ' || ifnull(city, '-'), ', ') FROM customers WHERE id NOT IN (1, 4, 5)";
    app.until_scalar(rows, "Ben Ortiz Porto, Chloe Roux Oslo, Finn Berg -");
}

#[test]
fn typing_in_the_value_panel_is_taken_back_at_once() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_label("1-6 of 6");
    app.click_cell("city", 0, 1);
    app.click("Show Value Panel");
    for text in ["Busan", "Daegu"] {
        app.click_role(Role::MultilineTextInput, "Value");
        app.key("secondary-a");
        app.type_text(text);
        app.click_cell("name", 3, 1);
        app.click_cell("city", 0, 1);
    }
    app.click_cell("name", 3, 1);
    app.key("secondary-z");
    app.screenshot("undone typing");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "Busan");
    app.key("secondary-z");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "Seoul");
}

#[test]
fn what_the_user_types_goes_into_all_selected_cells() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_label("1-6 of 6");
    app.click_cell("city", 1, 1);
    app.key("shift-down");
    app.key("shift-down");
    app.type_text("Paris");
    app.screenshot("typing into several cells");
    app.key("enter");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "Paris\nParis\nParis");
}

#[test]
fn a_value_with_several_lines_is_edited_in_the_value_panel() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_label("1-6 of 6");
    app.click_cell("city", 0, 1);
    app.key("shift-f2");
    app.key("secondary-a");
    app.type_text("'two' || char(10) || 'lines'");
    app.key("enter");
    app.click("Submit");
    app.until_scalar("SELECT city FROM customers WHERE id = 1", "two\nlines");
    app.until_role(Role::Cell, "two↵lines");

    app.click_cell("city", 0, 2);
    app.until_role(Role::MultilineTextInput, "Value");
    app.type_text(" more");
    app.screenshot("editing lines");
    app.key("escape");
    app.key("down");
    app.key("down");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "Lyon");
    app.click("Submit");
    app.until_scalar("SELECT city FROM customers WHERE id = 1", "two\nlines more");
}

#[test]
fn a_tab_stays_in_a_text_that_is_edited() {
    let notes = "CREATE TABLE notes (id INTEGER PRIMARY KEY, text TEXT);
         INSERT INTO notes (text) VALUES ('one' || char(9) || 'two')";
    let mut app = Driver::open_files(&[("shop", notes)]);
    app.open_tree_item("shop");
    app.open_tree_item("notes");
    app.until_label("1-1 of 1");
    app.click_cell("text", 0, 2);
    app.until_role(Role::MultilineTextInput, "Value");
    app.type_text(" three");
    app.click("Submit");
    app.until_scalar("SELECT text FROM notes", "one\ttwo three");
}

#[test]
fn a_cell_takes_sql_instead_of_a_value() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_label("1-6 of 6");
    app.click_cell("name", 1, 1);
    app.key("shift-down");
    app.key("shift-f2");
    app.type_text(" || (id");
    app.screenshot("editing sql");
    app.key("enter");
    app.click("Submit");
    app.until_label("The SQL for name cannot be used: the parentheses do not match");
    app.screenshot("refused sql");
    app.click_cell("name", 1, 1);
    app.key("shift-down");
    app.key("enter");
    app.type_text(" * 2)");
    app.key("enter");

    app.click("Add Row");
    app.type_text("Finn Berg");
    app.key("enter");
    app.choose_in_cell("city", 6, "Edit as SQL");
    app.type_text("SELECT max(city) FROM customers");
    app.key("enter");
    app.screenshot("sql in cells");
    app.click("Preview Pending Changes");
    let sql = app.until_role(Role::MultilineTextInput, "Pending Changes").value().unwrap_or_default().to_owned();
    let expected = r#"UPDATE "main"."customers" SET "name" = (name || (id * 2)) WHERE "id" = 2;
UPDATE "main"."customers" SET "name" = (name || (id * 2)) WHERE "id" = 3;
INSERT INTO "main"."customers" ("name", "city") VALUES ('Finn Berg', (SELECT max(city) FROM customers));"#;
    assert_eq!(sql, expected);
    app.screenshot("preview of sql");
    app.click("Submit");
    let rows = "SELECT group_concat(name || ' ' || ifnull(city, '-'), ', ') FROM customers WHERE id IN (2, 3, 7)";
    app.until_scalar(rows, "Ben Ortiz4 -, Chloe Roux6 Lyon, Finn Berg Utrecht");
    app.until_role(Role::Cell, "Chloe Roux6");
}

#[test]
fn sql_in_cells_is_copied_as_sql() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_label("1-6 of 6");
    app.choose_in_cell("city", 2, "Edit as SQL");
    app.key("secondary-a");
    app.type_text("lower(name)");
    app.key("enter");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "lower(name)");
    app.choose_below_cell("city", 2, "Copy Rows As", "SQL Inserts");
    app.until_label("1 row copied as SQL Inserts");
    let sql = app.clipboard();
    assert!(sql.ends_with("VALUES (3, 'Chloe Roux', 'chloe@example.com', (lower(name)), 0);\n"), "{sql}");
}

#[test]
fn selected_rows_are_copied_as_statements() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_label("1-6 of 6");
    let number = app.until_role(Role::Cell, "2").bounds().center();
    app.act(|window, cx| press_at(window, MouseButton::Left, number, 1, cx));
    app.key("shift-down");
    app.screenshot("whole rows");
    app.choose_below_cell("name", 2, "Copy Rows As", "SQL Inserts");
    app.until_label("2 rows copied as SQL Inserts");
    let sql = app.clipboard();
    assert_eq!(sql.lines().count(), 2, "{sql}");
    assert!(
        sql.starts_with(r#"INSERT INTO customers ("id", "name", "email", "city", "vip") VALUES (2, 'Ben Ortiz'"#),
        "{sql}"
    );
    app.choose_below_cell("name", 2, "Copy Rows As", "SQL Updates");
    app.until_label("2 rows copied as SQL Updates");
    let sql = app.clipboard();
    assert!(sql.starts_with(r#"UPDATE customers SET "name" = 'Ben Ortiz', "email" = "#), "{sql}");
    assert!(sql.lines().next().unwrap().ends_with(r#" WHERE "id" = 2;"#), "{sql}");
}

#[test]
fn the_values_of_cells_are_copied_as_a_list_for_in() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_label("1-6 of 6");
    app.click_cell("city", 3, 1);
    app.type_text("Seoul");
    app.key("enter");
    app.click_cell("city", 0, 1);
    (0..5).for_each(|_| app.key("shift-down"));
    let cell = app.cell("city", 2);
    app.act(|window, cx| press_at(window, MouseButton::Right, cell, 1, cx));
    app.until_role(Role::MenuItem, "Copy for IN");
    app.screenshot("copy for in");
    app.click_role(Role::MenuItem, "Copy for IN");
    app.until_label("3 values copied for IN");
    app.screenshot("copied for in");
    assert_eq!(app.clipboard(), "('Seoul', 'Lyon', 'Osaka')");
}

#[test]
fn a_double_click_on_its_edge_fits_a_column_to_its_text() {
    let mut app = Driver::open_editor("SELECT 1 AS id, printf('%.80c', 'x') AS note|");
    app.key("secondary-enter");
    app.until_label("1-1 of 1");
    let before = app.until_role(Role::ColumnHeader, "note").bounds();
    let edge = gpui_kit::point(before.right() - px(1.), before.center().y);
    app.act(|window, cx| press_at(window, MouseButton::Left, edge, 2, cx));
    let after = app.until_role(Role::ColumnHeader, "note").bounds();
    assert!(after.size.width > before.size.width * 1.5, "{before:?} {after:?}");
    app.screenshot("fitted column");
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

#[test]
fn a_cell_takes_its_value_from_a_file() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_label("1-6 of 6");
    let files = ["city.txt", "name.txt"].map(|name| app.folder.path().join(name));
    std::fs::write(&files[0], "Den Haag").unwrap();
    // The dialog of the system, which asks for the file, is left out.
    let (main, [city, name]) = (app.main.clone(), files.clone());
    app.act(|window, cx| {
        let data = main.read(cx).open_table_tab().unwrap().read(cx).data.clone();
        data.update(cx, |data, cx| {
            data.save_to(&ripgrip_db::Value::Text("Ada Park".into()), &name, cx);
            data.load_from(data.data(cx).remember(1), 3, city, window, cx);
        });
    });
    app.until_role(Role::Cell, "Den Haag");
    assert_eq!(std::fs::read_to_string(&files[1]).unwrap(), "Ada Park");
}

#[test]
fn a_file_goes_into_the_chosen_one_of_several_equal_rows() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_label("1-6 of 6");
    (0..3).for_each(|_| app.click("Add Row"));
    let file = app.folder.path().join("name.txt");
    std::fs::write(&file, "Gio Neri").unwrap();
    let main = app.main.clone();
    app.act(|window, cx| {
        let data = main.read(cx).open_table_tab().unwrap().read(cx).data.clone();
        data.update(cx, |data, cx| {
            data.load_from(data.data(cx).remember(7), 1, file, window, cx);
            // The one before it goes away while the file is read, and the user goes on with this one.
            data.change(cx, |data| {
                data.set(7, 3, ripgrip_db::Value::Text("Rome".into()));
                data.delete(6..=6);
            });
        });
    });
    app.until_cell("name", 6, "Gio Neri");
    app.until_cell("city", 6, "Rome");
}

#[test]
fn the_value_panel_shows_pictures() {
    const PNG: &str = "\
        89504e470d0a1a0a0000000d49484452000000280000001e08060000005edd5cdd000000404944415458c3edce4101802000\
        0031201151884454a318c1e7f9d8126c3e67dff163ab0e080ad60141c13a202858070405eb80a0601d1014ac03828275e0cb\
        0ba73d021cda33b05c0000000049454e44ae426082";
    // There are two pictures in it.
    const GIF: &str = "\
        47494638396118001000f00000ff000000000021ff0b4e45545343415045322e30030100000021f90400000000002c000000\
        0018001000000211848fa9cbed0fa39cb4da8bb3debcfbaf140021f90400000000002c0000000018001000800000ff000000\
        0211848fa9cbed0fa39cb4da8bb3debcfbaf14003b";
    let sql = "CREATE TABLE files (id INTEGER PRIMARY KEY, content BLOB); INSERT INTO files (content) VALUES";
    let mut app = Driver::open_files(&[("shop", &format!("{sql} (X'{PNG}'), (X'{GIF}'), (X'00ff')"))]);
    app.open_tree_item("shop");
    app.open_tree_item("files");
    app.until_label("1-3 of 3");
    app.click_cell("content", 0, 1);
    app.click("Show Value Panel");
    app.until_label("PNG   40 × 30   121 B");
    app.screenshot("picture in a cell");
    app.key("down");
    app.until_label("GIF   24 × 16   121 B");
    app.key("down");
    assert_eq!(app.until_role(Role::MultilineTextInput, "Value").value(), Some("0x00ff"));

    let (path, main) = (app.folder.path().join("photo.png"), app.main.clone());
    let database = rusqlite::Connection::open(app.folder.path().join("shop.db")).unwrap();
    let png: Vec<u8> = database.query_row("SELECT content FROM files WHERE id = 1", (), |row| row.get(0)).unwrap();
    std::fs::write(&path, png).unwrap();
    app.act(|window, cx| {
        let data = main.read(cx).open_table_tab().unwrap().read(cx).data.clone();
        data.update(cx, |data, cx| data.load_from(data.data(cx).remember(2), 1, path, window, cx));
    });
    app.until_label("PNG   40 × 30   121 B");
    app.key("secondary-z");
    assert_eq!(app.until_role(Role::MultilineTextInput, "Value").value(), Some("0x00ff"));
}

#[test]
fn a_cell_gets_a_new_uuid() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_label("1-6 of 6");
    app.choose_in_cell("name", 0, "Generate UUID");
    app.key("secondary-c");
    let name = app.clipboard();
    assert_eq!(uuid::Uuid::parse_str(&name).map(|id| id.get_version_num()), Ok(4), "{name}");
}

#[test]
fn two_cells_are_compared() {
    let mut app = Driver::open_editor(
        r#"SELECT '{"city": "Seoul", "vip": true}' AS before, '{"city": "Lyon", "vip": true}' AS after|"#,
    );
    app.key("secondary-enter");
    app.until_label("1-1 of 1");
    app.click_cell("before", 0, 1);
    app.key("shift-right");
    app.run_command("Compare Cells");
    app.until_label("1 difference");
    app.until_label("before, row 1");
    app.screenshot("compared cells");
    app.key("escape");
    app.until("no dialog", |window| window.try_find_by_label("1 difference").is_none().then_some(()));
    app.key("left");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), r#"{"city": "Seoul", "vip": true}"#);
}

#[test]
fn cells_look_as_the_user_has_set_them() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_label("1-6 of 6");
    app.until_role(Role::Cell, "<null>");
    app.click("Settings");
    app.click_role(Role::ListItem, "Data");
    app.click("NULL values");
    app.click_role(Role::MenuItem, "∅");
    app.click("Every other row darker");
    app.key("escape");
    app.until_role(Role::Cell, "∅");
    app.screenshot("another null");
}

#[test]
fn rows_are_copied_in_a_format_of_the_user() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_role(Role::ColumnHeader, "email");
    app.click_role(Role::Button, "Copy Page As");
    app.click_role(Role::MenuItem, "CSV Formats…");
    app.click_role(Role::Button, "New Format");
    app.type_text("Bank");
    app.click_field("Delimiter");
    app.key("secondary-a");
    app.type_text("^");
    app.click_field("Text for NULL");
    app.type_text("\\N");
    app.click("First row has the names");
    app.screenshot("csv format");
    app.click("Save");
    app.click_role(Role::Button, "Copy Page As");
    app.click_role(Role::MenuItem, "Bank");
    app.until_label("6 rows copied as Bank");
    let text = app.clipboard();
    assert!(text.starts_with("1^Ada Park^"), "{text}");
    assert!(text.contains("^\\N^"), "{text}");
}

#[test]
fn copied_rows_get_their_numbers() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_role(Role::ColumnHeader, "email");
    app.click_role(Role::Button, "Copy Page As");
    app.click_role(Role::MenuItem, "Options");
    app.until_role(Role::MenuItem, "Table Definition");
    app.screenshot("export options");
    app.click_role(Role::MenuItem, "Row Numbers");
    app.click_role(Role::Button, "Copy Page As");
    app.click_role(Role::MenuItem, "CSV");
    app.until_label("6 rows copied as CSV");
    let text = app.clipboard();
    assert!(text.starts_with("#,id,name,"), "{text}");
    assert!(text.contains("\n6,6,"), "{text}");
}

#[test]
fn a_text_is_found_in_every_table() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_label("orders");
    app.choose_in_menu(Role::TreeItem, "shop", "Find in Data…");
    app.until_label("in");
    app.type_text("5");
    app.key("enter");
    app.until_label("At least 101 rows in 2 of 2 tables");
    app.click_role(Role::ListItem, "orders, 100+");
    app.until_label("Only the first 100 rows");

    app.click_role(Role::Button, "How to compare");
    app.click_role(Role::MenuItem, "Is exactly");
    app.click_field("Text to find");
    app.key("secondary-a");
    app.type_text("1200");
    app.click("Find");
    // One has it as its number, and one as its total.
    app.until_label("2 rows in 1 of 2 tables");
    app.click("Open Table");
    app.until_label("1-2 of 2");
}

/// Stands in for the real program, and writes down what it was asked for.
#[cfg(unix)]
const PROGRAM: &str = r#"#!/bin/sh
if [ "$1" = --version ]; then echo 'pg_dump (PostgreSQL) 17.2'; exit; fi
for argument; do case $argument in --file=*) file=${argument#*=} ;; esac; done
echo "$PGUSER at $PGHOST:$PGPORT, $PGDATABASE:" "$@" > "$file"
"#;

#[cfg(unix)]
#[test]
#[ignore = "needs the servers of compose.yaml"]
fn a_database_is_backed_up_with_pg_dump() {
    use std::os::unix::fs::PermissionsExt as _;
    let mut app = Driver::open_postgres();
    let (program, file) = (app.folder.path().join("pg_dump"), app.folder.path().join("ripgrip.sql"));
    std::fs::write(&program, PROGRAM).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let settings =
        ripgrip_db::Settings { programs: [("pg_dump".to_owned(), program)].into(), ..ripgrip_db::Settings::default() };
    let source = Store::new(app.folder.path()).load_sources().unwrap()[0].id;
    let (main, path) = (app.main.clone(), file.clone());
    app.act(|window, cx| {
        crate::settings::apply(settings, cx);
        main.update(cx, |main, cx| main.back_up(path, source, (Some("Shop".into()), None), window, cx));
    });
    app.click_role(Role::Button, "Content");
    app.click_role(Role::MenuItem, "Only the structure");
    app.click_role(Role::CheckBox, "Owners and rights");
    app.click_field("More arguments");
    app.type_text("--exclude-table='old *'");
    app.until_label(
        "pg_dump --schema-only --format=plain '--schema=\"Shop\"' --no-owner --no-privileges '--exclude-table=old *'",
    );
    app.screenshot("back up");
    app.click("Back Up");
    app.until_label("1 kilobyte written to ripgrip.sql");
    let written = std::fs::read_to_string(file).unwrap();
    assert!(written.starts_with("postgres at 127.0.0.1:55432, ripgrip: --no-password --file="), "{written}");
    assert!(written.trim_end().ends_with("--no-privileges --exclude-table=old *"), "{written}");
}

#[test]
fn rows_are_read_again_after_the_data_source_has_changed() {
    let staging = format!("{SHOP} UPDATE customers SET city = 'Busan' WHERE id = 1;");
    let mut app = Driver::open_files(&[("shop", SHOP), ("staging", &staging)]);
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("SELECT * FROM customers");
    app.key("secondary-enter");
    app.until_label("1-6 of 6");
    app.click_cell("city", 0, 1);
    app.type_text("Porto");
    app.key("enter");

    let path = app.folder.path().join("staging.db").to_string_lossy().into_owned();
    app.choose_in_menu(Role::TreeItem, "shop", "Properties…");
    app.click_field("File");
    app.key("secondary-a");
    app.type_text(&path);
    app.click("OK");
    app.click("Submit");
    app.until_label("These rows are out of date. Reload them first.");
    app.screenshot("rows of another database");
    app.click("Reload Page");
    app.click("Discard");
    app.until_cell("city", 0, "Busan");
    app.click_cell("city", 0, 1);
    app.type_text("Porto");
    app.key("enter");
    app.click("Submit");
    app.until_label("Changes to customers submitted");
    assert_eq!(app.scalar("SELECT city FROM customers WHERE id = 1"), "Seoul");
}

#[test]
fn cells_wait_while_a_submit_runs() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_label("1-6 of 6");
    app.click_cell("city", 0, 1);
    app.type_text("Porto");
    app.key("enter");

    // The database takes nothing until the other program is done.
    let other = rusqlite::Connection::open(app.folder.path().join("shop.db")).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    app.click("Submit");
    app.until_label("Cancel");
    app.click_cell("city", 2, 1);
    app.type_text("Lisbon");
    app.key("enter");
    assert_eq!(app.copy_cell("city", 2), "Lyon");
    app.screenshot("cells wait for the submit");
    other.execute_batch("COMMIT").unwrap();

    app.until_label("Changes to customers submitted");
    app.until("the rows", |window| window.find_all_by_label("Cancel").is_empty().then_some(()));
    app.click_cell("city", 2, 1);
    app.type_text("Lisbon");
    app.key("enter");
    app.click("Submit");
    app.until_scalar("SELECT city FROM customers WHERE id = 3", "Lisbon");
}

#[test]
fn a_value_is_corrected_below_a_long_error() {
    let reason = "This city is not one of ours. ".repeat(300);
    let rule = format!(
        "{SHOP}; CREATE TRIGGER known BEFORE UPDATE ON customers WHEN NEW.city = 'Porto'
         BEGIN SELECT RAISE(ABORT, '{reason}'); END"
    );
    let mut app = Driver::open_files(&[("shop", &rule)]);
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_label("1-6 of 6");
    app.click_cell("city", 0, 1);
    app.type_text("Porto");
    app.key("enter");
    app.click("Submit");
    app.until("the error", |window| {
        let labels = window.find_all_by_role(Role::Label);
        labels.iter().any(|label| label.label().is_some_and(|text| text.contains("not one of ours"))).then_some(())
    });
    app.screenshot("long error");
    app.click_cell("city", 0, 1);
    app.type_text("Lisbon");
    app.key("enter");
    app.click("Submit");
    app.until_scalar("SELECT city FROM customers WHERE id = 1", "Lisbon");
}

#[test]
#[ignore = "needs docker compose up"]
fn a_cloned_row_gets_its_own_numbers() {
    let source = DataSource {
        host: "127.0.0.1".into(),
        port: 55432,
        user: "postgres".into(),
        database: "ripgrip".into(),
        ..DataSource::new(Engine::Postgres)
    };
    // Returns the cells of the last result.
    let run = |statements: &[&str]| -> Vec<String> {
        let work = async {
            let credentials = Credentials { password: Some("ripgrip".into()), ..Credentials::default() };
            let mut session = Session::connect(&source, &credentials, &Tunnels::default()).await.unwrap();
            let mut last = Vec::new();
            for sql in statements {
                last = session.query(sql, Rows::ALL).await.unwrap().0;
            }
            let cells = last.into_iter().flat_map(|result| result.rows).flatten();
            cells.map(|cell| cell.display().unwrap_or_default()).collect()
        };
        tokio::runtime::Runtime::new().unwrap().block_on(work)
    };
    let table = format!("tickets_{}", uuid::Uuid::new_v4().simple());
    run(&[
        &format!(
            "CREATE TABLE {table} (id int GENERATED ALWAYS AS IDENTITY PRIMARY KEY, \
             number int GENERATED ALWAYS AS IDENTITY (START WITH 100), place serial, title text)"
        ),
        &format!("INSERT INTO {table} (title) VALUES ('Ada')"),
    ]);

    let mut app = Driver::open_postgres();
    app.open_tree_item(&table);
    app.click_cell("title", 0, 1);
    app.key("secondary-d");
    app.screenshot("clone numbers");
    app.key("secondary-enter");
    app.until_label(&format!("Changes to {table} submitted"));
    let cells = run(&[&format!("SELECT * FROM {table} ORDER BY id")]);
    run(&[&format!("DROP TABLE {table}")]);
    assert_eq!(cells, ["1", "100", "1", "Ada", "2", "101", "2", "Ada"]);
}

#[test]
fn columns_are_found_hidden_and_moved_in_a_list() {
    let mut app = Driver::start(Driver::folder_with(&[(
        "shop",
        "CREATE TABLE people (id INTEGER, name TEXT, email TEXT, city TEXT); INSERT INTO people VALUES (1, 'Mia', 'm@x', 'Bern');",
    )]));
    app.open_tree_item("shop");
    app.open_tree_item("people");
    app.choose_in_header("id", "Manage Columns…");
    app.until_role(Role::ListItem, "email");
    app.screenshot("manage columns");
    app.type_text("mail");
    app.key("alt-up");
    app.key("secondary-a");
    app.type_text("city");
    app.key("space");
    app.key("secondary-a");
    app.key("backspace");
    app.click("Copy Names and Types");
    assert_eq!(app.clipboard(), "id INTEGER,\nemail TEXT,\nname TEXT");
    app.key("enter");
    let headers = app.act(|window, _| {
        let headers = window.find_all_by_role(Role::ColumnHeader);
        headers.iter().filter_map(|header| header.label().map(str::to_owned)).collect::<Vec<_>>()
    });
    // The first one is above the numbers of the rows.
    assert_eq!(headers[1..], ["id", "email", "name"]);
}
