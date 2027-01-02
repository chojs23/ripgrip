//! Running SQL in a console, and what becomes of the results.

use super::*;

#[test]
fn a_pinned_result_stays_next_to_new_ones() {
    let mut app = Driver::open_editor("-- Everyone\nSELECT * FROM customers;\n\nSELECT * FROM or|ders");
    app.key("secondary-a");
    app.key("secondary-enter");
    app.until_role(Role::Tab, "orders");
    app.choose_in_menu(Role::Tab, "Everyone", "Pin Tab");
    app.choose_in_menu(Role::Tab, "Everyone", "Rename…");
    app.key("secondary-a");
    app.type_text("Before");
    app.key("enter");
    app.until_role(Role::Tab, "Before");

    app.run_command("Execute");
    app.until_role(Role::Tab, "Everyone");
    app.until_role(Role::Tab, "orders");
    assert_eq!(app.tabs(), ["console", "Output", "Before", "Everyone", "orders"]);
    app.screenshot("pinned result");
    app.choose_in_menu(Role::Tab, "Before", "Close Others");
    app.click_role(Role::Tab, "Before");
    app.until_label("1-6 of 6");
    assert_eq!(app.tabs(), ["console", "Output", "Before"]);
}

#[test]
fn a_result_shows_its_query_and_leads_back_to_it() {
    let mut app = Driver::open_editor("SELECT * FROM customers;\n\nSELECT id, total FROM orders WHERE id < :last|");
    app.key("secondary-enter");
    app.click_field(":last");
    app.type_text("5");
    app.key("enter");
    app.until_label("1-4 of 4");
    app.click_role(Role::MultilineTextInput, "SQL");
    app.key("secondary-up");
    app.type_text("-- Changed\n");
    app.click("Show Query");
    app.until_label("SELECT id, total FROM orders WHERE id < 5");
    app.screenshot("query of a result");
    app.click("Copy");
    assert_eq!(app.clipboard(), "SELECT id, total FROM orders WHERE id < 5");
    app.click("Show Query");
    app.click("Go to Query");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "SELECT id, total FROM orders WHERE id < :last");
}

#[test]
fn two_results_are_compared_row_by_row() {
    let mut app = Driver::open_editor(
        "-- Before\nSELECT id, name, city FROM customers WHERE id < 6;\n\n-- After\n\
         SELECT vip, name, iif(id = 4, 'Delft', city) AS city, id FROM customers WHERE id <> 2|",
    );
    app.key("secondary-a");
    app.key("secondary-enter");
    app.until_role(Role::Tab, "After");
    app.choose_in_menu(Role::Tab, "After", "Compare With…");
    app.until_label("1 changed");
    app.until_label("1 only in the first");
    app.until_label("1 only in the second");
    app.until_label("3 the same");
    app.until_label("Not compared: vip");
    app.screenshot("compare results");
    assert_eq!([app.copy_cell("id", 0), app.copy_cell("id", 1), app.copy_cell("id", 2)], ["2", "4", "6"]);
    assert_eq!(app.copy_cell("city", 1), "Delft");

    app.click("Show Same Rows");
    assert_eq!(app.copy_cell("name", 0), "Ada Park");
    app.screenshot("compare results with same rows");
    app.click("Key: id");
    app.screenshot("compare results key");
    app.click_role(Role::MenuItem, "Row number");
    app.until_label("4 changed");
}

#[test]
fn a_query_runs_again_and_shows_what_has_changed() {
    let mut app = Driver::open_editor("SELECT id, name, city FROM customers|");
    app.key("secondary-enter");
    app.until_label("1-6 of 6");
    let shop = rusqlite::Connection::open(app.folder.path().join("shop.db")).unwrap();
    shop.execute_batch(
        "PRAGMA foreign_keys = OFF; DELETE FROM customers WHERE id = 2;
         UPDATE customers SET city = 'Delft' WHERE id = 4;
         INSERT INTO customers (id, name, city) VALUES (9, 'Zoe Lind', 'Oslo')",
    )
    .unwrap();
    app.click("Run Again and Show Changes");
    app.until_label("1 changed");
    app.until_label("1 deleted");
    app.until_label("1 new");
    app.until_label("4 the same");
    app.screenshot("changes of a result");
    assert_eq!([app.copy_cell("id", 0), app.copy_cell("id", 1), app.copy_cell("id", 2)], ["2", "4", "9"]);

    // The next run is compared with the last one.
    app.run_command("Run Again and Show Changes");
    app.until_label("No changes in 6 rows");
    app.click("Back to All Rows");
    app.until_label("1-6 of 6");
    assert_eq!(app.copy_cell("id", 1), "3");
}

