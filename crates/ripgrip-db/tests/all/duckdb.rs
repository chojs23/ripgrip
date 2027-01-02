//! What the app does with DuckDB, which keeps a database in a file and also reads and writes other files.

use ripgrip_db::{Credentials, DataSource, Engine, ResultSet, Session, Tunnels, Window, may_change};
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
