//! The pictures of the manual, with made-up data. Each is saved in the light and the dark theme.
//!
//! ```sh
//! RIPGRIP_SCREENSHOTS=/tmp/pictures cargo test -p ripgrip-app manual:: -- --ignored
//! RIPGRIP_SCREENSHOTS=/tmp/german RIPGRIP_LANGUAGE=de cargo test -p ripgrip-app manual:: -- --ignored
//! ```
//!
//! The scenes of [`servers`] need PostgreSQL, Redis and MongoDB of `compose.yaml`, and those of [`readme`] need Redis.

use gpui_kit::{ClipboardItem, Modifiers, base::test_support::snapshots};
use ripgrip_db::{Credentials, Language, Look, Session, Settings, TabsPlace, Tunnels, Window as Rows};

use super::{language::names, *};
use crate::{
    action::grouped,
    connections_dialog::ConnectionsDialog,
    language,
    settings::{self, settings},
};

const DATA: &str = include_str!("manual.sql");

/// Left, top, width and height of parts of the window, in points.
const FULL: u32 = u32::MAX;
const WIDTH: f32 = 961.;
const HEIGHT: f32 = 680.;
/// Where the tabs start, next to the explorer.
const LEFT: u32 = 301;
const PANES: [u32; 4] = [LEFT, 40, 660, 614];
const TOP_PANE: [u32; 4] = [LEFT, 40, 660, 294];
const BOTTOM_PANE: [u32; 4] = [LEFT, 335, 660, 319];

fn pane(height: u32) -> [u32; 4] {
    [LEFT, 40, 660, height]
}

/// The language that the pictures are for.
fn language() -> Language {
    std::env::var("RIPGRIP_LANGUAGE").map_or(Language::English, |code| language::of_locale(&code))
}

/// The longest part of a text of the app that is no value, as the app shows it.
fn wording(text: &'static str) -> &'static str {
    let shown = language::words(language()).map_or(text, |words| &words.texts[text]);
    let parts = shown.split(['{', '}']).step_by(2);
    parts.max_by_key(|part| part.chars().count()).unwrap_or_default()
}

/// A console without its tab.
fn editor(height: u32) -> [u32; 4] {
    [LEFT, 78, 660, height]
}

impl Driver {
    fn shop() -> Self {
        Self::sources(&[("shop", DATA)])
    }

    fn sources(files: &[(&str, &str)]) -> Self {
        Self::sources_in(files, WIDTH, HEIGHT)
    }

    /// Has a window in which a tab is this high, so that a picture shows the buttons below its rows.
    fn low(files: &[(&str, &str)], width: f32, tab: u32) -> Self {
        Self::sources_in(files, width, tab as f32 + 70.)
    }

    /// Starts the app in the language that the pictures are for.
    fn start_in(folder: tempfile::TempDir, width: f32, height: f32) -> Self {
        let settings = Settings { language: language(), ..Settings::default() };
        Store::new(folder.path()).save_settings(&settings).unwrap();
        let mut app = Self::start_sized(folder, MemorySecrets::default(), size(px(width), px(height)));
        app.act(|window, _| window.activate_window());
        app
    }

    fn sources_in(files: &[(&str, &str)], width: f32, height: f32) -> Self {
        let mut app = Self::start_in(Self::folder_with(files), width, height);
        app.open_tree_item("shop");
        app.until_role(Role::TreeItem, "orders");
        app
    }

    /// Opens a console with this text, and the caret where the `|` is.
    fn console(text: &str) -> Self {
        let mut app = Self::shop();
        app.write(text);
        app
    }

    /// Has more room, for a list at the caret that is as wide as a pane.
    fn wide_console(text: &str) -> Self {
        let mut app = Self::sources_in(&[("shop", DATA)], 1041., HEIGHT);
        app.write(text);
        app
    }

    fn write(&mut self, text: &str) {
        self.key("secondary-shift-l");
        self.until_label("SQL");
        let (before, after) = text.split_once('|').expect("caret marker");
        self.put(after);
        self.key(if cfg!(target_os = "macos") { "cmd-up" } else { "ctrl-home" });
        self.put(before);
    }

    fn put(&mut self, text: &str) {
        self.cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned())));
        self.key("secondary-v");
    }

    fn table(&mut self, name: &str, header: &str) {
        self.open_tree_item(name);
        self.until_role(Role::ColumnHeader, header);
    }

    /// Waits for something that has a value next to this name.
    #[track_caller]
    fn until_part(&mut self, role: Role, part: &str) {
        let names = names(part);
        let has_name =
            |e: &ElementSnapshot| e.label().is_some_and(|label| names.iter().any(|name| label.contains(name)));
        self.until(part, |window| window.find_all_by_role(role).into_iter().find(has_name));
    }

    /// Saves the open dialog, or as much of it as this height shows.
    #[track_caller]
    fn dialog(&mut self, name: &str, height: u32) {
        let bounds = self.act(|window, _| {
            let mut surfaces = snapshots(window).into_iter().filter(|e| e.path().last() == Some(&"surface".into()));
            surfaces.next_back().expect("a dialog").bounds()
        });
        // A dialog can start and end inside of a point, where the window behind it shows through.
        let [left, top] = [bounds.left(), bounds.top()].map(|side| f32::from(side).ceil() as u32);
        let [right, bottom] = [bounds.right(), bounds.bottom()].map(|side| f32::from(side).floor() as u32);
        self.picture(name, [left, top, right - left, (bottom - top).min(height)]);
    }

    /// Saves the whole window as it is on a Mac: the menus are at the top of the screen there.
    fn window_picture(&mut self, name: &str) {
        let main = self.main.clone();
        self.act(|_, cx| main.update(cx, |main, _| main.has_menu = false));
        let size = self.act(|window, _| window.viewport_size());
        self.picture(name, [0, 0, f32::from(size.width) as u32, f32::from(size.height) as u32]);
    }

    /// Saves the window, and next to it which part of it the manual shows: left, top, width and
    /// height, in points.
    fn picture(&mut self, name: &str, part: [u32; 4]) {
        let Some(folder) = std::env::var_os("RIPGRIP_SCREENSHOTS").map(PathBuf::from) else { return };
        std::fs::write(
            folder.join(format!("{name}.part")),
            format!("{}\n", part.map(|side| side.to_string()).join(" ")),
        )
        .unwrap();
        for (look, ending) in [(Look::Dark, "-dark"), (Look::Light, "")] {
            self.act(|_, cx| settings::apply(ripgrip_db::Settings { look, ..settings(cx).clone() }, cx));
            // Animations come to their end.
            for _ in 0..3 {
                self.cx.advance_clock(Duration::from_millis(400));
                self.act(|_, _| ());
            }
            let mut image = self.cx.capture_screenshot(self.window).expect("a GPU or software renderer");
            if part[..2] == [0, 0] {
                image.enumerate_pixels_mut().for_each(|(column, row, pixel)| add_button(column, row, &mut pixel.0));
                // The status bar names the file, which is in a folder of the test. Only the buttons stay.
                let (width, height) = image.dimensions();
                let empty = *image.get_pixel(2, height - 4);
                let rest = (height - 2 * 30..height).flat_map(|row| (2 * 72..width).map(move |column| (column, row)));
                rest.for_each(|(column, row)| image.put_pixel(column, row, empty));
            }
            image.save(folder.join(format!("{name}{ending}.png"))).unwrap();
        }
    }
}