#[test]
fn a_query_shows_what_has_changed_after_a_column_is_gone() {
    let mut app = Driver::open_editor("SELECT * FROM customers|");
    app.key("secondary-enter");
    app.until_label("1-6 of 6");
    app.click("Run Again and Show Changes");
    app.until_label("No changes in 6 rows");
    app.sort_by("vip", Modifiers::none());
    let shop = rusqlite::Connection::open(app.folder.path().join("shop.db")).unwrap();
    shop.execute_batch("UPDATE customers SET city = 'Delft' WHERE id = 4; ALTER TABLE customers DROP COLUMN vip")
        .unwrap();
    app.run_command("Run Again and Show Changes");
    app.until_label("1 changed");
    assert_eq!(app.copy_cell("city", 0), "Delft");

    // Now both runs are without it.
    shop.execute_batch("UPDATE customers SET city = 'Gouda' WHERE id > 4").unwrap();
    app.run_command("Run Again and Show Changes");
    app.until_label("2 changed");
    assert_eq!(app.copy_cell("city", 0), "Gouda");
}

#[test]
fn a_result_is_compared_with_one_of_another_data_source() {
    let mut app = Driver::open_files(&[("shop", SHOP), ("staging", SHOP)]);
    for (source, sql) in
        [("staging", "SELECT * FROM orders; SELECT * FROM customers"), ("shop", "SELECT * FROM orders")]
    {
        app.open_tree_item(source);
        app.until_role(Role::TreeItem, "orders");
        app.choose_in_menu(Role::TreeItem, source, "New Query Console");
        app.type_text(sql);
        app.key("secondary-a");
        app.key("secondary-enter");
        app.until_role(Role::Tab, sql.rsplit(' ').next().unwrap());
        app.open_tree_item(source);
    }
    app.click("Compare With…");
    app.until_label("console · staging · 6 rows");
    app.screenshot("compare results pick");
    app.type_text("orders");
    app.key("enter");
    app.until_label("Both have the same 500 rows");
    app.until_label("Loaded rows only");
    app.screenshot("compare results of two sources");

    // It keeps its rows when a result is gone.
    let tabs = app.tabs();
    let console = tabs.iter().find(|tab| tab.contains("staging") && tab.contains("console")).unwrap();
    app.click_role(Role::Tab, console);
    app.choose_in_menu(Role::Tab, "orders", "Close");
    app.click_role(Role::Tab, "orders Data Compare");
    app.click("Show Same Rows");
    assert_eq!(app.copy_cell("status", 0), "paid");
}

#[test]
fn a_result_in_its_own_tab_stays_while_the_console_goes_on() {
    let mut app = Driver::open_editor("-- Before\nSELECT id, status, total FROM orders ORDER BY id|");
    app.key("secondary-enter");
    app.until_label("1-500 of 500+");
    app.choose_in_menu(Role::Tab, "Before", "Open in New Tab");
    app.until_label("SELECT id, status, total FROM orders ORDER BY id");
    assert_eq!(app.tabs(), ["console", "Before", "Output"]);
    app.choose_in_menu(Role::Tab, "Before", "Split and Move Right");
    app.click_role(Role::MultilineTextInput, "SQL");
    app.key("secondary-a");
    app.type_text("SELECT id, name, city FROM customers");
    app.key("secondary-enter");
    app.until_label("1-6 of 6");
    app.until_label("1-500 of 500+");
    app.screenshot("result in its own tab");

    app.click("Next Page");
    app.until_label("501-1000 of 1000+");
    app.screenshot("next page in its own tab");
    assert_eq!(app.copy_cell("total", 0), "626.25");
    app.click("Compare With…");
    app.until_role(Role::Tab, "customers Data Compare");
}

