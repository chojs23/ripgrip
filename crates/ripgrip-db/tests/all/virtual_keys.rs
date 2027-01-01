//! Foreign keys that only the user knows, in a file of SQLite.

use ripgrip_db::{
    Credentials, DataSource, Engine, ForeignKey, Session, Tunnels, Value, VirtualKeys, Window,
    complete::{Wishes, complete},
    design::Design,
    edit::{EditTarget, RowKey},
    related::{Choice, ChosenRows},
};

/// The last order of somebody is the one that no database knows about.
const SHOP: [&str; 4] = [
    "CREATE TABLE people (id INTEGER PRIMARY KEY, latest INTEGER NOT NULL)",
    "CREATE TABLE orders (id INTEGER PRIMARY KEY, buyer INTEGER NOT NULL REFERENCES people)",
    "INSERT INTO people VALUES (1, 12), (2, 20)",
    "INSERT INTO orders VALUES (11, 1), (12, 1), (20, 2)",
];

async fn shop(directory: &tempfile::TempDir) -> Session {
    let database = directory.path().join("shop.db").to_string_lossy().into_owned();
    let source = DataSource { database, ..DataSource::new(Engine::Sqlite) };
    let mut session = Session::connect(&source, &Credentials::default(), &Tunnels::default()).await.unwrap();
    for sql in SHOP {
        session.query(sql, Window::ALL).await.unwrap();
    }
    session
}

fn latest_order() -> VirtualKeys {
    let key = ForeignKey {
        name: "people_latest_fk".into(),
        columns: vec!["latest".into()],
        target_schema: "main".into(),
        target_table: "orders".into(),
        target_columns: vec!["id".into()],
        ..ForeignKey::default()
    };
    VirtualKeys::from([("main".into(), [("people".into(), vec![key])].into())])
}

#[tokio::test(flavor = "multi_thread")]
async fn a_join_uses_a_key_that_the_ddl_does_not_have() {
    let mut catalog = shop(&tempfile::tempdir().unwrap()).await.introspect().await.unwrap();
    catalog.set_virtual_keys(&latest_order());
    let text = "SELECT * FROM orders o JOIN people p ON ";
    let found = complete(Some(&catalog), Wishes::default(), Engine::Sqlite, text, text.len()).candidates;
    let offered: Vec<_> = found.iter().map(|candidate| candidate.insert.as_str()).collect();
    assert_eq!(offered[..2], ["p.latest = o.id", "p.id = o.buyer"]);

    let (schema, people) = catalog.table(None, "people").unwrap();
    let ddl = Design::of(&schema.name, people).create(Engine::Sqlite).unwrap().join("\n");
    assert!(ddl.contains("latest") && !ddl.contains("REFERENCES"), "{ddl}");
}

/// Both tables refer to each other, but the database only checks one of the keys.
#[tokio::test(flavor = "multi_thread")]
async fn rows_are_exported_along_a_key_that_nobody_checks() {
    let directory = tempfile::tempdir().unwrap();
    let mut session = shop(&directory).await;
    let catalog = session.introspect().await.unwrap();
    let (_, orders) = catalog.table(None, "orders").unwrap();
    let key = RowKey::new([(&orders.columns[0], &Value::Number("12".into()))].into_iter());
    let target = EditTarget { engine: Engine::Sqlite, schema: "main".into(), table: "orders".into() };
    let chosen = ChosenRows { target, keys: vec![key] };
    let related = session.find_related(&chosen, &latest_order(), |_| true).await.unwrap();

    let path = directory.path().join("rows.sql");
    // The buyer comes along, and with them their other order.
    assert_eq!(related.write(&Choice::default(), &path).unwrap().count, 3);
    let script = std::fs::read_to_string(path).unwrap();
    let place = |text: &str| script.find(text).unwrap_or_else(|| panic!("{text} is not in {script}"));
    assert!(place("INSERT INTO people") < place("INSERT INTO orders"), "{script}");
}
