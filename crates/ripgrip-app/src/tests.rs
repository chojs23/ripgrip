//! Drives the real window through clicks and keys, without a screen.
//!
//! Set `RIPGRIP_SCREENSHOTS` to a folder to get a picture of each step.

mod chart;
mod checkup;
mod clause_fields;
mod clickhouse;
mod cloud;
mod cockroach;
mod console;
mod data;
mod ddl_files;
mod debugger;
mod editor;
mod explorer;
mod files;
mod generate;
mod help;
mod joined;
mod language;
mod locks;
mod manual;
mod map;
mod mcp_server;
mod memory;
mod mongodb;
mod mssql;
mod navigation;
mod network;
mod oracle;
mod panels;
mod peek;
mod related;
mod rights;
mod risks;
mod row_colors;
mod sources;
mod splits;
mod summary;
mod table_rules;
mod tasks;
mod undo;
#[cfg(unix)]
mod updates;
mod vim;
mod virtual_keys;
mod virtual_objects;
mod windows;

use std::{
    io::{Read as _, Write as _},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{
    AnyWindowHandle, App, Bounds, ElementId, ElementInputHandler, Entity, Focusable as _, HeadlessAppContext,
    Modifiers, MouseButton, Pixels, PlatformInput, PlatformTextSystem, Role, ScrollDelta, ScrollEvent, Window,
    assets::AllAssets,
    base::Root,
    prelude::*,
    px, size,
    test::{ElementSnapshot, TestInput, TestQueryExt as _, TestWindowExt as _},
};
use ripgrip_db::{
    DataSource, DbError, DbObject, Engine, MemorySecrets, ObjectKind, PasswordFile, Secret, SecretStore, Settings,
    Store, TableKind, ThemeMode,
};
use uuid::Uuid;

use crate::{MainWindow, backend::Backend, settings::settings, theme, themes};

const SHOP: &str = "
    CREATE TABLE customers (
        id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT UNIQUE, city TEXT, vip BOOLEAN NOT NULL DEFAULT 0
    );
    CREATE TABLE orders (
        id INTEGER PRIMARY KEY, customer_id INTEGER NOT NULL REFERENCES customers(id),
        status TEXT NOT NULL DEFAULT 'new', total DECIMAL(10, 2) NOT NULL, note TEXT, created_at TIMESTAMP NOT NULL
    );
    CREATE INDEX orders_by_status ON orders (status, created_at);
    CREATE VIEW open_orders AS SELECT * FROM orders WHERE status <> 'done';
    INSERT INTO customers (name, email, city, vip) VALUES
        ('Ada Park', 'ada@example.com', 'Seoul', 1), ('Ben Ortiz', 'ben@example.com', NULL, 0),
        ('Chloe Roux', 'chloe@example.com', 'Lyon', 0), ('Daan Vos', NULL, 'Utrecht', 1),
        ('Emi Sato', 'emi@example.com', 'Osaka', 0), ('Test User', 'test@example.com', NULL, 0);
    WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1200)
    INSERT INTO orders (customer_id, status, total, note, created_at)
    SELECT i % 5 + 1, CASE i % 3 WHEN 0 THEN 'new' WHEN 1 THEN 'paid' ELSE 'done' END, i * 1.25,
        CASE WHEN i % 4 = 0 THEN 'gift wrap' END, datetime('2026-01-01', '+' || i || ' hours') FROM n;
";

/// The number of the dialog that something is in. The one in front has the highest.
fn dialog_of(element: &ElementSnapshot) -> Option<u64> {
    element.path().iter().rev().find_map(|id| match id {
        ElementId::NamedInteger(name, number) if name == "dialog-instance" => Some(*number),
        _ => None,
    })
}

/// A server that has just started needs its time for the first answers.
const PATIENCE: Duration = Duration::from_secs(30);

struct Driver {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    main: Entity<MainWindow>,
    folder: tempfile::TempDir,
}

#[cfg(target_os = "macos")]
fn text_system() -> Arc<dyn PlatformTextSystem> {
    Arc::new(gpui_platform_apple::AppleTextSystem::new())
}

/// The one of Linux. GPUI does not offer the one of Windows to tests.
#[cfg(not(target_os = "macos"))]
fn text_system() -> Arc<dyn PlatformTextSystem> {
    Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Inter"))
}

/// Empties a database of the Redis server of `compose.yaml`, and fills it by these commands.
fn fill_redis(database: u32, commands: &[&str]) {
    let mut server = std::net::TcpStream::connect(("127.0.0.1", 56379)).unwrap();
    let setup = format!("AUTH ripgrip\nSELECT {database}\nFLUSHDB\n{}\nQUIT\n", commands.join("\n"));
    server.write_all(setup.as_bytes()).unwrap();
    let mut replies = String::new();
    server.read_to_string(&mut replies).unwrap();
    assert!(!replies.contains("-ERR"), "{replies}");
}

impl Driver {
    /// Starts the app with the shop database as its only data source.
    fn open() -> Self {
        Self::open_files(&[("shop", SHOP)])
    }

    /// Starts the app with a database file for each name, filled by the SQL.
    fn open_files(files: &[(&str, &str)]) -> Self {
        Self::start(Self::folder_with(files))
    }