#[test]
fn a_result_below_its_statement_goes_to_a_tab_with_its_edits() {
    let mut app = Driver::open_editor("SELECT * FROM customers ORDER BY id|");
    app.click("Results Below Their Statements");
    app.key("secondary-enter");
    app.until_label("1-6 of 6");
    app.screenshot("result below a statement");
    app.click_cell("city", 1, 1);
    app.type_text("Porto");
    app.key("enter");
    app.run_command("Open Result in New Tab");
    app.until_role(Role::Tab, "customers");
    app.click_role(Role::Tab, "console");
    app.until("the output to go", |window| window.find_all_by_label("Close Result").is_empty().then_some(()));
    app.choose_in_menu(Role::Tab, "customers", "Close");
    app.until_label("customers: 1 change not submitted.");
    app.screenshot("close a result with edits");
    app.key("escape");
    app.click_role(Role::Tab, "customers");
    app.key("secondary-enter");
    app.until_label("Changes to customers submitted");
    app.screenshot("submitted in its own tab");
    assert_eq!(app.scalar("SELECT city FROM customers WHERE id = 2"), "Porto");
    app.choose_in_menu(Role::Tab, "customers", "Close");
    assert_eq!(app.tabs(), ["console"]);
}

#[test]
fn a_result_in_its_own_tab_says_why_it_cannot_load_again() {
    let mut app = Driver::open_editor("CREATE TEMP TABLE mine AS SELECT 42 AS answer; SELECT * FROM mine|");
    app.key("secondary-a");
    app.key("secondary-enter");
    app.choose_in_menu(Role::Tab, "mine", "Open in New Tab");
    app.key("secondary-r");
    app.until_label("no such table: mine");
    app.screenshot("reload without the temporary table");
    assert_eq!(app.copy_cell("answer", 0), "42");
}

#[test]
fn a_part_of_the_sql_can_be_picked_to_run() {
    let mut app = Driver::open_editor(
        "SELECT 1 AS one;\n\nSELECT count(*) AS big FROM (SELECT * FROM orders WHERE| total > 1000);\n\nSELECT 3 AS three",
    );
    app.run_command("Choose What to Execute");
    app.until_label("to the end: 2 statements");
    app.screenshot("choose what to execute");
    app.click_role(Role::ListItem, "SELECT * FROM orders WHERE total > 1000");
    app.until_label("1-400 of 400");

    app.click("Settings");
    app.click_field("Find Setting");
    app.type_text("execute runs");
    app.click("Without a selection, Execute runs");
    app.click_role(Role::MenuItem, "From the caret to the end");
    app.key("escape");
    app.key("escape");
    app.run_command("Execute or Submit");
    app.until_label("three");
    assert_eq!(app.tabs(), ["console", "Output", "orders", "result"]);
}

#[test]
fn in_a_subquery_execute_asks_what_to_run() {
    let mut app = Driver::open_editor(
        "SELECT 1 AS one;\n\nSELECT count(*) AS big\nFROM (\n    SELECT *\n    FROM orders\n    WHERE| total > 1000\n) large;",
    );
    app.screenshot("subquery framed");
    app.key("secondary-enter");
    app.until_role(Role::ListItem, "SELECT * FROM orders WHERE total > 1000");
    app.screenshot("subquery statement chosen");
    app.key("ctrl-p");
    app.screenshot("subquery chosen");
    app.key("enter");
    app.until_label("1-400 of 400");
}

#[test]
fn running_to_the_end_leaves_out_what_is_above_the_caret() {
    let mut app = Driver::open_editor("SELECT 1 AS above;\n\n|\n\nSELECT 2 AS below;\nSELECT 3 AS last");
    app.run_command("Choose What to Execute");
    app.until_label("to the end: 2 statements");
}

