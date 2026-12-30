use super::*;

#[test]
fn the_rules_and_indexes_of_a_table_are_changed() {
    let mut app = Driver::open_files(&[(
        "shop",
        "CREATE TABLE customers (id INTEGER PRIMARY KEY);
         CREATE TABLE visits (id INTEGER PRIMARY KEY, customer INTEGER REFERENCES customers (id), page TEXT);
         CREATE INDEX by_page ON visits (page)",
    )]);
    app.open_tree_item("shop");
    app.click("visits");
    app.key("secondary-f6");
    app.until_label("Modify Table visits");
    app.click_role(Role::Tab, "Indexes 1");
    app.click_field("Index Columns 1");
    app.key("end");
    app.type_text(", customer");
    app.click("Options of Index 1");
    app.click_field("Index Condition 1");
    app.type_text("page <> ''");
    app.screenshot("changed index");
    app.click_role(Role::Tab, "Foreign Keys 1");
    app.click("ON DELETE 1");
    app.click("CASCADE");
    app.screenshot("changed key");
    app.click_role(Role::Tab, "Checks");
    app.click("Add Check");
    app.type_text("id > 0");
    app.click_field("Check Name 1");
    app.type_text("real_id");
    app.screenshot("new check");
    app.key("enter");
    app.until_scalar(
        "SELECT group_concat(sql, '; ') FROM (SELECT sql FROM sqlite_master WHERE tbl_name = 'visits' ORDER BY name)",
        "CREATE INDEX by_page ON visits (page, customer) WHERE page <> ''; \
         CREATE TABLE \"visits\" (id INTEGER PRIMARY KEY, customer INTEGER, page TEXT,\n    \
         CONSTRAINT real_id CHECK (id > 0),\n    \
         FOREIGN KEY (customer) REFERENCES customers (id) ON DELETE CASCADE)",
    );
}
