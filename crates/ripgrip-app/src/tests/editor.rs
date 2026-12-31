//! What the editor offers while SQL is written.

use gpui_kit::{InputEvent as _, MouseDownEvent, MouseMoveEvent, MouseUpEvent};

use super::*;

impl Driver {
    /// A console of the shop with this text, and the caret where `|` is.
    #[track_caller]
    pub fn open_editor(text: &str) -> Self {
        let mut app = Self::open();
        app.open_tree_item("shop");
        app.until_role(Role::TreeItem, "orders");
        app.key("secondary-shift-l");
        app.until_label("SQL");
        let (before, after) = text.split_once('|').expect("caret marker");
        // The caret stays behind what is pasted last.
        app.paste(after);
        app.key(if cfg!(target_os = "macos") { "cmd-up" } else { "ctrl-home" });
        app.paste(before);
        app
    }

    pub fn paste(&mut self, text: &str) {
        self.cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.to_owned())));
        self.key("secondary-v");
    }

    /// What is selected in the editor.
    #[track_caller]
    fn copy_selection(&mut self) -> String {
        self.key("secondary-c");
        self.clipboard()
    }
}

#[test]
fn a_name_is_changed_everywhere_at_once() {
    let mut app =
        Driver::open_editor("SELECT c.name, c.city FROM customers c| WHERE c.id < 4;\nSELECT c.id FROM orders c");
    app.screenshot("usages");
    app.key("alt-f7");
    app.until_label("Usage 4 of 4");
    app.key("shift-f6");
    app.type_text("buyer");
    app.screenshot("renamed");
    assert_eq!(
        app.copy_all(),
        "SELECT buyer.name, buyer.city FROM customers buyer WHERE buyer.id < 4;\nSELECT c.id FROM orders c"
    );
}

#[test]
fn the_selection_grows_and_shrinks_by_the_parts_of_a_statement() {
    let mut app = Driver::open_editor("SELECT 1;\nSELECT id FROM orders WHERE lower(sta|tus) = 'new'");
    app.key("alt-up");
    app.key("alt-up");
    app.key("alt-up");
    assert_eq!(app.copy_selection(), "lower(status) = 'new'");
    app.key("alt-down");
    assert_eq!(app.copy_selection(), "lower(status)");
    app.key("alt-pageup");
    app.key("alt-up");
    assert_eq!(app.copy_selection(), "SELECT");
}

#[test]
fn the_menu_fixes_a_mistake() {
    let mut app = Driver::open_editor("SELECT * FROM customers c WHERE c.nmae| = 'Ada' AND vip");
    app.key("alt-enter");
    app.screenshot("fixes");
    app.key("enter");
    assert_eq!(app.copy_all(), "SELECT * FROM customers c WHERE c.name = 'Ada' AND vip");
}

#[test]
fn a_kind_of_problem_is_fixed_everywhere_and_turned_off() {
    let mut app =
        Driver::open_editor("SELECT id FROM orders WHERE note = NULL|;\nSELECT id FROM orders WHERE status = NULL");
    app.key("alt-enter");
    app.screenshot("fix all");
    app.key("down");
    app.key("enter");
    let fixed = "SELECT id FROM orders WHERE note IS NULL;\nSELECT id FROM orders WHERE status IS NULL";
    assert_eq!(app.copy_all(), fixed);

    app.key("right");
    app.type_text(" ORDER BY id ASC");
    app.key("f2");
    app.until_label("ORDER BY sorts this way without ASC as well.");
    app.key("alt-enter");
    app.key("up");
    app.screenshot("turn off");
    app.key("enter");
    app.until_label("“ASC, which is the usual order” is off");
    app.key("f2");
    app.until_label("No problems found");

    app.click("Settings");
    app.click_role(Role::ListItem, "SQL Checks");
    app.screenshot("checks");
    app.click_field("Find Setting");
    app.type_text("asc");
    app.click("ASC, which is the usual order");
    app.key("escape");
    app.key("escape");
    app.key("f2");
    app.until_label("ORDER BY sorts this way without ASC as well.");
}

