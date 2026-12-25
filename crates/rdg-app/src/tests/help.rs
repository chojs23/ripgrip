use rdg_db::LogFile;

use super::*;

#[test]
fn the_help_menu_tells_about_the_app_and_its_keys() {
    let mut app = Driver::open();
    app.click("Help");
    app.click_role(Role::MenuItem, "About ripgrip");
    app.until_label("Copy and Close");
    app.screenshot("about");
    app.click("Copy and Close");
    assert!(app.clipboard().starts_with("ripgrip\nVersion: 0.1.0"), "{}", app.clipboard());

    app.click("Help");
    app.click_role(Role::MenuItem, "Keyboard Shortcuts");
    app.until_label("Change Shortcuts…");
    app.screenshot("shortcuts");
    app.type_text("query console");
    app.screenshot("shortcuts-found");
    app.click("Change Shortcuts…");
    app.until_label("Find by Shortcut");
}

#[test]
fn the_report_has_what_helps_to_find_a_problem() {
    let mut app = Driver::open();
    let (main, path) = (app.main.clone(), app.folder.path().join("report.txt"));
    let log = LogFile::new(&Store::new(app.folder.path()));
    log.write("WARN  the server is gone").unwrap();
    app.act(|window, cx| main.update(cx, |main, cx| main.save_report(&path, window, cx)));
    let report = std::fs::read_to_string(app.folder.path().join("report.txt")).unwrap();
    for part in ["Version: 0.1.0", "SQLite: 1 (0 with SSH, 0 read-only)", "\"zoom\": 100", "WARN  the server is gone"] {
        assert!(report.contains(part), "{report}");
    }
}
