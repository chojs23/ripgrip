//! Rows with a color because of the value of a column.

use ripgrip_db::SourceColor::{self, Blue, Green, Red};

use super::*;
use crate::grid::GridModel as _;

impl Driver {
    /// Those of the first rows in the open table.
    fn row_colors<const ROWS: usize>(&mut self) -> [Option<SourceColor>; ROWS] {
        let main = self.main.clone();
        self.act(|_, cx| {
            let data = main.read(cx).open_table_tab().expect("a table is open").read(cx).data.read(cx).data(cx);
            std::array::from_fn(|row| data.row_color(row))
        })
    }
}

#[test]
fn rows_keep_the_color_of_their_status_until_it_is_taken_away() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_label("1-500 of 500+");
    app.choose_below_cell("status", 0, "Row Color", "Red");
    app.choose_below_cell("status", 1, "Row Color", "Green");
    app.choose_below_cell("note", 0, "Row Color", "Blue");
    app.click_cell("total", 4, 1);
    app.screenshot("colored rows");
    // The last rule counts, and it is for all rows without a note.
    assert_eq!(app.row_colors(), [Some(Blue), Some(Blue), Some(Blue), Some(Red), Some(Blue)]);

    let mut app = Driver::start(app.folder);
    app.until_label("1-500 of 500+");
    app.choose_below_cell("note", 0, "Row Color", "No color");
    assert_eq!(app.row_colors(), [Some(Red), Some(Green), None, Some(Red), Some(Green)]);

    // A query over the same table has them, too.
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("SELECT id, status AS state, upper(note) FROM orders WHERE id < 7");
    app.key("secondary-enter");
    app.until_label("1-6 of 6");
    app.screenshot("colored rows of a query");
    app.choose_below_cell("state", 0, "Row Color", "No color");
    app.click_role(Role::Tab, "orders");
    assert_eq!(app.row_colors(), [None, Some(Green), None, None, Some(Green)]);
}

#[test]
fn a_row_changes_its_color_with_its_value() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_label("1-500 of 500+");
    app.choose_below_cell("status", 0, "Row Color", "Red");
    app.click_cell("status", 1, 1);
    app.type_text("paid");
    app.key("enter");
    app.click_cell("status", 3, 1);
    app.type_text("new");
    app.key("enter");
    app.screenshot("colored rows with changes");
    assert_eq!(app.row_colors(), [Some(Red), Some(Red), None, None]);
}

#[test]
fn rows_keep_their_colors_when_the_table_is_renamed() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_label("1-6 of 6");
    app.choose_below_cell("vip", 0, "Row Color", "Green");
    app.click_role(Role::TreeItem, "customers");
    app.key("shift-f6");
    app.until_label("Rename Table customers");
    app.type_text("people");
    app.key("enter");
    app.until_role(Role::Tab, "people");
    app.until_role(Role::TreeItem, "people");
    assert_eq!(app.row_colors(), [Some(Green), None, None, Some(Green)]);

    app.key("secondary-r");
    app.until_label("1-6 of 6");
    assert_eq!(app.row_colors(), [Some(Green), None, None, Some(Green)]);
}
