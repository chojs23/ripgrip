//! What an AI tool gets to see. The tests speak plain HTTP, as it does.
//!
//! One of them needs `docker compose up -d --wait` and runs with `cargo test -p ripgrip-mcp -- --include-ignored`.

use std::time::{Duration, Instant};

use ripgrip_db::{Credentials, DataSource, Engine, Result, Session, Tunnels};
use ripgrip_mcp::{Approval, Host, Lent, Server, Wish};
use serde_json::{Value as Json, json};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::TcpStream,
};

const KEY: &str = "a-key";

struct Sources(Vec<Lent>);

/// This user allows everything but to delete.
impl Host for Sources {
    fn sources(&self) -> Vec<Lent> {
        self.0.clone()
    }

    async fn connect(&self, source: DataSource) -> Result<Session> {
        let credentials = Credentials { password: Some("ripgrip".into()), ..Credentials::default() };
        Session::connect(&source, &credentials, &Tunnels::default()).await
    }

    async fn approve(&self, wish: Wish) -> Option<Approval> {
        assert_eq!(wish.asker, "robot");
        (!wish.sql.starts_with("DELETE")).then(Approval::default)
    }

    fn has_run(&self, _: Wish) {}
}

/// A shop in a file, which ends with the folder.
fn shop() -> (tempfile::TempDir, DataSource) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("shop.db");
    let sql = "
        CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL, about TEXT);
        CREATE TABLE orders (
            id INTEGER PRIMARY KEY, customer_id INTEGER NOT NULL REFERENCES customers (id), total DECIMAL(10, 2)
        );
        CREATE INDEX orders_by_customer ON orders (customer_id);
        INSERT INTO customers VALUES (1, 'Ada', NULL), (2, 'Ben \"B\"', hex(zeroblob(5000)));
        INSERT INTO orders VALUES (1, 1, 12.5), (2, 1, 7);";
    rusqlite::Connection::open(&path).unwrap().execute_batch(sql).unwrap();
    let mut source = DataSource::new(Engine::Sqlite);
    (source.name, source.database) = ("shop".into(), path.to_string_lossy().into_owned());
    (folder, source)
}

async fn start(sources: &[DataSource]) -> Server {
    let read = |source: &DataSource| Lent { source: source.clone(), may_write: false };
    Server::start(Sources(sources.iter().map(read).collect()), KEY, 0).await.unwrap()
}

/// The status and the body of the answer.
async fn post(server: &Server, headers: &[(&str, &str)], message: &Json) -> (u16, Json) {
    let mut stream = send(server, headers, message).await;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    (head.split(' ').nth(1).unwrap().parse().unwrap(), serde_json::from_str(body).unwrap_or_default())
}

async fn send(server: &Server, headers: &[(&str, &str)], message: &Json) -> TcpStream {
    let body = message.to_string();
    let mut all = vec![("Host", "127.0.0.1"), ("Content-Type", "application/json"), ("Connection", "close")];
    all.retain(|(name, _)| headers.iter().all(|(other, _)| name != other));
    all.extend(headers);
    let head: String = all.iter().map(|(name, value)| format!("{name}: {value}\r\n")).collect();
    let mut stream = TcpStream::connect(("127.0.0.1", server.port())).await.unwrap();
    let request = format!("POST /mcp HTTP/1.1\r\n{head}Content-Length: {}\r\n\r\n{body}", body.len());
    stream.write_all(request.as_bytes()).await.unwrap();
    stream
}

/// A request of the version from 2026-07-28 on.
fn request(method: &str, mut params: Json) -> Json {
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "robot", "version": "1"},
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
}

async fn ask(server: &Server, method: &str, params: Json) -> Json {
    let name = params["name"].as_str().unwrap_or_default().to_owned();
    let key = format!("Bearer {KEY}");
    let mut headers = vec![("Authorization", &*key), ("MCP-Protocol-Version", "2026-07-28"), ("Mcp-Method", method)];
    if method == "tools/call" {
        headers.push(("Mcp-Name", &name));
    }
    let (status, answer) = post(server, &headers, &request(method, params)).await;
    assert_eq!((status, &answer["result"]["resultType"]), (200, &json!("complete")), "{answer}");
    answer["result"].clone()
}

