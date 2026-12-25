//! The user's own files.

use std::path::Path;

use gpui_kit::{ExternalPaths, FileDropEvent};

use super::*;

impl Driver {
    fn open_path(&mut self, path: &Path) {
        let (main, path) = (self.main.clone(), path.to_owned());
        self.act(|window, cx| main.update(cx, |main, cx| main.open_file(path, window, cx)));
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
    let (position, paths) =
        (gpui_kit::point(px(700.), px(400.)), ExternalPaths([folder.clone()].into_iter().collect()));
    let drop = [FileDropEvent::Entered { position, paths }, FileDropEvent::Submit { position }];
    for event in drop {
        app.act(|window, cx| window.dispatch_event(PlatformInput::FileDrop(event), cx));
    }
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
