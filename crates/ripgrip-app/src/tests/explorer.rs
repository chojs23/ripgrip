//! The tree of the explorer, and what can be done with several of its lines.

use gpui_kit::{InputEvent as _, Modifiers, MouseDownEvent, MouseUpEvent, base::test_support::texts};
use ripgrip_db::{Credentials, Depth, Session, Tunnels, Window as Rows};

use super::*;

impl Driver {
    /// Clicks a line while these keys are held.
    #[track_caller]
    fn click_with(&mut self, label: &str, modifiers: Modifiers) {
        let position = self.until_role(Role::TreeItem, label).bounds().center();
        self.act(|window, cx| {
            let (button, click_count) = (MouseButton::Left, 1);
            let down = MouseDownEvent { button, position, modifiers, click_count, ..Default::default() };
            window.dispatch_event(down.to_platform_input(), cx);
            window.render_frame(cx);
            let up = MouseUpEvent { button, position, modifiers, click_count };
            window.dispatch_event(up.to_platform_input(), cx);
            window.render_frame(cx);
        });
    }

    fn lines(&mut self) -> Vec<String> {
        let items = self.act(|window, _| window.find_all_by_role(Role::TreeItem));
        items.into_iter().filter_map(|item| item.label().map(str::to_owned)).collect()
    }

    #[track_caller]
    fn drag_line(&mut self, label: &str, to: &str) {
        let from = self.until_role(Role::TreeItem, label).bounds().center();
        let to = self.until_role(Role::TreeItem, to).bounds().center();
        self.act(|window, cx| window.drag(from, to, cx));
    }

    #[track_caller]
    fn drag_into_editor(&mut self, label: &str) {
        let from = self.until_role(Role::TreeItem, label).bounds().center();
        let to = self.until_label("SQL").bounds().center();
        self.act(|window, cx| window.drag(from, to, cx));
    }

    #[track_caller]
    fn choose_in_submenu(&mut self, label: &str, menu: &str, item: &str) {
        self.choose_in_menu(Role::TreeItem, label, menu);
        self.until_role(Role::MenuItem, item);
        self.screenshot("submenu of the explorer");
        self.click_role(Role::MenuItem, item);
    }

    /// The entries of the open menu that show a key, with that key.
    fn keys_in_menu(&mut self) -> Vec<(String, String)> {
        self.act(|window, _| {
            let (items, texts) = (window.find_all_by_role(Role::MenuItem), texts(window));
            let key = |item: &ElementSnapshot| {
                let key = texts.iter().find(|text| {
                    item.bounds().contains(&text.bounds().center()) && Some(text.text()) != item.label()
                })?;
                Some((item.label()?.to_owned(), key.text().to_owned()))
            };
            items.iter().filter_map(key).collect()
        })
    }

    fn selected_lines(&mut self) -> Vec<String> {
        let items = self.act(|window, _| window.find_all_by_role(Role::TreeItem));
        let selected = items.into_iter().filter(|item| item.selected() == Some(true));
        selected.filter_map(|item| item.label().map(str::to_owned)).collect()
    }
}

#[test]
fn several_lines_are_selected_and_dropped_together() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.click_role(Role::TreeItem, "customers");
    app.key("shift-down");
    assert_eq!(app.selected_lines(), ["customers", "orders"]);
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "customers\norders");
    let secondary = app.act(|_, cx| Modifiers::secondary_key(cx));
    app.click_with("open_orders", secondary);
    assert_eq!(app.selected_lines(), ["customers", "orders", "open_orders"]);

    app.choose_in_menu(Role::TreeItem, "orders", "Drop…");
    app.until_label("Drop 3 objects");
    app.screenshot("drop several");
    // Everything goes before what it needs.
    app.click("Drop");
    app.until_label("3 objects dropped");
    assert_eq!(app.scalar("SELECT count(*) FROM sqlite_master"), "0");
    app.until("the tree is loaded again", |window| window.find_all_by_label("orders").is_empty().then_some(()));
    // The keys still are for the tree.
    app.key("down");
    assert_eq!(app.selected_lines(), ["shop"]);
}

#[test]
fn a_trigger_is_below_its_table() {
    let trigger = "CREATE TRIGGER late AFTER INSERT ON orders BEGIN DELETE FROM orders WHERE id < 0; END";
    let mut app = Driver::open_files(&[("shop", &format!("CREATE TABLE orders (id INT); {trigger};"))]);
    app.open_tree_item("shop");
    app.click_role(Role::TreeItem, "orders");
    app.key("right");
    app.open_tree_item("triggers");
    app.open_tree_item("late");
    app.until_role(Role::Tab, "late DDL");
    app.click_role(Role::MultilineTextInput, "SQL");
    assert_eq!(app.copy_all(), format!("{trigger};\n"));
    app.choose_in_menu(Role::TreeItem, "late", "Drop…");
    app.until_label("Drop Trigger late");
    app.click("Drop");
    app.until_label("late dropped");
    assert_eq!(app.scalar("SELECT count(*) FROM sqlite_master"), "1");
}

