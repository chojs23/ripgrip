//! Connections through the proxies of `compose.yaml`. The names of the servers only mean something
//! to them, so a connection that works has taken that way.

use ripgrip_db::{Credentials, DataSource, Engine, Proxy, ProxyKind, ProxyLogin, Session, TlsMode, Tunnels, Window};

fn login(kind: ProxyKind, password: &str) -> ProxyLogin {
    let port = if kind == ProxyKind::Socks5 { 51080 } else { 58888 };
    let proxy = Proxy { kind, host: "localhost".into(), port, user: "ada".into(), except: String::new() };
    ProxyLogin { proxy, password: Some(password.into()) }
}

fn source(engine: Engine) -> DataSource {
    let (host, user) = match engine {
        Engine::Postgres => ("postgres", "postgres"),
        Engine::Mysql => ("mysql", "root"),
        Engine::Redis => ("redis", ""),
        Engine::MongoDb => ("mongo", "root"),
        Engine::ClickHouse => ("clickhouse", "ripgrip"),
        Engine::DynamoDb => ("http://dynamodb:8000", "proxytest"),
        Engine::Cockroach | Engine::DuckDb | Engine::Oracle | Engine::Redshift | Engine::Sqlite | Engine::SqlServer => {
            unreachable!("is not among them")
        }
    };
    let database = if engine == Engine::DynamoDb { "eu-west-1" } else { "" };
    let (host, user, database) = (host.into(), user.into(), database.into());
    DataSource { host, user, database, tls: TlsMode::Disable, ..DataSource::new(engine) }
}

async fn connect(login: &ProxyLogin, source: &DataSource) -> ripgrip_db::Result<Session> {
    let credentials = Credentials { password: Some("ripgrip".into()), ..Credentials::default() };
    Session::connect_through(Some(login), source, &credentials, &Tunnels::default()).await
}

#[tokio::test]
#[ignore = "needs the servers of compose.yaml"]
async fn servers_are_reached_through_a_proxy() {
    for kind in [ProxyKind::Socks5, ProxyKind::Http] {
        for engine in [Engine::Postgres, Engine::Mysql, Engine::Redis, Engine::MongoDb, Engine::ClickHouse] {
            let mut session = connect(&login(kind, "ripgrip-proxy"), &source(engine)).await.unwrap();
            let question = match engine {
                Engine::Redis => "ECHO 1",
                Engine::MongoDb => "db.version()",
                _ => "SELECT 1",
            };
            let (results, _) = session.query(question, Window::ALL).await.unwrap();
            assert_eq!(results[0].rows.len(), 1, "{engine:?} through {kind:?}");
        }
    }
    connect(&login(ProxyKind::Http, "ripgrip-proxy"), &source(Engine::DynamoDb)).await.unwrap();
}

#[tokio::test]
#[ignore = "needs the servers of compose.yaml"]
async fn a_proxy_that_refuses_says_why() {
    for kind in [ProxyKind::Socks5, ProxyKind::Http] {
        let error = connect(&login(kind, "wrong"), &source(Engine::Postgres)).await.err().unwrap();
        assert_eq!(error.message, "The proxy cannot be used: it refuses the user or the password", "{kind:?}");
    }
}

#[test]
fn exceptions_are_reached_directly() {
    let proxy = Proxy { except: "example.com, *.internal, 10.*".into(), ..Proxy::default() };
    let is_for = |host: &str| proxy.is_for(&DataSource { host: host.into(), ..source(Engine::Postgres) });
    let hosts =
        ["db.example.org", "example.com", "db.example.com", "db.internal", "10.0.0.5", "localhost", "127.0.0.1"];
    assert_eq!(hosts.map(is_for), [true, false, false, false, false, false, false]);
}