#[test]
fn a_join_and_a_new_row_are_written_with_their_columns() {
    let mut app = Driver::open_editor("SELECT * FROM customers c |");
    app.type_text("JOIN ");
    app.screenshot("join");
    app.key("enter");
    assert_eq!(app.copy_all(), "SELECT * FROM customers c JOIN orders o ON o.customer_id = c.id");

    app.type_text("INSERT INTO orders ");
    app.screenshot("row");
    app.key("enter");
    app.screenshot("stops");
    app.type_text("7");
    app.key("tab");
    app.type_text("low");
    app.key("enter");
    app.type_text("'NEW'");
    app.key("tab");
    app.type_text("5.5");
    app.screenshot("stop-2");
    let row = "INSERT INTO orders (customer_id, status, total, note, created_at) \
               VALUES (7, lower('NEW'), 5.5, note, created_at)";
    assert_eq!(app.copy_all(), row);
}

#[test]
fn a_table_gets_a_short_name() {
    let mut app = Driver::open_editor("SELECT * FROM |");
    app.type_text("customers ");
    app.key("ctrl-space");
    app.screenshot("aliases");
    app.key("escape");

    app.click("Settings");
    app.click_role(Role::ListItem, "SQL Editor");
    app.click("Add an alias to tables");
    app.screenshot("settings-editor");
    app.key("escape");
    app.key("secondary-a");
    app.type_text("SELECT * FROM ord");
    app.key("enter");
    assert_eq!(app.copy_all(), "SELECT * FROM orders o");
}

#[test]
fn the_arguments_of_a_call_are_shown_while_it_is_written() {
    let mut app = Driver::open_editor("SELECT id FROM orders WHERE status = |");
    app.type_text("replace(");
    app.until_label("replace(text, from, to)");
    app.type_text("status, lower(");
    app.until_label("lower(text)");
    app.type_text("note)");
    app.until_label("replace(text, from, to)");
    app.screenshot("arguments");
    // The first one is for the completions.
    app.key("escape");
    app.key("escape");
    app.until("no arguments", |window| window.try_find_by_label("replace(text, from, to)").is_none().then_some(()));

    app.key("secondary-shift-space");
    app.until_label("replace(text, from, to)");
    app.type_text(", note)");
    app.until("no arguments", |window| window.try_find_by_label("replace(text, from, to)").is_none().then_some(()));
}

#[test]
fn sql_in_a_string_is_completed_as_well() {
    let mut app = Driver::open_editor("SELECT /* language=SQL */ 'SELECT id, ''new'' FROM |'");
    app.type_text("ord");
    app.screenshot("sql in a string");
    app.key("enter");
    app.type_text(" WHERE stat");
    app.key("enter");
    assert_eq!(app.copy_all(), "SELECT /* language=SQL */ 'SELECT id, ''new'' FROM orders WHERE status'");
}

#[test]
fn a_macro_is_recorded_and_played() {
    let mut app = Driver::open_editor("|id\nname\ncity\ntotal");
    app.run_command("Start or Stop Recording a Macro");
    app.type_text("'");
    app.key("end");
    app.type_text(",");
    app.key("down");
    app.key("home");
    app.screenshot("macro recording");
    app.click("Recording Macro");
    app.type_text("quote");
    app.key("enter");
    app.run_command("Play Last Macro");
    app.run_command("Play Macro");
    app.until_label("quote");
    app.screenshot("macro list");
    app.key("enter");
    assert_eq!(app.copy_all(), "'id,\n'name,\n'city,\ntotal");
}

#[test]
fn completions_come_only_with_the_key_if_it_is_set() {
    let mut app = Driver::open_editor("SELECT * FROM |");
    app.click("Settings");
    app.click_role(Role::ListItem, "SQL Editor");
    app.click("Show completions while typing");
    app.screenshot("settings-completion");
    app.key("escape");
    app.type_text("ord");
    app.key("enter");
    app.type_text(", cust");
    app.key("ctrl-space");
    app.key("enter");
    assert_eq!(app.copy_all(), "SELECT * FROM ord\n, customers");
}