    /// The folder of an app with a database file for each name.
    fn folder_with(files: &[(&str, &str)]) -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        let sources = files.iter().map(|(name, sql)| {
            let database = folder.path().join(format!("{name}.db"));
            rusqlite::Connection::open(&database).unwrap().execute_batch(sql).unwrap();
            let mut source = DataSource::new(Engine::Sqlite);
            source.name = (*name).into();
            source.database = database.to_string_lossy().into_owned();
            source
        });
        Store::new(folder.path()).save_sources(&sources.collect::<Vec<_>>()).unwrap();
        folder
    }

    /// Starts the app with the PostgreSQL server of `compose.yaml` as its data source.
    fn open_postgres() -> Self {
        Self::open_postgres_with(MemorySecrets::default())
    }

    fn open_postgres_with(secrets: impl SecretStore + 'static) -> Self {
        Self::open_postgres_at(55432, secrets)
    }

    fn open_postgres_at(port: u16, secrets: impl SecretStore + 'static) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let mut source = DataSource::new(Engine::Postgres);
        (source.name, source.host, source.port) = ("server".into(), "127.0.0.1".into(), port);
        (source.user, source.database) = ("postgres".into(), "ripgrip".into());
        Store::new(folder.path()).save_sources(&[source]).unwrap();
        let mut app = Self::start_with(folder, secrets);
        app.open_server();
        app
    }

    /// Starts the app with one schema of the MySQL server of `compose.yaml` as its data source.
    fn open_mysql() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let mut source = DataSource::new(Engine::Mysql);
        (source.name, source.host, source.port) = ("server".into(), "127.0.0.1".into(), 53306);
        (source.user, source.database) = ("root".into(), "ripgrip".into());
        Store::new(folder.path()).save_sources(&[source]).unwrap();
        let mut app = Self::start(folder);
        app.open_server();
        app
    }

    /// Starts the app with a database of the Redis server of `compose.yaml` as its data source.
    /// Before that, the database is emptied and filled by these commands.
    fn open_redis(database: u32, commands: &[&str]) -> Self {
        fill_redis(database, commands);
        let folder = tempfile::tempdir().unwrap();
        let (name, host, database) = ("cache".into(), "127.0.0.1".into(), database.to_string());
        let source = DataSource { name, host, port: 56379, database, ..DataSource::new(Engine::Redis) };
        Store::new(folder.path()).save_sources(&[source]).unwrap();
        let mut app = Self::start(folder);
        app.open_tree_item("cache");
        app.enter_password();
        app
    }

    #[track_caller]
    fn open_server(&mut self) {
        self.open_tree_item("server");
        self.enter_password();
        self.until_role(Role::TreeItem, "ripgrip");
    }

    #[track_caller]
    fn enter_password(&mut self) {
        self.until_label("OK");
        self.type_text("ripgrip");
        self.key("enter");
        // Until then, the next dialog would give the focus back to where this one was opened.
        self.cx.advance_clock(Duration::from_secs(1));
    }

    #[track_caller]
    fn run_command(&mut self, name: &str) {
        self.key("secondary-shift-a");
        self.type_text(language::names(name).last().expect("a name"));
        self.key("enter");
    }

    /// The titles of the tabs, from left to right.
    fn tabs(&mut self) -> Vec<String> {
        let tabs = self.act(|window, _| window.find_all_by_role(Role::Tab));
        tabs.iter().filter_map(|tab| tab.label().map(str::to_owned)).collect()
    }

    fn start(folder: tempfile::TempDir) -> Self {
        Self::start_with(folder, MemorySecrets::default())
    }

    fn start_with(folder: tempfile::TempDir, secrets: impl SecretStore + 'static) -> Self {
        let mut app = Self::start_behind(folder, secrets);
        // Carets and selections are only drawn in the active window.
        app.act(|window, _| window.activate_window());
        app
    }

    /// Starts the app while the user is in another one.
    fn start_behind(folder: tempfile::TempDir, secrets: impl SecretStore + 'static) -> Self {
        Self::start_sized(folder, secrets, size(px(1280.), px(800.)))
    }

    fn start_sized(
        folder: tempfile::TempDir,
        secrets: impl SecretStore + 'static,
        size: gpui_kit::Size<Pixels>,
    ) -> Self {
        let store = Store::new(folder.path());
        // Without a GPU, as at GitHub, the processor would have to draw each frame, and only a picture shows them.
        let has_pictures = std::env::var_os("RIPGRIP_SCREENSHOTS").is_some();
        let renderer = move || if has_pictures { gpui_kit::platform::current_headless_renderer() } else { Ok(None) };
        let mut cx = HeadlessAppContext::with_platform(text_system(), Arc::new(AllAssets), renderer);
        // Database work runs on threads that the test clock does not know.
        cx.allow_parking();
        cx.update(crate::init);
        let mut main = None;
        let window = cx
            .open_window(size, |window, cx| {
                let backend = Backend::new(Arc::new(secrets)).unwrap();
                backend.use_password_file(Some(PasswordFile::new(folder.path().join("pgpass"))));
                let view = cx.new(|cx| MainWindow::new(store, backend, window, cx));
                main = Some(view.clone());
                cx.new(|cx| Root::new(view, window, cx))
            })
            .unwrap();
        cx.run_until_parked();
        Self { window: window.into(), main: main.unwrap(), cx, folder }
    }

    fn scalar(&self, sql: &str) -> String {
        let database = rusqlite::Connection::open(self.folder.path().join("shop.db")).unwrap();
        database.query_row(sql, [], |row| row.get::<_, rusqlite::types::Value>(0)).map_or_else(
            |error| error.to_string(),
            |value| match value {
                rusqlite::types::Value::Text(text) => text,
                rusqlite::types::Value::Integer(number) => number.to_string(),
                other => format!("{other:?}"),
            },
        )
    }

    /// Waits until a statement of the app has changed the shop.
    #[track_caller]
    fn until_scalar(&mut self, sql: &str, expected: &str) {
        let deadline = Instant::now() + PATIENCE;
        while self.scalar(sql) != expected {
            if Instant::now() >= deadline {
                self.screenshot("timeout scalar");
                panic!("timed out waiting for {expected} from {sql}");
            }
            self.act(|_, _| ());
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Does something in the window, and lets the app react to it.
    fn act<R>(&mut self, act: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        let result = self.cx.update_window(self.window, |_, window, cx| act(window, cx)).unwrap();
        self.cx.run_until_parked();
        // What was done can have closed the window.
        let _ = self.cx.update_window(self.window, |_, window, cx| window.render_frame(cx));
        self.cx.run_until_parked();
        result
    }

    /// Draws frames until the app shows what is expected. Queries run in the
    /// background, so their results arrive some frames later.
    #[track_caller]
    fn until<R>(&mut self, what: &str, mut find: impl FnMut(&Window) -> Option<R>) -> R {
        let deadline = Instant::now() + PATIENCE;
        loop {
            if let Some(found) = self.act(|window, _| find(window)) {
                return found;
            }
            if Instant::now() > deadline {
                self.screenshot(&format!("timeout {}", std::thread::current().name().unwrap_or("")));
                panic!("timed out waiting for {what}");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[track_caller]
    fn until_label(&mut self, label: &str) -> ElementSnapshot {
        let names = language::names(label);
        self.until(label, |window| names.iter().flat_map(|name| window.find_all_by_label(name)).find(|e| e.visible()))
    }

    #[track_caller]
    fn until_role(&mut self, role: Role, label: &str) -> ElementSnapshot {
        let names = language::names(label);
        let has_name = |e: &ElementSnapshot| e.label().is_some_and(|label| names.iter().any(|name| name == label));
        self.until(label, |window| window.find_all_by_role(role).into_iter().find(|e| e.visible() && has_name(e)))
    }

    /// Some buttons are off until the structure of a database is read, and a click would do
    /// nothing before that. Of several, this takes the one in the dialog in front, or the last one.
    #[track_caller]
    fn click(&mut self, label: &str) {
        let element = self.until_ready(label);
        self.click_element(&element, 1);
    }

    #[track_caller]
    fn until_ready(&mut self, label: &str) -> ElementSnapshot {
        let is_ready = |e: &ElementSnapshot| e.visible() && e.disabled() != Some(true);
        let names = language::names(label);
        self.until(label, |window| {
            let found = names.iter().flat_map(|name| window.find_all_by_label(name));
            found.filter(is_ready).max_by_key(dialog_of)
        })
    }

    /// Goes through the menus of the window.
    #[track_caller]
    fn choose_in_main_menu(&mut self, path: &[&str]) {
        self.click("Menu");
        for entry in path {
            self.click_role(Role::MenuItem, entry);
        }
    }

    /// Answers the question of a dialog. Before that is open, only the menu has this name.
    #[track_caller]
    fn agree_to_run(&mut self) {
        self.until_label("Cancel");
        self.click("Run");
    }

    #[track_caller]
    fn click_field(&mut self, label: &str) {
        let element = self.until_role(Role::TextInput, label);
        self.click_element(&element, 1);
    }

    #[track_caller]
    fn click_role(&mut self, role: Role, label: &str) {
        let element = self.until_role(role, label);
        self.click_element(&element, 1);
    }

    fn click_element(&mut self, element: &ElementSnapshot, times: usize) {
        let at = Self::place_of(element);
        self.act(|window, cx| press_at(window, MouseButton::Left, at, times, cx));
    }

    /// Where to click on it. The middle of a line of a tree can have a button, so this is its start.
    fn place_of(element: &ElementSnapshot) -> gpui_kit::Point<Pixels> {
        let (bounds, mut at) = (element.bounds(), element.bounds().center());
        if element.role() == Some(Role::TreeItem) {
            at.x = bounds.left() + px(3.);
        }
        at
    }

    #[track_caller]
    fn open_tree_item(&mut self, label: &str) {
        let item = self.until_role(Role::TreeItem, label);
        self.click_element(&item, 2);
    }

    /// Presses a key, such as `cmd-enter`.
    fn key(&mut self, key: &str) {
        self.act(|window, cx| window.press(key, cx));
    }

    fn type_text(&mut self, text: &str) {
        for character in text.chars() {
            self.act(|window, cx| window.input(&character.to_string(), cx));
        }
    }

    #[track_caller]
    fn click_cell(&mut self, column: &str, row: usize, times: usize) {
        let at = self.cell(column, row);
        self.act(|window, cx| press_at(window, MouseButton::Left, at, times, cx));
    }

    #[track_caller]
    fn cell(&mut self, column: &str, row: usize) -> gpui_kit::Point<Pixels> {
        let header = self.until_role(Role::ColumnHeader, column).bounds();
        gpui_kit::point(header.center().x, header.bottom() + px(24.) * (row as f32 + 0.5))
    }

    #[track_caller]
    fn choose_in_header(&mut self, column: &str, item: &str) {
        self.choose_in_menu(Role::ColumnHeader, column, item);
    }

    #[track_caller]
    fn choose_in_menu(&mut self, role: Role, label: &str, item: &str) {
        let at = Self::place_of(&self.until_role(role, label));
        self.choose_at(at, item);
    }

    #[track_caller]
    fn choose_in_cell(&mut self, column: &str, row: usize, item: &str) {
        let at = self.cell(column, row);
        self.choose_at(at, item);
    }

    #[track_caller]
    fn choose_at(&mut self, at: gpui_kit::Point<Pixels>, item: &str) {
        self.act(|window, cx| press_at(window, MouseButton::Right, at, 1, cx));
        let item = self.until_role(Role::MenuItem, item);
        self.click_element(&item, 1);
    }

    /// Drags a column to the left edge of another one.
    #[track_caller]
    fn drag_header(&mut self, column: &str, to: &str) {
        let from = self.until_role(Role::ColumnHeader, column).bounds().center();
        let to = self.until_role(Role::ColumnHeader, to).bounds();
        let to = gpui_kit::point(to.left() + px(4.), to.center().y);
        self.act(|window, cx| window.drag(from, to, cx));
    }

    /// Selects a cell, copies it, and returns the text from the clipboard.
    #[track_caller]
    fn copy_cell(&mut self, column: &str, row: usize) -> String {
        self.click_cell(column, row, 1);
        self.key("secondary-c");
        self.clipboard()
    }

    /// Selects a cell again and again until other rows with this text have arrived.
    #[track_caller]
    fn until_cell(&mut self, column: &str, row: usize, expected: &str) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            self.click_cell(column, row, 1);
            self.key("secondary-c");
            // There is nothing to copy before the first row has arrived.
            let copied = self.cx.update(|cx| cx.read_from_clipboard()).and_then(|item| item.text());
            if copied.as_deref() == Some(expected) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {expected} in {column}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Opens the import dialog, as if the user had chosen a file with this text.
    #[track_caller]
    fn import_customers(&mut self, text: &str) {
        let path = self.folder.path().join("people.csv");
        std::fs::write(&path, text).unwrap();
        self.import_into_customers(path);
    }

    #[track_caller]
    fn import_into_customers(&mut self, path: PathBuf) {
        let source = Store::new(self.folder.path()).load_sources().unwrap()[0].id;
        let kind = ObjectKind::Table(TableKind::Table);
        let table = DbObject { schema: "main".into(), name: "customers".into(), kind };
        let main = self.main.clone();
        self.act(|window, cx| main.update(cx, |main, cx| main.import_file(path, source, &table, window, cx)));
        self.until_label("Field for email");
    }

    /// The text of the editor that has the focus.
    #[track_caller]
    fn copy_all(&mut self) -> String {
        self.key("secondary-a");
        self.key("secondary-c");
        self.clipboard()
    }

    #[track_caller]
    fn clipboard(&mut self) -> String {
        self.cx.update(|cx| cx.read_from_clipboard()).and_then(|item| item.text()).expect("something was copied")
    }

    /// What the system does while a syllable is composed: it talks to the control
    /// that has the focus.
    fn compose(&mut self, text: &str, done: bool) {
        let main = self.main.clone();
        self.act(|window, cx| {
            let grid = main.read(cx).open_table_tab().expect("a table is open").read(cx).data.read(cx).grid.clone();
            let editor = grid.read(cx).editor.clone();
            let bounds = Bounds::default();
            let mut input = if editor.focus_handle(cx).is_focused(window) {
                TestInput::new(ElementInputHandler::new(bounds, editor), window)
            } else {
                TestInput::new(ElementInputHandler::new(bounds, grid), window)
            };
            match done {
                true => input.commit_text(text, cx),
                false => input.compose_text(None, text, None, cx),
            }
        });
    }

    fn screenshot(&mut self, name: &str) {
        if let Some(folder) = std::env::var_os("RIPGRIP_SCREENSHOTS") {
            self.act(|_, _| ());
            let image = self.cx.capture_screenshot(self.window).expect("a GPU or software renderer");
            image.save(PathBuf::from(folder).join(format!("{name}.png"))).unwrap();
        }
    }
}

fn press_at(window: &mut Window, button: MouseButton, position: gpui_kit::Point<Pixels>, times: usize, cx: &mut App) {
    use gpui_kit::{InputEvent as _, MouseDownEvent, MouseMoveEvent, MouseUpEvent};
    window.dispatch_event(MouseMoveEvent { position, ..Default::default() }.to_platform_input(), cx);
    window.render_frame(cx);
    for click_count in 1..=times {
        let down = MouseDownEvent { button, position, click_count, ..Default::default() };
        window.dispatch_event(down.to_platform_input(), cx);
        window.render_frame(cx);
        let up = MouseUpEvent { button, position, click_count, ..Default::default() };
        window.dispatch_event(up.to_platform_input(), cx);
        window.render_frame(cx);
    }
}

#[test]
fn explorer_shows_the_structure_of_a_data_source() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.screenshot("explorer");
    for label in ["customers", "open_orders"] {
        app.until_role(Role::TreeItem, label);
    }
}

#[test]
fn console_completes_runs_and_shows_results() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.key("secondary-shift-l");
    app.until_label("SQL");

    app.type_text("SELECT status, count(*) AS orders FROM ord");
    app.screenshot("completion");
    app.key("tab");
    app.type_text(" GROUP BY status ORDER BY status;");
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "status");
    app.screenshot("console");
    assert_eq!(app.copy_cell("status", 1), "new");
    assert_eq!(app.copy_cell("orders", 1), "400");
}

#[test]
fn the_result_of_a_query_is_edited() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("SELECT id, city AS town, upper(name) FROM customers WHERE id < 4");
    app.key("secondary-enter");

    app.click_cell("town", 1, 2);
    app.type_text("Porto");
    app.key("enter");
    app.screenshot("result edit");
    app.key("secondary-enter");
    app.until_label("Changes to customers submitted");
    app.screenshot("result submitted");
    assert_eq!(app.scalar("SELECT city FROM customers WHERE id = 2"), "Porto");
    assert_eq!(app.copy_cell("town", 1), "Porto");
}

#[test]
fn a_console_explains_a_statement() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("SELECT * FROM orders o JOIN customers c ON c.id = o.customer_id WHERE o.status = 'new'");
    app.key("secondary-shift-e");
    app.until_label("SEARCH o USING INDEX orders_by_status (status=?)");
    app.screenshot("plan");
}

#[test]
fn the_editor_formats_sql_and_comments_lines_out() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("select id, total from orders where status='new' -- 새 주문\n;select 1");
    app.key("secondary-alt-l");
    app.screenshot("formatted");
    let text = "SELECT id, total\nFROM orders\nWHERE status = 'new' -- 새 주문\n;SELECT 1";
    assert_eq!(app.copy_all(), text);

    app.key(if cfg!(target_os = "macos") { "cmd-up" } else { "ctrl-home" });
    app.key("secondary-/");
    app.key("secondary-/");
    app.screenshot("commented");
    assert_eq!(app.copy_all(), text.replace("SELECT id", "-- SELECT id").replace("FROM", "-- FROM"));
}

/// A keychain that the user does not open.
struct LockedKeychain;

impl SecretStore for LockedKeychain {
    fn get(&self, _: Uuid, _: Secret) -> ripgrip_db::Result<Option<String>> {
        Err(DbError::query("locked"))
    }

    fn set(&self, _: Uuid, _: Secret, _: &str) -> ripgrip_db::Result<()> {
        Err(DbError::query("locked"))
    }

    fn remove(&self, _: Uuid, _: Secret) -> ripgrip_db::Result<()> {
        Err(DbError::query("locked"))
    }
}

#[test]
#[ignore = "needs docker compose up"]
fn the_app_asks_for_a_password_that_the_keychain_does_not_give() {
    let mut app = Driver::open_postgres_with(LockedKeychain);
    app.until_label("locked");
}

#[test]
#[ignore = "needs docker compose up"]
fn a_console_runs_on_any_database_of_the_server() {
    let mut app = Driver::open_postgres();
    // Folds the first database, as the schemas of other tests push the next one away.
    app.open_tree_item("ripgrip");
    app.open_tree_item("postgres");
    app.key("secondary-shift-l");
    app.until_label("server / postgres");
    app.type_text("SELECT current_database()");
    app.key("secondary-enter");
    assert_eq!(app.copy_cell("current_database", 0), "postgres");
    app.screenshot("databases");

    app.click("server / postgres");
    let item = app.until_role(Role::MenuItem, "server");
    app.click_element(&item, 1);
    app.key("secondary-enter");
    assert_eq!(app.copy_cell("current_database", 0), "ripgrip");
}