#[test]
fn a_view_is_changed_by_its_definition() {
    // The text comes back from the database, which adds the end of the statement.
    let until_text = |app: &mut Driver, text: &str| {
        app.until(text, |window| {
            let editors = window.find_all_by_role(Role::MultilineTextInput);
            editors.iter().any(|editor| editor.value() == Some(text)).then_some(())
        });
    };
    let mut app = Driver::open_files(&[("shop", "CREATE VIEW cheap AS SELECT 1 AS price; CREATE TABLE a (b INT)")]);
    app.open_tree_item("shop");
    app.choose_in_menu(Role::TreeItem, "cheap", "Show DDL");
    app.until_role(Role::Tab, "cheap DDL");
    app.click_role(Role::MultilineTextInput, "SQL");
    app.key("secondary-a");
    app.type_text("CREATE VIEW cheap AS SELECT 2 AS price");
    app.screenshot("definition changed");
    app.click_role(Role::Button, "Submit");
    app.until_label("cheap changed");
    until_text(&mut app, "CREATE VIEW cheap AS SELECT 2 AS price;\n");
    assert_eq!(app.scalar("SELECT price FROM cheap"), "2");

    // Somebody else is faster.
    app.key("secondary-a");
    app.type_text("CREATE VIEW cheap AS SELECT 4 AS price");
    app.scalar("DROP VIEW cheap");
    app.scalar("CREATE VIEW cheap AS SELECT 3 AS price");
    app.key("secondary-enter");
    app.until_label("Newer Definition of cheap");
    app.screenshot("definition outdated");
    app.click("Save Anyway");
    until_text(&mut app, "CREATE VIEW cheap AS SELECT 4 AS price;\n");
    assert_eq!(app.scalar("SELECT price FROM cheap"), "4");

    app.key("secondary-a");
    app.type_text("CREATE VIEW other AS SELECT 5 AS price");
    app.key("secondary-enter");
    app.until_label("The name cheap cannot be changed here");
    app.screenshot("definition refused");
    app.click_role(Role::Button, "Revert Changes");
    assert_eq!(app.copy_all(), "CREATE VIEW cheap AS SELECT 4 AS price;\n");
}

#[test]
#[ignore = "needs docker compose up"]
fn a_view_gets_comments_and_another_name() {
    let mut app = Driver::open_postgres();
    app.open_tree_item("ripgrip");
    app.open_tree_item("postgres");
    app.until_role(Role::TreeItem, "public");
    app.key("secondary-shift-l");
    app.until_label("server / postgres");
    app.type_text("DROP VIEW IF EXISTS cheap, bargains; CREATE VIEW cheap AS SELECT 1 AS id, 2 AS price");
    app.key("secondary-a");
    app.key("secondary-enter");
    app.choose_in_menu(Role::TreeItem, "cheap", "Modify…");
    app.until_label("Modify View cheap");
    app.click_field("Comment");
    app.type_text("below 5");
    app.click_field("Comment of price");
    app.type_text("in euros");
    app.screenshot("view comments");
    app.click_field("Name");
    app.key("secondary-a");
    app.type_text("bargains");
    app.click("Modify");
    app.until_label("Renamed to bargains");
    app.choose_in_menu(Role::TreeItem, "bargains", "Modify…");
    let field = app.until_role(Role::TextInput, "Comment of price");
    assert_eq!(field.value(), Some("in euros"));
}

#[test]
fn a_name_is_copied_with_its_schema() {
    let mut app = Driver::open_files(&[("shop", "CREATE TABLE \"two words\" (id INT)")]);
    app.open_tree_item("shop");
    app.click("two words");
    app.key("secondary-alt-shift-c");
    assert_eq!(app.clipboard(), "main.\"two words\"");
    app.key("right");
    app.open_tree_item("columns");
    app.choose_in_menu(Role::TreeItem, "id", "Copy Full Name");
    assert_eq!(app.clipboard(), "main.\"two words\".id");
}

#[test]
fn typing_in_the_tree_goes_to_a_line() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.click_role(Role::TreeItem, "shop");
    app.type_text("orde");
    assert_eq!(app.selected_lines(), ["orders"]);
    app.key("down");
    assert_eq!(app.selected_lines(), ["open_orders"]);
    app.screenshot("find in explorer");
    app.key("escape");
    app.key("up");
    assert_eq!(app.selected_lines(), ["views"]);

    app.type_text("cust");
    app.key("enter");
    app.until_role(Role::Tab, "customers");
}