/// The system draws the buttons of a window, so a picture from a test has none.
fn add_button(column: u32, row: u32, pixel: &mut [u8; 4]) {
    for (x, color) in [(20., [255, 95, 87]), (40., [254, 188, 46]), (60., [40, 200, 64])] {
        let (dx, dy) = (column as f32 + 0.5 - x * 2., row as f32 + 0.5 - 40.);
        let inside = (12.5 - dx.hypot(dy)).clamp(0., 1.);
        for (now, new) in pixel.iter_mut().zip(color) {
            *now = (f32::from(*now) * (1. - inside) + new as f32 * inside).round() as u8;
        }
    }
}

const BEST: &str = "SELECT c.name, c.city, count(*) AS orders,\n       round(sum(o.total), 2) AS spent\n\
    FROM orders o\n     JOIN customers c ON c.id = o.customer_id\nWHERE o.created_at >= '2026-07-01'\n  \
    AND o.status <> 'returned'\nGROUP BY c.id\nORDER BY spent DESC;";

// What the manual and the README show alike.

fn best_customers(app: &mut Driver) {
    let title = match language() {
        Language::System | Language::English => "Best customers since July",
        Language::German => "Beste Kunden seit Juli",
        Language::Spanish => "Mejores clientes desde julio",
        Language::French => "Meilleurs clients depuis juillet",
        Language::Korean => "7월 이후 우수 고객",
        Language::Japanese => "7月以降の優良顧客",
        Language::SimplifiedChinese => "7 月以来的优质客户",
    };
    app.write(&format!("-- {title}\n{BEST}|"));
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "spent");
    app.click_cell("spent", 2, 1);
}

fn change_customers(app: &mut Driver) {
    app.table("customers", "city");
    app.click_cell("city", 1, 2);
    app.key("secondary-a");
    app.type_text("Seville");
    app.key("enter");
    app.click_cell("name", 4, 1);
    app.click("Delete Rows");
    app.click("Add Row");
    app.type_text("Mia Lind");
    app.key("enter");
}

fn add_phone(app: &mut Driver) {
    app.click_role(Role::TreeItem, "customers");
    app.key("secondary-f6");
    app.until_label("Modify Table customers");
    app.click("Add Column");
    app.type_text("phone");
    app.click_field("Type 7");
    app.type_text("TEXT");
}

/// Of the rows that are shown.
fn weekly_sales(app: &mut Driver) {
    app.click("Show Chart");
    app.until_part(Role::Image, wording("Chart: {title}"));
    app.click("Group X");
    app.click_role(Role::MenuItem, "By week");
    app.click("Split by");
    app.click_role(Role::MenuItem, "status");
}

fn keys_of_a_cache(database: u32) {
    let mut commands: Vec<String> = [("ada", "Seoul"), ("ben", "Lyon"), ("chloe", "Oslo"), ("daan", "Porto")]
        .iter()
        .map(|(name, city)| format!("HSET user:{name} name {name} city {city} visits 12 theme dark"))
        .collect();
    commands.extend((1..=9).map(|id| format!("SET session:{id}f3a9 open EX {}", 3600 * id)));
    commands.extend((1..=5).map(|id| format!("SET cache:page:{id} '<html>' EX 600")));
    commands.push("RPUSH queue:mail welcome receipt reminder".into());
    commands.push("ZADD scores 310 ada 280 ben 145 chloe".into());
    fill_redis(database, &commands.iter().map(String::as_str).collect::<Vec<_>>());
}

