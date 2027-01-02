//! The user's own files.

use std::path::Path;

use gpui_kit::{ClipboardItem, ExternalPaths, FileDropEvent, http_client::Url, point};
use ripgrip_db::{Asked, Versions, Wish};

use super::*;

impl Driver {
    pub fn open_path(&mut self, path: &Path) {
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
    app.key("right");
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
fn the_files_of_a_folder_run_on_the_data_source_chosen_for_it() {
    let archive = "CREATE TABLE old_orders (id INTEGER);";
    let mut app = Driver::start(Driver::folder_with(&[("shop", ""), ("archive", archive)]));
    app.open_tree_item("shop");
    let folder = app.folder.path().join("reports");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("count.sql"), "SELECT count(*) FROM old_orders;").unwrap();
    app.drop_path(&folder);
    app.until_role(Role::TreeItem, "count.sql");
    app.choose_in_menu(Role::TreeItem, "reports", "Data Source");
    app.screenshot("data source of a folder");
    app.click_role(Role::MenuItem, "archive");
    app.open_tree_item("count.sql");
    app.until_role(Role::Tab, "count.sql");
    app.key("secondary-enter");
    app.until_role(Role::Cell, "0");

    // The choice in the tab is for this file from now on.
    app.click_role(Role::Button, "archive");
    app.click_role(Role::MenuItem, "shop");
    app.key("secondary-w");
    app.open_tree_item("count.sql");
    app.until_role(Role::Button, "shop");
}

#[test]
fn files_from_the_file_manager_open_in_the_window() {
    let mut app = Driver::open_files(&[("shop", SHOP), ("empty", "")]);
    let folder = app.folder.path().canonicalize().unwrap();
    let (script, new) = (folder.join("매출 100%.sql"), folder.join("new shop.sqlite"));
    std::fs::write(&script, "SELECT 1").unwrap();
    std::fs::write(&new, "").unwrap();
    // This is how macOS names them.
    let files = [&script, &folder.join("shop.db"), &new];
    let paths = crate::files_in_urls(&files.map(|file| Url::from_file_path(file).unwrap().to_string()));
    // Users click again if nothing happens at once.
    for _ in 0..2 {
        let main = app.main.clone();
        app.act(|window, cx| main.update(cx, |main, cx| main.open_paths(&paths, window, cx)));
    }
    app.until_role(Role::Tab, "매출 100%.sql");
    // The new one waits for the user, and the known one is opened behind the dialog.
    app.until("the form", |window| {
        window.find_all_by_label("File").into_iter().find(|field| field.value() == new.to_str())
    });
    app.screenshot("opened files");
    let names = app.act(|window, _| window.find_all_by_label("new shop.sqlite"));
    assert_eq!(names.len(), 1);
    app.key("escape");
    app.until("the known database", |window| {
        let mut items = window.find_all_by_role(Role::TreeItem).into_iter();
        items.find(|item| item.selected() == Some(true) && item.label() == Some("shop"))
    });
    app.until_role(Role::TreeItem, "orders");
    app.screenshot("opened database");
}

#[test]
fn data_files_and_databases_of_duckdb_open() {
    let mut app = Driver::open();
    app.until_role(Role::TreeItem, "shop");
    let folder = app.folder.path().canonicalize().unwrap();
    let [sales, people, shop] = ["sales '26 [1].csv", "people.parquet", "crm.duckdb"].map(|name| folder.join(name));
    std::fs::write(&sales, "region,amount\nSeoul,120\nBusan,80\n").unwrap();
    // This is what DuckDB would find for the name of the other one.
    std::fs::write(folder.join("sales '26 1.csv"), "region,amount\nDaegu,10\n").unwrap();
    app.act({
        let (main, sales) = (app.main.clone(), sales.clone());
        move |window, cx| main.update(cx, |main, cx| main.query_files(&[sales], window, cx))
    });
    app.until_role(Role::Cell, "Busan");
    app.until_role(Role::TreeItem, "DuckDB");
    app.screenshot("data file");

    app.key("secondary-a");
    app.paste(&format!(
        "COPY (SELECT 'Ada' AS name, ['a', 'b'] AS tags) TO '{}'; ATTACH '{}' AS crm; \
         CREATE TABLE crm.visits (id INTEGER); DETACH crm;",
        people.display(),
        shop.display()
    ));
    app.key("secondary-a");
    app.key("secondary-enter");
    app.until("the files", |_| (people.exists() && shop.exists()).then_some(()));
    app.open_path(&people);
    app.until_role(Role::Cell, "[a, b]");

    app.act({
        let (main, shop) = (app.main.clone(), shop.clone());
        move |window, cx| main.update(cx, |main, cx| main.open_paths(&[shop], window, cx))
    });
    app.until_label("crm.duckdb");
    app.screenshot("duckdb form");
    app.click("OK");
    app.open_tree_item("crm.duckdb");
    app.until_role(Role::TreeItem, "visits");
    app.screenshot("duckdb tree");
}

#[test]
fn a_text_is_found_and_replaced_in_all_consoles_and_files() {
    let mut app = Driver::open_editor("SELECT total FROM orders;\n-- the total of all|");
    let folder = app.folder.path().join("reports");
    std::fs::create_dir(&folder).unwrap();
    let (sales, people) = (folder.join("sales.sql"), folder.join("people.sql"));
    std::fs::write(&sales, "SELECT id\r\nFROM orders\r\nWHERE total > 1").unwrap();
    std::fs::write(&people, "SELECT name FROM customers").unwrap();
    // The same file under another name.
    #[cfg(unix)]
    std::os::unix::fs::symlink(&sales, folder.join("year.sql")).unwrap();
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

#[test]
fn sql_of_a_form_is_found_and_replaced() {
    let mut app = Driver::open_editor("SELECT ifnull(note,\n  'no, nothing'), IFNULL(lower(status), 0) FROM orders|");
    app.key("secondary-shift-r");
    app.until_label("Text to find");
    app.click("SQL Pattern");
    app.type_text("ifnull($a$, $b$)");
    app.cx.advance_clock(Duration::from_secs(1));
    app.until_label("2 lines in 1 file");
    app.click_field("Replace with");
    app.type_text("coalesce($a$, $b$)");
    app.screenshot("find pattern");
    app.click("Replace All…");
    app.click("Replace All");
    app.until_label("Nothing found");
    app.key("escape");
    let text = "SELECT coalesce(note, 'no, nothing'), coalesce(lower(status), 0) FROM orders";
    assert_eq!(app.copy_all(), text);
}

#[test]
fn what_uses_a_table_or_a_column_is_found_in_all_consoles_and_files() {
    let mut app = Driver::open_editor("SELECT o.id FROM orders o;\nSELECT 'total', tot|al FROM orders -- total");
    let folder = app.folder.path().join("reports");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("sales.sql"), "SELECT id\nFROM orders\nWHERE total > 1").unwrap();
    std::fs::write(folder.join("total.sql"), "SELECT 'orders' AS total").unwrap();
    app.key("secondary-shift-f7");
    app.until_label("Usages of orders.total");
    app.until_label("1 line in 1 file");
    app.key("escape");
    app.drop_path(&folder);
    app.until_role(Role::TreeItem, "sales.sql");
    app.click("Database Explorer");

    app.choose_in_menu(Role::TreeItem, "orders", "Find Usages");
    app.until_label("3 lines in 2 files");
    app.key("down");
    app.key("down");
    app.screenshot("usages in files");
    app.key("enter");
    app.until_role(Role::Tab, "sales.sql");
    app.until_role(Role::Button, "2:12 (6 characters)");
}

#[test]
fn a_text_takes_over_lines_from_the_clipboard() {
    let lines: String = (1..=12).map(|id| format!("-- {id}\n")).collect();
    let mut app = Driver::open_editor(&format!("SELECT id, total\nFROM orders;\n{lines}SELECT 1;|"));
    let other = format!("SELECT id, amount\nFROM orders;\n{lines}SELECT 1;\nSELECT 2;");
    app.act(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(other)));
    app.run_command("Compare with Clipboard");
    app.until_label("2 differences");
    app.screenshot("compare");
    app.click("Take Left Lines");
    app.until_label("1 difference");
    app.click("12 equal lines");
    app.key("escape");
    assert_eq!(app.copy_all(), format!("SELECT id, total\nFROM orders;\n{lines}SELECT 1;\nSELECT 2;"));
}

