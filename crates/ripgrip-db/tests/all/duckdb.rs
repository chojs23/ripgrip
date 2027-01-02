//! What the app does with DuckDB, which keeps a database in a file and also reads and writes other files.

use ripgrip_db::{
    Credentials, DataSource, Engine, ResultSet, Session, Tunnels, Window, condition, may_change, structure::Kind,
};
use tempfile::TempDir;

fn source(folder: &TempDir) -> DataSource {
    DataSource { database: folder.path().join("shop.db").display().to_string(), ..DataSource::new(Engine::DuckDb) }
}

async fn connect(source: &DataSource) -> Session {
    Session::connect(source, &Credentials::default(), &Tunnels::default()).await.unwrap()
}

async fn run(session: &mut Session, sql: &str) -> Option<ResultSet> {
    let (results, _) = session.query(sql, Window::ALL).await.unwrap_or_else(|error| panic!("{error}\n{sql}"));
    results.into_iter().next()
}

async fn rows(session: &mut Session, sql: &str) -> Vec<Vec<Option<String>>> {
    let result = run(session, sql).await.expect("a result");
    result.rows.iter().map(|row| row.iter().map(|value| value.display()).collect()).collect()
}

fn texts(row: &[&str]) -> Vec<Option<String>> {
    row.iter().map(|text| Some((*text).to_owned())).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn sessions_that_come_and_go_keep_all_rows() {
    let folder = TempDir::new().unwrap();
    let source = source(&folder);
    run(&mut connect(&source).await, "CREATE TABLE visits (id INT, note VARCHAR)").await;
    let visitors = (0..4).map(|visitor| {
        let source = source.clone();
        tokio::spawn(async move {
            for _ in 0..60 {
                let add = "INSERT INTO visits SELECT i, repeat('x', 2000) FROM range(50) numbers(i)";
                run(&mut connect(&source).await, add).await;
                tokio::time::sleep(std::time::Duration::from_micros(300 * (visitor + 1))).await;
            }
        })
    });
    for visitor in visitors.collect::<Vec<_>>() {
        visitor.await.unwrap();
    }
    assert_eq!(rows(&mut connect(&source).await, "SELECT count(*) FROM visits").await, [texts(&["12000"])]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_read_only_data_source_writes_no_files() {
    let folder = TempDir::new().unwrap();
    drop(connect(&source(&folder)).await);
    let mut session = connect(&DataSource { read_only: true, ..source(&folder) }).await;
    let copy = format!("COPY (SELECT 1) TO '{}'", folder.path().join("out.csv").display());
    for sql in [
        copy.clone(),
        format!("WITH f AS (COPY (SELECT 1) TO '{}') SELECT * FROM f", folder.path().join("out.csv").display()),
        format!("EXPLAIN ANALYZE {copy}"),
        format!("EXPLAIN (ANALYZE, FORMAT JSON) {copy}"),
        format!("PREPARE later AS {copy}"),
    ] {
        let refused = session.query(&sql, Window::ALL).await.unwrap_err();
        assert!(refused.message.contains("so COPY does not run"), "{refused}\n{sql}");
        assert!(sql.starts_with("PREPARE") || may_change(&sql, Engine::DuckDb), "{sql}");
    }
    assert!(!folder.path().join("out.csv").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_in_a_named_query_stays_if_not_all_of_its_rows_are_shown() {
    let folder = TempDir::new().unwrap();
    let mut session = connect(&source(&folder)).await;
    run(&mut session, "CREATE TABLE old AS SELECT i FROM range(5000) numbers(i)").await;
    let moved = "WITH moved AS (DELETE FROM old RETURNING *) SELECT * FROM moved";
    let (results, _) = session.query(moved, Window::first(100)).await.unwrap();
    assert_eq!((results[0].rows.len(), results[0].has_more), (100, true));
    assert_eq!(rows(&mut session, "SELECT count(*) FROM old").await, [texts(&["0"])]);
}

#[tokio::test(flavor = "multi_thread")]
async fn shows_times_with_a_zone_and_nanoseconds() {
    let folder = TempDir::new().unwrap();
    let mut session = connect(&DataSource { time_zone: "Asia/Seoul".into(), ..source(&folder) }).await;
    let sql = "SELECT seen, seen::VARCHAR FROM (SELECT '2024-02-03 10:00:00.123456789+00'::TIMESTAMPTZ_NS AS seen)";
    let result = run(&mut session, sql).await.unwrap();
    assert_eq!(result.columns[0].type_name, "TIMESTAMPTZ_NS");
    assert_eq!(result.rows[0][0].display(), result.rows[0][1].display());
}

#[tokio::test(flavor = "multi_thread")]
async fn attaches_another_database_for_all_sessions() {
    let folder = TempDir::new().unwrap();
    let other = DataSource { database: folder.path().join("other.db").display().to_string(), ..source(&folder) };
    run(&mut connect(&other).await, "CREATE VIEW sales AS SELECT 7 AS total").await;
    let startup = format!("ATTACH '{}' AS other; SET VARIABLE discount = 3", other.database);
    let source = DataSource { startup, ..source(&folder) };
    let (mut first, mut second) = (connect(&source).await, connect(&source).await);
    let mut reading = connect(&source.to_read()).await;
    for session in [&mut first, &mut second, &mut reading] {
        let sql = "SELECT total, getvariable('discount') FROM other.sales";
        assert_eq!(rows(session, sql).await, [texts(&["7", "3"])]);
    }
    run(&mut first, "CREATE VIEW own AS SELECT 1 AS total").await;
    let views = first.structure("main").await.unwrap().objects.into_iter().filter(|object| object.kind == Kind::View);
    assert_eq!(views.map(|view| view.name).collect::<Vec<_>>(), ["own"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn finds_small_numbers_of_a_float_column_again() {
    let folder = TempDir::new().unwrap();
    let mut session = connect(&source(&folder)).await;
    run(&mut session, "CREATE TABLE weights AS SELECT 0.00001::FLOAT AS weight").await;
    let result = run(&mut session, "SELECT weight FROM weights").await.unwrap();
    let equal = condition::conditions(Engine::DuckDb, &result.columns[0], &result.rows[0][0]).remove(0);
    assert_eq!(rows(&mut session, &format!("SELECT count(*) FROM weights WHERE {equal}")).await, [texts(&["1"])]);
}
