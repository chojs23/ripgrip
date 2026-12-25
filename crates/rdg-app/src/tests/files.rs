//! The user's own files.

use std::path::Path;

use gpui_kit::{ExternalPaths, FileDropEvent, point};

use super::*;

impl Driver {
    fn open_path(&mut self, path: &Path) {
        let (main, path) = (self.main.clone(), path.to_owned());
        self.act(|window, cx| main.update(cx, |main, cx| main.open_file(path, window, cx)));
    }

    fn drop_path(&mut self, path: &Path) {
        let (position, paths) = (point(px(700.), px(400.)), ExternalPaths([path.to_owned()].into_iter().collect()));
        for event in [FileDropEvent::Entered { position, paths }, FileDropEvent::Submit { position }] {
            self.act(|window, cx| window.dispatch_event(PlatformInput::FileDrop(event), cx));
        }
    }
}

#[test]
fn a_file_keeps_its_encoding_until_the_user_changes_it() {
    let mut app = Driver::open_editor("|");
    let path = app.folder.path().join("seoul.sql");
    // This is EUC-KR.
    std::fs::write(&path, b"SELECT 1;\r\nSELECT '\xbc\xad\xbf\xef';").unwrap();
    app.open_path(&path);
    app.until_role(Role::Button, "Encoding: EUC-KR");
    assert_eq!(app.copy_all(), "SELECT 1;\nSELECT '서울';");
    app.key("secondary-down");
    app.type_text(" -- 서");
    app.key("secondary-s");
    app.until_role(Role::Tab, "seoul.sql");
    assert_eq!(std::fs::read(&path).unwrap(), b"SELECT 1;\r\nSELECT '\xbc\xad\xbf\xef'; -- \xbc\xad");

    app.click_role(Role::Button, "Line Breaks: CRLF");
    app.click_role(Role::MenuItem, "LF");
    app.click_role(Role::Button, "Encoding: EUC-KR");
    app.screenshot("encodings");
    let last = app.until("both lists", |window| window.find_all_by_label("UTF-8").into_iter().nth(1));
    app.click_element(&last, 1);
    app.until_role(Role::Button, "Encoding: UTF-8");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "SELECT 1;\nSELECT '서울'; -- 서");
}

#[test]
fn a_dropped_folder_stays_in_view_with_its_files() {
    let mut app = Driver::open();
    app.until_role(Role::TreeItem, "shop");
    let folder = app.folder.path().join("reports");
    std::fs::create_dir_all(folder.join("old")).unwrap();
    std::fs::write(folder.join("sales.sql"), "SELECT 1").unwrap();
    std::fs::write(folder.join("old/people.sql"), "SELECT 2").unwrap();
    app.drop_path(&folder);
    app.open_tree_item("old");
    app.until_role(Role::TreeItem, "people.sql");
    app.open_tree_item("sales.sql");
    app.until_role(Role::Tab, "sales.sql");
    app.screenshot("files");

    // The open tab goes along with a new name.
    app.choose_in_menu(Role::TreeItem, "sales.sql", "Rename…");
    app.key("secondary-a");
    app.type_text("orders.sql");
    app.key("enter");
    app.until_role(Role::Tab, "orders.sql");
    app.until_role(Role::TreeItem, "orders.sql");
    assert_eq!(std::fs::read_to_string(folder.join("orders.sql")).unwrap(), "SELECT 1");

    app.choose_in_menu(Role::TreeItem, "old", "New SQL File…");
    app.type_text("cities");
    app.key("enter");
    app.until_role(Role::Tab, "cities.sql");
    assert!(folder.join("old/cities.sql").exists());
}

#[test]
fn a_text_is_found_and_replaced_in_all_consoles_and_files() {
    let mut app = Driver::open_editor("SELECT total FROM orders;\n-- the total of all|");
    let folder = app.folder.path().join("reports");
    std::fs::create_dir(&folder).unwrap();
    let (sales, people) = (folder.join("sales.sql"), folder.join("people.sql"));
    std::fs::write(&sales, "SELECT id\r\nFROM orders\r\nWHERE total > 1").unwrap();
    std::fs::write(&people, "SELECT name FROM customers").unwrap();
    app.drop_path(&folder);

    app.key("secondary-shift-f");
    app.until_label("Text to find");
    app.type_text("total");
    app.cx.advance_clock(Duration::from_secs(1));
    app.until_label("3 lines in 2 files");
    app.key("down");
    app.key("down");
    app.screenshot("find");
    app.key("enter");
    app.until_role(Role::Tab, "sales.sql");
    app.until_role(Role::Button, "3:12 (5 characters)");
    app.key("secondary-w");

    // The dialog goes on where it was.
    app.key("secondary-shift-r");
    app.until_label("3 lines in 2 files");
    app.click_field("Replace with");
    app.type_text("amount");
    app.screenshot("replace");
    app.click("Replace All…");
    app.click("Replace All");
    app.until_label("Nothing found");
    app.key("escape");
    app.until("the changed file", |_| std::fs::read_to_string(&sales).ok().filter(|text| text.contains("amount")));
    assert_eq!(std::fs::read_to_string(&sales).unwrap(), "SELECT id\r\nFROM orders\r\nWHERE amount > 1");
    app.click_role(Role::Tab, "console");
    assert_eq!(app.copy_all(), "SELECT amount FROM orders;\n-- the amount of all");
}
