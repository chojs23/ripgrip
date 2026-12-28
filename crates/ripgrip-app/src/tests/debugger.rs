//! Running a routine step by step.

use super::*;

const ROUTINES: &str = "
CREATE SCHEMA debugged;
-- Two tests at the same time would both add it.
DO $$ BEGIN PERFORM pg_advisory_xact_lock(1); CREATE EXTENSION IF NOT EXISTS pldbgapi; END $$;
CREATE TABLE debugged.visits (id int, total int);
CREATE FUNCTION debugged.twice(x int) RETURNS int LANGUAGE plpgsql AS $$
BEGIN
  x := x * 2;
  RETURN x;
END $$;
CREATE FUNCTION debugged.visit(p_id int) RETURNS int LANGUAGE plpgsql AS $$
DECLARE
  total int := 1;
  note text := 'it''s new';
BEGIN
  total := total + p_id;
  total := debugged.twice(total);
  RAISE NOTICE 'total %', total;
  INSERT INTO debugged.visits VALUES (p_id, total);
  RETURN total;
END $$;";

#[test]
#[ignore = "needs the servers of compose.yaml"]
fn a_routine_runs_step_by_step() {
    let mut app = Driver::open_postgres_at(55433, MemorySecrets::default());
    // The explorer could still show the routines of an earlier run.
    let schema = format!("debugged_{}", uuid::Uuid::new_v4().simple());
    let routines = ROUTINES.replace("debugged", &schema);
    app.cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(routines)));
    app.key("secondary-shift-l");
    app.until_role(Role::Tab, "console");
    app.key("secondary-v");
    app.key("secondary-a");
    app.key("secondary-enter");
    app.open_tree_item(&schema);
    app.open_tree_item("routines");
    app.choose_in_menu(Role::TreeItem, "visit", "Debug…");
    app.until_role(Role::Tab, "Debug visit");
    app.until("the text of the routine", |window| {
        window.find_all_by_label("Start Debugging").into_iter().find(|button| button.disabled() != Some(true))
    });
    app.screenshot("debugger before");
    app.click("Start Debugging");
    app.until_label("Parameters");
    app.type_text("4");
    app.key("enter");
    app.until_label("Waits in line 9");
    app.click("Step Over");
    app.until_label("Waits in line 10");
    app.click("Step Into");
    app.until_label("Waits in line 6");
    app.until_cell("value", 0, "5");
    app.click_field("New value of x");
    app.key("secondary-a");
    app.type_text("50");
    app.key("enter");
    app.until_cell("value", 0, "50");

    app.click_beside_line(7);
    app.click("Resume");
    app.until_label("Waits in line 7");
    app.until_cell("value", 0, "100");
    app.screenshot("debugger at a breakpoint");
    app.click("Resume");
    app.until_label("1-1 of 1");
    app.screenshot("debugger ended");
    assert_eq!(app.copy_cell("visit", 0), "100");

    app.click("Start Debugging");
    app.until_label("Parameters");
    app.key("enter");
    app.until_label("Waits in line 7");
    app.key("secondary-w");
    app.until_role(Role::Tab, "console");
    app.key("secondary-a");
    app.type_text(&format!(
        "SELECT count(*) AS left_over FROM pg_stat_activity WHERE state = 'active' AND query LIKE '%{schema}.vis' || 'it%'"
    ));
    app.key("secondary-enter");
    app.until_cell("left_over", 0, "0");
    app.choose_in_menu(Role::TreeItem, &schema, "Drop…");
    app.click_role(Role::CheckBox, "Drop dependent objects too");
    app.click("Drop");
    app.until("the schema to go", |window| window.find_all_by_label(&schema).is_empty().then_some(()));
}

impl Driver {
    /// Clicks on the number of a line in the text of the routine.
    #[track_caller]
    fn click_beside_line(&mut self, line: usize) {
        let texts = self.act(|window, _| window.find_all_by_label("SQL"));
        let text = texts.iter().map(|text| text.bounds()).max_by_key(|bounds| bounds.top()).unwrap();
        let at = gpui_kit::point(text.left() + px(40.), text.top() + px(20.25) * (line as f32 - 0.5));
        self.act(|window, cx| press_at(window, MouseButton::Left, at, 1, cx));
    }
}

#[test]
#[ignore = "needs the servers of compose.yaml"]
fn a_routine_asks_before_a_run_whose_changes_stay() {
    let mut app = Driver::open_postgres_at(55433, MemorySecrets::default());
    let schema = format!("asked_{}", uuid::Uuid::new_v4().simple());
    let routines = ROUTINES.replace("debugged", &schema);
    app.cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(routines)));
    app.key("secondary-shift-l");
    app.until_role(Role::Tab, "console");
    app.key("secondary-v");
    app.key("secondary-a");
    app.key("secondary-enter");
    app.until_role(Role::TreeItem, &schema);
    super::risks::ask_before_changes(&mut app, "server");
    app.open_tree_item(&schema);
    app.open_tree_item("routines");
    app.choose_in_menu(Role::TreeItem, "twice", "Debug…");
    app.until("the text of the routine", |window| {
        window.find_all_by_label("Start Debugging").into_iter().find(|button| button.disabled() != Some(true))
    });
    app.click_role(Role::CheckBox, "Undo the changes at the end");
    app.click("Start Debugging");
    app.until_label("Parameters");
    app.type_text("4");
    app.key("enter");
    app.until_label("Run This on server?");
    app.screenshot("ask debugger");
    app.agree_to_run();
    app.until_label("Waits in line 6");
    app.click("Resume");
    app.until_label("1-1 of 1");
    app.choose_in_menu(Role::TreeItem, &schema, "Drop…");
    app.click_role(Role::CheckBox, "Drop dependent objects too");
    app.click("Drop");
    app.until("the schema to go", |window| window.find_all_by_label(&schema).is_empty().then_some(()));
}
