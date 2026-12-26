//! Rows on a map.

use super::*;

#[test]
fn a_click_on_the_map_selects_the_row() {
    let mut app = Driver::open_files(&[(
        "shop",
        "CREATE TABLE stores (name TEXT, lat REAL, lng REAL);
         INSERT INTO stores VALUES ('Planned', NULL, NULL), ('North', 10, 120), ('South', -10, 100), ('Middle', 0, 110)",
    )]);
    app.open_tree_item("shop");
    app.open_tree_item("stores");
    app.click("Show Map");
    app.until_label("3 rows on the map");
    app.until_label("1 row without a place");
    app.click("Map");
    app.screenshot("map");

    app.click("Show Map");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "Middle");
}
