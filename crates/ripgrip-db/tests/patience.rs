//! Servers that keep the app waiting.

use std::time::{Duration, Instant};

use futures_util::future::join_all;
use ripgrip_db::{Credentials, DataSource, Engine, ErrorKind, Session, Times, Tunnels};
use tokio::net::TcpListener;

#[tokio::test]
async fn a_data_source_says_how_long_to_wait_for_a_connection() {
    // The system accepts the connections, and nobody says anything.
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = silent.local_addr().unwrap().port();
    let engines =
        [Engine::Postgres, Engine::Mysql, Engine::SqlServer, Engine::MongoDb, Engine::Redis, Engine::DynamoDb];
    let connecting = engines.map(|engine| async move {
        let (host, database) = match engine {
            Engine::DynamoDb => (format!("http://127.0.0.1:{port}"), "eu-west-1".into()),
            _ => ("127.0.0.1".into(), String::new()),
        };
        let times = Times { connect: Some(1), ..Times::default() };
        let source = DataSource { host, port, database, times, ..DataSource::new(engine) };
        let started = Instant::now();
        let error = Session::connect(&source, &Credentials::default(), &Tunnels::default()).await.err().unwrap();
        assert_eq!(error.kind, ErrorKind::Connection, "{engine:?}: {error}");
        let waited = started.elapsed();
        assert!((1..5).contains(&waited.as_secs()), "{engine:?} waited for {waited:?}");
    });
    tokio::time::timeout(Duration::from_secs(20), join_all(connecting)).await.unwrap();
}
