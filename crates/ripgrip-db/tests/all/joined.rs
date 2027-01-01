//! Queries over the tables of several data sources.
//!
//! The server test needs `docker compose up -d --wait` and runs with
//! `cargo test -p ripgrip-db -- --include-ignored`.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use ripgrip_db::{
    Credentials, DataSource, Engine, Result, Session, Tunnels, Window,
    joined::{self, Reach},
};
use uuid::Uuid;

struct Known(Vec<DataSource>);

impl Reach for Known {
    fn sources(&self) -> Vec<DataSource> {
        self.0.clone()
    }

    fn connect(&self, source: DataSource) -> BoxFuture<'_, Result<Session>> {
        Box::pin(async move {
            let credentials = Credentials { password: Some("ripgrip".into()), ..Credentials::default() };
            Session::connect(&source, &credentials, &Tunnels::default()).await
        })
    }

    fn loading(&self, _: &str, _: usize) {}
}

/// Runs the statements in a data source.
async fn prepare(source: &DataSource, statements: &[String]) {
    let mut session = Known(Vec::new()).connect(source.clone()).await.unwrap();
    for sql in statements {
        session.query(sql, Window::ALL).await.unwrap_or_else(|error| panic!("{sql}: {error}"));
    }
}

async fn rows(session: &mut Session, sql: &str, window: Window) -> Vec<Vec<String>> {
    let (results, _) = session.query(sql, window).await.unwrap_or_else(|error| panic!("{sql}: {error:?}"));
    let text = |row: &Vec<ripgrip_db::Value>| row.iter().map(|value| value.display().unwrap_or_default()).collect();
    results[0].rows.iter().map(text).collect()
}

