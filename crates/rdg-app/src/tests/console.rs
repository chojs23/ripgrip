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
    app.click_role(Role::ListItem, "SQL Editor");
    app.click("Without a selection, Execute runs");
    app.click_role(Role::MenuItem, "From the caret to the end");
    app.key("escape");
    app.run_command("Execute or Submit");
    app.until_label("three");
    assert_eq!(app.tabs(), ["console", "Output", "orders", "result"]);
}