#[test]
fn the_rows_of_a_query_become_a_table_of_another_data_source() {
    let mut app = Driver::open_files(&[("archive", "CREATE TABLE notes (id INTEGER)"), ("shop", SHOP)]);
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.choose_in_menu(Role::TreeItem, "shop", "New Query Console");
    app.type_text("SELECT id, total * 2 AS twice, note AS id FROM orders");
    app.key("secondary-enter");
    app.until_label("1-500 of 500+");
    app.click("Export All Rows");
    app.click_role(Role::MenuItem, "Table of a Data Source…");
    app.until_label("All rows of the query, not only the 500 rows here");
    app.click("Target data source");
    app.click_role(Role::MenuItem, "archive");
    app.screenshot("copy rows");
    app.click("Copy");
    app.until_label("1200 rows copied into orders");
    let archive = rusqlite::Connection::open(app.folder.path().join("archive.db")).unwrap();
    let found = |row: &rusqlite::Row| Ok((row.get(0)?, row.get(1)?, row.get(2)?));
    let row = archive.query_row("SELECT count(*), max(twice), max(id_2) FROM orders", [], found).unwrap();
    assert_eq!(row, (1200, 3000.0, "gift wrap".to_owned()));
}

#[test]
fn consoles_share_a_session_and_its_transaction() {
    let mut app = Driver::open_editor("CREATE TEMP TABLE mine AS SELECT 42 AS answer|");
    app.click("Tx: Auto");
    app.click_role(Role::MenuItem, "Tx: Manual");
    app.key("secondary-enter");
    app.until_ready("Commit");
    app.choose_in_menu(Role::TreeItem, "shop", "New Query Console");
    app.type_text("SELECT answer FROM mine");
    app.click("Own Session");
    app.screenshot("choose session");
    app.click_role(Role::MenuItem, "Session of console");
    app.key("secondary-enter");
    app.until_label("1-1 of 1");
    assert_eq!(app.copy_cell("answer", 0), "42");

    // Either of them can end the transaction.
    app.click("Commit");
    app.click_role(Role::Tab, "console");
    app.click("Session of console_1");
    app.click_role(Role::MenuItem, "A Session of Its Own");
    app.until_label("Own Session");
}

#[test]
fn a_closed_console_stops_its_query_so_that_others_can_use_the_session() {
    let endless = "WITH RECURSIVE n (x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n) SELECT count(*) FROM n|";
    let mut app = Driver::open_editor(endless);
    app.choose_in_menu(Role::TreeItem, "shop", "New Query Console");
    app.type_text("SELECT 42 AS answer");
    app.click("Own Session");
    app.click_role(Role::MenuItem, "Session of console");
    app.click_role(Role::Tab, "console");
    app.key("secondary-enter");
    app.until_ready("Cancel Running Statement");
    app.key("secondary-w");
    app.click_role(Role::MultilineTextInput, "SQL");
    app.until_ready("Execute");
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "answer");
}

#[test]
#[ignore = "needs the servers of compose.yaml"]
fn a_console_chooses_how_much_its_transactions_see() {
    let mut app = Driver::open_postgres();
    app.open_tree_item("ripgrip");
    app.choose_in_menu(Role::TreeItem, "postgres", "New Query Console");
    app.click("Tx: Auto");
    app.click_role(Role::MenuItem, "Tx: Manual");
    app.click("Tx: Manual");
    app.until_role(Role::MenuItem, "Serializable");
    app.screenshot("isolation level");
    app.click_role(Role::MenuItem, "Serializable");
    app.type_text("SELECT current_setting('transaction_isolation') AS level");
    app.key("secondary-enter");
    app.until_ready("Commit");
    assert_eq!(app.copy_cell("level", 0), "serializable");

    // A mistake does not end the transaction.
    app.click_role(Role::MultilineTextInput, "SQL");
    app.key("secondary-a");
    app.type_text("SELECT nothing");
    app.key("secondary-enter");
    app.until_label("[42703] ERROR: column \"nothing\" does not exist");
    app.screenshot("transaction after a mistake");
    app.key("secondary-a");
    app.type_text("SELECT 42 AS answer");
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "answer");
    assert_eq!(app.copy_cell("answer", 0), "42");
}