/// The text of the answer, and whether the tool has failed.
async fn call(server: &Server, name: &str, arguments: Json) -> (String, bool) {
    let result = ask(server, "tools/call", json!({"name": name, "arguments": arguments})).await;
    (result["content"][0]["text"].as_str().unwrap().to_owned(), result["isError"].as_bool().unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ai_tool_finds_its_way_to_the_rows() {
    let (_folder, source) = shop();
    let server = start(&[source]).await;
    let found = ask(&server, "server/discover", json!({})).await;
    assert_eq!(found["supportedVersions"], json!(["2026-07-28"]));
    let tools = ask(&server, "tools/list", json!({})).await["tools"].clone();
    let names: Vec<_> = tools.as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap()).collect();
    assert_eq!(names[..3], ["list_data_sources", "list_tables", "describe_tables"]);
    assert_eq!(names[3..], ["run_query", "explain_query", "execute_statement"]);

    let (text, _) = call(&server, "list_data_sources", json!({})).await;
    assert_eq!(text, r#"{"name":"shop","engine":"SQLite","access":"read-only"}"#);
    let (text, _) = call(&server, "list_tables", json!({"data_source": "shop", "search": "ORD"})).await;
    assert_eq!(text, "main.orders\nDefault schema: main\n");
    let (text, _) = call(&server, "describe_tables", json!({"data_source": "shop", "tables": ["orders"]})).await;
    assert_eq!(
        text,
        "main.orders\n  id INTEGER, primary key\n  customer_id INTEGER, not null\n  \
         total DECIMAL(10, 2)\n  index orders_by_customer (customer_id)\n  \
         foreign key (customer_id) -> main.customers (id)"
    );

    let sql = "SELECT id, name, about FROM customers";
    let (text, _) = call(&server, "run_query", json!({"data_source": "shop", "statement": sql})).await;
    let answer: Json = serde_json::from_str(&text).unwrap();
    assert_eq!((&answer["columns"], &answer["rows"][0]), (&json!(["id", "name", "about"]), &json!([1, "Ada", null])));
    assert_eq!(answer["rows"][1][1], "Ben \"B\"");
    assert!(answer["rows"][1][2].as_str().unwrap().ends_with("0… (cut, 10000 characters)"));
    let query = json!({"data_source": "shop", "statement": "SELECT total FROM orders", "max_rows": 1});
    let (text, _) = call(&server, "run_query", query).await;
    assert!(text.starts_with("{\"columns\":[\"total\"],\"rows\":[\n[12.5]\n],\"has_more\":true"), "{text}");
    let plan = json!({"data_source": "shop", "statement": "SELECT * FROM orders WHERE customer_id = 1"});
    let (text, _) = call(&server, "explain_query", plan).await;
    assert!(text.contains("orders_by_customer"), "{text}");

    let write = json!({"data_source": "shop", "statement": "DELETE FROM orders"});
    assert_eq!(call(&server, "run_query", write).await, ("Only statements that read run here".into(), true));
    let write = json!({"data_source": "shop", "statement": "DELETE FROM orders"});
    assert!(call(&server, "execute_statement", write).await.0.starts_with("shop is read-only here."));
    let (text, is_error) = call(&server, "list_tables", json!({"data_source": "bank"})).await;
    assert_eq!((&*text, is_error), ("There is no data source \"bank\". These are there: shop", true));
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_user_allows_changes_the_rows() {
    let (_folder, source) = shop();
    let server = Server::start(Sources(vec![Lent { source, may_write: true }]), KEY, 0).await.unwrap();
    let execute =
        async |sql: &str| call(&server, "execute_statement", json!({"data_source": "shop", "statement": sql})).await;
    let raise = "UPDATE orders SET total = total + 1";
    assert_eq!(execute(raise).await, ("{\"changed_rows\":2}".into(), false));
    let (text, _) = execute("INSERT INTO orders VALUES (3, 2, 1) RETURNING id").await;
    assert_eq!(text, "{\"columns\":[\"id\"],\"rows\":[\n[3]\n],\"has_more\":false}");
    assert_eq!(execute("CREATE TABLE notes (id INTEGER)").await, ("Done".into(), false));
    let (text, is_error) = execute("DELETE FROM orders").await;
    assert!(is_error && text.starts_with("The user has refused"), "{text}");
    // This would keep the table locked.
    assert!(execute("BEGIN").await.0.starts_with("Transactions do not work here"));

    let sum = json!({"data_source": "shop", "statement": "SELECT sum(total) FROM orders"});
    assert!(call(&server, "run_query", sum).await.0.contains("[22.5]"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tool_of_the_time_before_introduces_itself_first() {
    let (_folder, source) = shop();
    let server = start(&[source]).await;
    let key = format!("Bearer {KEY}");
    let headers = [("Authorization", &*key), ("MCP-Protocol-Version", "2025-06-18")];
    let hello =
        json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "robot", "version": "1"}});
    let message = json!({"jsonrpc": "2.0", "id": "a", "method": "initialize", "params": hello});
    let (_, answer) = post(&server, &headers[..1], &message).await;
    assert_eq!((&answer["id"], &answer["result"]["protocolVersion"]), (&json!("a"), &json!("2025-06-18")));
    let message = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    assert_eq!(post(&server, &headers, &message).await, (202, Json::Null));
    let call = json!({"name": "run_query", "arguments": {"data_source": "shop", "statement": "SELECT 1 AS one"}});
    let message = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": call});
    let (_, answer) = post(&server, &headers, &message).await;
    assert_eq!(answer["result"]["content"][0]["text"], "{\"columns\":[\"one\"],\"rows\":[\n[1]\n],\"has_more\":false}");
}

#[tokio::test]
async fn only_who_has_the_key_gets_in() {
    let server = start(&[]).await;
    let message = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
    let key = ("Authorization", "Bearer a-key");
    for (status, headers) in [
        (200, vec![key]),
        (401, vec![]),
        (401, vec![("Authorization", "Bearer another")]),
        // Web pages, also one whose name leads to this computer.
        (403, vec![key, ("Origin", "https://example.com")]),
        (403, vec![key, ("Host", "example.com")]),
    ] {
        assert_eq!(post(&server, &headers, &message).await.0, status, "{headers:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_query_ends_when_nobody_waits_for_it() {
    let mut source = DataSource::new(Engine::Postgres);
    (source.name, source.host, source.port) = ("server".into(), "127.0.0.1".into(), 55432);
    (source.user, source.database) = ("postgres".into(), "ripgrip".into());
    let mut own = Sources(Vec::new()).connect(source.clone()).await.unwrap();
    source.startup = "SET application_name = 'nobody waits'".into();
    let server = start(&[source]).await;
    let call = |sql: &str| {
        let arguments = json!({"data_source": "server", "statement": sql});
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "run_query", "arguments": arguments}})
    };
    let headers = [("Authorization", "Bearer a-key")];
    let stream = send(&server, &headers, &call("SELECT pg_sleep(25)")).await;
    let running = "SELECT count(*) FROM pg_stat_activity
        WHERE application_name = 'nobody waits' AND wait_event = 'PgSleep'";
    let mut until = async |count: &str| {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let (results, _) = own.query(running, ripgrip_db::Window::ALL).await.unwrap();
            if results[0].rows[0][0].display().unwrap() == count {
                return;
            }
            assert!(Instant::now() < deadline, "not {count}");
        }
    };
    until("1").await;
    drop(stream);
    until("0").await;
}