fn one_user(app: &mut Driver, database: &str) {
    app.open_tree_item(database);
    app.until_role(Role::ColumnHeader, "ttl");
    app.click("Folders");
    app.click_role(Role::TreeItem, "user");
    app.until_label("1-4 of 4");
    app.click_cell("key", 0, 1);
    app.until_role(Role::ColumnHeader, "field");
}

macro_rules! scenes {
    ($($name:ident $body:block)*) => {
        $(
            #[test]
            #[ignore = "takes the pictures of the manual"]
            fn $name() $body
        )*
    };
}

scenes! {
    overview {
        let mut app = Driver::shop();
        best_customers(&mut app);
        app.window_picture("overview");
    }

    new_source {
        let mut app = Driver::shop();
        app.click("New Data Source or Folder");
        app.click_role(Role::MenuItem, "PostgreSQL");
        app.until_label("Data Sources");
        app.click_field("Name");
        app.key("secondary-a");
        app.type_text("warehouse");
        app.click_field("Host");
        app.key("secondary-a");
        app.type_text("db.example.com");
        app.click_field("User");
        app.key("secondary-a");
        app.type_text("ada");
        app.click_field("Database");
        app.key("secondary-a");
        app.type_text("store");
        app.dialog("source-general", FULL);
        app.click_role(Role::Tab, "SSH/TLS");
        app.click_field("SSH server");
        app.type_text("ada@jump.example.com");
        app.dialog("source-ssh", FULL);
        app.click_role(Role::Tab, "Options");
        app.click_role(Role::CheckBox, "Ask before changes");
        app.dialog("source-options", FULL);
    }

    explorer {
        let mut app = Driver::shop();
        app.click_role(Role::TreeItem, "orders");
        app.key("right");
        app.open_tree_item("columns");
        app.until_role(Role::TreeItem, "created_at");
        app.picture("explorer", [0, 40, 300, 614]);
        app.key("secondary-f");
        app.type_text("cust");
        app.picture("explorer-filter", [0, 40, 300, 180]);
    }

    table_menu {
        let mut app = Driver::shop();
        let table = app.until_role(Role::TreeItem, "customers").bounds().center();
        app.act(|window, cx| press_at(window, MouseButton::Right, table, 1, cx));
        app.until_role(Role::MenuItem, "Rename…");
        app.picture("table-menu", [0, 40, 440, 614]);
    }

    completion {
        let mut app = Driver::console("SELECT o.id, o.total\nFROM orders o\n|");
        app.type_text("JOIN ");
        app.until_role(Role::MenuItem, "customers");
        app.picture("completion", editor(400));
    }

    ran {
        let mut app = Driver::console(
            "SELECT count(*) FROM orders;\n\nUPDATE orders SET note = 'call first'\nWHERE id IN (3, 5, 8);\n\n\
             SELECT * FROM shipments;|",
        );
        app.key("secondary-a");
        app.key("secondary-enter");
        app.until_label("Failed");
        app.click_role(Role::MultilineTextInput, "SQL");
        app.key("secondary-a");
        app.key("left");
        app.picture("console-ran", PANES);
    }

    choose_what_to_run {
        let mut app = Driver::wide_console(
            "SELECT city, count(*) AS people\nFROM customers\nWHERE id IN (\n    SELECT customer_id\n    FROM orders\n    \
             WHERE| total > 300\n)\nGROUP BY city;",
        );
        app.key("secondary-enter");
        app.until_label("statement");
        app.picture("console-choose", [LEFT, 78, 740, 240]);
    }

    parameters {
        let mut app = Driver::console("SELECT id, total, created_at\nFROM orders\nWHERE status = :status\n  AND total > :least;|");
        app.key("secondary-enter");
        app.until_label("Parameters");
        app.type_text("paid");
        app.click_field(":least");
        app.type_text("300");
        app.dialog("console-parameters", FULL);
    }

    results_below {
        let mut app = Driver::console(
            "SELECT status, count(*) AS orders FROM orders GROUP BY status;\n\nSELECT name, city FROM customers WHERE vip LIMIT 3;|",
        );
        app.click("Results Below Their Statements");
        app.key("secondary-a");
        app.key("secondary-enter");
        app.until_role(Role::ColumnHeader, "city");
        app.key("left");
        app.picture("console-below", editor(574));
    }

    history {
        let mut app = Driver::shop();
        app.write("|");
        for sql in ["SELECT max(total) FROM orders", "SELECT count(*) FROM customers", "SELECT * FROM products WHERE stock < 10"] {
            app.key("secondary-a");
            app.put(sql);
            app.key("secondary-enter");
            app.act(|_, _| ());
            app.until_ready("Execute");
        }
        app.key("secondary-alt-e");
        app.until_label("Query History of shop");
        app.key("down");
        app.dialog("console-history", 200);
    }

    problems {
        let mut app = Driver::console(
            "SELECT nme, city FROM customers;\n\nSELECT *\nFROM orders\nWHERE note = NULL;\n\nDELETE FROM order_items;|",
        );
        app.key(if cfg!(target_os = "macos") { "cmd-up" } else { "ctrl-home" });
        for _ in 0..9 {
            app.key("right");
        }
        app.until_role(Role::Button, "Next Problem");

        app.key("alt-enter");
        app.picture("editor-fixes", editor(200));
    }

    formatted {
        let mut app = Driver::shop();
        app.key("secondary-,");
        app.click_role(Role::ListItem, "SQL Format");
        app.dialog("settings-format", FULL);
    }

    templates {
        let mut app = Driver::shop();
        app.choose_in_main_menu(&["Code", "Statement Templates…"]);
        app.dialog("templates", FULL);
    }

    plan {
        let mut app = Driver::console(
            "SELECT c.name, o.total\nFROM orders o\n     JOIN customers c ON c.id = o.customer_id\nWHERE o.status = 'new'\nORDER BY o.total;|",
        );
        app.key("secondary-shift-e");
        app.until_label("SEARCH o USING INDEX orders_by_status (status=?)");
        app.picture("plan", BOTTOM_PANE);
    }

    table {
        let mut app = Driver::shop();
        app.table("orders", "total");
        app.until_label("1-500 of 500+");
        app.click_field("WHERE");
        app.type_text("sta");
        app.until_label("status");
        app.picture("table-filter", pane(256));
    }

    peek {
        let mut app = Driver::shop();
        app.table("orders", "total");
        app.click_cell("customer_id", 2, 1);
        app.key("f1");
        app.act(|_, _| ());
        app.until_label("Go to Referenced Row");
        app.picture("table-peek", pane(420));
    }

    record {
        let mut app = Driver::low(&[("shop", DATA)], WIDTH, 330);
        app.table("customers", "email");
        app.click_cell("name", 1, 1);
        app.click("Show Record");
        app.picture("table-record", pane(330));
    }

    colors {
        let mut app = Driver::low(&[("shop", DATA)], 1060., 420);
        app.table("orders", "total");
        app.choose_below_cell("status", 0, "Row Color", "Green");
        app.choose_below_cell("status", 2, "Row Color", "Orange");
        app.click_cell("total", 1, 1);
        app.key("shift-down");
        app.key("shift-down");
        app.key("shift-down");
        // The totals of the cells need more room than the tab has beside the explorer.
        app.key("secondary-1");
        app.key("secondary-1");
        app.picture("table-colors", [0, 40, 1060, 420]);
    }

    edits {
        let mut app = Driver::low(&[("shop", DATA)], WIDTH, 474);
        change_customers(&mut app);
        app.picture("edit-pending", pane(474));
        app.click("Preview Pending Changes");
        app.until_role(Role::MultilineTextInput, "Pending Changes");
        app.dialog("edit-preview", 150);
    }

    newer_values {
        let mut app = Driver::shop();
        app.table("orders", "note");
        app.until_label("1-500 of 500+");
        let id = app.copy_cell("id", 0);
        app.click_cell("note", 0, 1);
        app.type_text("leave at the door");
        app.key("enter");
        let shop = rusqlite::Connection::open(app.folder.path().join("shop.db")).unwrap();
        shop.execute("UPDATE orders SET note = 'call first' WHERE id = ?1", [&id]).unwrap();
        app.click("Submit");
        app.until_label("Newer Values in orders");
        app.dialog("edit-newer", FULL);
    }

    undo {
        let mut app = Driver::shop();
        app.write("|");
        for sql in ["UPDATE customers SET city = 'Oslo' WHERE id < 4", "DELETE FROM customers WHERE id = 12"] {
            app.key("secondary-a");
            app.put(sql);
            app.key("secondary-enter");
            app.act(|_, _| ());
            app.until_ready("Execute");
        }
        app.run_command("Undo Executed Changes");
        app.until_label("Undo Executed Changes of shop");
        app.type_text("oslo");
        app.key("enter");
        app.until_label("3 changed");
        app.picture("undo", TOP_PANE);
    }

    chart {
        let mut app = Driver::shop();
        app.table("orders", "total");
        app.write("SELECT created_at, status, total FROM orders WHERE created_at < '2026-06-01'|");
        app.key("secondary-enter");
        weekly_sales(&mut app);
        app.picture("chart", BOTTOM_PANE);
    }

    map {
        let mut app = Driver::shop();
        app.table("stores", "latitude");
        app.click("Show Map");
        app.until_label("9 rows on the map");
        app.picture("map", PANES);
    }

    summary {
        let mut app = Driver::shop();
        app.table("orders", "total");
        app.choose_in_header("total", "Column Summary…");
        app.until_part(Role::Label, "Average");
        app.cx.advance_clock(Duration::from_secs(1));
        app.act(|_, _| ());
        app.dialog("summary", FULL);
    }

    import {
        let mut app = Driver::shop();
        app.table("customers", "email");
        app.import_customers("E-Mail,Name,City\nzoe@example.com,Zoe Hart,Bristol\nmin@example.com,Yu Min,Busan\nola@example.com,Ola Lie,Bergen\n");
        app.dialog("import", FULL);
    }

    csv_format {
        let mut app = Driver::shop();
        app.choose_in_main_menu(&["File", "CSV Formats…"]);
        app.click_role(Role::Button, "New Format");
        app.type_text("Accounting");
        app.click_field("Delimiter");
        app.key("secondary-a");
        app.type_text(";");
        app.click_field("Text for NULL");
        app.type_text("-");
        app.dialog("csv-formats", FULL);
    }

    related {
        let mut app = Driver::shop();
        app.table("orders", "total");
        app.choose_in_cell("id", 0, "Export with Related Rows…");
        app.until_label("orders: 1");
        app.until_label("customers: 1");
        app.dialog("related", FULL);
    }

    test_data {
        let mut app = Driver::shop();
        app.choose_in_menu(Role::TreeItem, "customers", "Generate Test Data…");
        app.until_label("Generate");
        app.dialog("test-data", FULL);
    }

    modify {
        let mut app = Driver::shop();
        add_phone(&mut app);
        app.dialog("modify-table", FULL);
    }

    risk {
        let mut app = Driver::console("DROP TABLE order_items;|");
        app.key("secondary-enter");
        app.until_label("Run This SQL?");
        app.dialog("risk", FULL);
    }

    compare_structure {
        let staging = format!("{DATA} ALTER TABLE customers DROP COLUMN since; DROP INDEX orders_by_status;
            ALTER TABLE products ADD COLUMN weight REAL;");
        let mut app = Driver::sources(&[("shop", DATA), ("staging", &staging)]);
        app.open_tree_item("shop");
        app.open_tree_item("staging");
        app.choose_in_menu(Role::TreeItem, "main", "Compare Structure…");
        app.click("Data source to match");
        app.click_role(Role::MenuItem, "shop");
        app.until_part(Role::Label, wording("{differences}, {count} chosen"));
        app.picture("compare-structure", PANES);
    }

    compare_data {
        let staging = format!("{DATA} PRAGMA foreign_keys = OFF; UPDATE customers SET city = 'Busan' WHERE id = 1; UPDATE customers SET vip = 0 WHERE id = 4;
            DELETE FROM customers WHERE id = 6; INSERT INTO customers (id, name, since) VALUES (20, 'Finn Ek', '2026-02-01');");
        let mut app = Driver::low(&[("shop", DATA), ("staging", &staging)], WIDTH, 350);
        app.choose_in_menu(Role::TreeItem, "customers", "Compare Data…");
        app.click("Data source to match");
        app.click_role(Role::MenuItem, "staging");
        app.click("Compare");
        app.until_label("2 changed");
        app.picture("compare-data", pane(350));
    }

    query_changes {
        let mut app = Driver::console(
            "SELECT id, customer_id, status, total\nFROM orders\nWHERE id > 1180 AND status <> 'shipped'\nORDER BY id DESC;|",
        );
        app.key("secondary-enter");
        app.until_role(Role::Tab, "orders");
        let shop = rusqlite::Connection::open(app.folder.path().join("shop.db")).unwrap();
        shop.execute_batch(
            "UPDATE orders SET status = 'paid' WHERE id IN (1194, 1198); UPDATE orders SET status = 'shipped' WHERE id = 1191;
             UPDATE orders SET total = 64.90 WHERE id = 1186;
             INSERT INTO orders (customer_id, total, created_at) VALUES (7, 128.40, '2026-12-18 09:30:00')",
        )
        .unwrap();
        app.click("Run Again and Show Changes");
        app.until_label("3 changed");
        app.picture("query-changes", PANES);
    }

    data_files {
        let folder = Driver::folder_with(&[("shop", DATA)]);
        let store = Store::new(folder.path());
        let startup = format!("SET file_search_path = '{}'", folder.path().display());
        let duckdb = DataSource { name: "DuckDB".into(), startup, ..DataSource::new(Engine::DuckDb) };
        store.save_sources(&[store.load_sources().unwrap().remove(0), duckdb]).unwrap();
        let mut app = Driver::start_in(folder, WIDTH, HEIGHT);
        app.open_tree_item("DuckDB");
        app.until_role(Role::TreeItem, "main");
        let place = app.folder.path().join("sales.parquet").display().to_string();
        app.write(&format!(
            "COPY (SELECT ['Seoul', 'Lyon', 'Osaka', 'Porto'][1 + n * n % 7 % 4] AS city,
                (20 + n * 37 % 90 + 0.5)::DECIMAL(10, 2) AS total FROM range(4210) t(n)) TO '{place}'|"
        ));
        app.key("secondary-enter");
        app.until("the file", |_| std::fs::exists(&place).unwrap().then_some(()));
        app.key("secondary-a");
        app.put("SELECT city, count(*) AS orders, sum(total) AS total\nFROM 'sales.parquet'\nGROUP BY city\nORDER BY total DESC;");
        app.key("secondary-enter");
        app.until_role(Role::ColumnHeader, "orders");
        app.picture("data-files", PANES);
    }

    diagram {
        let mut app = Driver::shop();
        app.choose_in_menu(Role::TreeItem, "main", "Show Diagram");
        app.until_role(Role::ListItem, "order_items");
        app.picture("diagram", PANES);
    }

    find_in_data {
        let mut app = Driver::shop();
        app.choose_in_menu(Role::TreeItem, "shop", "Find in Data…");
        app.until_label("in");
        app.type_text("lamp");
        app.key("enter");
        app.until_label("Open Table");
        app.cx.advance_clock(Duration::from_secs(1));
        app.act(|_, _| ());
        app.picture("find-in-data", pane(332));
    }

    split {
        let mut app = Driver::sources_in(&[("shop", DATA)], 1200., HEIGHT);
        app.write("SELECT *\nFROM orders\nWHERE customer_id = 3;|");
        app.choose_in_menu(Role::TreeItem, "customers", "Open in Right Split");
        app.until_role(Role::ColumnHeader, "name");
        app.picture("split", [0, 40, 1200, 420]);
    }

    go_to {
        let mut app = Driver::shop();
        app.key("secondary-p");
        app.type_text("cust");
        app.until_role(Role::ListItem, "customers");
        app.dialog("go-to", 190);
    }

    settings_window {
        let mut app = Driver::shop();
        app.key("secondary-,");
        app.dialog("settings", FULL);
        app.click_role(Role::ListItem, "Shortcuts");
        app.dialog("settings-shortcuts", FULL);
    }

    mcp {
        let folder = Driver::folder_with(&[("shop", DATA), ("billing", DATA)]);
        let home = folder.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join(".claude.json"), "{}").unwrap();
        let mut app = Driver::start_in(folder, WIDTH, HEIGHT);
        app.run_command("MCP Server");
        app.click("Enable MCP server");
        app.until_label("MCP Server On");
        app.click("shop");
        app.dialog("mcp", FULL);
    }

    ask {
        let mut app = Driver::shop();
        risks::ask_before_changes(&mut app, "shop");
        app.write("UPDATE products SET price = price * 1.05;|");
        app.key("secondary-a");
        app.put("UPDATE products SET price = price * 1.05 WHERE id < 5;");
        app.key("secondary-enter");
        app.until_label("Run This on shop?");
        app.dialog("ask", FULL);
    }

    checkup {
        let mut app = Driver::shop();
        app.choose_in_menu(Role::TreeItem, "shop", "Check Database");
        app.until_part(Role::Tab, "Missing Indexes");
        app.picture("checkup", pane(200));
    }

    joined {
        let levels = "CREATE TABLE levels (customer INTEGER, level TEXT); INSERT INTO levels VALUES (2, 'gold'), (4, 'silver'), (9, 'gold');";
        let mut app = Driver::sources(&[("crm", levels), ("shop", DATA)]);
        app.open_tree_item("shop");
        app.click("New Data Source or Folder");
        app.click_role(Role::MenuItem, "Several Data Sources");
        app.until_label("Data Sources");
        app.click_role(Role::Button, "OK");
        app.choose_in_menu(Role::TreeItem, "all", "New Query Console");
        app.until_role(Role::Tab, "console");
        app.put("SELECT c.name, l.level\nFROM shop.customers c\n     JOIN crm.levels l ON l.customer = c.id;");
        app.key("secondary-enter");
        app.until_role(Role::ColumnHeader, "level");
        app.picture("joined", [0, 40, 961, 480]);
    }

    ddl_files {
        // Its tables have the same names, so it stays closed.
        let mut app = Driver::start_in(Driver::folder_with(&[("shop", DATA)]), WIDTH, HEIGHT);
        let folder = app.folder.path().join("migrations");
        std::fs::create_dir(&folder).unwrap();
        for (name, sql) in [
            ("V1__customers.sql", "CREATE TABLE customers (\n    id INTEGER PRIMARY KEY,\n    name TEXT NOT NULL\n);\n"),
            ("V2__orders.sql", "CREATE TABLE products (\n    id INTEGER PRIMARY KEY,\n    name TEXT NOT NULL,\n    price REAL\n);\n\nCREATE TABLE orders (\n    id INTEGER PRIMARY KEY,\n    customer_id INTEGER REFERENCES customers (id),\n    created_at TEXT\n);\n"),
            ("V3__status.sql", "ALTER TABLE orders ADD COLUMN status TEXT;\n"),
        ] {
            std::fs::write(folder.join(name), sql).unwrap();
        }
        app.click("New Data Source or Folder");
        app.click_role(Role::MenuItem, "DDL Data Source");
        app.until_role(Role::MultilineTextInput, "SQL files");
        app.type_text(&folder.to_string_lossy());
        app.click_role(Role::Button, "OK");
        app.open_tree_item("orders");
        app.until_role(Role::Tab, "V2__orders.sql");
        app.picture("ddl-data-source", [0, 40, 961, 400]);
    }

    import_connections {
        let folder = Driver::folder_with(&[("shop", DATA)]);
        let project = folder.path().join("home/Library/DBeaverData/workspace6/General/.dbeaver");
        let server = |kind: &str, name: &str, host: &str, port: &str, database: &str| {
            serde_json::json!({
                "provider": kind, "driver": kind, "name": name,
                "configuration": {"host": host, "port": port, "database": database}
            })
        };
        let connections = serde_json::json!({"connections": {
            "1": server("postgresql", "orders", "db.example.com", "5432", "shop"),
            "2": server("mysql", "blog", "blog.example.com", "3306", "blog"),
            "3": server("sqlserver", "billing", "billing.example.com", "1433", "billing"),
        }});
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("data-sources.json"), connections.to_string()).unwrap();
        let compose = folder.path().join("compose.yaml");
        let services = "name: store\nservices:\n  db:\n    image: postgres\n    ports: [5433:5432]\n  cache:\n    \
            image: redis\n    ports: [6379:6379]\n";
        std::fs::write(&compose, services).unwrap();
        let mut app = Driver::start_in(folder, WIDTH, HEIGHT);
        let main = app.main.clone();
        let dialog = app.act(|window, cx| {
            let workspace = main.read(cx).workspace.clone();
            ConnectionsDialog::open(&workspace, |_, _, _| (), window, cx)
        });
        app.until_role(Role::CheckBox, "billing");
        app.act(|_, cx| dialog.update(cx, |dialog, cx| dialog.read_file(&compose, cx)));
        app.until_role(Role::CheckBox, "store-cache");
        app.dialog("import-connections", FULL);
    }

    versions {
        let mut app = Driver::shop();
        let path = app.folder.path().join("report.sql");
        std::fs::write(&path, "SELECT status, count(*)\nFROM orders\nGROUP BY status;\n").unwrap();
        app.act(|_, _| ());
        app.write("SELECT status, count(*)\nFROM orders\nGROUP BY status;|");
        app.act(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(
            "SELECT status, count(*) AS orders\nFROM orders\nWHERE total > 20\nGROUP BY status;".into())));
        app.run_command("Compare with Clipboard");
        app.until_label("Take Left Lines");
        app.dialog("compare-texts", 196);
    }

    cells {
        let mut app = Driver::shop();
        app.table("orders", "status");
        app.until_label("1-500 of 500+");
        app.choose_in_header("status", "Filter…");
        app.act(|_, _| ());
        app.dialog("table-values", FULL);
    }

    tabs_on_the_left {
        let mut app = Driver::shop();
        app.act(|_, cx| settings::apply(Settings { tabs_place: TabsPlace::Left, ..settings(cx).clone() }, cx));
        for (name, column) in [("customers", "city"), ("products", "price")] {
            app.table(name, column);
        }
        app.write("SELECT count(*) FROM orders;|");
        app.click_role(Role::Tab, "products");
        app.until_role(Role::ColumnHeader, "stock");
        app.click_cell("name", 1, 1);
        app.picture("tabs-left", [0, 40, 660, 340]);
    }

    tabs_switch {
        let mut app = Driver::shop();
        for (name, column) in [("customers", "city"), ("products", "price"), ("orders", "total")] {
            app.table(name, column);
        }
        app.key("ctrl-tab");
        app.hold(Modifiers::control());
        app.key("ctrl-tab");
        app.dialog("switcher", 190);
        app.hold(Modifiers::none());
    }
}