#[test]
fn a_part_of_a_statement_is_folded_away() {
    let mut app = Driver::open_editor("SELECT id\nFROM orders\nWHERE id IN (\n  SELECT 1\n  UNION\n  SELECT |2\n);");
    app.key("secondary--");
    app.screenshot("folded");
    // Now the statement around it. The caret goes to the line that is left of it.
    app.key("secondary--");
    app.type_text(", total");
    let text = "SELECT id, total\nFROM orders\nWHERE id IN (\n  SELECT 1\n  UNION\n  SELECT 2\n);";
    assert_eq!(app.copy_all(), text);
}

#[test]
fn a_line_below_a_folded_part_is_joined_with_its_end() {
    let mut app = Driver::open_editor("SELECT id\nFROM orders\nWHERE id = 1;\n|\nSELECT 2;");
    app.key("secondary-alt--");
    app.key("backspace");
    assert_eq!(app.copy_all(), "SELECT id\nFROM orders\nWHERE id = 1;\nSELECT 2;");
}

#[test]
fn equal_words_are_selected_one_by_one() {
    let mut app = Driver::open_editor("SELECT a, b| FROM t;\nSELECT b, bb");
    app.key("secondary-d");
    let next_occurrence = if cfg!(target_os = "macos") { "ctrl-g" } else { "alt-j" };
    app.key(next_occurrence);
    app.key(next_occurrence);
    app.type_text("x");
    assert_eq!(app.copy_all(), "SELECT a, b FROM t;\nSELECT a, x FROM t;\nSELECT x, bb");
}

#[test]
fn a_command_changes_the_lines_of_all_carets() {
    let mut app = Driver::open_editor("SELECT id|\nFROM orders;\nSELECT id\nFROM items;");
    let next_occurrence = if cfg!(target_os = "macos") { "ctrl-g" } else { "alt-j" };
    app.key(next_occurrence);
    app.key(next_occurrence);
    app.key("right");
    app.key("secondary-d");
    app.type_text("s");
    assert_eq!(app.copy_all(), "SELECT id\nSELECT ids\nFROM orders;\nSELECT id\nSELECT ids\nFROM items;");

    // Undo and Redo also bring the carets back.
    app.key("secondary-z");
    app.key("secondary-z");
    app.key(if cfg!(target_os = "macos") { "cmd-shift-z" } else { "ctrl-y" });
    app.type_text("s");
    assert_eq!(app.copy_all(), "SELECT id\nSELECT ids\nFROM orders;\nSELECT id\nSELECT ids\nFROM items;");
    app.key("secondary-z");
    app.key("secondary-z");
    app.type_text("x");
    assert_eq!(app.copy_all(), "SELECT idx\nFROM orders;\nSELECT idx\nFROM items;");
}

#[test]
fn a_statement_is_found_in_a_list() {
    let mut app = Driver::open_editor("SELECT 1;\n\nUPDATE orders\nSET total = 2;\nSELECT * FROM orders;|");
    app.key("secondary-f12");
    app.until_role(Role::ListItem, "SELECT * FROM orders");
    app.screenshot("statements");
    app.type_text("orders set");
    app.key("enter");
    app.type_text("/* here */ ");
    let text = "SELECT 1;\n\n/* here */ UPDATE orders\nSET total = 2;\nSELECT * FROM orders;";
    assert_eq!(app.copy_all(), text);
}

#[test]
fn a_template_is_made_from_a_statement_and_used() {
    let mut app = Driver::open_editor("SELECT ${id} FROM orders WHERE ${id} > ${0}|");
    // The menu of the editor belongs to the system, and tests cannot open it.
    app.act(|window, cx| window.dispatch_action(Box::new(crate::editor::SaveTemplate), cx));
    app.until_label("Statement Templates");
    app.type_text("above");
    app.screenshot("template-new");
    app.key("enter");

    app.key("secondary-a");
    app.type_text("above");
    app.screenshot("template-popup");
    app.key("enter");
    app.screenshot("template-inserted");
    app.type_text("total");
    app.key("tab");
    app.type_text("9.5");
    assert_eq!(app.copy_all(), "SELECT total FROM orders WHERE total > 9.5");
}

