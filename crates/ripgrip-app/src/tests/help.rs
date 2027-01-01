use ripgrip_db::{LogFile, complete::Template, portable::Part};

use super::*;
use crate::settings::settings;

const VERSION: &str = concat!("Version: ", env!("CARGO_PKG_VERSION"));

#[test]
fn the_help_menu_tells_about_the_app_and_its_keys() {
    let mut app = Driver::open();
    app.choose_in_main_menu(&["Help", "About ripgrip"]);
    app.until_label("Copy and Close");
    app.screenshot("about");
    app.click("Copy and Close");
    assert!(app.clipboard().starts_with(&format!("ripgrip\n{VERSION}")), "{}", app.clipboard());

    app.choose_in_main_menu(&["Help", "Keyboard Shortcuts"]);
    app.until_label("Change Shortcuts…");
    app.screenshot("shortcuts");
    app.type_text("query console");
    app.screenshot("shortcuts-found");
    app.click("Change Shortcuts…");
    app.until_label("Shortcuts as in");
}

#[test]
fn the_report_has_what_helps_to_find_a_problem() {
    let mut app = Driver::open();
    let (main, path) = (app.main.clone(), app.folder.path().join("report.txt"));
    let log = LogFile::new(&Store::new(app.folder.path()));
    log.write("WARN  the server is gone").unwrap();
    app.act(|window, cx| main.update(cx, |main, cx| main.save_report(&path, window, cx)));
    let report = std::fs::read_to_string(app.folder.path().join("report.txt")).unwrap();
    for part in [VERSION, "SQLite: 1 (0 with SSH, 0 read-only)", "\"zoom\": 100", "WARN  the server is gone"] {
        assert!(report.contains(part), "{report}");
    }
}

#[test]
fn settings_go_to_another_computer() {
    let mut app = Driver::open_editor("SELECT 'from the old computer'|");
    app.act(|_, cx| {
        let mut changed = settings(cx).clone();
        changed.zoom = 110;
        changed.templates.push(Template { name: "today".into(), text: "SELECT CURRENT_DATE".into() });
        crate::settings::apply(changed, cx);
    });
    app.run_command("Export Settings");
    app.until_label("Export");
    app.screenshot("export");
    app.click("Cancel");
    let (main, path) = (app.main.clone(), app.folder.path().join("settings.json"));
    app.act(|_, cx| main.update(cx, |main, cx| main.export_settings(&Part::ALL.into(), &path, cx)));

    let mut other = Driver::open();
    let main = other.main.clone();
    other.act(|window, cx| main.update(cx, |main, cx| main.ask_to_import(&path, window, cx)));
    other.until_label("Import");
    other.screenshot("import");
    other.click("Import");
    other.until_label("Imported: settings, 1 data source, 1 console, 1 template");
    let store = Store::new(other.folder.path());
    let saved = store.load_settings().unwrap();
    assert_eq!((saved.zoom, &*saved.templates[0].name), (110, "today"));
    let sources = store.load_sources().unwrap();
    let consoles = store.consoles(sources[1].id).unwrap();
    assert_eq!(store.load_console(&consoles[0]).unwrap(), "SELECT 'from the old computer'");
}