mod servers {
    use super::*;

    const STORE: &str = "
        CREATE TYPE order_status AS ENUM ('new', 'paid', 'shipped', 'returned');
        CREATE TABLE customers (id INTEGER GENERATED ALWAYS AS IDENTITY PRIMARY KEY, name TEXT NOT NULL, city TEXT);
        CREATE TABLE orders (
            id INTEGER GENERATED ALWAYS AS IDENTITY PRIMARY KEY, customer_id INTEGER NOT NULL REFERENCES customers (id),
            status order_status NOT NULL DEFAULT 'new', total NUMERIC(10, 2) NOT NULL, created_at TIMESTAMPTZ NOT NULL
        );
        INSERT INTO customers (name, city) SELECT 'Customer ' || n, (ARRAY['Seoul', 'Lyon', 'Oslo', 'Porto'])[n % 4 + 1]
            FROM generate_series(1, 4000) AS n;
        INSERT INTO orders (customer_id, status, total, created_at)
            SELECT n % 4000 + 1, (ARRAY['new', 'paid', 'shipped', 'returned'])[n % 4 + 1]::order_status, n % 380 + 4.2,
                   timestamptz '2026-01-02' + n * interval '5 minutes' FROM generate_series(1, 90000) AS n;
        CREATE INDEX orders_by_status ON orders (status, created_at);
        ANALYZE;
        CREATE SCHEMA archive; CREATE SCHEMA billing; CREATE SCHEMA staging";