fn file(directory: &tempfile::TempDir, name: &str) -> DataSource {
    let database = directory.path().join(format!("{name}.db")).to_string_lossy().into_owned();
    DataSource { name: name.into(), database, ..DataSource::new(Engine::Sqlite) }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the servers of compose.yaml"]
async fn joins_tables_of_three_kinds_of_databases() {
    let unique = format!("j{}", Uuid::new_v4().simple());
    let directory = tempfile::tempdir().unwrap();
    let server = |engine, name: &str, port, user: &str| DataSource {
        name: name.into(),
        host: "127.0.0.1".into(),
        port,
        user: user.into(),
        ..DataSource::new(engine)
    };
    let shop = DataSource { database: "ripgrip".into(), ..server(Engine::Postgres, "shop", 55432, "postgres") };
    let crm = server(Engine::Mysql, "CRM eu", 53306, "root");
    let notes = file(&directory, "notes");
    let orders = format!("shop.{unique}.orders");
    let customers = format!("\"CRM eu\".{unique}.Customers");
    prepare(
        &shop,
        &[
            format!("CREATE SCHEMA {unique}"),
            format!(
                "CREATE TABLE {unique}.orders AS SELECT n AS id, n % 3 + 1 AS customer_id, n * 1.5 AS total,
                     timestamp '2026-12-01' + n * interval '1 day' AS placed, repeat('x', 1000) AS unused
                 FROM generate_series(1, 30) n"
            ),
        ],
    )
    .await;
    prepare(
        &crm,
        &[
            format!("CREATE DATABASE {unique}"),
            format!("CREATE TABLE {unique}.Customers (id INT PRIMARY KEY, name VARCHAR(20), vip BOOLEAN)"),
            format!("INSERT INTO {unique}.Customers VALUES (1, 'Ada', true), (2, 'Bob', false), (3, '한나', true)"),
        ],
    )
    .await;
    prepare(
        &notes,
        &["CREATE TABLE notes (customer INTEGER, text TEXT)".into(), "INSERT INTO notes VALUES (3, 'calls')".into()],
    )
    .await;

    let known = vec![shop.clone(), crm.clone(), notes, DataSource::joining("all")];
    let mut session = Session::join(Arc::new(Known(known))).unwrap();
    let sql = format!(
        "SELECT c.name, o.id, o.total, n.text FROM {orders} o JOIN {customers} c ON c.id = o.customer_id
         LEFT JOIN notes.notes n ON n.customer = c.id
         WHERE o.id > 10 AND o.placed < '2026-12-20' AND c.vip ORDER BY o.id"
    );
    let page = rows(&mut session, &sql, Window { offset: 1, limit: Some(2) }).await;
    assert_eq!(page, [["Ada", "12", "18", ""], ["한나", "14", "21", "calls"]]);
    // PostgreSQL has left out the rows that cannot be in the result. Its time compares as a text here,
    // so the last day comes along.
    let read = [format!("shop.{unique}.orders: 9 rows read"), format!("CRM eu.{unique}.Customers: 3 rows read")];
    let notices = session.take_notices();
    assert_eq!(notices, [&read[..], &["notes.notes: 1 row read".into()]].concat());

    // Another page of it needs no server.
    assert_eq!(rows(&mut session, &sql, Window { offset: 3, limit: Some(2) }).await[0][1], "15");
    assert_eq!(session.take_notices(), [""; 0]);

    // PostgreSQL adds up by itself, with a function that SQLite does not have.
    let sql = format!(
        "WITH sums AS (SELECT customer_id, sum(total) AS total, string_agg(id::text, '-' ORDER BY id) AS ids
                       FROM {orders} WHERE id <= 6 GROUP BY customer_id)
         SELECT c.name, s.total, s.ids FROM sums s JOIN {customers} c ON c.id = s.customer_id ORDER BY 1"
    );
    let found = rows(&mut session, &sql, Window::ALL).await;
    assert_eq!(found, [["Ada", "13.5", "3-6"], ["Bob", "7.5", "1-4"], ["한나", "10.5", "2-5"]]);
    assert_eq!(session.take_notices()[0], "shop: 3 rows read");

    // This needs nothing from the others.
    let sql = format!("SELECT date_trunc('month', max(placed))::date FROM {orders}");
    assert_eq!(rows(&mut session, &sql, Window::ALL).await, [["2026-12-01"]]);
    assert_eq!(session.take_notices(), ["Only shop is needed, so the query runs there"]);

    let error = session.query(&format!("SELECT o.nothing FROM {orders} o"), Window::ALL).await.unwrap_err();
    assert_eq!(error.position, Some("SELECT ".len()), "{error:?}");
    prepare(&shop, &[format!("DROP SCHEMA {unique} CASCADE")]).await;
    prepare(&crm, &[format!("DROP DATABASE {unique}")]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn joins_a_data_file_with_a_table() {
    let directory = tempfile::tempdir().unwrap();
    let (shop, sales) =
        (file(&directory, "shop"), DataSource { name: "sales".into(), ..DataSource::new(Engine::DuckDb) });
    let customers =
        ["CREATE TABLE customers (id INTEGER, name TEXT)", "INSERT INTO customers VALUES (1, 'Ada'), (2, 'Bo')"];
    prepare(&shop, &customers.map(String::from)).await;
    let csv = directory.path().join("orders.csv");
    std::fs::write(&csv, "customer,day,total\n1,2026-12-01,12.5\n2,2026-12-02,8\n1,2026-12-03,3\n").unwrap();
    // A table in memory is there as long as a session is.
    let mut open = Known(Vec::new()).connect(sales.clone()).await.unwrap();
    open.query(&format!("CREATE VIEW orders AS FROM '{}'", csv.display()), Window::ALL).await.unwrap();

    let known = vec![shop, sales, DataSource::joining("all")];
    let mut session = Session::join(Arc::new(Known(known))).unwrap();
    let sql = "SELECT c.name, o.total FROM shop.customers c JOIN sales.orders o ON o.customer = c.id
               WHERE o.day >= '2026-12-02' AND o.total < 10 ORDER BY 1";
    assert_eq!(rows(&mut session, sql, Window::ALL).await, [["Ada", "3.0"], ["Bo", "8.0"]]);
    assert_eq!(session.take_notices(), ["shop.customers: 2 rows read", "sales.orders: 2 rows read"]);
}

/// Completion and the checks see the tables of all data sources under the names that a query uses.
#[tokio::test(flavor = "multi_thread")]
async fn names_all_tables_after_their_data_source() {
    let directory = tempfile::tempdir().unwrap();
    let (shop, notes) = (file(&directory, "shop"), file(&directory, "notes"));
    let tables = ["CREATE TABLE customers (id INTEGER PRIMARY KEY)", "CREATE TABLE orders (id REFERENCES customers)"];
    prepare(&shop, &tables.map(str::to_owned)).await;
    let there = Known(Vec::new()).connect(shop.clone()).await.unwrap().introspect().await.unwrap();

    let known = [(&shop, Some(&there)), (&notes, None)];
    let catalog = joined::catalog(known.into_iter());
    let names: Vec<_> = catalog.schemas.iter().map(|schema| (schema.name.as_str(), schema.tables.len())).collect();
    assert_eq!(names, [("shop", 2), ("notes", 0)]);
    let (_, orders) = catalog.table(Some("shop"), "orders").unwrap();
    assert_eq!(orders.foreign_keys[0].target_schema, "shop");
    let (source, schema) = joined::origin(known.into_iter(), "shop").unwrap();
    assert_eq!((source.id, schema.as_str()), (shop.id, "main"));

    let sources = [shop, notes];
    let named = joined::named(&sources, "SELECT * FROM shop.orders o JOIN note");
    assert_eq!(named, sources[..1]);

    let mut session = Session::join(Arc::new(Known(sources.to_vec()))).unwrap();
    let error = session.query("SELECT 1 FROM orders", Window::ALL).await.unwrap_err();
    assert_eq!(error.position, Some("SELECT 1 FROM ".len()));
    assert_eq!(error.message, "orders needs the name of its data source in front, such as shop.orders");
}
