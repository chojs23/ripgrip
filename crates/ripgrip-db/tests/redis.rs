//! What the app does with Redis, which has keys in place of tables.
//!
//! The server tests need `docker compose up -d --wait` and run with
//! `cargo test -p ripgrip-db -- --include-ignored`.

use std::{collections::BTreeSet, time::Duration};

use ripgrip_db::{
    Collector, Credentials, DataSource, Engine, ErrorKind, Finish, Reader, ResultSet, Session, TlsFiles, TlsMode,
    Tunnels, Value, Window,
    channels::{self, Heard},
    complete::{Wishes, complete},
    export::{FileExporter, FileFormat, Format},
    key_commands::{self, NewKey},
    key_edit::{KeyChange, KeyEdit},
    key_memory::{KeyMemory, MemoryList},
    keys::{Browse, KeyKind},
    status::{ListedSession, Measure, Stop},
    stream_groups::{self, Start},
};

/// Tests run at the same time, so each has a database of its own.
fn source(database: u32) -> DataSource {
    let (host, port, database) = ("127.0.0.1".into(), 56379, database.to_string());
    DataSource { host, port, database, ..DataSource::new(Engine::Redis) }
}

async fn connect(source: &DataSource) -> Session {
    let credentials = Credentials { password: Some("ripgrip".into()), ..Credentials::default() };
    Session::connect(source, &credentials, &Tunnels::default()).await.unwrap()
}

/// Starts with an empty database, and runs these commands.
async fn with_keys(database: u32, commands: &[&str]) -> Session {
    let mut session = connect(&source(database)).await;
    session.query("FLUSHDB", Window::ALL).await.unwrap();
    for command in commands {
        session.query(command, Window::ALL).await.unwrap_or_else(|error| panic!("{error}\n{command}"));
    }
    session
}

/// A line per row, with the names of the columns first.
fn text(result: &ResultSet) -> Vec<String> {
    let cell = |value: &Value| value.display().unwrap_or("(nil)".into());
    let names = result.columns.iter().map(|column| column.name.clone()).collect::<Vec<_>>().join(" | ");
    let rows = result.rows.iter().map(|row| row.iter().map(cell).collect::<Vec<_>>().join(" | "));
    std::iter::once(names).chain(rows).collect()
}

async fn run(session: &mut Session, command: &str) -> Vec<String> {
    let (results, _) = session.query(command, Window::ALL).await.unwrap_or_else(|error| panic!("{error}\n{command}"));
    text(&results[0])
}