    pub(super) fn source(engine: Engine, name: &str, port: u16, user: &str, database: &str) -> DataSource {
        let (name, host, user, database) = (name.into(), "127.0.0.1".into(), user.into(), database.into());
        DataSource { name, host, port, user, database, ..DataSource::new(engine) }
    }

    async fn connect(source: &DataSource) -> Session {
        let credentials = Credentials { password: Some("ripgrip".into()), ..Credentials::default() };
        Session::connect(source, &credentials, &Tunnels::default()).await.unwrap()
    }

    /// Runs statements next to the app.
    fn run(source: &DataSource, statements: &[&str]) {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let mut session = connect(source).await;
            for text in statements {
                session.query(text, Rows::ALL).await.unwrap();
            }
        });
    }

    fn open(source: &DataSource) -> Driver {
        open_sized(source, WIDTH, HEIGHT)
    }

    fn open_sized(source: &DataSource, width: f32, height: f32) -> Driver {
        let folder = tempfile::tempdir().unwrap();
        Store::new(folder.path()).save_sources(std::slice::from_ref(source)).unwrap();
        let mut app = Driver::start_in(folder, width, height);
        app.open_tree_item(&source.name);
        app.enter_password();
        app
    }

    /// Every scene has its own database, as they run at the same time.
    fn store(database: &str) -> DataSource {
        let server = source(Engine::Postgres, "warehouse", 55432, "postgres", "postgres");
        run(
            &server,
            &[&format!("DROP DATABASE IF EXISTS {database} WITH (FORCE)"), &format!("CREATE DATABASE {database}")],
        );
        let store = DataSource { database: database.into(), ..server };
        run(&store, &STORE.split("; ").flat_map(|part| part.split(";\n")).collect::<Vec<_>>());
        store
    }

    scenes! {
        schemas {
            let mut app = open(&store("store"));
            app.until_role(Role::TreeItem, "public");
            app.choose_in_menu(Role::TreeItem, "store", "Choose Schemas…");
            let staging = app.until_role(Role::CheckBox, "staging");
            app.click_element(&staging, 1);
            app.picture("schemas", [0, 40, 440, 344]);
        }

        status_and_locks {
            let store = store("store_status");
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let mut first = runtime.block_on(connect(&store));
            for sql in ["BEGIN", "UPDATE orders SET status = 'paid' WHERE id = 7"] {
                runtime.block_on(first.query(sql, Rows::ALL)).unwrap();
            }
            for sql in ["UPDATE orders SET total = 0 WHERE id = 7", "ALTER TABLE orders ADD COLUMN note TEXT"] {
                let mut other = runtime.block_on(connect(&store));
                runtime.spawn(async move { other.query(sql, Rows::ALL).await.map(|_| ()) });
            }
            let mut app = open(&store);
            app.choose_in_menu(Role::TreeItem, "warehouse", "Show Status");
            app.until_role(Role::ColumnHeader, "state");
            app.picture("status", pane(446));
            app.click_role(Role::Tab, "Locks");
            app.until_role(Role::ColumnHeader, "blocked by");
            app.picture("locks", pane(446));
        }

        permissions {
            let store = store("store_rights");
            run(&store, &["DROP ROLE IF EXISTS reporting", "CREATE ROLE reporting LOGIN PASSWORD 'reporting'"]);
            let mut app = open(&store);
            app.until_role(Role::TreeItem, "orders");
            app.choose_in_menu(Role::TreeItem, "orders", "Permissions…");
            app.until_role(Role::ListItem, "reporting");
            app.click_role(Role::ListItem, "reporting");
            app.click_role(Role::CheckBox, "SELECT");
            app.dialog("permissions", FULL);
        }

        redis {
            keys_of_a_cache(3);
            let mut app = open_sized(&source(Engine::Redis, "cache", 56379, "", "3"), 1200., 426.);
            one_user(&mut app, "db3");
            app.picture("redis", [0, 40, 1200, 360]);
        }

        redis_memory {
            let users = "EVAL \"for i = 1, 3000 do redis.call('SET', 'user:' .. i .. ':name', 'Ada', 'EX', 7200) end\" 0";
            let jobs = "EVAL \"for i = 1, 20000 do redis.call('RPUSH', 'jobs', 'a job with a name') end\" 0";
            let carts = "EVAL \"for i = 1, 400 do redis.call('HSET', 'cart:' .. i, 'lamp', 2, 'shelf', 1) end\" 0";
            fill_redis(4, &[users, jobs, carts]);
            let mut app = open(&source(Engine::Redis, "cache", 56379, "", "4"));
            app.choose_in_menu(Role::TreeItem, "cache", "Analyze Memory");
            app.until_label(&language::counted(grouped(3401), "key"));
            app.click("Name Patterns");
            app.until_cell("name", 1, "user:*:name");
            app.picture("redis-memory", pane(260));
        }

        mongodb {
            let docs = source(Engine::MongoDb, "docs", 57017, "root", "store");
            run(&docs, &[
                "db.dropDatabase()",
                r#"db.orders.insertMany([
                    {customer: "Ada Park", total: NumberDecimal("291.49"), placed: ISODate("2026-01-02T15:20:00Z"), items: [{sku: "lamp", n: 2}, {sku: "shelf", n: 1}]},
                    {customer: "Ben Ortiz", total: NumberDecimal("198.78"), placed: ISODate("2026-01-02T22:41:00Z"), items: [{sku: "desk", n: 1}]},
                    {customer: "Chloe Roux", total: NumberDecimal("106.07"), placed: ISODate("2026-01-03T06:05:00Z"), express: true},
                    {customer: "Daan Vos", total: NumberDecimal("13.36"), placed: ISODate("2026-01-03T12:30:00Z"), items: [{sku: "notebook", n: 3}]},
                    {customer: "Emi Sato", total: NumberDecimal("300.65"), placed: ISODate("2026-01-03T19:12:00Z"), express: true}])"#,
                r#"db.customers.insertMany([{name: "Ada Park"}, {name: "Ben Ortiz"}])"#,
            ]);
            let mut app = open(&docs);
            app.open_tree_item("orders");
            app.until_label("1-5 of 5");
            app.picture("mongodb", pane(256));
            app.choose_in_menu(Role::TreeItem, "store", "New Query Console");
            app.until_label("SQL");
            app.put("db.orders.aggregate([\n  {$unwind: \"$items\"},\n  {$group: {_id: \"$items.sku\", sold: {$sum: \"$items.n\"}}},\n  {$sort: {sold: -1}}\n])");
            app.key("secondary-enter");
            app.until_role(Role::ColumnHeader, "sold");
            app.picture("mongodb-console", PANES);
        }
    }
}