#[test]
fn an_earlier_version_comes_back() {
    let mut app = Driver::open_editor("SELECT total FROM orders;|");
    let path = app.folder.path().join("sales.sql");
    std::fs::write(&path, "SELECT 1;\nSELECT 2;").unwrap();
    app.open_path(&path);
    app.until_role(Role::Tab, "sales.sql");
    app.key("secondary-a");
    app.type_text("SELECT 3;");
    app.key("secondary-s");
    // Another program writes it too.
    app.until("the saved file", |_| (std::fs::read_to_string(&path).unwrap() == "SELECT 3;").then_some(()));
    std::fs::write(&path, "SELECT 4;").unwrap();
    app.open_path(&path);
    app.run_command("Earlier Versions");
    app.until_label("1 difference");
    app.screenshot("versions");
    app.key("down");
    app.until_label("1 difference");
    app.click("Restore");
    assert_eq!(app.copy_all(), "SELECT 1;\nSELECT 2;");
}

#[test]
fn closing_a_file_tells_everything_that_would_be_lost() {
    let mut app = Driver::open_editor("SELECT total FROM orders;|");
    let path = app.folder.path().join("sales.sql");
    std::fs::write(&path, "").unwrap();
    app.open_path(&path);
    app.until_role(Role::Tab, "sales.sql");
    app.type_text("BEGIN;");
    app.key("secondary-enter");
    app.until_ready("Commit");
    app.key("secondary-w");
    app.until_label("Closing sales.sql rolls back its open transaction.\nsales.sql has changes that are not saved.");
    app.click("Cancel");

    app.key("secondary-a");
    app.type_text("CREATE TABLE numbers AS WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) ");
    app.type_text("SELECT i FROM n;");
    app.key("secondary-enter");
    app.key("secondary-w");
    app.until("the running statement", |window| {
        let texts = window.find_all_by_role(Role::Label);
        texts
            .iter()
            .filter_map(|text| text.label())
            .any(|text| text.ends_with("sales.sql is still running."))
            .then_some(())
    });
}

