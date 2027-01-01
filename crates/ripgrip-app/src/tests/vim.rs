//! The keys of Vim in the editor. What each key does to a text is tested where that is decided.

use super::*;

impl Driver {
    fn open_vim(text: &str) -> Self {
        let mut app = Self::open_editor(text);
        app.toggle_vim();
        app
    }

    fn toggle_vim(&mut self) {
        self.click("Settings");
        self.click_field("Find Setting");
        self.type_text("vim");
        self.click("Vim mode");
        self.screenshot("vim-settings");
        self.key("escape");
        self.key("escape");
    }

    /// The whole text, with Vim in the normal mode.
    fn vim_text(&mut self) -> String {
        let text = self.copy_all();
        self.key("escape");
        text
    }
}

#[test]
fn a_statement_is_edited_and_run_with_the_keys_of_vim() {
    let mut app = Driver::open_vim("SELECT name, city\nFROM customers\nWHERE id = 1|0;");
    app.until_label("NORMAL");
    app.screenshot("vim-normal");
    app.type_text("ciw4");
    app.until_label("INSERT");
    app.screenshot("vim-insert");
    app.key("escape");
    app.type_text("ggwdw");
    app.type_text("jV");
    app.until_label("V-LINE");
    app.screenshot("vim-lines");
    app.key("escape");
    app.key("ctrl-v");
    app.type_text("jl");
    app.until_label("V-BLOCK");
    app.screenshot("vim-block");
    app.key("escape");
    assert_eq!(app.vim_text(), "SELECT , city\nFROM customers\nWHERE id = 4;");
    app.type_text("ggwx");
    app.key("secondary-enter");
    app.until_label("Utrecht");

    app.toggle_vim();
    app.key("secondary-a");
    app.type_text("SELECT 1");
    assert_eq!(app.copy_all(), "SELECT 1");
}

#[test]
fn undo_takes_back_all_that_was_typed_in_one_go() {
    let mut app = Driver::open_vim("SELECT |1");
    app.type_text("cwid, total ");
    app.type_text("FROM orders");
    app.key("escape");
    app.type_text("a");
    app.type_text(" WHERE id = 1");
    app.key("escape");
    app.type_text("x");
    assert_eq!(app.vim_text(), "SELECT id, total FROM orders WHERE id = ");
    app.type_text("2u");
    assert_eq!(app.vim_text(), "SELECT id, total FROM orders");
    app.type_text("u");
    assert_eq!(app.vim_text(), "SELECT 1");
    app.key("ctrl-r");
    assert_eq!(app.vim_text(), "SELECT id, total FROM orders");
}

#[test]
fn letters_of_other_scripts_are_only_written_in_the_insert_mode() {
    let mut app = Driver::open_vim("SELECT |1");
    app.type_text("ㅎㅏ");
    app.type_text("i'한글' || ");
    app.key("escape");
    app.type_text("0f한x");
    assert_eq!(app.vim_text(), "SELECT '글' || 1");
}

#[test]
fn a_folded_part_is_deleted_like_a_line() {
    let mut app = Driver::open_vim("SELECT id\nFROM orders\nWHERE id IN (\n  SELECT 1\n  UNION\n  SELECT |2\n);");
    app.type_text("zc");
    app.screenshot("vim-fold");
    app.type_text("dd");
    assert_eq!(app.vim_text(), "SELECT id\nFROM orders\n);");
}

#[test]
fn a_definition_that_cannot_be_changed_is_read_with_the_keys_of_vim() {
    let mut app = Driver::open_vim("|");
    app.click("orders");
    app.key("secondary-b");
    app.until_role(Role::Tab, "orders DDL");
    app.until("the definition", |window| window.find_all_by_label("Loading").is_empty().then_some(()));
    app.type_text("wv");
    app.until_label("VISUAL");
    app.type_text("e\"+y");
    app.until_label("NORMAL");
    assert_eq!(app.clipboard(), "TABLE");
}

#[test]
fn a_text_is_searched_from_the_line_at_the_bottom() {
    let mut app = Driver::open_vim("|SELECT id FROM orders;\nSELECT id FROM customers;\nSELECT ID, total FROM orders;");
    app.type_text("/id");
    app.screenshot("vim-search");
    app.key("enter");
    app.type_text("nn");
    app.screenshot("vim-found");
    app.type_text("Ncwname");
    app.key("escape");
    app.type_text("ggd/from");
    app.key("enter");
    assert_eq!(app.vim_text(), "FROM orders;\nSELECT name FROM customers;\nSELECT ID, total FROM orders;");
    app.type_text("/nowhere");
    app.key("enter");
    app.until_label("“nowhere” was not found");
}

#[test]
fn a_file_is_changed_saved_and_closed_with_commands() {
    let mut app = Driver::open_vim("|");
    let path = app.folder.path().join("report.sql");
    std::fs::write(&path, "SELECT id\nFROM orders;\nSELECT id, ID\nFROM customers;").unwrap();
    app.open_path(&path);
    app.until_role(Role::Tab, "report.sql");
    app.type_text(":%s/id/name/gi");
    app.screenshot("vim-command");
    app.key("enter");
    app.type_text(":2");
    app.key("enter");
    app.type_text("dd:sort");
    app.key("enter");
    app.until_label("Unknown command: sort");
    app.type_text(":wq");
    app.key("enter");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "SELECT name\nSELECT name, name\nFROM customers;");
    assert_eq!(app.tabs(), ["console"]);
}