/// The whole window, larger than in the manual.
mod readme {
    use super::*;

    fn open() -> Driver {
        let folder = Driver::folder_with(&[("shop", DATA)]);
        let store = Store::new(folder.path());
        let mut sources = store.load_sources().unwrap();
        sources.push(servers::source(Engine::Redis, "cache", 56379, "", "5"));
        // They only show what else can be in the list.
        let others = [
            (Engine::Postgres, "warehouse"),
            (Engine::Mysql, "crm"),
            (Engine::MongoDb, "events"),
            (Engine::SqlServer, "billing"),
            (Engine::DynamoDb, "sessions"),
        ];
        sources.extend(others.map(|(engine, name)| servers::source(engine, name, 1, "ada", "")));
        store.save_sources(&sources).unwrap();
        Driver::start_in(folder, 1280., 800.)
    }

    fn shop() -> Driver {
        let mut app = open();
        app.open_tree_item("shop");
        app.until_role(Role::TreeItem, "orders");
        app
    }

    scenes! {
        console {
            let mut app = shop();
            best_customers(&mut app);
            app.window_picture("console");
        }

        edits {
            let mut app = shop();
            change_customers(&mut app);
            app.window_picture("edits");
        }

        modify_table {
            let mut app = shop();
            add_phone(&mut app);
            app.window_picture("modify-table");
        }

        chart {
            let mut app = shop();
            app.table("orders", "total");
            app.until_label("1-500 of 500+");
            weekly_sales(&mut app);
            app.window_picture("chart");
        }

        redis {
            keys_of_a_cache(5);
            let mut app = open();
            app.open_tree_item("cache");
            app.enter_password();
            one_user(&mut app, "db5");
            app.window_picture("redis");
        }
    }
}