/// This is how macOS ends the app when the user logs out, or quits it in the Dock.
#[test]
fn an_unsaved_file_can_come_back_after_the_app_was_ended() {
    let mut app = Driver::open_editor("SELECT total FROM orders;|");
    let path = app.folder.path().join("sales.sql");
    std::fs::write(&path, "SELECT 1;").unwrap();
    app.open_path(&path);
    app.until_role(Role::Tab, "sales.sql");
    app.key("secondary-a");
    app.type_text("SELECT 'an hour of work';");
    app.cx.update(|cx| cx.shutdown());

    let mut app = Driver::start(app.folder);
    app.until_role(Role::Tab, "sales.sql");
    app.run_command("Earlier Versions");
    app.click("Restore");
    assert_eq!(app.copy_all(), "SELECT 'an hour of work';");
}

#[test]
fn several_files_run_one_after_the_other() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    let source = Store::new(app.folder.path()).load_sources().unwrap()[0].id;
    let files = [("V2.sql", "INSERT INTO notes VALUES (1); INSERT INTO notes VALUES (2);"), ("V1.sql", NOTES)];
    let paths = files.map(|(name, sql)| {
        let path = app.folder.path().join(name);
        std::fs::write(&path, sql).unwrap();
        path
    });
    let main = app.main.clone();
    app.act(|window, cx| main.update(cx, |main, cx| main.run_files(paths.to_vec(), Some((source, None)), window, cx)));
    app.click_role(Role::ListItem, "V1.sql");
    app.until("the start of the file", |window| {
        let editors = window.find_all_by_role(Role::MultilineTextInput);
        editors.iter().any(|editor| editor.value() == Some(NOTES)).then_some(())
    });
    app.click_role(Role::Button, "Up");
    app.screenshot("run files");
    app.agree_to_run();
    app.until_label("3 statements of 2 files run");
    assert_eq!(app.scalar("SELECT count(*) FROM notes"), "2");
}

const NOTES: &str = "CREATE TABLE notes (id INTEGER);";

#[test]
fn files_run_in_several_places_again_and_again() {
    let mut app = Driver::open_files(&[("archive", "CREATE TABLE a (id)"), ("shop", "CREATE TABLE a (id)")]);
    app.until_role(Role::TreeItem, "shop");
    let path = app.folder.path().join("V1.sql");
    std::fs::write(&path, "CREATE TABLE IF NOT EXISTS notes (id INTEGER); INSERT INTO notes VALUES (1);").unwrap();
    let sources = Store::new(app.folder.path()).load_sources().unwrap();
    let main = app.main.clone();
    app.act(|window, cx| {
        main.update(cx, |main, cx| main.run_files(vec![path], Some((sources[0].id, None)), window, cx))
    });
    app.click("Add Target");
    app.click_field("Name");
    app.type_text("migrate");
    app.click("Save Configuration");
    app.until_ready("Delete Configuration");
    app.screenshot("run in several places");
    app.agree_to_run();
    app.until_label("4 statements of V1.sql run in 2 targets");

    app.run_command("Run SQL Files…");
    app.click("Saved Configurations");
    app.click_role(Role::MenuItem, "migrate");
    app.until_role(Role::ListItem, "V1.sql");
    app.agree_to_run();
    app.until("the rows of both runs", |_| {
        let count = |source: &DataSource| {
            let database = rusqlite::Connection::open(&source.database).unwrap();
            database.query_row("SELECT count(*) FROM notes", [], |row| row.get::<_, i64>(0)).unwrap()
        };
        (sources.iter().map(count).collect::<Vec<_>>() == [2, 2]).then_some(())
    });
}

