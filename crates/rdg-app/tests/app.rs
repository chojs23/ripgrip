//! Drives the real window through clicks and keys, without a screen.
//!
//! Set `RDG_SCREENSHOTS` to a folder to get a picture of each step.

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use egui::{Event, ImeEvent, Key, Modifiers, PointerButton, Pos2, Theme, accesskit::Role, vec2};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use egui_system_font_provider::SystemFontProvider;
use rdg_app::App;
use rdg_db::{DataSource, Engine, MemorySecrets, Store};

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

struct Window {
    harness: Harness<'static, App>,
    folder: tempfile::TempDir,
}

impl Window {
    /// Starts the app with the shop database as its only data source.
    fn open() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let database = folder.path().join("shop.db");
        rusqlite::Connection::open(&database).unwrap().execute_batch(SHOP).unwrap();
        let mut source = DataSource::new(Engine::Sqlite);
        source.name = "shop".into();
        source.database = database.to_string_lossy().into_owned();
        Store::new(folder.path()).save_sources(&[source]).unwrap();
        Self::start(folder)
    }

    fn start(folder: tempfile::TempDir) -> Self {
        let store = Store::new(folder.path());
        let harness = Harness::builder()
            .with_size(vec2(1280.0, 800.0))
            .with_pixels_per_point(2.0)
            .with_theme(Theme::Dark)
            .with_os(egui::os::OperatingSystem::Mac)
            // The default is so slow that two clicks are never a double click.
            .with_step_dt(1.0 / 60.0)
            // eframe finds fonts for Korean and other scripts in the system. Machines
            // without such fonts still have to pass.
            .with_context_setup(|ctx| ctx.add_font_provider(Arc::new(SystemFontProvider::new())))
            .allow_missing_glyphs()
            .wgpu()
            .build_eframe(|cc| App::new(cc, store, Arc::new(MemorySecrets::default())).unwrap());
        Self { harness, folder }
    }

    fn database(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.folder.path().join("shop.db")).unwrap()
    }

    fn scalar(&self, sql: &str) -> String {
        self.database().query_row(sql, [], |row| row.get::<_, rusqlite::types::Value>(0)).map_or_else(
            |error| error.to_string(),
            |value| match value {
                rusqlite::types::Value::Text(text) => text,
                rusqlite::types::Value::Integer(number) => number.to_string(),
                other => format!("{other:?}"),
            },
        )
    }

    /// Draws frames until the app shows what is expected. Queries run in the
    /// background, so their results arrive some frames later.
    #[track_caller]
    fn until(&mut self, what: &str, mut ready: impl FnMut(&Harness<'static, App>) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.harness.run_steps(2);
            if ready(&self.harness) {
                return;
            }
            if Instant::now() > deadline {
                self.screenshot(&format!("timeout {}", std::thread::current().name().unwrap_or("")));
                panic!("timed out waiting for {what}");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[track_caller]
    fn until_label(&mut self, label: &str) {
        self.until(label, |h| h.query_all_by_label(label).next().is_some());
    }

    #[track_caller]
    fn click(&mut self, label: &str) {
        self.until_label(label);
        let at = self.harness.query_all_by_label(label).next().unwrap().rect().center();
        self.click_at(at, 1);
    }

    /// Clicks an input. Its label is often also the text in front of it.
    #[track_caller]
    fn click_field(&mut self, label: &str) {
        let at = self.harness.get_by_role_and_label(Role::TextInput, label).rect().center();
        self.click_at(at, 1);
    }

    fn click_at(&mut self, at: Pos2, times: usize) {
        self.harness.event(Event::PointerMoved(at));
        // Half a second, or egui counts this and the last click as a double click.
        self.harness.run_steps(30);
        for _ in 0..times {
            for pressed in [true, false] {
                let button = PointerButton::Primary;
                self.harness.event(Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE });
                self.harness.run_steps(1);
            }
        }
        self.harness.run_steps(2);
    }

    fn open_tree_item(&mut self, label: &str) {
        let find = |h: &Harness<'static, App>| {
            h.query_all_by_role(Role::TreeItem)
                .find(|n| n.accesskit_node().label().as_deref() == Some(label))
                .map(|n| n.rect())
        };
        self.until(label, |h| find(h).is_some());
        let at = find(&self.harness).unwrap().center();
        self.click_at(at, 2);
    }

    fn key(&mut self, modifiers: Modifiers, key: Key) {
        self.harness.key_press_modifiers(modifiers, key);
        self.harness.run_steps(3);
    }

    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.harness.event(Event::Text(c.to_string()));
            self.harness.run_steps(1);
        }
        self.harness.run_steps(2);
    }

    /// The middle of a grid cell. Cells are painted, so only headers have a label.
    fn cell(&self, column: &str, row: usize) -> Pos2 {
        let header = self.harness.get_by_role_and_label(Role::ColumnHeader, column).rect();
        Pos2::new(header.center().x, header.bottom() + 24.0 * (row as f32 + 0.5))
    }

    /// Selects a cell, copies it, and returns the text from the clipboard.
    fn copy_cell(&mut self, column: &str, row: usize) -> String {
        self.click_at(self.cell(column, row), 1);
        self.harness.event(Event::Copy);
        self.harness.step();
        let commands = &self.harness.output().platform_output.commands;
        commands
            .iter()
            .find_map(|c| if let egui::OutputCommand::CopyText(text) = c { Some(text.clone()) } else { None })
            .expect("the grid copies on Cmd+C")
    }

    fn screenshot(&mut self, name: &str) {
        if let Some(folder) = std::env::var_os("RDG_SCREENSHOTS") {
            let image = self.harness.render().expect("a GPU or software renderer");
            image.save(PathBuf::from(folder).join(format!("{name}.png"))).unwrap();
        }
    }
}

