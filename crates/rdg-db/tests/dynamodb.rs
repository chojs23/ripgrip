//! What the app does with DynamoDB, whose items only share their key.
//!
//! The server tests need `docker compose up -d --wait` and run with
//! `cargo test -p rdg-db -- --include-ignored`.

use aws_sdk_dynamodb::{
    Client,
    config::{BehaviorVersion, Credentials as Key, Region},
    types::{
        AttributeDefinition, BillingMode, GlobalSecondaryIndex, KeySchemaElement, KeyType, Projection, ProjectionType,
        ScalarAttributeType,
    },
};
use rdg_db::{
    Credentials, DataSource, DbObject, Engine, ErrorKind, Finish, ObjectKind, ResultSet, Session, TableKind, Tunnels,
    Value, Window,
    complete::complete,
    edit::table_query,
    export::{FileExporter, FileFormat, Format},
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
            "Ada | 2001 | (nil) | (nil) | {\"by\":\"it's\",\"tags\":[\"a\",1]} | [\"x\"] | (nil) | none",
            "Ada | 1999 | jazz | (nil) | (nil) | (nil) | true | 12345678901234567890.5",
        ]
    );
    let chosen = "SELECT sold, \"Year\", info.\"by\" FROM \"music-shop\" WHERE Artist = 'Ada' AND \"Year\" = 2001";
    assert_eq!(
        text(&rows(&mut session, chosen, Window::ALL).await),
        ["sold string | Year number | by string", "none | 2001 | it's"]
    );

    let old = "DELETE FROM \"music-shop\" WHERE Artist = 'Ada' AND \"Year\" = 1999 RETURNING ALL OLD *";
    assert_eq!(rows(&mut session, old, Window::ALL).await.rows.len(), 1);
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

    let completion = complete(Some(&catalog), Engine::DynamoDb, "SELECT * FROM mus", 17);
    assert_eq!(completion.candidates[0].insert, "\"music-shop\"");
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