#[test]
fn the_filter_leaves_what_leads_to_a_match() {
    let mut app = Driver::open();
    // Its tables are known, and it is folded again.
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "customers");
    app.click_role(Role::TreeItem, "shop");
    app.key("left");
    app.key("secondary-f");
    app.type_text("ord");
    assert_eq!(app.lines(), ["shop", "main", "tables", "orders", "views", "open_orders"]);
    assert_eq!(app.selected_lines(), ["orders"]);
    app.screenshot("filter in explorer");

    // The folders open and close as usual.
    app.open_tree_item("tables");
    assert_eq!(app.lines(), ["shop", "main", "tables", "views", "open_orders"]);
    app.open_tree_item("tables");
    app.click_role(Role::TreeItem, "orders");
    app.key("right");
    app.until_role(Role::TreeItem, "columns");

    // What was found stays in view without the filter.
    app.key("secondary-f");
    app.key("escape");
    assert_eq!(app.selected_lines(), ["orders"]);
    assert!(app.lines().contains(&"customers".to_owned()));
}

#[test]
fn the_filter_finds_letters_that_are_apart() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "customers");
    app.key("secondary-f");
    app.type_text("cstm");
    assert_eq!(app.lines(), ["shop", "main", "tables", "customers"]);
    app.key("secondary-f");
    app.type_text("oor");
    assert_eq!(app.lines(), ["shop", "main", "views", "open_orders"]);
    app.screenshot("fuzzy filter in explorer");
    // Goes on to the line that fits best, although the selected one still matches.
    app.key("secondary-f");
    app.type_text("orders");
    assert_eq!(app.selected_lines(), ["orders"]);
}

#[test]
fn a_data_source_that_the_filter_finds_can_be_opened() {
    let mut app = Driver::open();
    app.click_role(Role::TreeItem, "shop");
    app.key("secondary-f");
    app.type_text("sho");
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "main");
    assert_eq!(app.lines(), ["shop", "main"]);
}

#[test]
fn several_tables_are_exported_into_a_folder() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.click_role(Role::TreeItem, "customers");
    let secondary = app.act(|_, cx| Modifiers::secondary_key(cx));
    app.click_with("orders", secondary);
    let at = Driver::place_of(&app.until_role(Role::TreeItem, "orders"));
    app.act(|window, cx| press_at(window, MouseButton::Right, at, 1, cx));
    app.until_role(Role::MenuItem, "Export Data…");
    app.screenshot("menu of several tables");
    app.key("escape");
    let source = Store::new(app.folder.path()).load_sources().unwrap()[0].id;
    let folder = app.folder.path().join("exported");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("customers.sql"), "old").unwrap();
    let (main, place) = (app.main.clone(), folder.clone());
    let tables = ("main".to_owned(), vec!["customers".to_owned(), "orders".to_owned()]);
    app.act(|window, cx| main.update(cx, |main, cx| main.export_tables(place, source, tables, window, cx)));
    app.click_role(Role::Button, "Format");
    app.click_role(Role::MenuItem, "SQL Updates");
    app.until_label("1 file will be replaced");
    app.click_role(Role::Button, "Format");
    app.click_role(Role::MenuItem, "SQL Inserts");
    app.click("Table Definition");
    app.screenshot("export tables");
    app.click("Export");
    app.until_label("1206 rows exported to exported");
    let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();
    assert!(read("customers.sql").starts_with("CREATE TABLE customers ("));
    assert_eq!(read("orders.sql").matches("INSERT INTO orders (").count(), 1200);
}

#[test]
fn a_table_becomes_like_another_one_that_is_selected_too() {
    let tables = "CREATE TABLE clients (id INTEGER PRIMARY KEY, fax TEXT);
                  CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT);
                  CREATE INDEX customers_by_name ON customers (name);
                  INSERT INTO clients VALUES (7, '123');";
    let mut app = Driver::open_files(&[("shop", tables)]);
    app.open_tree_item("shop");
    app.click_role(Role::TreeItem, "clients");
    let secondary = app.act(|_, cx| Modifiers::secondary_key(cx));
    app.click_with("customers", secondary);
    app.choose_in_menu(Role::TreeItem, "customers", "Compare Structure…");
    app.until_role(Role::Tab, "clients Compare");
    // The names of the tables differ, and that of the index only because of them.
    app.until_label("1 difference, 0 chosen");
    app.click("Choose all differences");
    app.until_label("1 difference, 1 chosen");
    app.screenshot("compare two tables");
    app.click("Apply…");
    app.until_label("Data is deleted in clients.");
    app.click("Apply");
    app.until_label("Both have the same structure");
    assert_eq!(app.scalar("SELECT id FROM clients WHERE name IS NULL"), "7");
    assert_eq!(app.scalar("SELECT name FROM pragma_index_list('clients')"), "clients_by_name");
}