#[test]
fn explorer_shows_the_structure_of_a_data_source() {
    let mut window = Window::open();
    window.open_tree_item("shop");
    window.until_label("orders");
    window.screenshot("explorer");
    for label in ["customers", "open_orders"] {
        assert!(window.harness.query_by_role_and_label(Role::TreeItem, label).is_some(), "{label}");
    }
}

#[test]
fn console_completes_runs_and_shows_results() {
    let mut window = Window::open();
    window.open_tree_item("shop");
    window.until_label("orders");
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::L);
    window.until_label("SQL");

    window.type_text("SELECT status, count(*) AS orders FROM ord");
    window.screenshot("completion");
    window.key(Modifiers::NONE, Key::Tab);
    window.type_text(" GROUP BY status ORDER BY status;");
    window.key(Modifiers::COMMAND, Key::Enter);
    window.until_label("status");
    window.screenshot("console");
    assert_eq!(window.copy_cell("status", 1), "new");
    assert_eq!(window.copy_cell("orders", 1), "400");
}

#[test]
fn table_edits_are_submitted_together() {
    let mut window = Window::open();
    window.open_tree_item("shop");
    window.open_tree_item("customers");
    window.until_label("city");

    window.click_at(window.cell("city", 1), 2);
    window.type_text("Porto");
    window.key(Modifiers::NONE, Key::Enter);
    window.click_at(window.cell("name", 5), 1);
    window.click("Delete Rows");
    window.click("Add Row");
    window.type_text("Finn Berg");
    window.key(Modifiers::NONE, Key::Enter);
    window.screenshot("edits");
    window.click("Preview Pending Changes");
    window.screenshot("preview");
    window.key(Modifiers::NONE, Key::Escape);
    assert_eq!(window.scalar("SELECT count(*) FROM customers WHERE city = 'Porto'"), "0");

    window.key(Modifiers::COMMAND, Key::Enter);
    window.until_label("Changes to customers submitted");
    window.screenshot("submitted");
    assert_eq!(window.scalar("SELECT name FROM customers WHERE city = 'Porto'"), "Ben Ortiz");
    assert_eq!(window.scalar("SELECT count(*) FROM customers WHERE name = 'Test User'"), "0");
    assert_eq!(window.scalar("SELECT city FROM customers WHERE name = 'Finn Berg'"), "Null");
    assert_eq!(window.scalar("SELECT count(*) FROM customers"), "6");
}

#[test]
fn an_input_method_can_start_typing_on_a_selected_cell() {
    let mut window = Window::open();
    window.open_tree_item("shop");
    window.open_tree_item("customers");
    window.until_label("city");
    window.click_at(window.cell("city", 1), 1);
    for composed in ["ㅅ", "서", "성"] {
        let preedit = ImeEvent::Preedit { text: composed.into(), active_range_chars: None };
        window.harness.event(Event::Ime(preedit));
        window.harness.step();
    }
    window.harness.event(Event::Ime(ImeEvent::Commit("성".into())));
    window.harness.step();
    window.type_text("남");
    window.key(Modifiers::NONE, Key::Enter);
    window.screenshot("korean");
    assert_eq!(window.copy_cell("city", 1), "성남");
}

#[test]
fn table_data_is_paged_sorted_and_filtered() {
    let mut window = Window::open();
    window.open_tree_item("shop");
    window.open_tree_item("orders");
    window.until_label("1-500 of 500+");
    window.click("Next Page");
    window.until_label("501-1000 of 1000+");
    assert_eq!(window.copy_cell("id", 0), "501");

    window.click("total");
    window.click("total");
    window.until_label("1-500 of 500+");
    assert_eq!(window.copy_cell("id", 0), "1200");

    window.click_field("WHERE");
    window.type_text("status = 'paid' AND id < 100");
    window.key(Modifiers::NONE, Key::Enter);
    window.until_label("1-33 of 33");
    window.screenshot("filtered");
    assert_eq!(window.copy_cell("id", 0), "97");
}

#[test]
fn a_data_source_is_added_in_the_dialog() {
    let folder = tempfile::tempdir().unwrap();
    let database = folder.path().join("shop.db");
    rusqlite::Connection::open(&database).unwrap().execute_batch(SHOP).unwrap();
    let mut window = Window::start(folder);
    window.screenshot("empty");
    window.click("New Data Source");
    window.click("SQLite");
    window.click_field("File");
    window.type_text(&database.to_string_lossy());
    window.click("Test Connection");
    window.until_label("Connection works");
    window.screenshot("dialog");
    window.click("OK");
    window.until_label("orders");
    assert_eq!(Store::new(window.folder.path()).load_sources().unwrap()[0].name, "shop.db");
}
