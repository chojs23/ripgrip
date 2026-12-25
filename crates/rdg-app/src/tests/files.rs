//! The user's own files.

use std::path::Path;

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
