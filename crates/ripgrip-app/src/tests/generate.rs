//! A table gets rows that are made up.

use super::*;

const BOOKINGS: &str = "
    CREATE TABLE bookings (id INTEGER PRIMARY KEY, customer_id INTEGER NOT NULL REFERENCES customers(id),
        email TEXT NOT NULL UNIQUE, status TEXT NOT NULL CHECK (status IN ('open', 'paid')), note TEXT);
";

#[test]
fn a_table_is_filled_with_test_data() {
    let mut app = Driver::open_files(&[("shop", &format!("{SHOP}{BOOKINGS}"))]);
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "bookings");
    app.choose_in_menu(Role::TreeItem, "bookings", "Generate Test Data…");
    app.click("Values of note");
    app.click_role(Role::MenuItem, "Fixed Value");
    app.click_field("Options of note");
    app.type_text("made up");
    app.click_field("Rows");
    app.key("secondary-a");
    app.type_text("250");
    app.screenshot("generate test data");
    app.click("Generate");
    app.until_label("250 rows added to bookings");
    let fitting = "SELECT count(*) FROM bookings JOIN customers c ON c.id = customer_id
        WHERE status IN ('open', 'paid') AND note = 'made up' AND bookings.email LIKE '%@example.com'";
    assert_eq!(app.scalar(fitting), "250");
}