#[test]
fn a_view_becomes_like_another_one() {
    let shop = "CREATE TABLE orders (id INTEGER PRIMARY KEY, total REAL, note TEXT);
                CREATE VIEW all_orders AS SELECT id, total, note FROM orders;
                CREATE VIEW big_orders AS SELECT id FROM orders WHERE total > 5;";
    let mut app = Driver::open_files(&[("shop", shop)]);
    app.open_tree_item("shop");
    app.choose_in_menu(Role::TreeItem, "big_orders", "Compare Structure…");
    app.until_label("Choose an object to compare with");
    app.click("Object to match");
    app.click_role(Role::MenuItem, "all_orders");
    app.until_label("1 difference, 1 chosen");
    app.screenshot("compare two views");
    app.click("Apply…");
    app.click("Apply");
    app.until_label("Both have the same structure");
    assert_eq!(app.scalar("SELECT count(*) FROM pragma_table_info('big_orders')"), "3");
}

#[test]
fn the_ddl_of_several_tables_goes_to_a_console_or_the_clipboard() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.click_role(Role::TreeItem, "customers");
    app.key("shift-down");
    app.choose_in_menu(Role::TreeItem, "orders", "Copy DDL");
    app.until_label("DDL of 2 objects copied");
    let ddl = app.clipboard();
    assert!(ddl.starts_with("CREATE TABLE customers") && ddl.contains("CREATE TABLE orders"), "{ddl}");

    app.choose_in_menu(Role::TreeItem, "orders", "DDL to Console");
    app.until_role(Role::Tab, "console");
    assert_eq!(app.copy_all(), ddl);
}

#[test]
fn data_sources_go_into_folders_and_keep_their_place() {
    let mut app = Driver::open_files(&[("shop", SHOP), ("archive", SHOP), ("test", SHOP)]);
    app.until_role(Role::TreeItem, "test");
    app.click_role(Role::TreeItem, "archive");
    app.key("shift-down");
    app.choose_in_submenu("archive", "Move", "New Folder…");
    app.until_label("New Folder");
    app.type_text("old");
    app.key("enter");
    app.until_role(Role::TreeItem, "old");
    assert_eq!(app.lines(), ["shop", "old", "archive", "test"]);

    app.drag_line("shop", "test");
    assert_eq!(app.lines(), ["old", "archive", "shop", "test"]);
    app.click_role(Role::TreeItem, "test");
    app.key("alt-shift-up");
    assert_eq!(app.lines(), ["old", "archive", "test", "shop"]);
    app.choose_in_submenu("archive", "Color", "Red");
    app.screenshot("folders of data sources");
    app.key("secondary-q");

    let mut app = Driver::start(app.folder);
    app.until_role(Role::TreeItem, "shop");
    assert_eq!(app.lines(), ["old", "archive", "test", "shop"]);
    let sources = Store::new(app.folder.path()).load_sources().unwrap();
    assert_eq!(sources[0].color, Some(ripgrip_db::SourceColor::Red));
}

#[test]
fn an_empty_folder_is_made_and_filled_later() {
    let mut app = Driver::open_files(&[("shop", SHOP), ("archive", SHOP)]);
    app.until_role(Role::TreeItem, "shop");
    let new_folder = |app: &mut Driver, name: &str| {
        app.click_role(Role::Button, "New Data Source or Folder");
        app.until_role(Role::MenuItem, "New Folder…");
        app.screenshot("menu of the explorer for new things");
        app.click_role(Role::MenuItem, "New Folder…");
        app.until_role(Role::TextInput, "Name");
        app.type_text(name);
        app.key("enter");
    };
    new_folder(&mut app, "prod");
    app.until_role(Role::TreeItem, "prod");
    // It is selected, so the next one goes into it.
    new_folder(&mut app, "eu");
    app.until_role(Role::TreeItem, "eu");
    app.screenshot("empty folders");
    assert_eq!(app.lines(), ["prod", "eu", "shop", "archive"]);
    app.key("secondary-q");

    let mut app = Driver::start(app.folder);
    app.until_role(Role::TreeItem, "eu");
    app.drag_line("archive", "eu");
    assert_eq!(app.lines(), ["prod", "eu", "archive", "shop"]);
    app.drag_line("archive", "shop");
    assert_eq!(app.lines(), ["prod", "eu", "archive", "shop"]);
    app.click_role(Role::TreeItem, "eu");
    app.key("delete");
    assert_eq!(app.lines(), ["prod", "archive", "shop"]);
    let sources = Store::new(app.folder.path()).load_sources().unwrap();
    assert!(sources.iter().all(|source| source.folder.is_empty()));
}

#[test]
#[ignore = "needs the servers of compose.yaml"]
fn a_button_chooses_which_databases_are_in_the_tree() {
    let mut app = Driver::open_postgres();
    // Folds the first database, as the schemas of other tests push the next one away.
    app.open_tree_item("ripgrip");
    app.until_role(Role::TreeItem, "postgres");
    app.act(|window, cx| {
        let line = window.find_all_by_role(Role::TreeItem).into_iter().find(|line| line.label() == Some("server"));
        let line = line.unwrap().bounds();
        let buttons = window.find_all_by_role(Role::Button);
        let button = buttons.iter().find(|button| line.contains(&button.bounds().center())).unwrap();
        press_at(window, MouseButton::Left, button.bounds().center(), 1, cx);
    });
    app.until_role(Role::CheckBox, "All Databases");
    app.screenshot("databases of the explorer");
    app.type_text("postgres");
    app.key("space");
    app.until("the database to go", |window| {
        let lines = window.find_all_by_role(Role::TreeItem);
        lines.iter().all(|line| line.label() != Some("postgres")).then_some(())
    });
    app.screenshot("databases of the explorer found");
    app.key("enter");
    app.key("secondary-q");

    let mut app = Driver::start(app.folder);
    app.open_tree_item("server");
    app.enter_password();
    app.until_role(Role::TreeItem, "ripgrip");
    assert!(!app.lines().contains(&"postgres".into()));
}