#[test]
#[ignore = "needs the servers of compose.yaml"]
fn hidden_schemas_stay_hidden_after_a_restart() {
    let mut app = Driver::open_postgres();
    app.open_tree_item("ripgrip");
    app.open_tree_item("postgres");
    app.until_role(Role::TreeItem, "public");
    app.key("secondary-shift-l");
    app.until_label("server / postgres");
    app.type_text("CREATE SCHEMA IF NOT EXISTS archive; CREATE SCHEMA IF NOT EXISTS staging");
    app.key("secondary-a");
    app.key("secondary-enter");
    // They are created one after the other, and the dialog only knows those that are there.
    app.until_role(Role::TreeItem, "staging");
    app.choose_in_menu(Role::TreeItem, "archive", "Hide Schema");
    app.choose_in_menu(Role::TreeItem, "postgres", "Choose Schemas…");
    let staging = app.until_role(Role::CheckBox, "staging");
    app.click_element(&staging, 1);
    app.screenshot("schemas");
    app.key("enter");

    let mut app = Driver::start(app.folder);
    app.enter_password();
    // The console is open again, so the tree already shows both databases. This one is in
    // the way, and closes.
    app.open_tree_item("ripgrip");
    app.until_role(Role::TreeItem, "public");
    app.screenshot("schemas hidden");
    let items = app.act(|window, _| window.find_all_by_role(Role::TreeItem));
    assert!(!items.iter().any(|item| matches!(item.label(), Some("archive" | "staging"))));
}

#[test]
fn a_delete_without_where_asks_first() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("DELETE FROM orders");
    app.key("secondary-enter");
    app.until_label("Run Without WHERE?");
    app.screenshot("risky");
    app.click("Cancel");
    assert_eq!(app.scalar("SELECT count(*) FROM orders"), "1200");
    app.key("secondary-enter");
    app.agree_to_run();
    app.until_scalar("SELECT count(*) FROM orders", "0");
}

#[test]
fn a_query_asks_for_its_parameters() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("SELECT id, :greeting AS hi FROM customers WHERE city = :city OR id = :id ORDER BY id");
    app.key("secondary-enter");
    app.until_role(Role::TextInput, ":greeting");
    app.type_text("it's");
    app.click_field(":city");
    app.type_text("Lyon");
    app.click_field(":id");
    app.type_text("5");
    app.screenshot("parameters");
    app.key("enter");
    assert_eq!(app.copy_cell("id", 0), "3");
    assert_eq!(app.copy_cell("id", 1), "5");
    assert_eq!(app.copy_cell("hi", 1), "it's");
}

#[test]
fn an_sql_file_is_opened_run_and_saved() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    let path = app.folder.path().join("report.sql");
    std::fs::write(&path, "SELECT name FROM customers\r\nWHERE vip").unwrap();
    let (main, opened) = (app.main.clone(), path.clone());
    app.act(|window, cx| main.update(cx, |main, cx| main.open_file(opened, window, cx)));
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "name");

    app.key("down");
    app.key("end");
    app.type_text(" AND id = 1");
    app.until_role(Role::Tab, "report.sql •");
    app.screenshot("file");
    app.key("secondary-s");
    app.until_role(Role::Tab, "report.sql");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "SELECT name FROM customers\r\nWHERE vip AND id = 1");
}

#[test]
fn an_old_statement_comes_back_from_the_history() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.key("secondary-shift-l");
    app.until_label("SQL");
    for sql in ["SELECT max(total) AS highest FROM orders", "SELECT count(*) AS people FROM customers"] {
        app.key("secondary-a");
        app.type_text(sql);
        app.key("secondary-enter");
        app.until_role(Role::ColumnHeader, sql.split(' ').nth(3).unwrap());
    }
    app.key("secondary-a");
    app.key("secondary-alt-e");
    app.key("down");
    app.screenshot("history");
    app.type_text("total orders");
    app.key("enter");
    assert_eq!(app.copy_all(), "SELECT max(total) AS highest FROM orders");

    app.key("secondary-alt-e");
    app.click("Delete");
    app.screenshot("history without one");
    app.key("enter");
    assert_eq!(app.copy_all(), "SELECT max(total) AS highest FROM orders");
}

#[test]
fn the_definition_of_a_table_is_shown() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.click("orders");
    app.key("secondary-b");
    app.until_role(Role::Tab, "orders DDL");
    app.until("the definition", |window| window.find_all_by_label("Loading").is_empty().then_some(()));
    app.screenshot("ddl");
    app.click("Copy All");
    let copied = app.clipboard();
    assert!(copied.starts_with("CREATE TABLE orders"), "{copied}");
    assert!(copied.contains("CREATE INDEX orders_by_status"), "{copied}");
}

#[test]
fn table_edits_are_submitted_together() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_role(Role::ColumnHeader, "city");

    app.click_cell("city", 1, 2);
    app.type_text("Porto");
    app.key("enter");
    app.click_cell("name", 5, 1);
    app.click("Delete Rows");
    app.click("Add Row");
    app.type_text("Finn Berg");
    app.key("enter");
    app.screenshot("edits");
    app.click("Preview Pending Changes");
    app.screenshot("preview");
    app.key("escape");
    assert_eq!(app.scalar("SELECT count(*) FROM customers WHERE city = 'Porto'"), "0");

    app.key("secondary-enter");
    app.until_label("Changes to customers submitted");
    app.screenshot("submitted");
    assert_eq!(app.scalar("SELECT name FROM customers WHERE city = 'Porto'"), "Ben Ortiz");
    assert_eq!(app.scalar("SELECT count(*) FROM customers WHERE name = 'Test User'"), "0");
    assert_eq!(app.scalar("SELECT city FROM customers WHERE name = 'Finn Berg'"), "Null");
    assert_eq!(app.scalar("SELECT count(*) FROM customers"), "6");
}

#[test]
fn a_row_is_cloned_and_a_cell_gets_its_default() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_role(Role::ColumnHeader, "vip");

    app.click_cell("vip", 0, 1);
    app.key("secondary-alt-d");
    app.click_cell("name", 2, 1);
    app.key("secondary-d");
    app.click_cell("email", 6, 2);
    app.key("secondary-a");
    app.type_text("second@example.com");
    app.key("enter");
    app.screenshot("clone");
    app.key("secondary-enter");
    app.until_label("Changes to customers submitted");
    assert_eq!(app.scalar("SELECT vip FROM customers WHERE id = 1"), "0");
    assert_eq!(app.scalar("SELECT id || name || city FROM customers WHERE email LIKE 'second%'"), "7Chloe RouxLyon");
}

#[test]
fn columns_are_pinned_hidden_and_moved() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_role(Role::ColumnHeader, "vip");

    app.choose_in_header("city", "Pin Column");
    app.choose_in_header("email", "Hide Column");
    app.drag_header("vip", "id");
    app.screenshot("columns");
    app.click_cell("city", 0, 1);
    app.key("shift-end");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "Seoul\t1\t1\tAda Park");

    app.click_cell("name", 0, 2);
    app.type_text("!");
    app.click("Show Hidden Columns");
    app.key("secondary-enter");
    app.until_label("Changes to customers submitted");
    assert_eq!(app.scalar("SELECT name || email FROM customers WHERE id = 1"), "Ada Park!ada@example.com");
}

#[test]
fn open_tabs_come_back_after_a_restart() {
    let archive = "CREATE TABLE customers (id INTEGER PRIMARY KEY, left_at TEXT)";
    let mut app = Driver::open_files(&[("shop", SHOP), ("archive", archive)]);
    app.open_tree_item("archive");
    app.open_tree_item("customers");
    app.until_role(Role::ColumnHeader, "left_at");
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("SELECT 42 AS answer");
    app.open_tree_item("archive");
    app.open_tree_item("shop");
    app.choose_in_menu(Role::TreeItem, "orders", "Show DDL");
    app.open_tree_item("customers");
    app.click_field("WHERE");
    app.type_text("city = 'Lyon'");
    app.key("enter");
    app.until_label("1-1 of 1");
    let tabs = ["customers [archive]", "console", "orders DDL", "customers [shop]"];
    assert_eq!(app.tabs(), tabs);
    app.key("secondary-q");

    let mut app = Driver::start(app.folder);
    app.until_label("1-1 of 1");
    assert_eq!(app.tabs(), tabs);
    assert_eq!(app.copy_cell("name", 0), "Chloe Roux");
    app.screenshot("tabs after a restart");
    app.click_role(Role::Tab, "console");
    app.until_label("SQL");
    assert_eq!(app.copy_all(), "SELECT 42 AS answer");
}

#[test]
fn closed_tabs_open_again_and_pinned_ones_stay() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    for name in ["customers", "orders", "open_orders"] {
        app.open_tree_item(name);
        app.until_role(Role::Tab, name);
    }
    app.key("secondary-shift-l");
    app.until_role(Role::Tab, "console");
    app.choose_in_menu(Role::Tab, "orders", "Pin Tab");
    assert_eq!(app.tabs(), ["orders", "customers", "open_orders", "console"]);
    app.screenshot("pinned tab");
    app.choose_in_menu(Role::Tab, "open_orders", "Close Others");
    assert_eq!(app.tabs(), ["orders", "open_orders"]);
    app.key("secondary-shift-t");
    app.key("secondary-shift-t");
    assert_eq!(app.tabs(), ["orders", "customers", "open_orders", "console"]);
}

#[test]
fn a_single_click_shows_tables_in_one_preview_tab() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.click("Settings");
    app.click_role(Role::ListItem, "Tabs");
    let preview = app.until_role(Role::Switch, "Show a table with a single click");
    app.click_element(&preview, 1);
    app.screenshot("preview setting");
    app.key("escape");
    app.click_role(Role::TreeItem, "customers");
    app.until_role(Role::ColumnHeader, "vip");
    app.click_role(Role::TreeItem, "orders");
    app.until_role(Role::ColumnHeader, "total");
    app.screenshot("preview tab");
    assert_eq!(app.tabs(), ["orders"]);
    app.open_tree_item("orders");
    app.click_role(Role::TreeItem, "customers");
    assert_eq!(app.tabs(), ["orders", "customers"]);
}

#[test]
fn tabs_can_be_reached_and_moved() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    for name in ["customers", "orders", "open_orders"] {
        app.open_tree_item(name);
        app.until_role(Role::Tab, name);
    }
    let (next, previous) =
        if cfg!(target_os = "macos") { ("cmd-}", "cmd-{") } else { ("ctrl-pagedown", "ctrl-pageup") };
    app.key(next);
    app.until_role(Role::ColumnHeader, "vip");
    app.key(previous);
    app.key(previous);
    app.until_role(Role::ColumnHeader, "total");
    app.click("All Tabs");
    app.screenshot("all tabs");
    app.click_role(Role::MenuItem, "customers");
    app.until_role(Role::ColumnHeader, "vip");

    let from = app.until_role(Role::Tab, "customers").bounds().center();
    let to = app.until_role(Role::Tab, "open_orders").bounds().center();
    app.act(|window, cx| window.drag(from, to, cx));
    assert_eq!(app.tabs(), ["orders", "open_orders", "customers"]);
    app.until_role(Role::ColumnHeader, "vip");
}

#[test]
fn the_menus_do_what_the_shortcuts_do() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.click("Menu");
    app.click_role(Role::MenuItem, "File");
    app.screenshot("menus");
    app.click_role(Role::MenuItem, "New Query Console");
    app.until_label("SQL");
    app.type_text("select 1");
    app.key("f10");
    app.click_role(Role::MenuItem, "Code");
    app.click_role(Role::MenuItem, "Format SQL");
    app.screenshot("menus after");
    assert_eq!(app.copy_all().trim_end(), "SELECT 1");
}

