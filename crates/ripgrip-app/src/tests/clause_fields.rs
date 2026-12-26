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