#[test]
fn a_long_line_goes_on_below_when_the_user_wants_it() {
    let mut app = Driver::open_editor(&format!("SELECT {}1|", "1 + ".repeat(100)));
    let below = app.until_label("SQL").bounds().origin + gpui_kit::point(px(200.), px(50.));
    let place = |app: &mut Driver| {
        app.act(|window, cx| press_at(window, MouseButton::Left, below, 1, cx));
        app.until("the place of the caret", |window| {
            let places = window.find_all_by_role(Role::Button);
            places.iter().filter_map(|button| button.label()).find(|label| label.starts_with("1:")).map(String::from)
        })
    };
    // There is only one line, so a click below it goes to its end.
    assert_eq!(place(&mut app), "1:409");
    app.key("alt-z");
    app.run_command("Show Spaces");
    app.screenshot("wrapped");
    assert_ne!(place(&mut app), "1:409");
}

#[test]
fn the_wheel_changes_the_font_size_together_with_a_key() {
    let mut app = Driver::open_editor("SELECT 1|");
    let position = app.until_label("SQL").bounds().center();
    let turn = |app: &mut Driver, lines| {
        app.act(|window, cx| {
            let delta = ScrollDelta::Lines(gpui_kit::point(0., lines));
            let turn = ScrollEvent { position, delta, modifiers: Modifiers::secondary_key(cx), ..Default::default() };
            window.dispatch_event(PlatformInput::Scroll(turn), cx);
        });
    };
    turn(&mut app, 3.);
    app.until_label("Font size 14");
    turn(&mut app, -3.);
    app.until_label("Font size 13");
}

#[test]
fn a_part_of_a_statement_is_put_into_a_function() {
    let mut app = Driver::open_editor("SELECT note| FROM orders");
    app.key("secondary-alt-t");
    app.screenshot("surround");
    app.key("down");
    app.key("down");
    app.key("enter");
    app.type_text("'none'");
    assert_eq!(app.copy_all(), "SELECT coalesce(note, 'none') FROM orders");
}

#[test]
fn every_selected_place_is_surrounded() {
    let mut app = Driver::open_editor("SELECT note| FROM a;\nSELECT note FROM b");
    let next_occurrence = if cfg!(target_os = "macos") { "ctrl-g" } else { "alt-j" };
    app.key(next_occurrence);
    app.key(next_occurrence);
    app.key("secondary-alt-t");
    app.key("enter");
    assert_eq!(app.copy_all(), "SELECT (note) FROM a;\nSELECT (note) FROM b");

    app.key("secondary-z");
    app.type_text("id");
    assert_eq!(app.copy_all(), "SELECT id FROM a;\nSELECT id FROM b");
}

#[test]
fn text_from_windows_is_pasted_with_the_ends_of_lines_of_the_editor() {
    let mut app = Driver::open_editor("SELECT |;");
    app.paste("'a\r\nb',\r\n1");
    app.type_text("0");
    let text = "SELECT 'a\nb',\n10;";
    assert_eq!(app.copy_all(), text);

    // The field for finding is a part of the editor, and gets what is pasted into it.
    app.key("secondary-f");
    app.paste("b',\r\n");
    app.key("escape");
    assert_eq!(app.copy_all(), text);
}

#[test]
fn a_block_is_selected_and_typed_over() {
    let mut app = Driver::open_editor("SELECT a.one,\n\n       a.two,\n       a|.three");
    app.run_command("Column Selection Mode");
    app.until_role(Role::Button, "Column Selection");
    // The empty line does not reach the block.
    ["shift-up", "shift-up", "shift-up", "shift-left"].into_iter().for_each(|key| app.key(key));
    app.screenshot("columns");
    app.type_text("t");
    assert_eq!(app.copy_all(), "SELECT t.one,\n\n       t.two,\n       t.three");

    // The other way round with the mouse, over two lines.
    let area = app.until_label("SQL").bounds();
    let at = |x: f32, line: f32| area.origin + gpui_kit::point(px(x), px(20. * line + 10.));
    let (from, to) = (at(500., 3.), at(400., 2.));
    let button = MouseButton::Left;
    let press = MouseDownEvent { button, position: from, click_count: 1, ..Default::default() };
    let drag = MouseMoveEvent { position: to, pressed_button: Some(button), ..Default::default() };
    let release = MouseUpEvent { button, position: to, click_count: 1, ..Default::default() };
    for event in [press.to_platform_input(), drag.to_platform_input(), release.to_platform_input()] {
        app.act(|window, cx| window.dispatch_event(event, cx));
    }
    app.type_text(" -- x");
    assert_eq!(app.copy_all(), "SELECT t.one,\n\n       t.two, -- x\n       t.three -- x");
}