#[test]
#[ignore = "needs the servers of compose.yaml"]
fn a_schema_of_the_server_is_shown_once_it_is_ticked() {
    let mut app = Driver::open_mysql();
    assert!(!app.lines().contains(&"performance_schema".into()));
    app.choose_in_menu(Role::TreeItem, "server", "Choose Schemas…");
    app.until_role(Role::CheckBox, "All Schemas");
    app.screenshot("schemas of the server");
    app.type_text("performance");
    app.until_role(Role::CheckBox, "performance_schema");
    app.key("space");
    app.until_role(Role::TreeItem, "performance_schema");
    app.screenshot("schemas of the server ticked");
    app.key("enter");
    app.open_tree_item("ripgrip");
    app.open_tree_item("performance_schema");
    app.open_tree_item("tables");
    app.until_role(Role::TreeItem, "accounts");
    app.key("secondary-q");

    let mut app = Driver::start(app.folder);
    app.open_server();
    app.choose_in_menu(Role::TreeItem, "performance_schema", "Hide Schema");
    app.until("the schema to go", |window| {
        let lines = window.find_all_by_role(Role::TreeItem);
        lines.iter().all(|line| line.label() != Some("performance_schema")).then_some(())
    });
}

#[test]
#[ignore = "needs the servers of compose.yaml"]
fn a_pattern_says_which_schemas_are_shown() {
    let mut app = Driver::open_mysql();
    app.choose_in_menu(Role::TreeItem, "server", "Properties…");
    app.click_role(Role::Tab, "Options");
    app.click_field("Schemas");
    app.type_text("shop_*, -*_old");
    app.screenshot("pattern of schemas");
    app.click("OK");
    app.until("the schema to go", |window| {
        let lines = window.find_all_by_role(Role::TreeItem);
        lines.iter().all(|line| line.label() != Some("ripgrip")).then_some(())
    });
    app.choose_in_menu(Role::TreeItem, "server", "Choose Schemas…");
    app.until_role(Role::CheckBox, "All Schemas");
    app.type_text("ripgrip");
    app.until_role(Role::CheckBox, "ripgrip");
    app.key("space");
    app.key("enter");
    app.open_tree_item("ripgrip");
    let saved = Store::new(app.folder.path()).load_sources().unwrap();
    assert_eq!(saved[0].schemas.text(), "shop_*, -*_old, ripgrip");
}

#[test]
fn data_sources_are_copied_and_pasted() {
    let mut app = Driver::open();
    app.click_role(Role::TreeItem, "shop");
    app.key("secondary-c");
    app.until_label("1 data source copied, without passwords");
    app.key("secondary-v");
    app.until_role(Role::TreeItem, "shop [2]");
    assert_eq!(app.selected_lines(), ["shop [2]"]);
    app.open_tree_item("shop [2]");
    app.until_role(Role::TreeItem, "orders");
}

#[test]
fn the_view_options_change_what_the_tree_shows() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    let choose = |app: &mut Driver, option: &str| {
        app.click_role(Role::Button, "View Options");
        app.until_role(Role::MenuItem, option);
        app.click_role(Role::MenuItem, option);
    };
    choose(&mut app, "Folders for Tables, Views and Routines");
    choose(&mut app, "Folders for Columns, Keys and Indexes");
    choose(&mut app, "Sort Columns by Name");
    app.until("the tables without a folder", |window| {
        let lines = window.find_all_by_role(Role::TreeItem);
        lines.iter().all(|line| line.label() != Some("tables")).then_some(())
    });
    app.click_role(Role::TreeItem, "customers");
    app.key("right");
    app.until_role(Role::TreeItem, "vip");
    app.click_role(Role::Button, "View Options");
    app.screenshot("view options");
    app.key("escape");
    let lines = app.lines();
    let table = lines.iter().position(|line| line == "customers").unwrap();
    assert_eq!(lines[table + 1..][..5], ["city", "email", "id", "name", "vip"]);
}

#[test]
fn a_hidden_schema_comes_back_when_it_is_the_only_one() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.choose_in_menu(Role::TreeItem, "main", "Hide Schema");
    app.choose_in_menu(Role::TreeItem, "shop", "Choose Schemas…");
    let main = app.until_role(Role::CheckBox, "main");
    app.click_element(&main, 1);
    app.key("enter");
    app.until_role(Role::TreeItem, "main");
}

