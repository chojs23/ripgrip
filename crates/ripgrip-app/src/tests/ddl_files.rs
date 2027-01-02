//! Data sources that stand for SQL files.

use super::*;

#[test]
fn sql_files_are_shown_like_the_database_that_they_create() {
    let mut app = Driver::open();
    let folder = app.folder.path().join("migrations");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(
        folder.join("V1__cities.sql"),
        "CREATE TABLE countries (code TEXT);\n\nCREATE TABLE cities (id INT);\n",
    )
    .unwrap();
    std::fs::write(folder.join("V2__names.sql"), "ALTER TABLE cities ADD COLUMN name TEXT;\n").unwrap();
    app.click("New Data Source or Folder");
    app.click_role(Role::MenuItem, "DDL Data Source");
    app.until_role(Role::MultilineTextInput, "SQL files");
    app.type_text(&folder.to_string_lossy());
    app.screenshot("ddl data source");
    app.click_role(Role::Button, "OK");

    app.open_tree_item("cities");
    app.until_role(Role::Tab, "V1__cities.sql");
    app.screenshot("ddl data source file");
    // The caret is in front of the statement.
    app.key("right");
    app.type_text("REATE TABLE rivers (id INT);\nC");
    app.key("secondary-s");
    app.until_role(Role::TreeItem, "rivers");
    let text = std::fs::read_to_string(folder.join("V1__cities.sql")).unwrap();
    assert_eq!(
        text,
        "CREATE TABLE countries (code TEXT);\n\nCREATE TABLE rivers (id INT);\nCREATE TABLE cities (id INT);\n"
    );
}

#[test]
fn sql_files_follow_the_database_that_they_come_from() {
    let mut app = Driver::open();
    app.until_role(Role::TreeItem, "shop");
    let folder = app.folder.path().join("schema");
    std::fs::create_dir(&folder).unwrap();
    let id = Store::new(app.folder.path()).load_sources().unwrap()[0].id;
    let (main, into) = (app.main.clone(), folder.clone());
    app.act(|window, cx| main.update(cx, |main, cx| main.dump_to_files(id, "main".into(), into, window, cx)));
    app.until_role(Role::TreeItem, "schema");
    let customers = folder.join("tables").join("customers.sql");
    assert!(std::fs::read_to_string(&customers).unwrap().starts_with("CREATE TABLE customers"));

    app.scalar("ALTER TABLE customers ADD COLUMN phone TEXT");
    app.click_role(Role::TreeItem, "schema");
    app.choose_in_menu(Role::TreeItem, "main", "Compare Structure…");
    app.click("Data source to match");
    app.click_role(Role::MenuItem, "shop");
    app.until_label("1 difference, 1 chosen");
    app.screenshot("ddl data source compare");
    app.click("Update Files…");
    app.until_label(&format!("~ {}", customers.strip_prefix(&folder).unwrap().display()));
    app.screenshot("ddl data source update");
    app.click("Update");
    app.until_label("Both have the same structure");
    assert!(std::fs::read_to_string(&customers).unwrap().contains("phone"));

    app.scalar("ALTER TABLE customers ADD COLUMN fax TEXT");
    let (main, into) = (app.main.clone(), folder.clone());
    app.act(|window, cx| main.update(cx, |main, cx| main.dump_to_files(id, "main".into(), into, window, cx)));
    app.until_label(&format!("~ {}", customers.strip_prefix(&folder).unwrap().display()));
    app.click("Update");
    app.until_label("1 file updated");
    let text = std::fs::read_to_string(&customers).unwrap();
    assert!(text.contains("fax") && text.matches("CREATE TABLE customers").count() == 1, "{text}");
}