#[test]
fn a_text_that_was_copied_earlier_is_pasted_again() {
    let mut app = Driver::open_editor("SELECT id, total| FROM orders");
    app.key("alt-up");
    app.key("secondary-c");
    app.key("secondary-a");
    app.key("secondary-x");
    app.key("secondary-shift-v");
    app.until_role(Role::ListItem, "total");
    app.screenshot("copied earlier");
    app.key("down");
    app.key("enter");
    assert_eq!(app.copy_all(), "total");
}

#[test]
fn the_first_line_of_a_long_statement_stays_in_view() {
    let rows = "    (1, 2, 'new', 1.5, NULL, NULL),\n".repeat(60);
    let mut app = Driver::open_editor(&format!(
        "SELECT 1;\n\nINSERT INTO orders VALUES\n{rows}    (2|, 2, 'new', 1, NULL, NULL);"
    ));
    app.key("right");
    app.until_role(Role::Button, "INSERT INTO orders VALUES");
    app.screenshot("pinned");
    app.click_role(Role::Button, "INSERT INTO orders VALUES");
    app.until_role(Role::Button, "3:1");
}

#[test]
fn one_key_goes_from_problem_to_problem() {
    let mut app = Driver::open_editor("|SELECT nmae FROM customers;\nSELECT * FROM ordres;");
    app.key("f2");
    app.until_role(Role::Button, "1:8");
    app.key("f2");
    app.until_role(Role::Button, "2:15");
    app.screenshot("second problem");
    app.key("f2");
    app.until_role(Role::Button, "1:8");
}

#[test]
fn saving_can_format_the_sql() {
    let mut app = Driver::open_editor("select id from orders where id = 1|");
    app.click("Settings");
    app.click_field("Find Setting");
    app.type_text("format saved");
    app.click("Format SQL when it is saved");
    app.key("escape");
    app.key("secondary-s");
    app.until_label("Saved");
    assert_eq!(app.copy_all(), "SELECT id\nFROM orders\nWHERE id = 1");
}

#[test]
fn the_format_follows_the_settings() {
    let mut app = Driver::open_editor("select id, name from customers where id = 1 and city = 'Seoul'|");
    app.click("Settings");
    app.click_role(Role::ListItem, "SQL Format");
    app.click("SELECT, SET, VALUES");
    app.click_role(Role::MenuItem, "Several lines");
    app.click("Commas start the line");
    app.key("escape");
    app.key("secondary-alt-l");
    assert_eq!(app.copy_all(), "SELECT id\n     , name\nFROM customers\nWHERE id = 1 AND city = 'Seoul'");
}

#[test]
fn the_list_stays_when_a_name_is_typed_to_its_end() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("select * from customers");
    app.until_role(Role::MenuItem, "customers");
    app.screenshot("typed to its end");
    app.key("enter");
    app.type_text("where cit");
    app.key("enter");
    app.type_text(" = 'Oslo' and vip");
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "city");
    app.screenshot("run while the list is open");
    assert_eq!(app.copy_all(), "select * from customers\nwhere city = 'Oslo' and vip");
}

#[test]
fn the_edge_of_the_editor_leads_to_the_problems() {
    let mut app = Driver::open_editor("|SELECT nme FROM customers;\n\nSELCET 1;\n\nDELETE FROM orders;");
    app.until_role(Role::Button, "Next Problem");
    app.screenshot("problems counted");
    app.click_role(Role::Button, "Next Problem");
    app.click_role(Role::Button, "Next Problem");
    app.until_label("There is no command SELCET.");
    app.until_label("3:1");
}