#[test]
fn the_layout_of_columns_comes_back_after_a_restart() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.choose_in_header("city", "Pin Column");
    app.choose_in_header("email", "Hide Column");
    app.drag_header("vip", "id");
    let before = app.until_role(Role::ColumnHeader, "name").bounds();
    let edge = before.top_right() + gpui_kit::point(px(-2.), px(10.));
    app.act(|window, cx| window.drag(edge, edge + gpui_kit::point(px(70.), px(0.)), cx));
    let width = app.until_role(Role::ColumnHeader, "name").bounds().size.width;
    assert!(width > before.size.width);
    let shop = rusqlite::Connection::open(app.folder.path().join("shop.db")).unwrap();
    shop.execute_batch("ALTER TABLE customers ADD COLUMN phone TEXT DEFAULT '010'").unwrap();

    let mut app = Driver::start(app.folder);
    app.click_cell("city", 0, 1);
    app.screenshot("columns after a restart");
    app.key("shift-end");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "Seoul\t1\t010\t1\tAda Park");
    assert_eq!(app.until_role(Role::ColumnHeader, "name").bounds().size.width, width);

    app.choose_in_header("city", "Reset Columns");
    app.click_cell("id", 0, 1);
    app.key("shift-end");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "1\tAda Park\tada@example.com\tSeoul\t1\t010");
}

#[test]
fn settings_work_at_once_and_after_a_restart() {
    let many = "CREATE TABLE numbers (id INTEGER PRIMARY KEY);
                WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 250)
                INSERT INTO numbers SELECT i FROM n";
    let mut app = Driver::open_files(&[("many", many)]);
    app.open_tree_item("many");
    app.open_tree_item("numbers");
    app.until_label("1-250 of 250");
    let width = app.until_role(Role::ColumnHeader, "id").bounds().size.width;

    app.click("Settings");
    app.click_field("Find Setting");
    app.type_text("font size");
    app.click("Font size of SQL and data");
    app.click_role(Role::MenuItem, "20");
    app.click_field("Find Setting");
    app.key("secondary-a");
    app.type_text("rows page");
    app.click("Rows per page");
    app.click_role(Role::MenuItem, "100");
    app.click_role(Role::ListItem, "Shortcuts");
    let shortcut = app.until("the shortcut of Go to", |window| {
        let mut buttons = window.find_all_by_role(Role::Button).into_iter();
        buttons.find(|button| button.label().is_some_and(|label| label.starts_with("Shortcut of Go to:")))
    });
    app.click_element(&shortcut, 1);
    app.key("secondary-shift-y");
    app.screenshot("settings");
    app.key("escape");
    app.key("secondary-r");
    app.until_label("1-100 of 100+");
    app.screenshot("large text");

    let mut app = Driver::start(app.folder);
    app.until_role(Role::TreeItem, "numbers");
    app.key("secondary-shift-y");
    app.type_text("num");
    app.key("enter");
    app.until_label("1-100 of 100+");
    assert!(app.until_role(Role::ColumnHeader, "id").bounds().size.width > width);
}

#[test]
fn a_command_has_the_keys_of_another_program_and_a_key_of_the_user() {
    let mut app = Driver::open();
    app.click("Settings");
    app.click_role(Role::ListItem, "Shortcuts");
    app.click("Shortcuts as in");
    app.click_role(Role::MenuItem, "VS Code");
    app.screenshot("keymap");
    app.click_field("Find Setting");
    let key = app.act(|_, cx| crate::keys::label("secondary-b", cx));
    app.type_text(&format!("everywhere {key}"));
    app.until("the command", |window| {
        let buttons = window.find_all_by_role(Role::Button).into_iter();
        let names = buttons.filter_map(|button| button.label().map(str::to_owned));
        let shortcuts: Vec<_> = names.filter(|name| name.starts_with("Shortcut of ")).collect();
        (shortcuts.len() == 1 && shortcuts[0].starts_with("Shortcut of Database Explorer:")).then_some(())
    });
    app.screenshot("found command");
    app.click("Add a Shortcut");
    app.key("secondary-shift-y");
    app.screenshot("two keys");
    app.key("escape");

    // The first time only goes to the explorer.
    app.until_role(Role::TreeItem, "shop");
    app.key("secondary-b");
    app.key("secondary-shift-y");
    let explorer = |window: &Window| window.find_all_by_role(Role::TreeItem).into_iter().any(|item| item.visible());
    app.until("no explorer", |window| (!explorer(window)).then_some(()));
    app.key("secondary-b");
    app.until("the explorer", |window| explorer(window).then_some(()));
}

#[test]
fn the_theme_the_zoom_and_the_fonts_stay_after_a_restart() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    let row = app.until_role(Role::TreeItem, "customers").bounds().size.height;
    let column = app.until_role(Role::ColumnHeader, "email").bounds().size.width;
    app.click("Settings");
    for (setting, value) in [("Theme mode", "Dark"), ("Zoom", "150%")] {
        app.click(setting);
        app.click_role(Role::MenuItem, value);
    }
    app.click_field("Find Setting");
    app.type_text("font of sql");
    app.click("Font of SQL and data");
    app.type_text("inter");
    app.key("enter");
    app.screenshot("appearance");
    app.key("escape");
    app.key("secondary-q");

    let mut app = Driver::start(app.folder);
    app.until_role(Role::ColumnHeader, "email");
    app.screenshot("zoomed");
    app.until_role(Role::Button, "Light Theme");
    assert_eq!(app.until_role(Role::TreeItem, "customers").bounds().size.height, row * 1.5);
    let zoomed = app.until_role(Role::ColumnHeader, "email").bounds().size.width;
    assert_ne!(zoomed, column * 1.5);
    app.key(if cfg!(target_os = "macos") { "ctrl-alt-0" } else { "alt-shift-0" });
    app.until("the usual size", |window| {
        let rows = window.find_all_by_label("customers").into_iter();
        rows.into_iter().find(|item| item.bounds().size.height == row)
    });
}

#[test]
fn numbers_and_dates_look_as_the_user_likes() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_role(Role::ColumnHeader, "total");
    app.click("Settings");
    app.click_role(Role::ListItem, "Data");
    for (setting, value) in [("Numbers", "1.234.567,5"), ("Dates", "31.01.2026")] {
        app.click(setting);
        app.click_role(Role::MenuItem, value);
    }
    app.screenshot("number setting");
    app.key("escape");
    app.until_role(Role::Cell, "2,5");
    app.until_role(Role::Cell, "01.01.2026 02:00:00");
    app.screenshot("numbers");
    // The value itself stays as it is.
    assert_eq!(app.copy_cell("total", 1), "2.5");
}

/// In the settings.
fn make_keywords_red(app: &mut Driver) {
    app.click_field("Find Setting");
    app.type_text("keywords");
    app.click("Keywords");
    app.screenshot("color picker");
    let is_code = |e: &ElementSnapshot| e.value().is_some_and(|value| value.starts_with('#'));
    let code =
        app.until("the code of the color", |window| window.find_all_by_role(Role::TextInput).into_iter().find(is_code));
    app.click_element(&code, 1);
    app.key("secondary-a");
    app.type_text("#ff0000");
    app.key("enter");
}

#[test]
fn a_theme_is_chosen_changed_and_given_to_others() {
    let codes = |app: &mut Driver| app.cx.update(|cx| theme::palette(cx).codes());
    let mut app = Driver::open();
    app.click("Settings");
    app.click("Theme mode");
    app.click_role(Role::MenuItem, "Dark");
    app.click_role(Role::RadioButton, "Nord");
    let nord = codes(&mut app);
    assert_eq!(nord["surface"], "#2e3440");
    app.screenshot("themes");

    app.click("More for Nord");
    app.click_role(Role::MenuItem, "Edit Colors");
    make_keywords_red(&mut app);
    app.screenshot("own theme");
    let red = codes(&mut app);
    assert_eq!(red["keyword"], "#ff0000");
    app.click_field("Find Setting");
    app.key("secondary-a");
    app.type_text("dark theme");
    app.click("More for Nord 2");
    app.screenshot("menu of an own theme");
    app.click_role(Role::MenuItem, "Rename…");
    app.type_text("Red Nord");
    app.key("enter");
    app.until_role(Role::RadioButton, "Red Nord");
    app.click_role(Role::RadioButton, "Nord");
    assert_eq!(codes(&mut app), nord);
    app.click_role(Role::RadioButton, "Red Nord");
    let file = app.folder.path().join("red.json");
    app.cx.update(|cx| themes::chosen(ThemeMode::Dark, settings(cx)).export(&file)).unwrap();

    let (folder, mut imported) = (Driver::folder_with(&[("shop", SHOP)]), Settings::default());
    themes::import(&file, &mut imported).unwrap();
    Store::new(folder.path()).save_settings(&imported).unwrap();
    let mut other = Driver::start(folder);
    other.click("Dark Theme");
    other.until_role(Role::Button, "Light Theme");
    assert_eq!(codes(&mut other), red);

    app.click("More for Red Nord");
    app.click_role(Role::MenuItem, "Delete");
    app.click_role(Role::Button, "Delete");
    assert_eq!(codes(&mut app), nord);
}

#[test]
fn a_color_is_changed_for_one_theme() {
    let mut app = Driver::open();
    let keyword = |app: &mut Driver| app.cx.update(|cx| theme::palette(cx).keyword);
    let usual = keyword(&mut app);
    app.click("Settings");
    app.click_role(Role::ListItem, "Colors");
    make_keywords_red(&mut app);
    app.key("escape");
    app.key("secondary-q");

    let mut app = Driver::start(app.folder);
    let red = keyword(&mut app);
    assert_ne!(red, usual);
    app.click("Dark Theme");
    app.until_role(Role::Button, "Light Theme");
    assert_ne!(keyword(&mut app), red);
    app.click("Light Theme");
    assert_eq!(keyword(&mut app), red);

    app.click("Settings");
    app.click_role(Role::ListItem, "Colors");
    app.screenshot("colors");
    app.click_field("Find Setting");
    app.type_text("keywords");
    app.click("Use the Usual Color");
    assert_eq!(keyword(&mut app), usual);
}

#[test]
fn a_table_is_found_by_the_start_of_its_words() {
    let tables = "CREATE TABLE orders (id INTEGER); CREATE TABLE order_items (id INTEGER);";
    let shop = format!("{tables} INSERT INTO order_items VALUES (42)");
    let mut app = Driver::open_files(&[("archive", tables), ("shop", &shop)]);
    app.open_tree_item("shop");
    app.open_tree_item("archive");
    app.until("tables of both", |window| (window.find_all_by_label("order_items").len() == 2).then_some(()));

    app.key("secondary-p");
    app.type_text("shop.orit");
    app.until_role(Role::ListItem, "order_items");
    app.screenshot("go to");
    app.key("enter");
    app.until_role(Role::Tab, "order_items");
    app.click_cell("id", 0, 1);
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "42");
}

#[test]
fn an_input_method_can_start_typing_on_a_selected_cell() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.click_cell("city", 1, 1);
    for composed in ["ㅅ", "서", "성"] {
        app.compose(composed, false);
    }
    app.screenshot("composing");
    app.compose("성", true);
    app.compose("남", true);
    app.key("enter");
    assert_eq!(app.copy_cell("city", 1), "성남");
}

#[test]
fn table_data_is_paged_sorted_and_filtered() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_label("1-500 of 500+");
    app.click("Next Page");
    app.until_label("501-1000 of 1000+");
    assert_eq!(app.copy_cell("id", 0), "501");

    for _ in 0..2 {
        let header = app.until_role(Role::ColumnHeader, "total");
        app.click_element(&header, 1);
        app.until_label("1-500 of 500+");
    }
    assert_eq!(app.copy_cell("id", 0), "1200");

    app.click_field("WHERE");
    app.type_text("status = 'paid' AND id < 100");
    app.key("enter");
    app.until_label("1-33 of 33");
    app.screenshot("filtered");
    assert_eq!(app.copy_cell("id", 0), "97");
}

