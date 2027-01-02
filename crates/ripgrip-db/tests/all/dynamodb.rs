//! What the app does with DynamoDB, whose items only share their key.
//!
//! The server tests need `docker compose up -d --wait` and run with
//! `cargo test -p ripgrip-db -- --include-ignored`.

use std::time::Duration;

use aws_sdk_dynamodb::{
    Client,
    config::{BehaviorVersion, Credentials as Key, Region},
    types::{
        AttributeDefinition, BillingMode, GlobalSecondaryIndex, KeySchemaElement, KeyType, Projection, ProjectionType,
        ScalarAttributeType,
    },
};
use ripgrip_db::{
    Collector, Credentials, DataSource, DbError, DbObject, Engine, ErrorKind, Finish, ObjectKind, Reader, ResultSet,
    Session, Submitted, TableKind, Tunnels, Value, Window,
    complete::{Wishes, complete},
    condition::conditions,
    edit::{
        EditTarget, Edits, LoadedCell, LoadedCells, LoadedRow, NewValue, OutdatedCell, RowChange, RowKey, read_cell,
        table_query,
    },
    export::{FileExporter, FileFormat, Format},
    status::Measure,
    template::{Statement, statement},
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{TcpListener, TcpStream},
};

const URL: &str = "http://127.0.0.1:58000";

/// The server keeps the tables of each access key apart, so every test has one of its own.
fn source(key: &str) -> DataSource {
    let (host, user, database) = (URL.into(), key.into(), "eu-west-1".into());
    DataSource { host, user, database, ..DataSource::new(Engine::DynamoDb) }
}

async fn connect(source: &DataSource) -> Session {
    let credentials = Credentials { password: Some("secret".into()), ..Credentials::default() };
    Session::connect(source, &credentials, &Tunnels::default()).await.unwrap()
}

/// Starts with nothing but an empty table `music-shop`, which has the key `Artist` and `Year` and
/// an index for `Genre`.
async fn with_table(key: &str) -> Session {
    let settings = aws_sdk_dynamodb::Config::builder()
        .behavior_version(BehaviorVersion::latest())
        .http_client(aws_smithy_http_client::Builder::new().build_http())
        .region(Region::new("eu-west-1"))
        .endpoint_url(URL)
        .credentials_provider(Key::new(key, "secret", None, None, "test"))
        .build();
    let client = Client::from_conf(settings);
    let _ = client.delete_table().table_name("music-shop").send().await;
    let attribute =
        |name: &str, kind| AttributeDefinition::builder().attribute_name(name).attribute_type(kind).build().unwrap();
    let part = |name: &str, kind| KeySchemaElement::builder().attribute_name(name).key_type(kind).build().unwrap();
    let index = GlobalSecondaryIndex::builder()
        .index_name("by-genre")
        .key_schema(part("Genre", KeyType::Hash))
        .projection(Projection::builder().projection_type(ProjectionType::KeysOnly).build());
    client
        .create_table()
        .table_name("music-shop")
        .attribute_definitions(attribute("Genre", ScalarAttributeType::S))
        .attribute_definitions(attribute("Year", ScalarAttributeType::N))
        .attribute_definitions(attribute("Artist", ScalarAttributeType::S))
        .key_schema(part("Artist", KeyType::Hash))
        .key_schema(part("Year", KeyType::Range))
        .global_secondary_indexes(index.build().unwrap())
        .billing_mode(BillingMode::PayPerRequest)
        .send()
        .await
        .unwrap();
    connect(&source(key)).await
}

async fn run(session: &mut Session, sql: &str) -> Finish {
    session.query(sql, Window::ALL).await.unwrap_or_else(|error| panic!("{error}\n{sql}")).1
}

async fn rows(session: &mut Session, sql: &str, window: Window) -> ResultSet {
    let (results, _) = session.query(sql, window).await.unwrap_or_else(|error| panic!("{error}\n{sql}"));
    results.into_iter().next().expect("a result")
}

/// Submits statements that write over nothing that was loaded.
async fn apply(session: &mut Session, statements: &[String]) -> Result<Submitted, DbError> {
    session.submit(&Edits { statements: statements.to_vec(), over: None }, None).await
}