#[test]
fn saved_files_that_cannot_be_read_are_kept() {
    let folder = tempfile::tempdir().unwrap();
    let sources =
        r#"[{"id": "00000000-0000-0000-0000-000000000001", "name": "new", "engine": "tomorrow", "tls": "prefer"}]"#;
    let settings = r#"{"look": "tomorrow", "templates": [{"name": "mine", "text": "SELECT 42"}]}"#;
    let files = [("data_sources", sources), ("settings", settings)];
    for (name, text) in files {
        std::fs::write(folder.path().join(format!("{name}.json")), text).unwrap();
    }
    let mut app = Driver::start(folder);
    app.screenshot("unreadable data sources");
    app.click("Dark Theme");
    Store::new(app.folder.path()).save_sources(&[DataSource::new(Engine::Sqlite)]).unwrap();
    for (name, text) in files {
        let read = |name: String| std::fs::read_to_string(app.folder.path().join(name)).unwrap();
        assert_eq!(read(format!("{name}.unreadable.json")), text);
        assert_ne!(read(format!("{name}.json")), text);
    }
}

#[test]
fn long_names_are_read_by_scrolling_sideways() {
    let name = "customer_subscription_items_with_discounts_of_partners_archive_2026";
    let mut app = Driver::open_files(&[("shop", &format!("{SHOP}; CREATE TABLE {name} (id INTEGER)"))]);
    app.open_tree_item("shop");
    let place = |app: &mut Driver| app.until_role(Role::TreeItem, name).bounds();
    let before = place(&mut app);
    app.screenshot("explorer long name");
    app.act(|window, cx| {
        let (position, delta) = (before.center(), ScrollDelta::Pixels(gpui_kit::point(px(-2000.), px(0.))));
        let event = ScrollEvent { position, delta, ..Default::default() };
        window.dispatch_event(PlatformInput::Scroll(event), cx);
        window.render_frame(cx);
    });
    let after = place(&mut app);
    app.screenshot("explorer scrolled sideways");
    assert!(after.left() < before.left() && after.right() == before.right(), "{before:?} {after:?}");

    app.click_role(Role::TreeItem, name);
    assert_eq!(place(&mut app), after);
    app.key("up");
    app.screenshot("explorer back");
    assert_eq!(place(&mut app), before);
}

#[test]
fn the_menu_of_a_table_shows_the_keys() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    let table = app.until_role(Role::TreeItem, "customers").bounds().center();
    app.act(|window, cx| press_at(window, MouseButton::Right, table, 1, cx));
    app.until_role(Role::MenuItem, "Rename…");
    app.screenshot("menu of a table");
    let keys = app.keys_in_menu();
    let key = |label: &str| keys.iter().find(|(item, _)| item == label).map(|(_, key)| key.as_str());
    let [rename, modify] = ["shift-f6", "secondary-f6"].map(|key| app.act(|_, cx| crate::keys::label(key, cx)));
    assert_eq!(key("Rename…"), Some(&*rename), "{keys:?}");
    assert_eq!(key("Modify Table…"), Some(&*modify), "{keys:?}");
    assert_eq!(key("Truncate…"), None, "{keys:?}");
}

#[test]
fn the_key_for_reloading_reads_the_structure_again() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.click_role(Role::TreeItem, "tables");
    let file = rusqlite::Connection::open(app.folder.path().join("shop.db")).unwrap();
    file.execute_batch("CREATE TABLE refunds (id INTEGER)").unwrap();
    app.key("secondary-r");
    app.until_role(Role::TreeItem, "refunds");
}

/// Runs statements in a database of the PostgreSQL server of `compose.yaml`, next to the app.
fn run_on_postgres(source: &DataSource, statements: &[&str]) {
    let work = async {
        let credentials = Credentials { password: Some("ripgrip".into()), ..Credentials::default() };
        let mut session = Session::connect(source, &credentials, &Tunnels::default()).await.unwrap();
        for sql in statements {
            session.query(sql, Rows::ALL).await.unwrap();
        }
    };
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(work);
}