#[test]
fn a_data_source_is_added_in_the_dialog() {
    let folder = tempfile::tempdir().unwrap();
    let database = folder.path().join("shop.db");
    rusqlite::Connection::open(&database).unwrap().execute_batch(SHOP).unwrap();
    let mut app = Driver::start(folder);
    app.screenshot("empty");
    app.click("New Data Source");
    app.click("SQLite");
    app.click_field("File");
    app.type_text(&database.to_string_lossy());
    app.click_role(Role::Tab, "Options");
    app.click_role(Role::MultilineTextInput, "Startup SQL");
    app.type_text("-- For new sessions");
    app.key("enter");
    app.type_text("PRAGMA foreign_keys = ON");
    app.click("Test Connection");
    app.until_label("Connection works");
    app.until("the version", |window| {
        let labels = window.find_all_by_role(Role::Label);
        labels.into_iter().find(|e| e.label().is_some_and(|label| label.starts_with("SQLite 3.")))
    });
    app.screenshot("dialog");
    app.click("OK");
    app.until_role(Role::TreeItem, "orders");
    let source = &Store::new(app.folder.path()).load_sources().unwrap()[0];
    assert_eq!((&*source.name, &*source.startup), ("shop.db", "-- For new sessions\nPRAGMA foreign_keys = ON"));
}

#[test]
fn foreign_keys_lead_to_the_rows_of_other_tables() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.click_cell("customer_id", 1, 1);
    app.key("secondary-b");
    app.until_role(Role::ColumnHeader, "email");
    assert_eq!(app.copy_cell("email", 0), "chloe@example.com");

    app.choose_in_cell("id", 0, "Go to orders where customer_id = 3");
    app.until_role(Role::ColumnHeader, "customer_id");
    app.screenshot("foreign key");
    app.until_label("1-240 of 240");
}

#[test]
fn names_in_sql_lead_to_their_declaration() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("SELECT c.id FROM orders o JOIN customers c ON c.id = o.customer_id");
    app.key("secondary-b");
    app.until_role(Role::Tab, "orders DDL");
    app.until("the definition", |window| window.find_all_by_label("Loading").is_empty().then_some(()));
    app.screenshot("declaration");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "customer_id");
}

#[test]
fn a_table_is_renamed_and_dropped() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_role(Role::ColumnHeader, "email");
    let table = app.until_role(Role::TreeItem, "customers");
    app.click_element(&table, 1);
    app.key("shift-f6");
    app.until_label("Rename Table customers");
    app.type_text("people");
    app.screenshot("rename");
    app.key("enter");
    // The open tab follows.
    app.until_role(Role::Tab, "people");
    app.until_role(Role::TreeItem, "people");

    app.choose_in_menu(Role::TreeItem, "open_orders", "Drop…");
    app.until_label("Drop View open_orders");
    app.screenshot("drop");
    app.click("Drop");
    app.until("the view to go", |window| window.find_all_by_label("open_orders").is_empty().then_some(()));
    assert_eq!(
        app.scalar("SELECT group_concat(name) FROM sqlite_master WHERE type IN ('table', 'view')"),
        "people,orders"
    );
}

#[test]
fn a_table_is_created_and_changed() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.choose_in_menu(Role::TreeItem, "tables", "New Table…");
    app.until_label("New Table in main");
    app.type_text("visits");
    app.click("Add Column");
    app.type_text("customer");
    app.click_field("Type 2");
    app.type_text("INTEGER");
    app.click_role(Role::CheckBox, "Not Null 2");
    app.click_role(Role::Tab, "Foreign Keys");
    app.click("Add Foreign Key");
    app.type_text("customer");
    app.click_field("Target Table 1");
    app.type_text("customers");
    app.screenshot("new-table");
    app.click("Create");
    let table = app.until_role(Role::TreeItem, "visits");
    assert_eq!(
        app.scalar("SELECT sql FROM sqlite_master WHERE name = 'visits'"),
        "CREATE TABLE visits (\n    id INTEGER PRIMARY KEY,\n    customer INTEGER NOT NULL,\n    \
         FOREIGN KEY (customer) REFERENCES customers (id)\n)"
    );

    app.click_element(&table, 1);
    app.key("secondary-f6");
    app.until_label("Modify Table visits");
    app.click("Add Column");
    app.type_text("note");
    app.click_field("Type 3");
    app.type_text("TEXT");
    app.screenshot("modify-table");
    app.key("enter");
    app.until_scalar("SELECT group_concat(name) FROM pragma_table_info('visits')", "id,customer,note");
    // The new column is there a moment before the dialog closes, which would still get the next key.
    app.until("the dialog to close", |window| window.find_all_by_label("Modify Table visits").is_empty().then_some(()));
    // The dialog starts with what the explorer knows.
    app.key("right");
    app.open_tree_item("columns");
    app.until_role(Role::TreeItem, "note");
    app.click_role(Role::TreeItem, "visits");

    app.key("secondary-f6");
    app.until_label("Modify Table visits");
    app.click_field("Type 3");
    app.key("secondary-a");
    app.type_text("VARCHAR(80)");
    app.click_role(Role::CheckBox, "Not Null 2");
    app.until_label("All rows are copied into a new table.");
    app.screenshot("modify-table anew");
    app.key("enter");
    app.until_scalar(
        "SELECT sql FROM sqlite_master WHERE name = 'visits'",
        "CREATE TABLE \"visits\" (\n    id INTEGER PRIMARY KEY,\n    customer INTEGER, note VARCHAR(80),\n    \
         FOREIGN KEY (customer) REFERENCES customers (id)\n)",
    );
}

#[test]
fn the_sql_of_a_dialog_can_be_changed_before_it_runs() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.choose_in_menu(Role::TreeItem, "tables", "New Table…");
    app.until_label("New Table in main");
    app.type_text("visits");
    app.click_role(Role::MultilineTextInput, "SQL");
    app.key("secondary-a");
    app.type_text("CREATE TABLE visits (day TEXT); CREATE INDEX by_day ON visits (day);");
    app.screenshot("changed preview");
    app.key("escape");
    app.until_label("Your changes are not saved.");
    app.key("escape");
    app.click("Create");
    app.until_role(Role::TreeItem, "visits");
    assert_eq!(app.scalar("SELECT group_concat(name) FROM sqlite_master WHERE tbl_name = 'visits'"), "visits,by_day");

    app.choose_in_menu(Role::TreeItem, "visits", "Drop…");
    app.click("Open in Console");
    app.until_role(Role::Tab, "console");
    assert_eq!(app.copy_all(), "DROP TABLE main.visits;");
}

#[test]
fn a_long_list_of_columns_follows_the_focus() {
    let columns = "a INT, b INT, c INT, d INT, e INT, f INT, g INT, h INT";
    let mut app = Driver::open_files(&[("shop", &format!("CREATE TABLE visits ({columns})"))]);
    app.open_tree_item("shop");
    app.click("visits");
    app.key("secondary-f6");
    app.until_label("Modify Table visits");
    app.click("Add Column");
    app.type_text("note");
    app.click_field("Type 9");
    app.type_text("TEXT");
    app.screenshot("column in view");

    app.click_field("Name 9");
    // Each of the eight rows before it has three fields, two boxes and two buttons.
    for _ in 0..8 * 7 {
        app.key("shift-tab");
    }
    app.click_field("Name 1");
    app.key("secondary-a");
    app.type_text("guests");
    app.key("enter");
    app.until_scalar("SELECT group_concat(name) FROM pragma_table_info('visits')", "guests,b,c,d,e,f,g,h,note");
}

#[test]
fn a_sqlite_table_without_types_is_changed() {
    let mut app = Driver::open_files(&[("shop", "CREATE TABLE visits (a, b)")]);
    app.open_tree_item("shop");
    app.click("visits");
    app.key("secondary-f6");
    app.until_label("Modify Table visits");
    app.click_field("Name 1");
    app.key("secondary-a");
    app.type_text("guest");
    app.click("Add Column");
    app.type_text("note");
    app.screenshot("without types");
    app.key("enter");
    app.until_scalar("SELECT sql FROM sqlite_master WHERE name = 'visits'", "CREATE TABLE visits (guest, b, note)");
}

#[test]
#[ignore = "needs docker compose up"]
fn a_routine_is_called_in_a_new_schema() {
    let mut app = Driver::open_postgres();
    let schema = format!("calls_{}", uuid::Uuid::new_v4().simple());
    // Folds the first database, as the schemas of other tests push the next one away.
    app.open_tree_item("ripgrip");
    app.open_tree_item("postgres");
    app.until_role(Role::TreeItem, "public");
    app.choose_in_menu(Role::TreeItem, "postgres", "New Schema…");
    app.until_label("New Schema in server / postgres");
    app.type_text(&schema);
    app.key("enter");
    app.until_role(Role::TreeItem, &schema);

    app.key("secondary-shift-l");
    app.until_role(Role::Tab, "console");
    app.type_text(&format!("CREATE FUNCTION {schema}.twice(n int) RETURNS int LANGUAGE sql AS 'SELECT n * 2'"));
    app.key("secondary-enter");
    app.open_tree_item(&schema);
    app.until_role(Role::TreeItem, "routines");
    app.open_tree_item("routines");
    app.choose_in_menu(Role::TreeItem, "twice", "Call in Console");
    app.until_role(Role::Tab, "console_1");
    app.key("secondary-enter");
    app.until_label("Parameters");
    app.type_text("21");
    app.screenshot("call");
    app.key("enter");
    assert_eq!(app.copy_cell("twice", 0), "42");

    app.choose_in_menu(Role::TreeItem, &schema, "Drop…");
    app.until_label(&format!("Drop Schema {schema}"));
    app.click("Drop dependent objects too");
    app.click("Drop");
    app.until("the schema to go", |window| window.find_all_by_label(&schema).is_empty().then_some(()));
}

#[test]
fn a_file_is_imported_into_a_table() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_role(Role::ColumnHeader, "email");
    // The names say which field belongs to which column.
    app.import_customers("E-Mail,Name,Remark\nzoe@example.com,Zoe,new\n,\"Yu, Min\",\n");
    app.screenshot("import");
    app.click("Import");
    app.until_scalar("SELECT group_concat(name, ';') FROM customers WHERE id > 6", "Zoe;Yu, Min");
    assert_eq!(app.scalar("SELECT count(*) FROM customers WHERE id > 6 AND email IS NULL"), "1");
    app.until_label("2 rows imported into customers");
}

#[test]
fn an_import_notices_that_its_file_has_new_fields() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "customers");
    app.import_customers("name,email\nZoe,zoe@example.com\n");
    std::fs::write(app.folder.path().join("people.csv"), "email,name\nzoe@example.com,Zoe\n").unwrap();
    app.click("Import");
    app.until_label("Nothing was imported. The fields of the file have changed since it was chosen. Choose it again");
}

#[test]
fn a_sheet_of_excel_is_imported_into_a_table() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "customers");
    let path = app.folder.path().join("people.xlsx");
    let mut book = rust_xlsxwriter::Workbook::new();
    book.add_worksheet().set_name("Notes").unwrap().write(0, 0, "From the fair").unwrap();
    let people = book.add_worksheet().set_name("People").unwrap();
    people.write_row_matrix(0, 0, [["Name", "E-Mail"], ["Zoe", "zoe@example.com"]]).unwrap();
    book.save(&path).unwrap();
    app.import_into_customers(path);
    app.click_role(Role::Button, "Sheet");
    app.click_role(Role::MenuItem, "People");
    app.until_label("zoe@example.com");
    app.screenshot("import sheet");
    app.click("Import");
    app.until_scalar("SELECT name || ' ' || email FROM customers WHERE id > 6", "Zoe zoe@example.com");
}

#[test]
fn a_file_becomes_a_new_table() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "customers");
    let path = app.folder.path().join("price list.csv");
    std::fs::write(&path, "id,Code,Price,Since\n1,007,2.50,2024-02-29\n2,012,,2024-03-01\n").unwrap();
    let source = Store::new(app.folder.path()).load_sources().unwrap()[0].id;
    let main = app.main.clone();
    app.act(|window, cx| main.update(cx, |main, cx| main.import_new(path, source, "main".into(), window, cx)));
    app.until_label("Type of Since");
    app.click_field("Name for Code");
    app.key("secondary-a");
    app.type_text("article");
    app.screenshot("import new");
    app.click("Import");
    // It is shown at once, and has a key, so its rows can be edited.
    app.until_role(Role::ColumnHeader, "article");
    assert_eq!(app.copy_cell("article", 0), "007");
    app.screenshot("imported");
    let columns = "SELECT group_concat(name || ' ' || type || ' ' || pk, ', ') FROM pragma_table_info('price_list')";
    assert_eq!(app.scalar(columns), "id INTEGER 1, article TEXT 0, Price DECIMAL 0, Since DATE 0");
}