#[test]
fn a_shared_transaction_stays_open_until_its_last_console_closes() {
    let mut app = Driver::open_editor("DELETE FROM customers WHERE id = 6|");
    app.click("Tx: Auto");
    app.click_role(Role::MenuItem, "Tx: Manual");
    app.key("secondary-enter");
    app.until_ready("Commit");
    app.choose_in_menu(Role::TreeItem, "shop", "New Query Console");
    app.click("Own Session");
    app.click_role(Role::MenuItem, "Session of console");
    app.key("secondary-w");
    app.until("one console", |window| (window.find_all_by_role(Role::Tab).len() == 2).then_some(()));
    app.until_ready("Commit");
    app.key("secondary-w");
    app.until_label("Close Tab?");
}

#[test]
fn a_transaction_that_was_left_open_is_rolled_back_from_its_notification() {
    let mut app = Driver::open_editor("UPDATE customers SET city = 'Porto' WHERE id = 1|");
    app.click("Tx: Auto");
    app.click_role(Role::MenuItem, "Tx: Manual");
    app.key("secondary-enter");
    app.until_ready("Commit");
    app.cx.advance_clock(Duration::from_secs(60));
    app.until_label("Open for 1 min");
    app.screenshot("open transaction");
    app.open_tree_item("orders");
    app.until_role(Role::ColumnHeader, "total");
    app.cx.advance_clock(Duration::from_secs(240));
    app.click_role(Role::Button, "Open transaction in console");
    app.until_role(Role::ListItem, "Open transaction in console");
    app.screenshot("transaction left open");
    app.click("Show");
    app.until_label("Tx: Manual");
    app.screenshot("console of the transaction");
    app.click("Roll Back");
    app.until("no notification", |window| window.find_all_by_role(Role::ListItem).is_empty().then_some(()));
    assert_eq!(app.scalar("SELECT city FROM customers WHERE id = 1"), "Seoul");
}

#[test]
fn parameters_can_have_the_form_that_templates_use() {
    let mut app = Driver::open_editor("SELECT id FROM ${table} WHERE city = '{{city}}' ORDER BY id|");
    app.click("Settings");
    app.click_field("Find Setting");
    app.type_text("forms of parameters");
    app.click("Other forms of parameters");
    app.type_text("${name} {{name}}");
    app.screenshot("forms of parameters");
    app.click("Save");
    app.key("escape");
    app.key("secondary-enter");
    app.until_role(Role::TextInput, "{{city}}");
    app.type_text("customers");
    app.click_role(Role::CheckBox, "SQL");
    app.click_field("{{city}}");
    app.type_text("Lyon");
    app.screenshot("values of parameters");
    app.agree_to_run();
    assert_eq!(app.copy_cell("id", 0), "3");
}

#[test]
fn a_phone_number_stays_whole_as_a_parameter() {
    let mut app = Driver::open_editor("UPDATE customers SET city = :phone WHERE id = 1|");
    app.key("secondary-enter");
    app.until_role(Role::TextInput, ":phone");
    app.type_text("01012345678");
    app.agree_to_run();
    app.until_scalar("SELECT city FROM customers WHERE id = 1", "01012345678");
}

#[test]
fn results_can_be_shown_below_their_statements() {
    let sql = "SELECT id, name FROM customers WHERE vip;\n\nUPDATE orders SET note = 'x' WHERE id < 4;\n\n\
               SELECT missing FROM orders;|";
    let mut app = Driver::open_editor(sql);
    app.click("Results Below Their Statements");
    app.key("secondary-a");
    app.key("secondary-enter");
    app.until_label("no such column: missing");
    app.screenshot("results below");
    assert_eq!(app.tabs(), ["console"]);

    // They move with their statement, and leave with it.
    app.key("left");
    app.type_text("-- first\n\n");
    app.until("the number of changed rows", |window| {
        let mut texts = window.find_all_by_role(Role::Label).into_iter();
        texts.find(|text| text.label().is_some_and(|label| label.starts_with("3 rows affected")))
    });
    assert_eq!(app.copy_cell("name", 0), "Ada Park");
    app.click("Show in the Panel Below");
    app.until_role(Role::Tab, "customers");
    app.click_role(Role::MultilineTextInput, "SQL");
    app.key("secondary-a");
    app.key("backspace");
    app.until("the outputs to go", |window| window.find_all_by_label("Close Result").is_empty().then_some(()));
}

