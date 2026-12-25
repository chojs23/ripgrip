//! Rows as a chart.

use super::*;

impl Driver {
    #[track_caller]
    fn choose(&mut self, button: &str, item: &str) {
        self.click(button);
        self.click_role(Role::MenuItem, item);
    }
}

#[test]
fn a_result_is_drawn_and_stays_a_chart_when_the_query_runs_again() {
    let mut app = Driver::open_editor("SELECT created_at, status, total FROM orders|");
    app.key("secondary-enter");
    app.click("Show Chart");
    app.until_label("Chart: total by created_at");
    app.screenshot("chart line");

    app.choose("X", "status");
    app.click("Bars");
    app.until_label("done: 52,396.25");
    app.choose("Combine Y", "Count");
    app.until_label("done: 167");
    app.screenshot("chart bars");

    app.click_role(Role::MultilineTextInput, "SQL");
    app.key(if cfg!(target_os = "macos") { "cmd-down" } else { "ctrl-end" });
    app.type_text(" WHERE");
    app.key("secondary-enter");
    app.until("the error", |window| window.find_all_by_label("Show Chart").is_empty().then_some(()));
    app.type_text(" id <= 10");
    app.key("secondary-enter");
    app.until_label("done: 3");
}

#[test]
fn a_table_is_drawn_by_day() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_role(Role::ColumnHeader, "total");
    app.click("Show Chart");
    app.choose("Group X", "By day");
    app.until_label("Chart: Sum of total by day of created_at");
    app.choose("Split by", "status");
    app.until_label("Chart: Sum of total by day of created_at and status");
    app.screenshot("chart days");
    app.click("Show Chart");
    app.until_role(Role::ColumnHeader, "total");
}