#[test]
fn a_running_import_is_stopped() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "customers");
    app.import_customers(&format!("name\n{}", "Zoe\n".repeat(1_000_000)));
    app.click("Import");
    app.key("escape");
    app.until_label("Stopped. Nothing was imported.");
    app.screenshot("import stopped");
    assert_eq!(app.scalar("SELECT count(*) FROM customers"), "6");
}

#[test]
fn columns_are_wide_enough_for_korean() {
    let sql = "CREATE TABLE notes (text TEXT); INSERT INTO notes VALUES ('안녕하세요여러분반갑습니다');";
    let mut app = Driver::open_files(&[("shop", sql)]);
    app.open_tree_item("shop");
    app.open_tree_item("notes");
    let column = app.until_role(Role::ColumnHeader, "text").bounds();
    app.screenshot("korean");
    // Every letter is as wide as the text is high.
    assert!(column.size.width >= px(13. * 13.), "{column:?}");
}

#[test]
fn selected_cells_show_their_totals() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.key("secondary-shift-l");
    app.until_role(Role::Tab, "console");
    app.type_text("SELECT 0.1 AS price UNION ALL SELECT 0.2 UNION ALL SELECT NULL");
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "price");
    app.click_cell("price", 0, 1);
    app.key("secondary-a");
    app.until_label("3 cells, 2 not null   Sum 0.3   Avg 0.15   Min 0.1   Max 0.2");
    app.screenshot("totals");
}

#[test]
fn a_table_is_read_with_the_keyboard() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    let table = app.until_role(Role::TreeItem, "customers");
    app.click_element(&table, 1);
    app.key("enter");
    app.until_role(Role::ColumnHeader, "email");
    // The first arrow key selects the first cell, and the next ones move on from there.
    for key in ["down", "down", "right", "secondary-c"] {
        app.key(key);
    }
    assert_eq!(app.clipboard(), app.scalar("SELECT name FROM customers WHERE id = 2"));
}

#[test]
fn a_message_goes_away() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.key("secondary-shift-l");
    app.key("secondary-s");
    app.until_label("Saved");
    app.cx.advance_clock(Duration::from_secs(10));
    assert!(app.act(|window, _| window.find_all_by_label("Saved").is_empty()));
}

#[test]
fn the_toolbar_acts_on_the_only_data_source() {
    let mut app = Driver::open();
    app.click("Refresh");
    app.until_role(Role::TreeItem, "customers");
}

#[test]
fn the_explorer_is_used_with_the_keyboard() {
    let mut app = Driver::open();
    app.key("secondary-1");
    app.key("right");
    app.until_role(Role::TreeItem, "customers");
    for key in ["down", "down", "down", "enter"] {
        app.key(key);
    }
    app.until_role(Role::ColumnHeader, "email");
    // From a table it goes back to the tree, and from there it hides the tree.
    for key in ["secondary-1", "down", "enter"] {
        app.key(key);
    }
    app.until_role(Role::ColumnHeader, "status");
    for key in ["secondary-1", "secondary-1"] {
        app.key(key);
    }
    assert!(app.act(|window, _| window.find_all_by_role(Role::TreeItem).is_empty()));
}

#[test]
fn menus_open_with_the_keyboard() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    let table = app.until_role(Role::TreeItem, "customers");
    app.click_element(&table, 1);
    app.key("shift-f10");
    app.until_role(Role::MenuItem, "Open Data");
    for key in ["down", "enter"] {
        app.key(key);
    }
    app.until_role(Role::ColumnHeader, "email");
    for key in ["down", "down", "right", "shift-f10"] {
        app.key(key);
    }
    app.until_role(Role::MenuItem, "Copy");
    for key in ["down", "enter"] {
        app.key(key);
    }
    assert_eq!(app.clipboard(), app.scalar("SELECT name FROM customers WHERE id = 2"));
}

#[test]
fn a_row_is_shown_as_a_record() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.until_role(Role::ColumnHeader, "email");
    app.click_cell("id", 1, 1);
    app.click("Show Record");
    let name = app.scalar("SELECT name FROM customers WHERE id = 2");
    app.click_role(Role::ListItem, &format!("name: {name}"));
    app.screenshot("record");
    // The click has selected the cell, and the arrow keys go to the next record.
    app.key("down");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), app.scalar("SELECT name FROM customers WHERE id = 3"));
}

/// What the shop was like some time ago.
const OLD_SHOP: &str = "
    CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT UNIQUE, city TEXT, fax TEXT);
    CREATE TABLE carts (id INTEGER PRIMARY KEY);
    INSERT INTO customers (name, city, fax) VALUES ('Ada Park', 'Seoul', '123');
";

#[test]
fn makes_an_old_schema_like_a_new_one() {
    let mut app = Driver::open_files(&[("old", OLD_SHOP), ("shop", SHOP)]);
    app.open_tree_item("old");
    app.choose_in_menu(Role::TreeItem, "main", "Compare Structure…");
    app.click("Data source to match");
    app.click_role(Role::MenuItem, "shop");
    app.until_label("4 differences, 2 chosen");
    app.screenshot("compare");

    // What was chosen for one schema is not for the other.
    app.click("Choose all differences");
    app.until_label("4 differences, 4 chosen");
    let swap = app.until_ready("Swap").bounds().center();
    let still_there = app.act(|window, cx| {
        // The new differences cannot arrive before this is over.
        press_at(window, MouseButton::Left, swap, 1, cx);
        window.find_all_by_label("4 differences, 4 chosen").len()
    });
    assert_eq!(still_there, 0);
    app.until_label("4 differences, 2 chosen");
    app.click("Swap");
    app.until_label("4 differences, 2 chosen");

    app.click("Choose all differences");
    app.until_label("4 differences, 4 chosen");
    app.click("Apply…");
    app.until_label("Data is deleted in carts, customers.");
    app.screenshot("compare apply");
    app.click("Apply");
    app.until_label("Both have the same structure");
    app.screenshot("compare done");
    let database = rusqlite::Connection::open(app.folder.path().join("old.db")).unwrap();
    let kept = database.query_row("SELECT name || vip FROM customers", [], |row| row.get::<_, String>(0)).unwrap();
    assert_eq!(kept, "Ada Park0");
}

#[test]
fn a_diagram_shows_the_tables_and_leads_to_their_rows() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.choose_in_menu(Role::TreeItem, "main", "Show Diagram");
    app.until_label("2 tables, 1 foreign key");
    let before = app.until_role(Role::ListItem, "orders").bounds().origin;
    let grip = before + gpui_kit::point(px(40.), px(10.));
    app.act(|window, cx| window.drag(grip, grip + gpui_kit::point(px(60.), px(90.)), cx));
    let after = app.until_role(Role::ListItem, "orders").bounds().origin;
    assert_eq!(after - before, gpui_kit::point(px(60.), px(90.)));
    app.screenshot("diagram");
    app.click("Save or Copy Diagram");
    app.screenshot("diagram menu");
    app.click_role(Role::MenuItem, "Copy as Mermaid");
    let copied = app.clipboard();
    assert!(copied.starts_with("erDiagram\n") && copied.contains("\"orders\" }o--"), "{copied}");

    let table = app.until_role(Role::ListItem, "customers");
    app.click_element(&table, 2);
    app.until_role(Role::ColumnHeader, "email");
}

#[test]
fn makes_the_rows_of_a_table_like_those_of_another() {
    let changes = "UPDATE customers SET city = 'Busan' WHERE id = 1;
                   UPDATE customers SET email = 'daan@example.com', vip = 0 WHERE id = 4;
                   DELETE FROM customers WHERE id = 6; INSERT INTO customers (id, name) VALUES (9, 'Finn Ek')";
    let mut app = Driver::open_files(&[("shop", SHOP), ("staging", &format!("{SHOP}{changes}"))]);
    app.open_tree_item("shop");
    app.choose_in_menu(Role::TreeItem, "customers", "Compare Data…");
    app.click("Data source to match");
    app.click_role(Role::MenuItem, "staging");
    app.click("Compare");
    app.until_label("2 changed");
    app.screenshot("compare rows");

    app.click_field("WHERE");
    app.type_text("ci");
    app.until_label("city");
    app.screenshot("compare rows where");
    app.key("enter");
    app.type_text(" = 'Osaka'");
    app.key("enter");
    app.until_label("Both have the same 1 row");
    app.key("secondary-a");
    app.key("backspace");
    app.key("enter");
    app.until_label("2 changed");

    // The fourth customer stays as it is.
    app.choose_in_cell("name", 1, "Revert Rows");
    app.click("Submit");
    app.until_label("3 rows of customers changed");
    app.until_label("1 changed");
    let names = app.scalar("SELECT group_concat(id || city || vip) FROM customers WHERE city IS NOT NULL");
    assert_eq!(names, "1Busan1,3Lyon0,4Utrecht1,5Osaka0");
    assert_eq!(app.scalar("SELECT group_concat(id) FROM (SELECT id FROM customers ORDER BY id)"), "1,2,3,4,5,9");
}