#[test]
#[ignore = "needs the servers of compose.yaml"]
fn routines_with_the_same_name_are_told_apart() {
    let (host, user, database) = ("127.0.0.1".into(), "postgres".into(), "ripgrip".into());
    let server = DataSource::new(Engine::Postgres);
    let mut server = DataSource { name: "server".into(), host, port: 55432, user, database, ..server };
    run_on_postgres(&server, &["DROP DATABASE IF EXISTS app_routines WITH (FORCE)", "CREATE DATABASE app_routines"]);
    server.database = "app_routines".into();
    let function = |head: &str| format!("CREATE FUNCTION {head} RETURNS int LANGUAGE sql AS 'SELECT 1'");
    let functions = ["area()", "total(a int)", "total(a text)"].map(function);
    run_on_postgres(&server, &functions.each_ref().map(String::as_str));
    let folder = tempfile::tempdir().unwrap();
    Store::new(folder.path()).save_sources(&[server.clone()]).unwrap();
    let mut app = Driver::start(folder);
    app.open_tree_item("server");
    app.enter_password();
    app.open_tree_item("routines");
    let line = app.until_role(Role::TreeItem, "area").bounds();
    let total = |number: f32| gpui_kit::point(line.center().x, line.center().y + line.size.height * number);

    app.act(|window, cx| press_at(window, MouseButton::Left, total(1.), 2, cx));
    app.until_label("Copy All");
    app.act(|window, cx| press_at(window, MouseButton::Left, total(2.), 2, cx));
    app.until("both tabs", |window| (window.find_all_by_role(Role::Tab).len() == 2).then_some(()));

    app.act(|window, cx| press_at(window, MouseButton::Left, total(1.), 1, cx));
    run_on_postgres(&server, &["DROP FUNCTION area()"]);
    app.key("secondary-r");
    app.until("the other function to go", |window| window.find_all_by_label("area").is_empty().then_some(()));
    app.key("shift-f6");
    app.until_label("Rename Function total");
    app.type_text("price");
    app.key("enter");
    app.until_label("Renamed to price");
    assert_eq!(app.tabs(), ["price DDL", "total DDL"]);
    run_on_postgres(&server, &["DROP FUNCTION price(int)", "DROP FUNCTION total(text)"]);
}

#[test]
fn a_table_starts_a_statement_in_a_console() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.choose_in_submenu("customers", "New Statement", "INSERT");
    app.until_role(Role::Tab, "console");
    app.until_label("SQL");
    assert_eq!(
        app.copy_all(),
        "INSERT INTO customers (name, email, city, vip)\nVALUES (:name, :email, :city, :vip);\n"
    );
}

#[test]
fn a_schema_starts_a_new_view_in_a_console() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.choose_in_submenu("main", "New in Console", "View");
    app.until_role(Role::Tab, "console");
    app.until_label("SQL");
    assert_eq!(app.copy_all(), "CREATE VIEW main.new_view AS\nSELECT *\nFROM ");
}

#[test]
fn names_are_dragged_into_the_editor() {
    let mut app = Driver::open_editor("SELECT |");
    app.click_role(Role::TreeItem, "customers");
    app.key("right");
    app.open_tree_item("columns");
    app.click_role(Role::TreeItem, "id");
    app.key("shift-down");
    app.drag_into_editor("id");
    // The caret has come along.
    app.type_text(" FROM ");
    app.drag_into_editor("orders");
    assert_eq!(app.copy_all(), "SELECT id, name FROM orders");
}

#[test]
fn tabs_follow_when_a_truncate_takes_rows_of_other_tables() {
    let tables = "CREATE TABLE albums (id INTEGER PRIMARY KEY); INSERT INTO albums VALUES (1);
        CREATE TABLE songs (id INTEGER PRIMARY KEY, album INTEGER REFERENCES albums ON DELETE CASCADE);
        INSERT INTO songs VALUES (7, 1)";
    let mut app = Driver::open_files(&[("music", tables)]);
    app.open_tree_item("music");
    app.open_tree_item("songs");
    app.until_role(Role::Cell, "7");
    app.choose_in_menu(Role::TreeItem, "albums", "Truncate…");
    app.click("Truncate");
    app.until_label("albums is empty now");
    app.until("the row to go", |window| {
        window.find_all_by_role(Role::Cell).iter().all(|cell| cell.label() != Some("7")).then_some(())
    });
}

#[test]
fn several_tables_are_copied_and_emptied_together() {
    let mut app = Driver::open_files(&[("shop", SHOP), ("storage", "CREATE TABLE notes (id INTEGER)")]);
    app.open_tree_item("shop");
    app.click_role(Role::TreeItem, "customers");
    app.key("shift-down");
    app.drag_line("orders", "storage");
    app.until_label("Copy 2 tables");
    app.until_label("Copy the rows too");
    app.screenshot("several tables to copy");
    app.click("Copy");
    app.until_label("1206 rows copied into 2 tables");
    app.choose_in_menu(Role::TreeItem, "customers", "Truncate…");
    app.until_label("Truncate 2 tables");
    app.screenshot("several tables to empty");
    app.click("Truncate");
    app.until_label("Truncated 2 tables");
    let count = |file: &str| {
        let database = rusqlite::Connection::open(app.folder.path().join(file)).unwrap();
        let sql = "SELECT (SELECT count(*) FROM customers) + (SELECT count(*) FROM orders)";
        database.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap()
    };
    assert_eq!((count("storage.db"), count("shop.db")), (1206, 0));
}