#[test]
fn a_terminal_opens_a_file_at_a_line_and_compares_two() {
    let mut app = Driver::open_files(&[("shop", SHOP)]);
    let path = |name: &str| app.folder.path().join(name);
    let (old, new) = (path("old.sql"), path("new.sql"));
    std::fs::write(&old, "SELECT 1;\nSELECT 2;\n").unwrap();
    std::fs::write(&new, "SELECT 1;\nSELECT 3;\n").unwrap();
    let main = app.main.clone();
    let mut grant = |wish: Wish| {
        app.act(|window, cx| main.update(cx, |main, cx| main.grant(Asked::new(wish), window, cx)));
    };
    grant(Wish::Open { files: vec![new.clone()], line: Some(2), waits: false });
    grant(Wish::Compare([old, new]));
    app.until_label("Compare new.sql with old.sql");
    app.screenshot("compare files");
    app.key("escape");
    app.until_label("2:1");
}

#[test]
fn two_versions_of_a_file_become_one() {
    let mut app = Driver::open_files(&[("shop", SHOP)]);
    let path = |name: &str| app.folder.path().join(name);
    let write = |name: &str, text: &str| std::fs::write(path(name), text).unwrap();
    write("base.sql", "SELECT id, total\nFROM orders\nWHERE id > 1\nORDER BY id\nLIMIT 5;\n");
    write("ours.sql", "SELECT id, total\nFROM orders\nWHERE id > 10\nORDER BY id\nLIMIT 5;\n");
    write("theirs.sql", "SELECT id, amount\nFROM orders\nWHERE id > 100\nORDER BY id\nLIMIT 5;\nSELECT 2;\n");
    let output = path("merged.sql");
    let versions = Versions {
        sides: [path("ours.sql"), path("theirs.sql")],
        base: Some(path("base.sql")),
        output: output.clone(),
    };
    let main = app.main.clone();
    app.act(|window, cx| main.update(cx, |main, cx| main.grant(Asked::new(Wish::Merge(versions)), window, cx)));
    app.until_label("1 open conflict");
    app.screenshot("merge conflict");
    app.click("Accept Left");
    app.until_label("0 open conflicts");
    app.screenshot("merge decided");
    app.click("Save");
    app.until("the result is written", |_| output.exists().then_some(()));
    let merged = "SELECT id, amount\nFROM orders\nWHERE id > 10\nORDER BY id\nLIMIT 5;\nSELECT 2;\n";
    assert_eq!(std::fs::read_to_string(&output).unwrap(), merged);
}

#[test]
fn the_rows_of_a_csv_file_are_edited_like_those_of_a_table() {
    let mut app = Driver::open_files(&[("shop", SHOP)]);
    let path = app.folder.path().join("people.csv");
    std::fs::write(&path, "id;name;note\r\n007;Ada;\"a;b\"\r\n008;Ben;\r\n009;Cy;\r\n").unwrap();
    let (main, file) = (app.main.clone(), path.clone());
    app.act(|window, cx| main.update(cx, |main, cx| main.open_file(file, window, cx)));
    app.until_label("3 rows");
    app.click_cell("name", 1, 2);
    app.key("secondary-a");
    app.type_text("Bea; the 2nd");
    app.key("enter");
    app.choose_in_cell("name", 0, "Delete Rows");
    app.click("Add Row");
    app.click_cell("id", 3, 2);
    app.type_text("010");
    app.key("enter");
    app.screenshot("csv file");
    app.key("secondary-s");
    app.until_label("3 rows");
    app.until("the file is saved", |_| {
        let text = std::fs::read_to_string(&path).unwrap();
        (text == "id;name;note\r\n008;\"Bea; the 2nd\";\r\n009;Cy;\r\n010;;\r\n").then_some(())
    });

    app.click("Edit as Text");
    app.until_label("1:1");
    app.screenshot("csv file as text");
    app.click("Edit as Table");
    app.until_label("3 rows");
}