#[test]
fn copies_a_table_to_another_data_source() {
    let mut app = Driver::open_files(&[("archive", "CREATE TABLE notes (id INTEGER)"), ("shop", SHOP)]);
    app.open_tree_item("shop");
    app.choose_in_menu(Role::TreeItem, "orders", "Copy Table to…");
    app.until_label("Copy the rows too");
    app.click("Target data source");
    app.click_role(Role::MenuItem, "archive");
    app.screenshot("copy");
    app.click("Copy");
    app.until_label("1200 rows copied into orders");
    let archive = rusqlite::Connection::open(app.folder.path().join("archive.db")).unwrap();
    let count = archive.query_row("SELECT count(*) FROM orders", [], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(count, 1200);
}

#[test]
fn a_sqlite_table_without_types_is_copied() {
    let visits = "CREATE TABLE visits (a, b); INSERT INTO visits VALUES (1, 'x')";
    let mut app = Driver::open_files(&[("archive", "CREATE TABLE notes (id INTEGER)"), ("shop", visits)]);
    app.open_tree_item("shop");
    app.choose_in_menu(Role::TreeItem, "visits", "Copy Table to…");
    app.until_label("Copy the rows too");
    app.click("Target data source");
    app.click_role(Role::MenuItem, "archive");
    app.screenshot("copy without types");
    app.click("Copy");
    app.until_label("1 row copied into visits");
    let archive = rusqlite::Connection::open(app.folder.path().join("archive.db")).unwrap();
    let row = "SELECT typeof(a) || typeof(b) FROM visits";
    assert_eq!(archive.query_row(row, [], |row| row.get::<_, String>(0)).unwrap(), "integertext");
}

#[test]
fn a_dump_is_run_in_another_data_source() {
    let mut app = Driver::open_files(&[("archive", "CREATE TABLE notes (id INTEGER)"), ("shop", SHOP)]);
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    let sources = Store::new(app.folder.path()).load_sources().unwrap();
    let (path, main) = (app.folder.path().join("shop.sql"), app.main.clone());
    let what = ("main".to_owned(), Vec::new());
    app.act(|window, cx| main.update(cx, |main, cx| main.dump(path.clone(), sources[1].id, what, window, cx)));
    app.until_label("Structure");
    app.screenshot("dump");
    app.click("Dump");
    app.until_label("1206 rows written to shop.sql");

    app.act(|window, cx| {
        main.update(cx, |main, cx| main.run_files(vec![path], Some((sources[0].id, Some("main".into()))), window, cx));
    });
    app.until_label("Continue after errors");
    app.screenshot("run file");
    app.agree_to_run();
    app.until_label("11 statements of shop.sql run");
    let archive = rusqlite::Connection::open(app.folder.path().join("archive.db")).unwrap();
    let count = archive.query_row("SELECT count(*) FROM orders", [], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(count, 1200);
}

/// What the Redis server of `compose.yaml` answers, without the lengths.
fn redis(database: u32, command: &str) -> Vec<String> {
    let mut server = std::net::TcpStream::connect(("127.0.0.1", 56379)).unwrap();
    server.write_all(format!("AUTH ripgrip\nSELECT {database}\n{command}\nQUIT\n").as_bytes()).unwrap();
    let mut replies = String::new();
    server.read_to_string(&mut replies).unwrap();
    replies.lines().filter(|line| !line.starts_with(['+', '$', '*'])).map(str::to_owned).collect()
}

#[test]
#[ignore = "needs docker compose up"]
fn values_of_redis_can_be_changed() {
    let commands = ["HSET user:1 name Ada city Seoul", r#"SET user:2 '{"name": "Ben", "tags": [1, 2]}'"#];
    let mut app = Driver::open_redis(12, &commands);
    app.open_tree_item("db12");
    app.until_label("1-2 of 2");
    // The server has its own order.
    let first = usize::from(app.copy_cell("key", 0) != "user:1");
    app.click_cell("key", first, 1);
    app.until_role(Role::ColumnHeader, "field");
    app.click_cell("value", 0, 2);
    app.key("secondary-a");
    app.type_text("Bea");
    app.key("enter");
    app.click("Add Row");
    app.type_text("age");
    app.key("enter");
    app.click("Submit");
    app.until_label("A row has no value yet");
    app.click_cell("value", 2, 2);
    app.type_text("36");
    app.key("enter");
    app.screenshot("redis edits");
    app.click("Preview Pending Changes");
    app.screenshot("redis preview");
    app.key("escape");

    // Another key would throw the changes away.
    app.click_cell("key", 1 - first, 1);
    app.until_label("Discard Changes?");
    app.screenshot("redis discard");
    app.click("Cancel");
    app.click("Submit");
    app.until_label("Changes to user:1 submitted");
    assert_eq!(redis(12, "HGETALL user:1"), ["name", "Bea", "city", "Seoul", "age", "36"]);

    app.click_cell("key", first, 1);
    app.click_cell("key", 1 - first, 1);
    app.click_role(Role::MultilineTextInput, "Value of the key");
    assert_eq!(app.copy_all(), "{\n  \"name\": \"Ben\",\n  \"tags\": [\n    1,\n    2\n  ]\n}");
    app.type_text("{\"name\": \"Cleo\",\n\"tags\": [1.50]");
    app.key("secondary-enter");
    app.until_label("value is no valid JSON any more: EOF while parsing an object at line 2 column 14");
    app.type_text("}");
    app.screenshot("redis text edit");
    app.key("secondary-enter");
    app.until_label("Changes to user:2 submitted");
    // Only the layout on the screen has lines.
    assert_eq!(redis(12, "GET user:2"), [r#"{"name": "Cleo", "tags": [1.50]}"#]);
}

#[test]
#[ignore = "needs docker compose up"]
fn keys_of_redis_can_expire_and_be_deleted() {
    let commands = ["SET job:1 a", "SET job:2 b EX 5400", "SET job:3 c"];
    let mut app = Driver::open_redis(14, &commands);
    app.open_tree_item("db14");
    app.until_label("1-3 of 3");
    app.click_role(Role::ColumnHeader, "key");
    app.until_cell("key", 0, "job:1");

    app.choose_in_cell("key", 1, "Change Expiry…");
    app.until_label("Change Expiry of 1 Key in cache / db14");
    app.screenshot("redis expiry");
    app.click("Never expires");
    app.click("Change");
    app.until_label("Expiry of 1 key changed");
    assert_eq!(redis(14, "TTL job:2"), [":-1"]);
    app.click("Change Expiry");
    app.until_label("Change Expiry of 1 Key in cache / db14");
    app.type_text("7d");
    app.click("Change");
    app.until_cell("ttl", 1, "604800");

    app.click_cell("key", 0, 1);
    app.key("shift-down");
    app.key("secondary-backspace");
    app.until_label("Delete 2 Keys in cache / db14");
    app.screenshot("redis delete");
    app.click("Delete");
    app.until_label("2 keys deleted");
    app.until_label("1-1 of 1");
    app.until_label("Select a key to see its value");
    app.screenshot("redis deleted");
    assert_eq!(redis(14, "KEYS *"), ["job:3"]);
}

#[test]
#[ignore = "needs docker compose up"]
fn keys_of_redis_can_be_made_renamed_and_copied() {
    let mut app = Driver::open_redis(15, &["SET taken 1"]);
    app.open_tree_item("db15");
    app.until_label("1-1 of 1");

    app.click("New Key");
    app.until_label("New Key in cache / db15");
    app.type_text("user:1");
    app.click("Type of the key");
    app.click_role(Role::MenuItem, "Hash");
    app.click_field("Field");
    app.type_text("name");
    app.click_role(Role::MultilineTextInput, "Value");
    app.type_text("Ada");
    app.click_field("Expires in");
    app.type_text("1h");
    app.screenshot("redis new key");
    app.click("Create");
    app.until_label("user:1 created");
    // The new key is open, so that more fields can follow.
    app.until_role(Role::ColumnHeader, "field");
    assert_eq!(app.copy_cell("value", 0), "Ada");
    app.until_label("1-2 of 2");
    assert_eq!(redis(15, "HGETALL user:1"), ["name", "Ada"]);

    app.click_role(Role::ColumnHeader, "key");
    app.until_cell("key", 1, "user:1");
    app.choose_in_cell("key", 1, "Duplicate Key…");
    app.until_label("Duplicate Key in cache / db15");
    app.type_text("user:2");
    app.click("Duplicate");
    app.until_label("user:1 copied to user:2");
    app.until_cell("key", 2, "user:2");
    app.choose_in_cell("key", 2, "Rename Key…");
    app.until_label("Rename Key in cache / db15");
    app.type_text("taken");
    app.click("Rename");
    app.until_label("Nothing was saved: taken exists already");
    app.screenshot("redis name taken");
    app.click_field("New name");
    app.key("secondary-a");
    app.type_text("visitor:2");
    app.click("Rename");
    app.until_label("user:2 renamed to visitor:2");
    app.until_cell("key", 2, "visitor:2");
    app.screenshot("redis renamed");
    assert_eq!(redis(15, "EXISTS user:1 user:2 visitor:2 taken"), [":3"]);
}

#[test]
#[ignore = "needs docker compose up"]
fn folders_lead_to_the_keys_of_redis() {
    let commands =
        ["SET user:1:name Ada", "SET user:1:city Seoul", "SET user:2:name Ben", "SET job:1 a", "SET ready 1"];
    let mut app = Driver::open_redis(21, &commands);
    app.open_tree_item("db21");
    app.until_label("1-5 of 5");
    app.click("Folders");
    app.click_role(Role::TreeItem, "user");
    app.until_label("1-3 of 3");
    app.key("right");
    app.key("down");
    app.until_label("1-2 of 2");
    app.screenshot("redis folders");

    app.click_cell("key", 0, 1);
    app.key("shift-down");
    app.key("secondary-backspace");
    app.click("Delete");
    app.until_label("2 keys deleted");
    app.until("the folder to go", |window| {
        let mut items = window.find_all_by_role(Role::TreeItem).into_iter();
        items.all(|item| item.label() != Some("1")).then_some(())
    });
    app.click_role(Role::TreeItem, "All Keys");
    app.until_label("1-3 of 3");
    app.screenshot("redis folders after");
}

#[test]
#[ignore = "needs docker compose up"]
fn the_status_of_a_server_is_shown() {
    let folder = tempfile::tempdir().unwrap();
    let (name, host, port) = ("cache".into(), "127.0.0.1".into(), 56379);
    let source = DataSource { name, host, port, ..DataSource::new(Engine::Redis) };
    Store::new(folder.path()).save_sources(&[source]).unwrap();
    let mut app = Driver::start(folder);
    app.choose_in_menu(Role::TreeItem, "cache", "Show Status");
    app.until_label("OK");
    app.type_text("ripgrip");
    app.key("enter");
    app.until_label("Role: Primary");
    app.until_role(Role::ColumnHeader, "last command");
    app.screenshot("status redis");

    // The number of commands in a second takes a second look, which comes by itself.
    app.until_label("Commands per Second: …");
    app.cx.advance_clock(Duration::from_secs(1));
    app.until("the rate", |window| {
        let facts = window.find_all_by_label("Commands per Second: …");
        facts.is_empty().then_some(())
    });
    app.click_role(Role::Tab, "Slow Commands");
    app.until_role(Role::ColumnHeader, "seconds ago");
    app.screenshot("status redis slow");
}

#[test]
#[ignore = "needs docker compose up"]
fn a_cluster_is_used_like_one_server() {
    let folder = tempfile::tempdir().unwrap();
    let mut source = DataSource { name: "cache".into(), ..DataSource::new(Engine::Redis) };
    source.read_url("jdbc:redis:cluster://127.0.0.1:57002,127.0.0.1:57003").unwrap();
    Store::new(folder.path()).save_sources(&[source]).unwrap();
    let mut app = Driver::start(folder);
    app.open_tree_item("cache");
    app.enter_password();
    app.until_role(Role::TreeItem, "db0");
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("MGET shown:{a} shown:{b} shown:{c}");
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "value");
    app.screenshot("cluster console");

    app.choose_in_menu(Role::TreeItem, "cache", "Show Status");
    app.until_label("Role: Cluster");
    app.until_role(Role::ColumnHeader, "slots");
    app.screenshot("cluster status");
}

#[test]
#[ignore = "needs docker compose up"]
fn a_client_of_a_server_can_be_disconnected() {
    // Other tests use the server too, so these have names to filter by.
    let client = |name: &str| {
        let mut client = std::net::TcpStream::connect(("127.0.0.1", 56379)).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        client.write_all(format!("AUTH ripgrip\nCLIENT SETNAME {name}\n").as_bytes()).unwrap();
        client.read_exact(&mut [0; 10]).unwrap();
        client
    };
    let (first, mut second) = (client("stop-first"), client("stop-second"));
    let mut app = Driver::open_redis(24, &[]);
    app.choose_in_menu(Role::TreeItem, "cache", "Show Status");
    app.until_role(Role::ColumnHeader, "last command");
    app.click_field("Filter loaded rows");
    app.type_text("stop-");
    app.until_cell("name", 1, "stop-second");

    // The list renews itself, and the selection follows its client to another row.
    drop(first);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !app.act(|window, _| window.find_all_by_label("stop-first").is_empty()) {
        assert!(Instant::now() < deadline, "the first client is still there");
        // The server can need a moment to notice, so one more list may not be enough.
        app.cx.advance_clock(Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }
    app.screenshot("stop selected");
    app.click("Disconnect Session");
    app.until_label("Cancel");
    app.screenshot("stop dialog");
    app.click_role(Role::Button, "Disconnect");
    app.until_label("1 session disconnected");
    assert_eq!(second.read(&mut [0; 10]).unwrap(), 0);
}

#[test]
#[ignore = "needs docker compose up"]
fn entries_of_a_stream_can_be_added_and_deleted() {
    let commands = ["XADD events 1-1 kind login", "XADD events 2-1 kind logout", "EXPIRE events 7200"];
    let mut app = Driver::open_redis(19, &commands);
    app.open_tree_item("db19");
    app.until_cell("key", 0, "events");
    app.click_cell("key", 0, 1);
    app.until_label("2 entries");

    app.click_cell("id", 1, 1);
    app.key("secondary-backspace");
    app.click("Add Row");
    app.type_text(r#"{"kind": "view", "page": 3}"#);
    app.key("enter");
    app.screenshot("redis stream");
    app.click("Submit");
    app.until_label("Changes to events submitted");
    app.until_cell("fields", 0, r#"{"kind":"view","page":"3"}"#);
    app.until_label("1-2 of 2");
    app.screenshot("redis stream saved");
    assert_eq!(redis(19, "XLEN events"), [":2"]);
    assert_eq!(redis(19, "XRANGE events 1-1 1-1"), Vec::<String>::new());
}

#[test]
#[ignore = "needs docker compose up"]
fn the_keys_of_redis_lead_to_their_values() {
    let commands = [
        "SET greeting hello",
        "HSET user:1 name Ada city Seoul",
        "HSET user:2 name Ben city Lyon",
        r#"SET user:3 '{"name":"Chloe"}'"#,
        "RPUSH queue first second",
    ];
    let mut app = Driver::open_redis(8, &commands);
    app.open_tree_item("db8");
    app.until_role(Role::ColumnHeader, "ttl");
    app.screenshot("redis keys");

    app.click_field("Find keys");
    app.type_text("user:1");
    app.key("enter");
    app.until_label("1-1 of 1");
    app.click_cell("key", 0, 1);
    app.until_role(Role::ColumnHeader, "field");
    assert_eq!(app.copy_cell("value", 0), "Ada");
    app.screenshot("redis hash");

    app.click_field("Find keys");
    app.key("secondary-a");
    app.type_text("user:3");
    app.key("enter");
    app.until_cell("key", 0, "user:3");
    app.click_role(Role::MultilineTextInput, "Value of the key");
    assert_eq!(app.copy_all(), "{\n  \"name\": \"Chloe\"\n}");
    app.screenshot("redis text");
}

#[test]
#[ignore = "needs docker compose up"]
fn a_console_runs_commands_of_redis() {
    let mut app = Driver::open_redis(9, &["HSET user:1 name Ada city Seoul"]);
    app.until_role(Role::TreeItem, "db9");
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("hgeta");
    app.screenshot("redis completion");
    app.key("tab");
    app.type_text(" user:1");
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "field");
    app.screenshot("redis console");
    assert_eq!(app.copy_cell("value", 1), "Seoul");
}

#[test]
#[ignore = "needs docker compose up"]
fn a_console_shows_all_that_a_command_of_redis_has_taken_away() {
    let fill = "EVAL \"for i = 1, 1200 do redis.call('RPUSH', 'jobs', i) end\" 0";
    let mut app = Driver::open_redis(28, &[fill]);
    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("LPOP jobs 1100");
    app.key("secondary-enter");
    app.until_label("1-1100 of 1100");
    assert_eq!(redis(28, "LLEN jobs"), [":100"]);
}

/// Sends a request to the DynamoDB of `compose.yaml`.
fn dynamodb(operation: &str, body: &str) -> String {
    let mut server = std::net::TcpStream::connect(("127.0.0.1", 58000)).unwrap();
    let key =
        "AWS4-HMAC-SHA256 Credential=local/20260101/eu-west-1/dynamodb/aws4_request, SignedHeaders=host, Signature=0";
    let request = format!(
        "POST / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nX-Amz-Target: DynamoDB_20120810.{operation}\r\n\
         Content-Type: application/x-amz-json-1.0\r\nAuthorization: {key}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    server.write_all(request.as_bytes()).unwrap();
    let mut reply = String::new();
    server.read_to_string(&mut reply).unwrap();
    reply
}

#[test]
#[ignore = "needs docker compose up"]
fn tables_of_dynamodb_show_and_change_their_items() {
    dynamodb("DeleteTable", r#"{"TableName":"music-shop"}"#);
    let table = r#"{"TableName":"music-shop","BillingMode":"PAY_PER_REQUEST",
        "AttributeDefinitions":[{"AttributeName":"Artist","AttributeType":"S"},{"AttributeName":"Year","AttributeType":"N"}],
        "KeySchema":[{"AttributeName":"Artist","KeyType":"HASH"},{"AttributeName":"Year","KeyType":"RANGE"}]}"#;
    assert!(dynamodb("CreateTable", table).contains("200 OK"));
    for (artist, year, more) in [
        ("Ada", 1999, r#","genre":{"S":"jazz"}"#),
        ("Ada", 2001, r#","info":{"M":{"tags":{"L":[{"S":"new"}]}}}"#),
        ("Ben", 2010, r#","sold":{"N":"1200"}"#),
    ] {
        let item = format!(r#"{{"Artist":{{"S":"{artist}"}},"Year":{{"N":"{year}"}}{more}}}"#);
        let reply = dynamodb("PutItem", &format!(r#"{{"TableName":"music-shop","Item":{item}}}"#));
        assert!(reply.contains("200 OK"), "{reply}");
    }

    let mut app = Driver::start(tempfile::tempdir().unwrap());
    app.click("New Data Source");
    app.click("DynamoDB");
    app.click_field("Region");
    app.type_text("eu-west-1");
    app.click_field("Endpoint");
    app.type_text("http://127.0.0.1:58000");
    app.click("Test Connection");
    app.until_label("Connection works");
    app.screenshot("dynamodb dialog");
    app.click("OK");
    app.open_tree_item("music-shop");
    app.until_label("1-3 of 3");
    app.screenshot("dynamodb table");
    app.click_field("WHERE");
    app.type_text("Artist = 'Ada'");
    app.key("enter");
    app.until_label("1-2 of 2");
    assert_eq!(app.copy_cell("Year", 1), "2001");

    app.click_cell("genre", 0, 2);
    app.key("secondary-a");
    app.type_text("blues");
    app.key("enter");
    app.click_cell("info", 1, 1);
    app.click("Show Value Panel");
    app.click_role(Role::MultilineTextInput, "Value");
    app.key("secondary-a");
    app.type_text(r#"{"tags": ["old", 2]}"#);
    app.click("Add Row");
    app.click_cell("Artist", 2, 2);
    app.type_text("Ada");
    app.key("enter");
    app.click_cell("Year", 2, 2);
    app.type_text("20x");
    app.key("enter");
    app.click("Submit");
    app.until_label("Year is a number here, so it cannot be: 20x");
    app.click_cell("Year", 2, 2);
    app.key("secondary-a");
    app.type_text("2020");
    app.key("enter");
    app.screenshot("dynamodb edits");
    app.click("Preview Pending Changes");
    app.screenshot("dynamodb preview");
    app.key("escape");
    app.click("Submit");
    app.until_label("Changes to music-shop submitted");
    app.until_label("1-3 of 3");
    let read = r#"{"TableName":"music-shop","Key":{"Artist":{"S":"Ada"},"Year":{"N":"2001"}}}"#;
    let saved = dynamodb("GetItem", read);
    assert!(saved.contains(r#""info":{"M":{"tags":{"L":[{"S":"old"},{"N":"2"}]}}}"#), "{saved}");
    assert_eq!((app.copy_cell("genre", 0), app.copy_cell("Year", 2)), ("blues".into(), "2020".into()));

    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("SELECT sold FROM \"music-shop\" WHERE Artist = 'Ben'");
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "sold");
    app.screenshot("dynamodb console");
    assert_eq!(app.copy_cell("sold", 0), "1200");
}

#[test]
#[ignore = "needs docker compose up"]
fn an_item_of_dynamodb_gets_a_new_attribute() {
    dynamodb("DeleteTable", r#"{"TableName":"book-shop"}"#);
    let table = r#"{"TableName":"book-shop","BillingMode":"PAY_PER_REQUEST",
        "AttributeDefinitions":[{"AttributeName":"Title","AttributeType":"S"}],
        "KeySchema":[{"AttributeName":"Title","KeyType":"HASH"}]}"#;
    assert!(dynamodb("CreateTable", table).contains("200 OK"));
    dynamodb("PutItem", r#"{"TableName":"book-shop","Item":{"Title":{"S":"Emma"},"pages":{"N":"474"}}}"#);
    let folder = tempfile::tempdir().unwrap();
    let (name, host, database) = ("aws".into(), "http://127.0.0.1:58000".into(), "eu-west-1".into());
    let source = DataSource { name, host, database, ..DataSource::new(Engine::DynamoDb) };
    Store::new(folder.path()).save_sources(&[source]).unwrap();
    let mut app = Driver::start(folder);
    app.open_tree_item("aws");
    app.open_tree_item("book-shop");
    app.until_label("1-1 of 1");

    app.click_cell("pages", 0, 2);
    app.key("secondary-a");
    app.type_text("475");
    app.click("New Attribute…");
    app.until_label("Only items with a value in this column get the attribute.");
    app.type_text("rating");
    app.click_role(Role::Button, "Type");
    app.click_role(Role::MenuItem, "number");
    app.screenshot("new attribute");
    app.click("Add");
    app.click_cell("rating", 0, 2);
    app.type_text("4.5");
    app.key("enter");
    app.screenshot("with attribute");
    app.click("Submit");
    app.until_label("Changes to book-shop submitted");
    let saved = dynamodb("GetItem", r#"{"TableName":"book-shop","Key":{"Title":{"S":"Emma"}}}"#);
    assert!(saved.contains(r#""rating":{"N":"4.5"}"#) && saved.contains(r#""pages":{"N":"475"}"#), "{saved}");

    app.choose_in_menu(Role::TreeItem, "aws", "Show Status");
    app.until_label("Region: eu-west-1");
    app.until_role(Role::ColumnHeader, "billing");
    app.screenshot("status dynamodb");
}

#[test]
#[ignore = "needs docker compose up"]
fn a_group_of_a_stream_hands_over_its_entries() {
    let commands = [
        "XADD jobs 1-0 task mail",
        "XADD jobs 2-0 task print",
        "XGROUP CREATE jobs workers 0",
        "XREADGROUP GROUP workers ada COUNT 2 STREAMS jobs >",
    ];
    let mut app = Driver::open_redis(25, &commands);
    app.open_tree_item("db25");
    app.until_label("1-1 of 1");
    app.click_cell("key", 0, 1);
    app.until_role(Role::ColumnHeader, "fields");
    app.click("Groups of Consumers");
    app.until_role(Role::ColumnHeader, "deliveries");
    app.screenshot("groups");

    app.click_cell("id", 0, 1);
    app.click("Hand Over to Another Consumer…");
    app.until_label("Hand Over Entries in cache / db25");
    app.type_text("bob");
    app.screenshot("groups hand over");
    app.click("Hand Over");
    app.until_label("1 entry handed over");
    app.click_cell("id", 1, 1);
    app.click("Acknowledge…");
    app.click("Acknowledge");
    app.until_label("1 entry acknowledged");
    app.click_role(Role::Tab, "Consumers");
    app.until_cell("consumer", 1, "bob");
    app.screenshot("groups consumers");
    let pending = redis(25, "XPENDING jobs workers - + 10");
    assert_eq!(pending[..2], ["1-0", "bob"]);

    app.click("New Group…");
    app.type_text("archive");
    app.click_role(Role::Button, "Reads");
    app.click_role(Role::MenuItem, "All entries");
    app.screenshot("groups new");
    app.click("Create");
    app.until_label("Group created");
    app.until_cell("group", 0, "archive");
}

#[test]
#[ignore = "needs docker compose up"]
fn messages_of_channels_are_shown_and_sent() {
    let mut app = Driver::open_redis(27, &[]);
    app.until_role(Role::TreeItem, "db27");
    app.choose_in_menu(Role::TreeItem, "cache", "Show Channels");
    app.click_field("Channels to listen to");
    app.type_text("app:news app:orders:*");
    app.key("enter");
    app.until_label("Listening to 2 channels");
    app.click("Reload Channels");
    app.until_cell("channel", 0, "app:news");
    app.screenshot("channels empty");

    app.click_field("Channel");
    app.type_text("app:orders:new");
    app.click_field("Message");
    app.type_text(r#"{"id": 7, "total": 9.5}"#);
    app.key("enter");
    app.until_label("Sent to 1 listener");
    app.until_cell("number", 0, "1");
    redis(27, "PUBLISH app:news hello");
    app.until_cell("message", 0, "hello");
    assert_eq!(app.copy_cell("message", 1), r#"{"id": 7, "total": 9.5}"#);
    app.screenshot("channels");

    app.click("Stop Listening");
    app.until_label("Listen");
    // The server notices a little later that the connection is closed.
    while !redis(27, "PUBSUB CHANNELS app:news").is_empty() {
        std::thread::sleep(Duration::from_millis(10));
    }
    app.click("Send");
    app.until_label("Sent. Nobody is listening");
}