#[test]
fn a_statement_that_ran_keeps_a_mark_and_its_time_until_it_is_edited() {
    let mut app = Driver::open_editor(
        "SELECT id, name\nFROM customers\n  WHERE id IN (1, 2, 3)\n  AND vip = 1; -- one\n\n\
         SELECT * FROM orders;\n\nSELECT * FROM nowhere|;\n",
    );
    app.screenshot("before statements ran");
    app.key("secondary-a");
    app.key("secondary-enter");
    app.until_label("Failed");
    let marks = |app: &mut Driver| {
        app.act(|window, _| ["Completed", "Failed"].map(|name| window.find_all_by_label(name).len()))
    };
    assert_eq!(marks(&mut app), [2, 1]);
    app.click_role(Role::MultilineTextInput, "SQL");
    app.key("secondary-a");
    app.key("left");
    app.screenshot("statements that ran");

    app.key("enter");
    app.key("up");
    app.type_text("-- Lines above do not matter");
    assert_eq!(marks(&mut app), [2, 1]);
    app.key("secondary-a");
    app.key("right");
    for key in ["up", "up", "up", "end", "left"] {
        app.key(key);
    }
    app.type_text("_old");
    assert_eq!(marks(&mut app), [1, 1]);
    app.screenshot("an edited statement that ran");
}

#[test]
#[ignore = "needs the servers of compose.yaml"]
fn use_completes_every_schema_of_the_server() {
    let mut app = Driver::open_mysql();
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("use ");
    app.until_label("information_schema");
    app.screenshot("use");
    app.type_text("perf");
    app.key("tab");
    assert_eq!(app.copy_all(), "use performance_schema");
}

#[test]
#[ignore = "needs the servers of compose.yaml"]
fn a_console_runs_in_the_schema_that_was_chosen_for_it() {
    let mut app = Driver::open_postgres();
    // The menu opens at the current schema, and other tests leave many on the server.
    let (north, south) = ("public_north", "public_south");
    let make = |schema: &str, place: &str| {
        format!(
            "CREATE SCHEMA IF NOT EXISTS {schema};
            CREATE TABLE IF NOT EXISTS {schema}.visits AS SELECT '{place}' AS place, 1 AS id;"
        )
    };
    let text = format!("{} {} SELECT 1 AS ready", make(north, "up here"), make(south, "down there"));
    app.cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text)));
    app.key("secondary-shift-l");
    app.until_role(Role::Tab, "console");
    app.key("secondary-v");
    app.key("secondary-a");
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "ready");
    app.until_role(Role::TreeItem, south);

    app.click_role(Role::Button, "public");
    app.until_role(Role::MenuItem, north);
    app.screenshot("choose schema");
    app.click_role(Role::MenuItem, north);
    app.until_role(Role::Button, north);
    app.click_role(Role::Tab, "console");
    app.key("secondary-a");
    app.type_text("SELECT * FROM visits");
    app.key("secondary-enter");
    app.until_cell("place", 0, "up here");
    app.screenshot("in a schema");

    // The old result stays what it is, and new ones follow.
    app.click_role(Role::Button, north);
    app.click_role(Role::MenuItem, south);
    app.until_role(Role::Button, south);
    app.click("Reload Page");
    app.until_ready("Reload Page");
    app.until_cell("place", 0, "up here");
    app.click_role(Role::Tab, "console");
    app.key("secondary-enter");
    app.until_cell("place", 0, "down there");

    app.click_role(Role::Tab, "console");
    app.key("secondary-a");
    app.type_text(&format!("SET search_path = {north}"));
    app.key("secondary-enter");
    app.until_role(Role::Button, north);
    app.key("secondary-q");
    let mut app = Driver::start(app.folder);
    app.open_server();
    app.until_role(Role::Button, north);
}