/// A line per row, with the names and types of the columns first.
fn text(result: &ResultSet) -> Vec<String> {
    let cell = |value: &Value| value.display().unwrap_or("(nil)".into());
    let names = result.columns.iter().map(|column| format!("{} {}", column.name, column.type_name).trim().to_owned());
    let rows = result.rows.iter().map(|row| row.iter().map(cell).collect::<Vec<_>>().join(" | "));
    std::iter::once(names.collect::<Vec<_>>().join(" | ")).chain(rows).collect()
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn shows_items_with_different_attributes() {
    let mut session = with_table("items").await;
    for item in [
        "{'Artist':'Ada','Year':1999,'Genre':'jazz','sold':12345678901234567890.5,'live':true}",
        "{'Artist':'Ada','Year':2001,'info':{'tags':['a',1],'by':'it''s'},'labels':<<'x'>>,'sold':'none','gone':NULL}",
    ] {
        assert_eq!(run(&mut session, &format!("INSERT INTO \"music-shop\" VALUE {item}")).await, Finish::Done);
    }
    let sql = table_query(Engine::DynamoDb, "eu-west-1", "music-shop", "Artist = 'Ada' -- only hers", "\"Year\" DESC");
    let shown = text(&rows(&mut session, &sql, Window::first(10)).await);
    assert_eq!(
        shown,
        [
            "Artist string | Year number | Genre string | gone null | info map | labels set | live boolean | sold",
            "Ada | 2001 | (nil) | (nil) | {\"by\":\"it's\",\"tags\":[\"a\",1]} | <<\"x\">> | (nil) | none",
            "Ada | 1999 | jazz | (nil) | (nil) | (nil) | true | 12345678901234567890.5",
        ]
    );
    let chosen = "SELECT sold, \"Year\", info.\"by\" FROM \"music-shop\" WHERE Artist = 'Ada' AND \"Year\" = 2001";
    assert_eq!(
        text(&rows(&mut session, chosen, Window::ALL).await),
        ["sold string | Year number | by string", "none | 2001 | it's"]
    );

    run(&mut session, "UPDATE \"music-shop\" SET \"copy\" = \"Artist\" WHERE Artist = 'Ada' AND \"Year\" = 1999").await;
    let copied = "SELECT Artist FROM \"music-shop\" WHERE \"copy\" = 'Ada'";
    assert_eq!(rows(&mut session, copied, Window::ALL).await.rows.len(), 1);

    let old = "DELETE FROM \"music-shop\" WHERE Artist = 'Ada' AND \"Year\" = 1999 RETURNING ALL OLD *";
    assert_eq!(rows(&mut session, old, Window::ALL).await.rows.len(), 1);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn saves_edited_items_together() {
    let mut session = with_table("edits").await;
    for item in [
        "{'Artist':'Ada','Year':1999,'Genre':'jazz','sold':12,'info':{'by':'me','codes':<<1,2>>}}",
        "{'Artist':'Ben','Year':2001,'notes':'short'}",
        "{'Artist':'Cleo','Year':2002}",
    ] {
        run(&mut session, &format!("INSERT INTO \"music-shop\" VALUE {item}")).await;
    }
    let sql = table_query(Engine::DynamoDb, "", "music-shop", "", "");
    let loaded = rows(&mut session, &sql, Window::ALL).await;
    let names: Vec<&str> = loaded.columns.iter().map(|column| column.name.as_str()).collect();
    assert_eq!(names, ["Artist", "Year", "Genre", "info", "notes", "sold"]);
    let info = session.introspect().await.unwrap().schemas[0].tables[0].columns.clone();
    let row = |artist: &str| loaded.rows.iter().find(|row| row[0].display().unwrap() == artist).unwrap();
    let key = |artist: &str| RowKey::new(info.iter().zip(row(artist)));
    let new = |column: usize, artist: &str, text: &str| {
        let value = read_cell(text, &loaded.columns[column], Some(&row(artist)[column]));
        (names[column].to_owned(), NewValue::Value(value))
    };
    let target = EditTarget { engine: Engine::DynamoDb, schema: "eu-west-1".into(), table: "music-shop".into() };

    // More than DynamoDB reads of a statement.
    let long = "it's long ".repeat(2000);
    let changes = [
        RowChange::Delete { key: key("Cleo") },
        RowChange::Update {
            key: key("Ada"),
            set: vec![
                ("Genre".into(), NewValue::Value(Value::Null)),
                new(3, "Ada", "{\n  \"by\": \"you\",\n  \"codes\": <<3>>, \"live\": [true, null, -1.50]\n}"),
                new(5, "Ada", "12345678901234567890.5"),
            ],
        },
        RowChange::Update { key: key("Ben"), set: vec![new(4, "Ben", &long)] },
        RowChange::Insert {
            values: vec![
                ("Artist".into(), NewValue::Value(Value::Text("Dan".into()))),
                ("Year".into(), NewValue::Value(Value::Number("2020".into()))),
                ("Genre".into(), NewValue::Value(Value::Null)),
                ("cover".into(), NewValue::Value(Value::Bytes(vec![0, 255]))),
            ],
            sets_identity: false,
        },
    ];
    let mut statements: Vec<String> = changes.iter().map(|change| change.to_sql(&target)).collect();
    apply(&mut session, &statements).await.unwrap();
    let saved = rows(&mut session, &sql, Window::ALL).await;
    let mut shown = text(&saved).into_iter().map(|row| row.replace(&long, "<long>")).collect::<Vec<_>>();
    shown[1..].sort();
    assert_eq!(
        shown,
        [
            "Artist string | Year number | cover binary | info map | notes string | sold number",
            "Ada | 1999 | (nil) | {\"by\":\"you\",\"codes\":<<3>>,\"live\":[true,null,-1.50]} | (nil) | 12345678901234567890.5",
            "Ben | 2001 | (nil) | (nil) | <long> | (nil)",
            "Dan | 2020 | 0x00ff | (nil) | (nil) | (nil)",
        ]
    );

    // What the menu of a cell offers finds the row, also for bytes and for more than fits into a statement.
    for column in [2, 4] {
        let row = saved.rows.iter().find(|row| row[column] != Value::Null).unwrap();
        let condition = &conditions(Engine::DynamoDb, &saved.columns[column], &row[column])[0];
        let sql = table_query(Engine::DynamoDb, "", "music-shop", condition, "");
        let found = rows(&mut session, &sql, Window::ALL).await;
        assert_eq!((found.rows.len(), &found.rows[0][0]), (1, &row[0]));
    }

    // Cleo is gone now, so none of this may be saved.
    statements = [("Ada", "blues"), ("Cleo", "blues")]
        .map(|(artist, genre)| RowChange::Update { key: key(artist), set: vec![new(2, artist, genre)] }.to_sql(&target))
        .to_vec();
    let error = apply(&mut session, &statements).await.unwrap_err();
    assert_eq!(error.message, format!("Nothing was saved: this item does not exist any more\n{}", statements[1]));
    assert_eq!(rows(&mut session, &sql, Window::ALL).await.rows, saved.rows);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn tells_which_attributes_others_have_changed() {
    let mut session = with_table("outdated").await;
    let items = [
        "{'Artist': 'Ada', 'Year': 1, 'sold': 1.50, 'info': {'z': 1, 'b': [true, null], 'a': <<'x', 'y'>>}, 'note': 'x'}",
        "{'Artist': 'Ben', 'Year': 2, 'sold': 'many', 'live': true, 'note': 'y'}",
    ];
    for item in items {
        run(&mut session, &format!("INSERT INTO \"music-shop\" VALUE {item}")).await;
    }
    let loaded = rows(&mut session, "SELECT * FROM \"music-shop\"", Window::ALL).await;
    let info = session.introspect().await.unwrap().schemas[0].tables[0].columns.clone();
    let row = |(row, values): (usize, &Vec<Value>)| {
        let cells = loaded.columns.iter().zip(values).enumerate().skip(2).map(|(place, (column, value))| LoadedCell {
            place: (row, place),
            name: column.name.clone(),
            column: column.clone(),
            value: value.clone(),
            new: Some(Value::Text("mine".into())),
        });
        LoadedRow { key: RowKey::new(info.iter().zip(values)), cells: cells.collect() }
    };
    let rows = loaded.rows.iter().enumerate().map(row).collect();
    let target = EditTarget { engine: Engine::DynamoDb, schema: "eu-west-1".into(), table: "music-shop".into() };
    let edits = Edits { statements: Vec::new(), over: Some(LoadedCells { target, rows }) };
    let find = async |session: &mut Session| match session.submit(&edits, None).await {
        Ok(Submitted::Outdated(cells)) => cells,
        // There is nothing to save.
        _ => Vec::new(),
    };
    assert_eq!(find(&mut session).await, []);

    let change = "UPDATE \"music-shop\" SET sold = 2 REMOVE note WHERE Artist = 'Ben' AND \"Year\" = 2";
    run(&mut session, change).await;
    let ben = loaded.rows.iter().position(|row| row[0] == Value::Text("Ben".into())).unwrap();
    let place = |name: &str| (ben, loaded.columns.iter().position(|column| column.name == name).unwrap());
    let mut changed = find(&mut session).await;
    changed.sort_by_key(|cell| cell.now == Value::Null);
    let expected = [("sold", Value::Number("2".into())), ("note", Value::Null)];
    assert_eq!(changed, expected.map(|(name, now)| OutdatedCell { place: place(name), now }));
}

/// Stands in front of the server, and hangs up in place of the answer to each `UPDATE`.
async fn address_that_loses_answers() -> String {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let (mut client, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut server = TcpStream::connect(URL.trim_start_matches("http://")).await.unwrap();
                let mut bytes = vec![0; 65536];
                while let Ok(length @ 1..) = client.read(&mut bytes).await {
                    server.write_all(&bytes[..length]).await.unwrap();
                    let is_change = String::from_utf8_lossy(&bytes[..length]).contains("UPDATE");
                    let length = server.read(&mut bytes).await.unwrap();
                    if is_change {
                        break;
                    }
                    client.write_all(&bytes[..length]).await.unwrap();
                }
            });
        }
    });
    address
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn a_change_counts_once_when_its_answer_gets_lost() {
    let mut session = with_table("lost").await;
    run(&mut session, "INSERT INTO \"music-shop\" VALUE {'Artist':'Ada','Year':1,'sold':1}").await;
    let host = address_that_loses_answers().await;
    let mut far = connect(&DataSource { host, ..source("lost") }).await;
    let change = "UPDATE \"music-shop\" SET sold = sold + 1 WHERE Artist = 'Ada' AND \"Year\" = 1";
    let of_console = far.query(change, Window::ALL).await.unwrap_err();
    let of_submit = apply(&mut far, &[change.to_owned()]).await.unwrap_err();
    for error in [of_console, of_submit] {
        assert_eq!(error.kind, ErrorKind::Connection);
        assert!(error.message.contains("may already be saved"), "{error}");
    }
    let sold = rows(&mut session, "SELECT sold FROM \"music-shop\"", Window::ALL).await;
    assert_eq!(text(&sold), ["sold number", "3"]);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn goes_through_items_page_by_page() {
    let mut session = with_table("pages").await;
    for year in 0..25 {
        let genre = if year % 2 == 0 { "even" } else { "odd" };
        let item = format!("{{'Artist':'Ada','Year':{year},'Genre':'{genre}'}}");
        run(&mut session, &format!("INSERT INTO \"music-shop\" VALUE {item}")).await;
    }
    for (filter, expected) in [("", 25), ("Genre = 'odd'", 12)] {
        let sql = table_query(Engine::DynamoDb, "", "music-shop", filter, "");
        let (mut years, mut offset) = (Vec::new(), 0);
        loop {
            let page = rows(&mut session, &sql, Window { offset, limit: Some(5) }).await;
            years.extend(page.rows.iter().map(|row| row[1].display().unwrap().parse::<u32>().unwrap()));
            offset += page.rows.len();
            if !page.has_more {
                break;
            }
            assert_eq!(page.rows.len(), 5);
        }
        assert_eq!(years.len(), expected);
        assert!(years.is_sorted_by(|a, b| a < b), "{years:?}");
    }
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn exports_all_attributes() {
    let mut session = with_table("export").await;
    run(&mut session, "INSERT INTO \"music-shop\" VALUE {'Artist':'Ada','Year':1}").await;
    run(&mut session, "INSERT INTO \"music-shop\" VALUE {'Artist':'Ada','Year':2,'late':'yes'}").await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("music.csv");
    let mut exporter = FileExporter::create(&path, FileFormat::Text(Format::Csv), Engine::DynamoDb, "music").unwrap();
    session.run("SELECT * FROM \"music-shop\"", Window::ALL, &mut exporter).await.unwrap();
    exporter.finish().unwrap();
    assert_eq!(std::fs::read_to_string(path).unwrap(), "Artist,Year,late\nAda,1,\nAda,2,yes\n");
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn reads_the_keys_and_indexes_of_tables() {
    let mut session = with_table("catalog").await;
    let catalog = session.introspect().await.unwrap();
    let (schema, table) = catalog.table(None, "music-shop").unwrap();
    assert_eq!(schema.name, "eu-west-1");
    let columns = table.columns.iter().map(|c| (c.name.as_str(), c.type_name.as_str(), c.primary_key));
    let expected = [("Artist", "string", true), ("Year", "number", true), ("Genre", "string", false)];
    assert_eq!(columns.collect::<Vec<_>>(), expected);
    assert_eq!(
        (table.indexes[0].name.as_str(), &table.indexes[0].columns[..]),
        ("by-genre", &["Genre".to_owned()][..])
    );

    let object =
        DbObject { schema: schema.name.clone(), name: "music-shop".into(), kind: ObjectKind::Table(TableKind::Table) };
    let definition: serde_json::Value = serde_json::from_str(&session.ddl(&object).await.unwrap()).unwrap();
    assert_eq!(definition["GlobalSecondaryIndexes"][0]["Projection"]["ProjectionType"], "KEYS_ONLY");
    assert_eq!(definition["BillingMode"], "PAY_PER_REQUEST");

    let completion = complete(Some(&catalog), Wishes::default(), Engine::DynamoDb, "SELECT * FROM mus", 17);
    assert_eq!(completion.candidates[0].insert, "\"music-shop\"");
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn writes_statements_for_a_table() {
    let mut session = with_table("statements").await;
    let catalog = session.introspect().await.unwrap();
    let (schema, table) = catalog.table(None, "music-shop").unwrap();
    let write = |kind| {
        let sql = statement(Engine::DynamoDb, Some(&catalog), &schema.name, table, kind).unwrap();
        sql.replace("'Artist': ''", "'Artist': 'Nina'").replace("\"Artist\" = ''", "\"Artist\" = 'Nina'")
    };
    run(&mut session, &write(Statement::Insert).replace("'Genre': ''", "'Genre': 'Soul'")).await;
    run(&mut session, &write(Statement::Update).replace("\"Genre\" = ''", "\"Genre\" = 'Jazz'")).await;
    let found = rows(&mut session, &write(Statement::Select), Window::ALL).await;
    let row = found.rows[0].iter().map(|value| value.display().unwrap()).collect::<Vec<_>>();
    assert_eq!(row, ["Nina", "0", "Jazz"]);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn tells_how_its_tables_are_doing() {
    let mut session = with_table("status").await;
    run(&mut session, "INSERT INTO \"music-shop\" VALUE {'Artist':'Ada','Year':1,'Genre':'jazz'}").await;
    let status = session.status().await.unwrap();
    let fact = |name: &str| status.facts.iter().find(|fact| fact.name == name).map(|fact| fact.measure.clone());
    assert_eq!(fact("Region"), Some(Measure::Text("eu-west-1".into())));
    assert_eq!(fact("Items"), Some(Measure::Count(1)));

    let list = |index: usize| {
        let rows = status.lists[index].rows.as_ref().unwrap();
        let names: Vec<&str> = rows.columns.iter().map(|column| column.name.as_str()).collect();
        let cells = rows.rows[0].iter().map(|value| value.display().unwrap_or_default()).collect::<Vec<_>>();
        (names.join(" | "), cells.join(" | "))
    };
    let (names, cells) = list(0);
    assert_eq!(
        names,
        "table | status | key | items | bytes | billing | read units | write units | class | stream | protected"
    );
    assert!(cells.starts_with("music-shop | ACTIVE | Artist, Year | 1 | "), "{cells}");
    assert!(cells.contains(" | on demand |  |  | STANDARD"), "{cells}");
    let (names, cells) = list(1);
    assert_eq!(names, "table | index | kind | key | attributes | status | items | bytes | read units | write units");
    assert!(cells.starts_with("music-shop | by-genre | global | Genre | keys | ACTIVE | 1 | "), "{cells}");
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn a_read_only_source_changes_nothing() {
    with_table("reader").await;
    let mut session = connect(&DataSource { read_only: true, ..source("reader") }).await;
    let insert = "/* SELECT */ INSERT INTO \"music-shop\" VALUE {'Artist':'Ada','Year':1}";
    assert_eq!(session.query(insert, Window::ALL).await.unwrap_err().kind, ErrorKind::Query);
    assert_eq!(rows(&mut session, "SELECT * FROM \"music-shop\"", Window::ALL).await.rows.len(), 0);
}

#[tokio::test]
async fn asks_for_the_secret_of_an_access_key() {
    let error = Session::connect(&source("x"), &Credentials::default(), &Tunnels::default()).await.err().unwrap();
    assert_eq!(error.kind, ErrorKind::Auth);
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
    let mut own = with_table("robot").await;
    run(&mut own, r#"INSERT INTO "music-shop" VALUE {'Artist': 'Ada', 'Year': 1}"#).await;
    let source = DataSource { read_only: true, ..source("robot") };
    let mut reader = Reader::new(connect(&source).await).unwrap();
    let sql = r#"SELECT * FROM "music-shop""#;
    assert_eq!(read(&mut reader, sql, 100, time).await.unwrap()[0].rows.len(), 1);
    let refused = r#"DELETE FROM "music-shop" WHERE Artist = 'Ada' AND "Year" = 1"#;
    read(&mut reader, refused, 100, time).await.unwrap_err();
    assert_eq!(rows(&mut own, sql, Window::ALL).await.rows.len(), 1);
}
