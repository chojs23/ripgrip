use super::*;

#[test]
fn the_fields_above_a_table_complete_what_is_typed() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_label("1-500 of 500+");
    app.click_field("WHERE");
    app.type_text("sta");
    app.until_label("status");
    app.screenshot("clause filter");
    app.key("enter");
    app.type_text(" = 'paid' AN");
    app.key("tab");
    app.type_text(" id < 100");
    app.key("enter");
    app.until_label("1-33 of 33");

    app.key("tab");
    app.type_text("to");
    app.key("enter");
    app.type_text(" des");
    app.screenshot("clause order");
    app.key("enter");
    app.key("enter");
    app.until("the last order first", |window| {
        let cells = window.find_all_by_role(Role::Cell);
        cells.iter().any(|cell| cell.label().or(cell.value()) == Some("97")).then_some(())
    });
    assert_eq!(app.copy_cell("id", 0), "97");
}

#[test]
fn ctrl_n_and_ctrl_p_move_through_lists() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_label("1-500 of 500+");
    app.click_field("ORDER BY");
    app.type_text("c");
    app.until_label("customer_id");
    for key in ["ctrl-n", "ctrl-n", "ctrl-p"] {
        app.key(key);
    }
    app.screenshot("clause ctrl-n");
    app.key("enter");
    app.key("secondary-a");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "created_at");

    app.key("secondary-p");
    app.type_text("o");
    let chosen = |app: &mut Driver| {
        app.until("a chosen line", |window| {
            let lines = window.find_all_by_role(Role::ListItem);
            lines.iter().position(|line| line.selected() == Some(true))
        })
    };
    app.until_role(Role::ListItem, "orders");
    app.key("ctrl-n");
    app.key("ctrl-n");
    assert_eq!(chosen(&mut app), 2);
    app.key("ctrl-p");
    assert_eq!(chosen(&mut app), 1);
    app.key("escape");

    app.click_role(Role::Button, "View Options");
    app.until_role(Role::MenuItem, "Empty Folders");
    for key in ["ctrl-n", "ctrl-n", "ctrl-n", "ctrl-n", "ctrl-p", "enter"] {
        app.key(key);
    }
    app.until_label("routines");
}

/// Filters the orders by one condition after the other.
fn open_filtered_orders() -> Driver {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_label("1-500 of 500+");
    app.click_field("WHERE");
    for (condition, rows) in [("status = 'paid' AND id < 100", "1-33 of 33"), ("id < 12", "1-11 of 11")] {
        app.key("secondary-a");
        app.type_text(condition);
        app.key("enter");
        app.until_label(rows);
    }
    app
}

#[test]
fn a_condition_that_was_used_before_can_be_picked_again() {
    let mut app = open_filtered_orders();
    app.key("secondary-w");
    app.key("secondary-q");

    let mut app = Driver::start(app.folder);
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_label("1-500 of 500+");
    app.screenshot("used conditions button");
    app.click("Recent Conditions");
    app.screenshot("used conditions");
    app.click_role(Role::ListItem, "status = 'paid' AND id < 100");
    app.until_label("1-33 of 33");
    app.screenshot("used condition picked");

    // It is the last one now, so the other one comes after it.
    app.key("alt-down");
    app.key("down");
    app.screenshot("used conditions by key");
    app.key("enter");
    app.until_label("1-11 of 11");
    assert_eq!(app.copy_all(), "id < 12");
}

#[test]
fn a_used_condition_can_be_removed_from_the_list() {
    let mut app = open_filtered_orders();
    app.key("alt-down");
    app.until_role(Role::ListItem, "id < 12");
    app.key("delete");
    app.screenshot("used condition removed");
    let left = app.until("the other condition alone", |window| {
        let lines = window.find_all_by_role(Role::ListItem);
        (lines.len() == 1).then(|| lines[0].label().map(str::to_owned))
    });
    assert_eq!(left.as_deref(), Some("status = 'paid' AND id < 100"));
}