#[test]
fn a_table_is_dragged_to_another_data_source() {
    let mut app = Driver::open_files(&[("archive", "CREATE TABLE notes (id INTEGER)"), ("shop", SHOP)]);
    app.open_tree_item("shop");
    app.drag_line("orders", "archive");
    app.until_label("Copy the rows too");
    app.screenshot("table dragged to another data source");
    app.click("Copy");
    app.until_label("1200 rows copied into orders");
    let archive = rusqlite::Connection::open(app.folder.path().join("archive.db")).unwrap();
    let count = archive.query_row("SELECT count(*) FROM orders", [], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(count, 1200);
}

#[test]
fn a_console_keeps_its_text_with_another_name() {
    let mut app = Driver::open();
    app.choose_in_menu(Role::TreeItem, "shop", "New Query Console");
    app.until_role(Role::Tab, "console");
    app.type_text("SELECT 1");
    app.open_tree_item("consoles");
    app.choose_in_menu(Role::TreeItem, "console", "Rename…");
    app.until_label("Rename Console");
    app.type_text("sales");
    app.key("enter");
    app.until_role(Role::TreeItem, "sales");
    app.click_role(Role::Tab, "sales");
    app.type_text("23");
    app.screenshot("renamed console");
    let folder = std::fs::read_dir(app.folder.path().join("consoles")).unwrap().next().unwrap().unwrap().path();
    app.cx.advance_clock(Duration::from_secs(2));
    app.until("the text", |_| {
        let text = std::fs::read_to_string(folder.join("sales.sql")).unwrap();
        (text == "SELECT 123" && !folder.join("console.sql").exists()).then_some(())
    });
}

#[test]
#[ignore = "needs the servers of compose.yaml"]
fn a_schema_is_refreshed_alone() {
    let mut app = Driver::open_postgres();
    app.open_tree_item("ripgrip");
    app.open_tree_item("postgres");
    app.until_role(Role::TreeItem, "public");
    app.key("secondary-shift-l");
    app.until_label("server / postgres");
    app.type_text("DROP SCHEMA IF EXISTS north, south CASCADE; CREATE SCHEMA north; CREATE SCHEMA south");
    app.key("secondary-a");
    app.key("secondary-enter");
    app.agree_to_run();
    app.until_role(Role::TreeItem, "south");
    // The app cannot see in this statement that it changes the structure.
    let hidden =
        "DO $$ BEGIN CREATE TABLE north.birds (id int); CREATE TABLE south.fish (id int); END $$; SELECT 1 AS done";
    app.key("secondary-a");
    app.type_text(hidden);
    app.key("secondary-a");
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "done");
    app.choose_in_menu(Role::TreeItem, "north", "Refresh");
    app.open_tree_item("north");
    app.until_role(Role::TreeItem, "tables");
    app.screenshot("schema refreshed");
    app.open_tree_item("north");
    app.open_tree_item("south");
    let items = app.act(|window, _| window.find_all_by_role(Role::TreeItem));
    assert!(!items.iter().any(|item| item.label() == Some("tables")));
    app.key("secondary-r");
    app.until_role(Role::TreeItem, "tables");
}

#[test]
fn a_table_gets_its_columns_when_somebody_needs_them() {
    let folder = Driver::folder_with(&[(
        "shop",
        "CREATE TABLE customers (id INTEGER PRIMARY KEY, city TEXT);
         CREATE TABLE orders (id INTEGER PRIMARY KEY, placed TEXT);
         INSERT INTO customers VALUES (1, 'Seoul')",
    )]);
    let store = Store::new(folder.path());
    let mut sources = store.load_sources().unwrap();
    sources[0].depth = Depth::Names;
    store.save_sources(&sources).unwrap();
    let mut app = Driver::start(folder);
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.screenshot("names only");

    app.click_role(Role::TreeItem, "orders");
    app.key("right");
    app.open_tree_item("columns");
    app.until_role(Role::TreeItem, "placed");

    // Its name in a query is enough.
    app.choose_in_menu(Role::TreeItem, "shop", "New Query Console");
    app.until_role(Role::MultilineTextInput, "SQL");
    app.type_text("SELECT  FROM customers");
    (0.." FROM customers".len()).for_each(|_| app.key("left"));
    app.type_text("cit");
    app.until_label("city");
    app.key("enter");
    assert_eq!(app.copy_all(), "SELECT city FROM customers");

    app.open_tree_item("customers");
    assert_eq!(app.copy_cell("city", 0), "Seoul");
}

#[test]
fn a_single_table_is_loaded_again() {
    let mut app = Driver::open_files(&[("shop", "CREATE TABLE orders (id INTEGER)")]);
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    let database = rusqlite::Connection::open(app.folder.path().join("shop.db")).unwrap();
    database.execute_batch("ALTER TABLE orders ADD COLUMN total REAL").unwrap();
    app.choose_in_menu(Role::TreeItem, "orders", "Refresh");
    app.choose_in_menu(Role::TreeItem, "orders", "Modify Table…");
    app.until("the new column", |window| {
        let fields = window.find_all_by_role(Role::TextInput);
        fields.iter().any(|field| field.value() == Some("total")).then_some(())
    });
}