fn browse_keys(pattern: &str, kind: Option<KeyKind>) -> Browse {
    Browse::Keys { pattern: pattern.into(), kind }
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn finds_keys_by_pattern_and_type() {
    let commands =
        ["SET user:1 a", "SET user:2 b EX 100", "HSET user:3 name Ada", "SADD tags x", r#"SET "\xac\xed" binary"#];
    let mut session = with_keys(1, &commands).await;
    let mut find = async |pattern: &str, kind| {
        let mut found = text(&session.browse(&browse_keys(pattern, kind), Window::ALL).await.unwrap());
        found[1..].sort();
        found
    };
    assert_eq!(
        find("user:*", None).await,
        ["key | type | ttl", "user:1 | string | (nil)", "user:2 | string | 100", "user:3 | hash | (nil)"]
    );
    assert_eq!(find("", Some(KeyKind::Hash)).await[1..], ["user:3 | hash | (nil)"]);
    assert_eq!(find("tags", None).await[1..], ["tags | set | (nil)"]);
    assert_eq!(find("*", None).await[1], "0xaced | string | (nil)");

    let catalog = session.introspect().await.unwrap();
    assert_eq!((catalog.databases[0].as_str(), catalog.key_counts["1"]), ("1", 5));
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn goes_through_many_keys_page_by_page() {
    let fill = "EVAL 'for i = 1, 5000 do redis.call(\"SET\", \"key:\" .. i, i) end' 0";
    let mut session = with_keys(2, &[fill]).await;
    let (mut found, mut offset) = (BTreeSet::new(), 0);
    loop {
        let window = Window { offset, limit: Some(700) };
        let page = session.browse(&browse_keys("key:*", None), window).await.unwrap();
        found.extend(page.rows.iter().map(|row| row[0].display()));
        offset += page.rows.len();
        if !page.has_more {
            break;
        }
        assert_eq!(page.rows.len(), 700);
    }
    assert_eq!((found.len(), offset), (5000, 5000));

    // Going back has to start over, and finds the same.
    let first = session.browse(&browse_keys("key:*", None), Window::first(3)).await.unwrap();
    let second = session.browse(&browse_keys("key:*", None), Window { offset: 1, limit: Some(2) }).await.unwrap();
    assert_eq!(first.rows[1..], second.rows);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn shows_what_is_in_a_key() {
    let commands = [
        "SET string 열",
        "HSET hash name Ada city Seoul",
        "RPUSH list a b c",
        "SADD set x",
        "ZADD sorted 1.5 low 20 high",
        "XADD stream 5-0 a 1",
        "XADD stream 5-1 a 2 a 3",
        r#"JSON.SET json $ '{"a": [1, 2]}'"#,
    ];
    let mut session = with_keys(3, &commands).await;
    let mut show = async |key: &str, kind, window| {
        text(&session.browse(&Browse::Value { key: key.into(), kind }, window).await.unwrap())
    };
    assert_eq!(show("string", KeyKind::String, Window::ALL).await, ["value", "열"]);
    assert_eq!(show("hash", KeyKind::Hash, Window::ALL).await, ["field | value", "name | Ada", "city | Seoul"]);
    assert_eq!(show("set", KeyKind::Set, Window::ALL).await, ["member", "x"]);
    assert_eq!(show("json", KeyKind::Json, Window::ALL).await, ["value", r#"{"a":[1,2]}"#]);

    let second = Window { offset: 1, limit: Some(1) };
    assert_eq!(show("list", KeyKind::List, second).await, ["index | value", "1 | b"]);
    assert_eq!(show("sorted", KeyKind::SortedSet, second).await, ["member | score", "high | 20"]);
    assert_eq!(show("stream", KeyKind::Stream, Window::first(1)).await, ["id | fields", r#"5-1 | {"a":"2","a":"3"}"#]);
    assert_eq!(show("stream", KeyKind::Stream, second).await, ["id | fields", r#"5-0 | {"a":"1"}"#]);
}

/// Three servers that share the keys. There is only one database, so each test has a prefix of its own.
async fn cluster(prefix: &str, commands: &[&str]) -> Session {
    let source = DataSource { host: "localhost:1,127.0.0.1".into(), port: 57001, ..source(0) };
    let mut session = connect(&source).await;
    for key in run(&mut session, &format!("KEYS *{prefix}:*")).await.split_off(1) {
        session.query(&format!("DEL {key}"), Window::ALL).await.unwrap();
    }
    for command in commands {
        session.query(command, Window::ALL).await.unwrap_or_else(|error| panic!("{error}\n{command}"));
    }
    session
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn finds_and_measures_the_keys_of_all_servers_of_a_cluster() {
    let fill: Vec<String> = (0..2000).map(|index| format!("SET found:{index} {index}")).collect();
    let mut session = cluster("found", &[]).await;
    session.execute(&fill).await.unwrap();
    let (mut found, mut offset) = (BTreeSet::new(), 0);
    loop {
        let page = session.browse(&browse_keys("found:*", None), Window { offset, limit: Some(300) }).await.unwrap();
        found.extend(page.rows.iter().map(|row| row[0].display()));
        offset += page.rows.len();
        if !page.has_more {
            break;
        }
    }
    assert_eq!((found.len(), offset), (2000, 2000));

    let (mut folders, mut next) = session.key_folders(None).await.unwrap();
    while next.is_some() {
        let (found, rest) = session.key_folders(next).await.unwrap();
        folders.merge(found);
        next = rest;
    }
    assert_eq!(folders.folders["found"].keys, 2000);
    let first = session.key_memory(KeyMemory::default(), 500).await.unwrap();
    assert!(!first.is_complete && first.total >= 2000, "{:?}", first.all);
    let memory = session.key_memory(first, u64::MAX).await.unwrap();
    assert!(memory.is_complete && memory.all.keys >= 2000, "{:?}", memory.all);
    let catalog = session.introspect().await.unwrap();
    assert!(catalog.databases == ["0"] && catalog.key_counts["0"] >= 2000, "{:?}", catalog.key_counts);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn changes_keys_on_the_right_server_of_a_cluster() {
    let mut session = cluster("changed", &[]).await;
    for name in ["changed:a", "changed:b", "changed:c", "changed:d"] {
        session.query(&format!("HSET {name} name Ada city Seoul"), Window::ALL).await.unwrap();
        let edit = KeyEdit {
            key: name.into(),
            kind: KeyKind::Hash,
            changes: vec![change(KeyKind::Hash, "name|Ada", "name|Grace")],
        };
        session.change_key(&edit).await.unwrap();
        assert_eq!(run(&mut session, &format!("HGET {name} name")).await, ["value", "Grace"]);
    }

    let same_slot = key_commands::rename(b"changed:a", "{changed:a}:new");
    session.make_key(b"{changed:a}:new", &[same_slot]).await.unwrap();
    let other_slot = key_commands::rename(b"changed:b", "changed:new");
    let error = session.make_key(b"changed:new", &[other_slot]).await.unwrap_err();
    assert!(error.message.contains("in different slots of the cluster"), "{error}");
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn runs_commands_where_their_keys_are_in_a_cluster() {
    let mut session = cluster("typed", &["MSET typed:{a} 1 typed:{b} 2 typed:{c} 3"]).await;
    assert_eq!(run(&mut session, "MGET typed:{c} typed:missing typed:{a}").await, ["value", "3", "(nil)", "1"]);
    assert_eq!(run(&mut session, "EVAL 'return redis.call(\"GET\", KEYS[1])' 1 typed:{b}").await, ["value", "2"]);

    // Only the first command of a transaction tells where it has to be.
    for command in ["WATCH typed:{b}", "MULTI", "INCR typed:{b}", "INCR typed:{b}"] {
        session.query(command, Window::ALL).await.unwrap();
    }
    assert_eq!(run(&mut session, "EXEC").await, ["value", "3", "4"]);
    session.query("MULTI", Window::ALL).await.unwrap();
    session.query("INCR typed:{c}", Window::ALL).await.unwrap();
    assert_eq!(run(&mut session, "EXEC").await, ["value", "4"]);
    assert_eq!(run(&mut session, "DEL typed:{a} typed:{b} typed:{c}").await, ["value", "3"]);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn follows_a_key_to_another_server_of_the_cluster() {
    let mut session = cluster("moved", &["SET moved:a 1"]).await;
    let slot = run(&mut session, "CLUSTER KEYSLOT moved:a").await.remove(1);
    let mut servers = Vec::new();
    for port in [57002, 57001] {
        let mut server = connect(&DataSource { port, ..source(0) }).await;
        let id = run(&mut server, "CLUSTER MYID").await.remove(1);
        servers.push((server, id, port));
    }
    // There and back again, so that the next test finds it where it was.
    for (from, to) in [(0, 1), (1, 0)] {
        let (from_id, to_id, to_port) = (servers[from].1.clone(), servers[to].1.clone(), servers[to].2);
        let mut on = async |at: usize, command: String| {
            servers[at].0.query(&command, Window::ALL).await.unwrap_or_else(|error| panic!("{error}\n{command}"));
        };
        on(to, format!("CLUSTER SETSLOT {slot} IMPORTING {from_id}")).await;
        on(from, format!("CLUSTER SETSLOT {slot} MIGRATING {to_id}")).await;
        on(from, format!("MIGRATE 127.0.0.1 {to_port} moved:a 0 5000 AUTH ripgrip")).await;
        assert_eq!(run(&mut session, "INCR moved:a").await.len(), 2);
        on(to, format!("CLUSTER SETSLOT {slot} NODE {to_id}")).await;
        on(from, format!("CLUSTER SETSLOT {slot} NODE {to_id}")).await;
        assert_eq!(run(&mut session, "INCR moved:a").await.len(), 2);
    }
    assert_eq!(run(&mut session, "GET moved:a").await, ["value", "5"]);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn tells_how_the_servers_of_a_cluster_are_doing() {
    let mut session = cluster("told", &[]).await;
    let mut other = cluster("told", &["SET told:{a} 1", "SET told:{b} 1", "SET told:{c} 1"]).await;
    other.query("CLIENT SETNAME told", Window::ALL).await.unwrap();
    let mut lists = session.status().await.unwrap().lists.into_iter().map(|list| list.rows.unwrap());
    let (servers, clients) = (text(&lists.next().unwrap()), lists.next().unwrap());
    assert!(servers[1].starts_with("127.0.0.1:57001 | primary | 0-"), "{servers:?}");
    assert_eq!(servers.len(), 4);

    let found = clients.rows.iter().find(|row| row[2] == Value::Text("told".into())).unwrap();
    let found = ListedSession::read(Engine::Redis, &clients.columns, |column| &found[column]).unwrap();
    assert_eq!(session.stop(&[found], Stop::Session).await.unwrap().count, 1);
}

/// A row as it was loaded, and as it is going to be. Its cells are separated by `|`.
fn change(kind: KeyKind, old: &str, new: &str) -> KeyChange {
    let row = |text: &str| -> Option<Vec<Value>> {
        let is_number = |index| matches!((kind, index), (KeyKind::List, 0) | (KeyKind::SortedSet, 1));
        let cell = |(index, text): (usize, &str)| match text {
            "" => Value::Null,
            _ if is_number(index) => Value::Number(text.into()),
            _ => Value::Text(text.into()),
        };
        (!text.is_empty()).then(|| text.split('|').enumerate().map(cell).collect())
    };
    KeyChange { old: row(old), new: row(new) }
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn saves_an_edited_value() {
    let commands = [
        "SET string old EX 1000",
        r#"JSON.SET json $ '{"a": 1}'"#,
        "EXPIRE json 1000",
        "HSET hash name Ada city Seoul age 36",
        "HEXPIRE hash 1000 FIELDS 1 name",
        "RPUSH list a b c b",
        "SADD set x y",
        "EXPIRE set 1000",
        "ZADD sorted 1.5 low 20 high",
    ];
    let mut session = with_keys(10, &commands).await;
    for (key, kind, changes, expected) in [
        ("string", KeyKind::String, vec![("old", "two\nlines \"열\"")], vec!["two\nlines \"열\""]),
        ("json", KeyKind::Json, vec![("{\"a\":1}", "{\"a\": [2]}")], vec!["{\"a\":[2]}"]),
        (
            "hash",
            KeyKind::Hash,
            vec![("name|Ada", "name|Bea"), ("city|Seoul", "town|Seoul"), ("age|36", ""), ("", "new|1")],
            vec!["name | Bea", "new | 1", "town | Seoul"],
        ),
        (
            "list",
            KeyKind::List,
            vec![("1|b", ""), ("2|c", "2|see"), ("", "|last")],
            vec!["0 | a", "1 | see", "2 | b", "3 | last"],
        ),
        // Not even for a moment may the set be empty, as it would lose the time when it expires.
        ("set", KeyKind::Set, vec![("x", "z"), ("y", "")], vec!["z"]),
        (
            "sorted",
            KeyKind::SortedSet,
            vec![("low|1.5", "low|30"), ("high|20", "top|20")],
            vec!["low | 30", "top | 20"],
        ),
    ] {
        let changes = changes.into_iter().map(|(old, new)| change(kind, old, new)).collect();
        let edit = KeyEdit { key: key.into(), kind, changes };
        session.change_key(&edit).await.unwrap_or_else(|error| panic!("{key}: {error}"));
        let saved = session.browse(&Browse::Value { key: key.into(), kind }, Window::ALL).await.unwrap();
        let mut rows = text(&saved)[1..].to_vec();
        rows.sort();
        assert_eq!(rows, expected, "{key}");
    }
    for command in ["TTL string", "TTL json", "TTL set", "HTTL hash FIELDS 1 name"] {
        let rest = run(&mut session, command).await[1].parse::<u32>();
        assert!(rest.as_ref().is_ok_and(|rest| *rest > 900), "{command}: {rest:?}");
    }
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn saves_nothing_over_the_changes_of_others() {
    let mut session = with_keys(11, &["RPUSH queue first second third"]).await;
    let kind = KeyKind::List;
    let changes = vec![change(kind, "0|first", "0|FIRST"), change(kind, "2|third", "")];
    let edit = KeyEdit { key: "queue".into(), kind, changes };
    run(&mut connect(&source(11)).await, "LPOP queue").await;

    let error = session.change_key(&edit).await.unwrap_err();
    assert_eq!(error.message, "Nothing was saved: number 0 has changed since it was loaded. Reload to see it");
    assert_eq!(run(&mut session, "LRANGE queue 0 -1").await, ["value", "second", "third"]);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn deletes_keys_and_changes_when_they_expire() {
    let commands = ["SET a 1", "RPUSH \"two words\" x", "SET \"\\xff\\x00\" 1", "SET b 1 EX 50", "SET c 1", "SET d 1"];
    let mut session = with_keys(13, &commands).await;
    let name = |key: &[u8]| key.to_vec();
    session.execute(&key_commands::delete(&[name(b"a"), name(b"two words"), name(b"\xff\0")])).await.unwrap();
    session.execute(&key_commands::expire(&[name(b"b")], None)).await.unwrap();
    session.execute(&key_commands::expire(&[name(b"c"), name(b"d")], key_commands::parse_span("2h"))).await.unwrap();

    let left = text(&session.browse(&browse_keys("*", None), Window::ALL).await.unwrap());
    let left: BTreeSet<&str> = left[1..].iter().map(String::as_str).collect();
    assert_eq!(left, BTreeSet::from(["b | string | (nil)", "c | string | 7200", "d | string | 7200"]));
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn makes_renames_and_copies_keys() {
    let mut session = with_keys(16, &[]).await;
    let number = |text: &str| Value::Number(text.into());
    let word = |text: &str| Value::Text(text.into());
    for (kind, row, expected) in [
        (KeyKind::String, vec![word("two\nlines")], "two\nlines"),
        (KeyKind::Hash, vec![word("name"), word("Ada")], "name | Ada"),
        (KeyKind::List, vec![Value::Null, word("first")], "0 | first"),
        (KeyKind::Set, vec![word("x")], "x"),
        (KeyKind::SortedSet, vec![word("low"), number("1.5")], "low | 1.5"),
        (KeyKind::Json, vec![word("{\"a\": 1}")], "{\"a\":1}"),
        (KeyKind::Stream, vec![Value::Null, word("{\"b\": \"2\", \"a\": 1}")], "{\"b\":\"2\",\"a\":\"1\"}"),
    ] {
        let name = format!("new {}", kind.label());
        let new = NewKey { name: name.clone(), kind, row, expiry: key_commands::parse_span("1h") };
        session.make_key(name.as_bytes(), &new.commands().unwrap()).await.unwrap();
        let shown = session.browse(&Browse::Value { key: name.into(), kind }, Window::ALL).await.unwrap();
        assert!(text(&shown)[1].ends_with(expected), "{kind:?}: {:?}", text(&shown));
    }

    let rename = key_commands::rename(b"new Set", "tags");
    session.make_key(b"tags", &[rename]).await.unwrap();
    session.make_key(b"copy", &[key_commands::copy(b"tags", "copy")]).await.unwrap();
    // A name that is taken stays as it is.
    let error = session.make_key(b"copy", &[key_commands::rename(b"new Hash", "copy")]).await.unwrap_err();
    assert_eq!(error.message, "Nothing was saved: copy exists already");
    let found = text(&session.browse(&browse_keys("", Some(KeyKind::Set)), Window::ALL).await.unwrap());
    let found: BTreeSet<&str> = found[1..].iter().map(String::as_str).collect();
    assert_eq!(found, BTreeSet::from(["copy | set | 3600", "tags | set | 3600"]));
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn finds_the_folders_of_keys() {
    let fill = "EVAL \"for i = 1, 120000 do redis.call('SET', 'user:' .. i .. ':name', i) end\" 0";
    let mut session = with_keys(20, &[fill, "SET queue 1"]).await;
    let (mut all, mut next) = session.key_folders(None).await.unwrap();
    // These are too many for one step.
    assert!(next.is_some());
    while next.is_some() {
        let (found, rest) = session.key_folders(next).await.unwrap();
        all.merge(found);
        next = rest;
    }
    assert_eq!(all.folders.keys().collect::<Vec<_>>(), ["user"]);
    assert_eq!(all.folders["user"].folders.len(), 120_000);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn measures_the_memory_of_keys() {
    let fill = "EVAL \"for i = 1, 5000 do redis.call('SET', 'user:' .. i .. ':name', 'Ada', 'EX', 7200) end\" 0";
    let list = "EVAL \"for i = 1, 20000 do redis.call('RPUSH', 'jobs', 'a job with a name') end\" 0";
    let mut session = with_keys(26, &[fill, list, "SET plain 1"]).await;
    let first = session.key_memory(KeyMemory::default(), 1000).await.unwrap();
    assert!(!first.is_complete && first.all.keys < 5002 && first.total == 5002, "{:?}", first.all);

    let all = session.key_memory(first, u64::MAX).await.unwrap();
    assert!(all.is_complete && all.all.keys == 5002, "{:?}", all.all);
    let lists = MemoryList::ALL.map(|list| text(&list.table(&all)));
    assert!(lists[0][1].starts_with("jobs | list | ") && lists[0][1].ends_with(" | 20000 | (nil)"), "{}", lists[0][1]);
    let start = |list: &[String]| -> Vec<String> {
        list.iter().map(|line| line.split(" | ").take(2).collect::<Vec<_>>().join(" ")).collect()
    };
    assert_eq!(start(&lists[1]), ["name keys", "jobs 1", "user:*:name 5000", "plain 1"]);
    assert_eq!(start(&lists[2]), ["type keys", "list 1", "string 5001"]);
    assert_eq!(start(&lists[3]), ["expires keys", "Within a day 5000", "Never 2"]);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn tells_how_it_is_doing() {
    // The first one is slow enough for the list of slow commands.
    let slow = "EVAL \"for i = 1, 200000 do redis.call('SET', 'slow', i) end\" 0";
    let mut session = with_keys(22, &[slow]).await;
    let mut other = connect(&source(22)).await;
    let status = session.status().await.unwrap();
    let fact = |name: &str| status.facts.iter().find(|fact| fact.name == name).map(|fact| fact.measure.clone());
    assert!(matches!(fact("Keys"), Some(Measure::Count(keys)) if keys > 0), "{:?}", status.facts);
    assert!(matches!(fact("Clients"), Some(Measure::CountOf(1.., 10000))), "{:?}", status.facts);

    let mut lists = status.lists.into_iter().map(|list| list.rows.unwrap());
    let (clients, commands) = (lists.next().unwrap(), text(&lists.next().unwrap()));
    assert!(commands.iter().any(|command| command.contains("'slow'")), "{commands:?}");

    let is_other = |row: &&Vec<Value>| {
        text(&ResultSet { rows: vec![row.to_vec()], ..ResultSet::default() })[1].contains(" | client | 22 | ")
    };
    let found = clients.rows.iter().find(is_other).unwrap();
    let found = ListedSession::read(Engine::Redis, &clients.columns, |column| &found[column]).unwrap();
    assert_eq!(session.stop(&[found], Stop::Session).await.unwrap().count, 1);
    assert_eq!(other.query("PING", Window::ALL).await.unwrap_err().kind, ErrorKind::Connection);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn tells_about_a_key() {
    let mut session = with_keys(17, &["HSET user name Ada city Seoul", "SET text hello EX 90"]).await;
    let user = session.key_facts(b"user", KeyKind::Hash).await.unwrap();
    assert_eq!((user.length, user.expiry), (Some(2), None));
    assert!(user.memory.is_some_and(|bytes| bytes > 10));
    let text = session.key_facts(b"text", KeyKind::String).await.unwrap();
    assert_eq!((text.length, text.expiry), (Some(5), Some(90)));
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn adds_and_deletes_entries_of_a_stream() {
    let mut session = with_keys(18, &["XADD events 1-1 kind login", "XADD events 2-1 kind logout"]).await;
    let browse = Browse::Value { key: b"events".into(), kind: KeyKind::Stream };
    let entry = |id: Value, fields: &str| vec![id, Value::Text(fields.into())];
    let changes = vec![
        KeyChange { old: Some(entry(Value::Text("1-1".into()), "{\"kind\":\"login\"}")), new: None },
        KeyChange { old: None, new: Some(entry(Value::Null, "{\"kind\": \"view\", \"price\": 1.50}")) },
    ];
    session.change_key(&KeyEdit { key: b"events".into(), kind: KeyKind::Stream, changes }).await.unwrap();
    let shown = session.browse(&browse, Window::ALL).await.unwrap();
    // The newest comes first.
    let fields: Vec<_> = shown.rows.iter().map(|row| row[1].display().unwrap()).collect();
    assert_eq!(fields, [r#"{"kind":"view","price":"1.50"}"#, r#"{"kind":"logout"}"#]);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn exports_a_whole_value() {
    let fill = "EVAL 'for i = 1, 2500 do redis.call(\"RPUSH\", \"queue\", \"job \" .. i) end' 0";
    let mut session = with_keys(7, &[fill]).await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("queue.csv");
    let mut exporter = FileExporter::create(&path, FileFormat::Text(Format::Csv), Engine::Redis, "queue").unwrap();
    let queue = Browse::Value { key: b"queue".into(), kind: KeyKind::List };
    session.browse_into(&queue, Window::ALL, &mut exporter).await.unwrap();
    assert_eq!(exporter.finish().unwrap().count, 2500);

    let text = std::fs::read_to_string(&path).unwrap();
    let lines = text.lines().collect::<Vec<_>>();
    assert_eq!((lines[0], lines[1], lines[2500]), ("index,value", "0,job 1", "2499,job 2500"));
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn shows_replies_as_rows() {
    let mut session = with_keys(4, &["HSET hash name Ada city Seoul", "ZADD sorted 1.5 low 20 high"]).await;
    assert_eq!(run(&mut session, "HGETALL hash").await, ["field | value", "name | Ada", "city | Seoul"]);
    assert_eq!(run(&mut session, "ZRANGE sorted 0 -1 WITHSCORES").await, ["member | score", "low | 1.5", "high | 20"]);
    assert_eq!(run(&mut session, "HMGET hash city none").await, ["value", "Seoul", "(nil)"]);
    assert_eq!(run(&mut session, "INFO keyspace").await[1], "# Keyspace");
    assert_eq!(run(&mut session, r#"EVAL "return {1, {2, 'x'}}" 0"#).await, ["value", "1", r#"[2,"x"]"#]);

    assert_eq!(session.query("SET a 1", Window::ALL).await.unwrap().1, Finish::Done);
    let error = session.query("INCR hash", Window::ALL).await.unwrap_err();
    assert!(error.kind == ErrorKind::Query && error.message.starts_with("WRONGTYPE"), "{error}");
    // Its answer is not a reply, and nobody should wait for one.
    let error = session.query("UNSUBSCRIBE", Window::ALL).await.unwrap_err();
    assert!(error.message.ends_with("so a console cannot show it"), "{error}");
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn a_read_only_source_changes_nothing() {
    with_keys(5, &["SET a 1", "VADD vectors VALUES 2 1 1 item"]).await;
    let mut session = connect(&DataSource { read_only: true, ..source(5) }).await;
    // Only the server knows what the last one does.
    for command in ["GET a", "CONFIG GET databases", "VCARD vectors"] {
        run(&mut session, command).await;
    }
    for command in
        ["SET a 2", "config set maxmemory 0", "EVAL \"return 1\" 0", "VREM vectors item", "FT.CONFIG SET none 1"]
    {
        let error = session.query(command, Window::ALL).await.unwrap_err();
        assert!(error.message.ends_with("this data source is read-only"), "{command}: {error}");
    }
    assert_eq!(run(&mut session, "GET a").await, ["value", "1"]);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn cancels_a_command_that_waits() {
    let mut session = with_keys(6, &[]).await;
    let canceller = session.canceller();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        canceller.cancel().await.unwrap();
    });
    assert_eq!(session.query("BLPOP nothing 0", Window::ALL).await.unwrap_err().kind, ErrorKind::Cancelled);
    assert_eq!(run(&mut session, "ECHO again").await, ["value", "again"]);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn logs_in_again_after_the_server_has_forgotten_it() {
    let mut session = connect(&source(6)).await;
    for command in ["QUIT", "RESET"] {
        session.query(command, Window::ALL).await.unwrap();
        assert_eq!(run(&mut session, "ECHO again").await, ["value", "again"]);
    }
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn a_new_connection_goes_on_in_the_database_that_a_transaction_has_chosen() {
    let mut session = connect(&source(6)).await;
    for command in ["MULTI", "SELECT 7", "EXEC", "QUIT"] {
        session.query(command, Window::ALL).await.unwrap();
    }
    let client = run(&mut session, "CLIENT INFO").await;
    assert!(client[1].contains(" db=7 "), "{client:?}");
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn asks_for_a_missing_password() {
    let result = Session::connect(&source(0), &Credentials::default(), &Tunnels::default()).await;
    assert_eq!(result.err().unwrap().kind, ErrorKind::Auth);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn checks_certificates_of_the_user() {
    let folder = tempfile::tempdir().unwrap();
    let mut session = connect(&source(0)).await;
    let mut file = async |name: &str| {
        let path = folder.path().join(name);
        std::fs::write(&path, run(&mut session, &format!("GET /certs/{name}")).await[1..].join("\n")).unwrap();
        path.display().to_string()
    };
    let tls_files =
        TlsFiles { ca: file("ca.pem").await, certificate: file("client.pem").await, key: file("client.key").await };
    let source = DataSource { port: 56380, tls: TlsMode::VerifyFull, tls_files, ..source(0) };
    assert_eq!(run(&mut connect(&source).await, "PING").await, ["value", "PONG"]);
}

/// The server only finds out after it has saved what comes before.
#[test]
fn only_sends_scores_that_the_server_can_keep() {
    let edit = |score: &str| {
        let changes = vec![change(KeyKind::SortedSet, "low|1", &format!("low|{score}"))];
        KeyEdit { key: b"sorted".into(), kind: KeyKind::SortedSet, changes }.to_text().is_ok()
    };
    let scores = ["1e300", "-inf", "0", "0.0e5", "1e400", "1e-400", "nan", "one"];
    assert_eq!(scores.map(edit), [true, true, true, true, false, false, false, false]);
}

#[test]
fn completes_commands_with_their_second_word() {
    let labels = |text: &str| {
        let completion = complete(None, Wishes::default(), Engine::Redis, text, text.len());
        let labels = completion.candidates.into_iter().take(2).map(|candidate| candidate.label);
        (completion.replace, labels.collect::<Vec<_>>())
    };
    assert_eq!(labels("GET a\nhget"), (6..10, vec!["HGET".into(), "HGETALL".into()]));
    assert_eq!(labels("config g"), (0..8, vec!["CONFIG GET".into()]));
    assert_eq!(labels("GET a").1, Vec::<String>::new());
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn shows_and_changes_the_groups_of_a_stream() {
    let commands = [
        "XADD jobs 1-0 task mail",
        "XADD jobs 2-0 task print",
        "XADD jobs 3-0 task pack",
        "XGROUP CREATE jobs archive $",
        "XGROUP CREATE jobs workers 0",
        "XREADGROUP GROUP workers ada COUNT 2 STREAMS jobs >",
    ];
    let mut session = with_keys(23, &commands).await;
    let found = session.stream_groups(b"jobs", Some(b"workers")).await.unwrap();
    let names = "group | consumers | pending | last id | read | waiting";
    // The server cannot tell how much a group has read that started in the middle.
    assert_eq!(text(&found.groups)[0], names);
    assert_eq!(text(&found.groups)[2], "workers | 1 | 2 | 2-0 | 2 | 1");
    assert_eq!(text(&found.consumers), ["consumer | pending | idle seconds", "ada | 2 | 0"]);
    let names = "id | consumer | idle seconds | deliveries | fields";
    let first = r#"1-0 | ada | 0 | 1 | {"task":"mail"}"#;
    assert_eq!(text(&found.pending), [names, first, r#"2-0 | ada | 0 | 1 | {"task":"print"}"#]);

    let mut commands = stream_groups::acknowledge(b"jobs", b"workers", &["1-0".into()]);
    commands.extend(stream_groups::claim(b"jobs", b"workers", "bob smith", &["2-0".into()]));
    commands.extend(stream_groups::delete_consumers(b"jobs", b"workers", &[b"ada".to_vec()]));
    commands.push(stream_groups::move_to(b"jobs", b"workers", &Start::After("1-0".into())));
    commands.push(stream_groups::delete(b"jobs", b"archive"));
    commands.push(stream_groups::create(b"jobs", "late", &Start::New));
    session.execute(&commands).await.unwrap();
    let found = session.stream_groups(b"jobs", Some(b"workers")).await.unwrap();
    let groups: Vec<_> = found.groups.rows.iter().map(|row| [&row[0], &row[3]].map(|cell| cell.display())).collect();
    assert_eq!(groups, [["late", "3-0"], ["workers", "1-0"]].map(|row| row.map(|cell| Some(cell.to_owned()))));
    assert_eq!(text(&found.consumers)[1..], ["bob smith | 1 | 0"]);
    assert_eq!(text(&found.pending)[1..], [r#"2-0 | bob smith | 0 | 1 | {"task":"print"}"#]);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn listens_to_channels() {
    let mut listener = connect(&source(27)).await;
    let (sender, mut heard) = tokio::sync::mpsc::unbounded_channel();
    let chosen = channels::typed_name(b"test:user[1]");
    let names = channels::read_names(&format!(r#""my news" test:orders:* {chosen}"#)).unwrap();
    let listening = tokio::spawn(async move { listener.listen(&names, |heard| _ = sender.send(heard)).await });
    for _ in 0..3 {
        assert_eq!(heard.recv().await, Some(Heard::Subscribed));
    }

    let mut session = connect(&source(27)).await;
    assert!(text(&session.channels().await.unwrap()).contains(&"my news | 1".to_owned()));
    assert_eq!(session.publish(b"my news", "hello").await.unwrap(), 1);
    assert_eq!(session.publish(b"test:orders:new", "7").await.unwrap(), 1);
    assert_eq!(session.publish(b"test:user[1]", "hi").await.unwrap(), 1);
    for (channel, text) in [("my news", "hello"), ("test:orders:new", "7"), ("test:user[1]", "hi")] {
        let Some(Heard::Message(message)) = heard.recv().await else { panic!("no message") };
        assert_eq!([message.channel, message.text], [channel, text].map(|text| Value::Text(text.into())));
    }

    listening.abort();
    assert!(listening.await.unwrap_err().is_cancelled());
    // The server notices the closed connection a moment later.
    while session.publish(b"my news", "again").await.unwrap() > 0 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let mut session = connect(&DataSource { read_only: true, ..source(27) }).await;
    let error = session.publish(b"my news", "hello").await.unwrap_err();
    assert!(error.message.ends_with("this data source is read-only"), "{error}");
}

async fn read(reader: &mut Reader, sql: &str, limit: usize, time: Duration) -> ripgrip_db::Result<Vec<ResultSet>> {
    let mut rows = Collector::new(Window::first(limit));
    reader.read(sql, limit, &mut rows, time).await?;
    Ok(rows.results)
}

/// What an AI tool may do.
#[tokio::test]
#[ignore = "needs docker compose up"]
async fn a_reader_reads_and_changes_nothing() {
    let time = Duration::from_secs(20);
    let mut own = with_keys(30, &["SET a 1", "RPUSH list x y"]).await;
    let source = DataSource { read_only: true, ..source(30) };
    let mut reader = Reader::new(connect(&source).await).unwrap();
    assert_eq!(read(&mut reader, "LRANGE list 0 -1", 1, time).await.unwrap()[0].rows.len(), 1);
    let refused = ["SET a 2", "DEL a", "KEYS *", "CONFIG GET *", "EVAL_RO 'return 1' 0", "SELECT 0", "GET a\nDEL a"];
    for command in refused {
        read(&mut reader, command, 100, time).await.expect_err(command);
    }
    assert_eq!(run(&mut own, "GET a").await[1], "1");
}
