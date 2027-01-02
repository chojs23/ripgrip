//! What the app does with MongoDB, whose documents have types of their own.
//!
//! The tests need `docker compose up -d --wait` and run with
//! `cargo test -p ripgrip-db -- --include-ignored`.

use std::time::{Duration, Instant};

use ripgrip_db::{
    Collector, Credentials, DataSource, DbError, DbObject, Engine, ErrorKind, Finish, MongoLogin, MongoOptions,
    ObjectKind, Reader, ReadsFrom, ResultSet, Session, Submitted, TableKind, TlsMode, Tunnels, Value, Wanted, Window,
    change,
    complete::{Wishes, complete},
    condition::{both, conditions},
    documents::{Content, DocumentImport, Empty, Field, json_documents},
    edit::{
        EditTarget, Edits, LoadedCell, LoadedCells, LoadedRow, NewValue, OutdatedCell, RowChange, RowKey, count_query,
        exact, order_by, read_cell, table_query,
    },
    export::{FileExporter, FileFormat, Format},
    guess,
    records::Preview,
    status::{ListedSession, Measure, Stop},
    summary::{Details, Subject},
    template::{Statement, statement},
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

fn source(database: &str) -> DataSource {
    let (user, database) = ("root".into(), database.into());
    DataSource { host: "127.0.0.1".into(), port: 57017, user, database, ..DataSource::new(Engine::MongoDb) }
}

async fn connect(source: &DataSource) -> Session {
    let credentials = Credentials { password: Some("ripgrip".into()), ..Credentials::default() };
    Session::connect(source, &credentials, &Tunnels::default()).await.unwrap()
}

/// Starts with a new database. Each test has one of its own.
async fn with_documents(database: &str, documents: &str) -> Session {
    let mut session = connect(&source(database)).await;
    run(&mut session, "db.dropDatabase()").await;
    if !documents.is_empty() {
        run(&mut session, &format!("db.orders.insertMany([{documents}])")).await;
    }
    session
}

async fn run(session: &mut Session, text: &str) -> Vec<ResultSet> {
    session.query(text, Window::ALL).await.unwrap_or_else(|error| panic!("{error}\n{text}")).0
}

async fn rows(session: &mut Session, text: &str, window: Window) -> ResultSet {
    let (results, _) = session.query(text, window).await.unwrap_or_else(|error| panic!("{error}\n{text}"));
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
async fn shows_documents_with_different_fields() {
    let documents = r#"
        {_id: 1, status: "new", total: NumberDecimal("12.50"), placed: ISODate("2026-01-02T03:04:05Z"), n: 1},
        {_id: 2, status: "paid", items: [{sku: "a'b", n: 2}], total: NumberDecimal("7"), n: "many"},
        {_id: 3, status: "new", ref: ObjectId("65a1b2c3d4e5f60718293a4b"), big: NumberLong("9007199254740993"), gone: null}"#;
    let mut session = with_documents("docs", documents).await;
    let sql = table_query(Engine::MongoDb, "docs", "orders", "total: {$gt: 0}", "total: -1");
    assert_eq!(
        text(&rows(&mut session, &sql, Window::first(10)).await),
        [
            "_id int | status string | total decimal | placed date | n | items array",
            "1 | new | 12.50 | 2026-01-02T03:04:05Z | 1 | (nil)",
            "2 | paid | 7 | (nil) | many | [{\"sku\":\"a'b\",\"n\":2}]",
        ]
    );
    assert_eq!(
        text(&rows(&mut session, "db.orders.find({_id: 3}, {_id: 0, status: 0})", Window::ALL).await),
        ["ref objectId | big long | gone null", "65a1b2c3d4e5f60718293a4b | 9007199254740993 | (nil)"]
    );
    let grouped = "db.orders.aggregate([{$group: {_id: '$status', n: {$sum: 1}}}, {$sort: {_id: 1}}])";
    assert_eq!(text(&rows(&mut session, grouped, Window::ALL).await), ["_id string | n int", "new | 2", "paid | 1"]);

    // What the menu of a cell offers finds the row of that cell.
    let all = rows(&mut session, "db.orders.find()", Window::ALL).await;
    for (column, info) in all.columns.iter().enumerate() {
        for row in &all.rows {
            // For a whole document, it only offers whether there is one.
            let offered = conditions(Engine::MongoDb, info, &row[column]);
            let is_document = matches!(row[column], Value::Document(_));
            let condition = if is_document { offered.last() } else { offered.first() }.unwrap();
            let filter = both(Engine::MongoDb, "_id: {$gt: 0}", condition);
            let query = table_query(Engine::MongoDb, "docs", "orders", &filter, "");
            let found = rows(&mut session, &query, Window::ALL).await;
            assert!(found.rows.iter().any(|other| other[0] == row[0]), "{filter}: {:?}", text(&found));
        }
    }
    let count = count_query(Engine::MongoDb, "docs", "orders", "status: 'new'");
    assert_eq!(rows(&mut session, &count, Window::ALL).await.rows[0][0].display().unwrap(), "2");
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn saves_edited_documents_with_their_types() {
    let documents = r#"
        {_id: ObjectId("65a1b2c3d4e5f60718293a4b"), total: NumberDecimal("1.5"), at: ISODate("2026-01-02T03:04:05.678Z"),
         n: NumberLong(1), info: {by: "me", codes: [NumberLong(1), 2.5]}, "a b": "x"},
        {_id: ObjectId("65a1b2c3d4e5f60718293a4c"), total: NumberDecimal("2.5"), at: ISODate("2026-01-03T00:00:00Z"),
         n: NumberLong(2), info: null},
        {_id: ObjectId("65a1b2c3d4e5f60718293a4d"), n: NumberLong(3)}"#;
    let mut session = with_documents("edits", documents).await;
    let sql = table_query(Engine::MongoDb, "edits", "orders", "", "_id: 1");
    let loaded = rows(&mut session, &sql, Window::ALL).await;
    let names: Vec<&str> = loaded.columns.iter().map(|column| column.name.as_str()).collect();
    assert_eq!(names, ["_id", "total", "at", "n", "info", "a b"]);
    let catalog = session.introspect().await.unwrap();
    let info = &catalog.table(Some("edits"), "orders").unwrap().1.columns;
    let value = |row: usize, column: usize, typed: &str| {
        let old = row.checked_sub(1).map(|row| &loaded.rows[row][column]);
        let typed = read_cell(typed, &loaded.columns[column], old);
        (names[column].to_owned(), NewValue::Value(exact(Engine::MongoDb, &loaded.columns[column], old, &typed)))
    };
    let key = |row: usize| {
        let cells = &loaded.rows[row - 1];
        let id = exact(Engine::MongoDb, &loaded.columns[0], Some(&cells[0]), &cells[0]);
        RowKey::new(info.iter().zip([&id]))
    };
    let target = EditTarget { engine: Engine::MongoDb, schema: "edits".into(), table: "orders".into() };
    let changes = [
        RowChange::Delete { key: key(3) },
        RowChange::Update {
            key: key(1),
            set: vec![
                value(1, 1, "99999999999999999999.10"),
                value(1, 2, "2026-07-01 12:00"),
                value(1, 3, "9007199254740993"),
                value(1, 4, r#"{by: "it's you", codes: [NumberLong(7)], live: true}"#),
                value(1, 5, "두 단어"),
            ],
        },
        RowChange::Insert { values: vec![value(0, 1, "3"), value(0, 3, "4")], sets_identity: false },
    ];
    let statements: Vec<String> = changes.iter().map(|change| change.to_sql(&target)).collect();
    apply(&mut session, &statements).await.unwrap();
    let types = "db.orders.aggregate([{$sort: {_id: 1}}, {$project: {_id: {$type: '$_id'}, total: {$type: '$total'}, \
                 at: {$type: '$at'}, n: {$type: '$n'}, code: {$type: {$first: '$info.codes'}}}}])";
    let saved = text(&rows(&mut session, &sql, Window::ALL).await);
    assert_eq!(
        saved[1..3],
        [
            "65a1b2c3d4e5f60718293a4b | 99999999999999999999.10 | 2026-07-01T12:00:00Z | 9007199254740993 | \
             {\"by\":\"it's you\",\"codes\":[NumberLong(\"7\")],\"live\":true} | 두 단어",
            "65a1b2c3d4e5f60718293a4c | 2.5 | 2026-01-03T00:00:00Z | 2 | (nil) | (nil)",
        ]
    );
    assert!(saved.len() == 4 && saved[3].ends_with(" | 3 | (nil) | 4 | (nil) | (nil)"), "{saved:?}");
    assert_eq!(
        text(&rows(&mut session, types, Window::ALL).await)[1..],
        [
            "objectId | decimal | date | long | long",
            "objectId | decimal | date | long | null",
            "objectId | decimal | missing | long | null",
        ]
    );

    // Fields go away, which is another thing than a field with nothing in it.
    let gone = |column: usize| (names[column].to_owned(), NewValue::Default(None));
    run(&mut session, "db.orders.updateOne({n: NumberLong(2)}, [{$replaceWith: {$setField: {field: 'a.b', input: '$$ROOT', value: 1}}}])").await;
    let changes = [
        RowChange::Update { key: key(1), set: vec![value(1, 3, "5"), gone(4), gone(5)] },
        RowChange::Update { key: key(2), set: vec![gone(1), ("a.b".into(), NewValue::Default(None))] },
    ];
    let statements: Vec<String> = changes.iter().map(|change| change.to_sql(&target)).collect();
    apply(&mut session, &statements).await.unwrap();
    let left = "db.orders.aggregate([{$sort: {_id: 1}}, {$limit: 2}, {$project: {_id: 0, left: {$reduce: {input: \
                {$objectToArray: '$$ROOT'}, initialValue: '', in: {$concat: ['$$value', '$$this.k', ' ']}}}}}])";
    assert_eq!(text(&rows(&mut session, left, Window::ALL).await)[1..], ["_id total at n ", "_id at n info "]);
    let saved = text(&rows(&mut session, &sql, Window::ALL).await);

    // The third document is gone now, so nothing of this may be saved.
    let changes = [1, 3].map(|row| RowChange::Update { key: key(row), set: vec![value(row, 3, "0")] }.to_sql(&target));
    let error = apply(&mut session, &changes).await.unwrap_err();
    assert_eq!(error.message, format!("Nothing was saved: This document does not exist any more\n{}", changes[1]));
    assert_eq!(text(&rows(&mut session, &sql, Window::ALL).await), saved);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn tells_which_fields_others_have_changed() {
    let documents = r#"
        {_id: ObjectId("65a1b2c3d4e5f60718293a4b"), total: NumberDecimal("1.5"), at: ISODate("2026-01-02T03:04:05.678Z"),
         n: NumberLong(1), d: 2.0, mixed: NumberLong(7), any: 1, info: {b: "me", a: [NumberLong(1), 2.5]}, note: "x", bin: BinData(0, "AAE=")},
        {_id: ObjectId("65a1b2c3d4e5f60718293a4c"), total: NumberDecimal("2.50"), at: ISODate("2026-01-03T00:00:00Z"),
         n: NumberLong(2), d: 1.5, mixed: 3.0, any: "text", info: null, note: "y"},
        {_id: ObjectId("65a1b2c3d4e5f60718293a4d"), n: NumberLong(3), mixed: 4, any: ObjectId("65a1b2c3d4e5f60718293a4d")}"#;
    let mut session = with_documents("outdated", documents).await;
    let sql = table_query(Engine::MongoDb, "outdated", "orders", "", "_id: 1");
    let loaded = rows(&mut session, &sql, Window::ALL).await;
    let catalog = session.introspect().await.unwrap();
    let info = &catalog.table(Some("outdated"), "orders").unwrap().1.columns;
    let row = |(row, values): (usize, &Vec<Value>)| {
        let cells = loaded.columns.iter().zip(values).enumerate().skip(1).map(|(place, (column, value))| LoadedCell {
            place: (row, place),
            name: column.name.clone(),
            column: column.clone(),
            value: value.clone(),
            new: Some(Value::Text("mine".into())),
        });
        LoadedRow {
            key: {
                let id = exact(Engine::MongoDb, &loaded.columns[0], Some(&values[0]), &values[0]);
                RowKey::new(info.iter().zip([&id]))
            },
            cells: cells.collect(),
        }
    };
    let rows = loaded.rows.iter().enumerate().map(row).collect();
    let target = EditTarget { engine: Engine::MongoDb, schema: "outdated".into(), table: "orders".into() };
    let edits = Edits { statements: Vec::new(), over: Some(LoadedCells { target, rows }) };
    assert_eq!(session.submit(&edits, None).await.unwrap(), Submitted::Saved(None));

    run(&mut session, "db.orders.updateOne({n: NumberLong(2)}, {$set: {n: NumberLong(5)}, $unset: {note: ''}})").await;
    let place = |name: &str| (1, loaded.columns.iter().position(|column| column.name == name).unwrap());
    let changed = [("n", Value::Number("5".into())), ("note", Value::Null)];
    let changed = changed.map(|(name, now)| OutdatedCell { place: place(name), now });
    assert_eq!(session.submit(&edits, None).await.unwrap(), Submitted::Outdated(changed.into()));
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn loads_the_databases_of_the_server_for_who_asks() {
    let mut session = with_documents("asked", "{_id: 1}").await;
    let catalog = session.introspect().await.unwrap();
    assert!(catalog.schema("asked").is_some());
    assert!(["admin", "config", "local"].iter().all(|name| catalog.left_out.iter().any(|other| other == name)));
    let catalog = session.introspect_with(&Wanted::with("local")).await.unwrap();
    assert!(catalog.table(Some("local"), "startup_log").is_some_and(|(_, table)| table.columns.len() > 1));
    assert!(catalog.left_out.iter().all(|name| name != "local"));
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn deletes_the_chosen_document_of_a_time_series() {
    let mut session = with_documents("measured", "").await;
    run(&mut session, "db.createCollection('heat', {timeseries: {timeField: 'at', metaField: 'room'}})").await;
    let documents = "{_id: 1, at: ISODate('2026-01-01'), room: 'a'}, {_id: 1, at: ISODate('2026-01-01'), room: 'b'}, \
                     {_id: 1, at: ISODate('2026-01-02'), room: 'b'}";
    run(&mut session, &format!("db.heat.insertMany([{documents}])")).await;
    let sql = "db.heat.find({}, {_id: 1, at: 1, room: 1}).sort({at: 1, room: 1})";
    let loaded = rows(&mut session, sql, Window::ALL).await;
    let catalog = session.introspect().await.unwrap();
    let info = &catalog.table(Some("measured"), "heat").unwrap().1.columns;
    let cells = loaded.columns.iter().zip(&loaded.rows[2]);
    let cells: Vec<_> = cells
        .map(|(column, value)| {
            let info = info.iter().find(|info| info.name == column.name).unwrap();
            (info, exact(Engine::MongoDb, column, Some(value), value))
        })
        .collect();
    let key = RowKey::new(cells.iter().map(|(info, value)| (*info, value)));
    let target = EditTarget { engine: Engine::MongoDb, schema: "measured".into(), table: "heat".into() };
    apply(&mut session, &[RowChange::Delete { key }.to_sql(&target)]).await.unwrap();
    let left = text(&rows(&mut session, sql, Window::ALL).await);
    assert_eq!(left[1..], ["1 | 2026-01-01T00:00:00Z | a", "1 | 2026-01-01T00:00:00Z | b"]);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn goes_through_documents_page_by_page() {
    let mut session = with_documents("pages", "").await;
    let documents = (0..2500).map(|n| format!("{{_id: {n}, odd: {}}}", n % 2 == 1)).collect::<Vec<_>>().join(", ");
    run(&mut session, &format!("db.orders.insertMany([{documents}])")).await;
    for (filter, expected) in [("", 2500), ("odd: true", 1250)] {
        let sql = table_query(Engine::MongoDb, "pages", "orders", filter, "_id: 1");
        let (mut ids, mut offset) = (Vec::new(), 0);
        loop {
            let page = rows(&mut session, &sql, Window { offset, limit: Some(500) }).await;
            ids.extend(page.rows.iter().map(|row| row[0].display().unwrap().parse::<u32>().unwrap()));
            offset += page.rows.len();
            if !page.has_more {
                break;
            }
            assert_eq!(page.rows.len(), 500);
        }
        assert_eq!(ids.len(), expected);
        assert!(ids.is_sorted_by(|a, b| a < b));
    }

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("orders.csv");
    let mut exporter = FileExporter::create(&path, FileFormat::Text(Format::Csv), Engine::MongoDb, "orders").unwrap();
    session.run("db.orders.find().sort({_id: 1})", Window::ALL, &mut exporter).await.unwrap();
    exporter.finish().unwrap();
    let file = std::fs::read_to_string(path).unwrap();
    assert!(file.starts_with("_id,odd\n0,false\n1,true\n") && file.lines().count() == 2501);
}

/// Imports a file into `people`, with the names and types that the app finds by itself.
async fn import(session: &mut Session, database: &str, text: &str) -> Result<usize, String> {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), text).unwrap();
    let content = match json_documents(file.path()).unwrap_or(Some(Vec::new())) {
        Some(_) => Content::Json,
        None => {
            let Preview { layout, fields, .. } = Preview::read(file.path(), None).unwrap();
            let types = guess::guess(file.path(), &layout, || true).unwrap();
            let field = |(position, (name, guess)): (usize, (String, &guess::FieldGuess))| Field {
                name,
                type_name: guess.field_type().into(),
                position,
            };
            let names = fields.clone();
            let fields = fields.into_iter().zip(&types).enumerate().map(field).collect();
            Content::Records { layout, names, fields, empty: Empty::LeftOut }
        }
    };
    let (path, database, collection) = (file.path().to_owned(), database.into(), "people".into());
    let import = DocumentImport { path, database, collection, content };
    session.import_documents(&import, |_| true).await.map(|outcome| outcome.count).map_err(|error| error.message)
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn imports_the_records_of_files_as_documents() {
    let mut session = with_documents("imported", "").await;
    let table = "_id,name,address.city,age,since,vip,score\n\
                 65a1b2c3d4e5f60718293a4b,Ada,Seoul,36,2024-02-29,true,1.5\n\
                 65a1b2c3d4e5f60718293a4c,하나,,3000000000,2024-03-01T10:00:00Z,false,\n";
    assert_eq!(import(&mut session, "imported", table).await, Ok(2));
    let list = r#"[{"_id": 1, "name": "Ben", "age": -7, "big": {"$numberLong": "5"}},
                   {"_id": {"$oid": "65a1b2c3d4e5f60718293a4d"}, "since": {"$date": "2024-05-06T07:08:09Z"}}]"#;
    assert_eq!(import(&mut session, "imported", list).await, Ok(2));
    let lines = "{\"name\": \"Cy\", \"tags\": [\"a\", 2]}\n".repeat(2500);
    assert_eq!(import(&mut session, "imported", &lines).await, Ok(2500));

    let sql = "db.people.find({name: {$ne: 'Cy'}}).sort({_id: 1})";
    let found = rows(&mut session, sql, Window::ALL).await;
    let documents: Vec<String> = found
        .rows
        .iter()
        .map(|row| {
            let cells = found.columns.iter().zip(row).filter(|(_, value)| **value != Value::Null);
            cells
                .map(|(column, value)| format!("{}={}", column.name, value.display().unwrap()))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    assert_eq!(
        documents,
        [
            "_id=1 name=Ben age=-7 big=5",
            "_id=ObjectId(\"65a1b2c3d4e5f60718293a4b\") name=Ada age=36 address={\"city\":\"Seoul\"} since=2024-02-29 \
             vip=true score=1.5",
            "_id=ObjectId(\"65a1b2c3d4e5f60718293a4c\") name=하나 age=3000000000 since=2024-03-01T10:00:00Z vip=false",
            "_id=ObjectId(\"65a1b2c3d4e5f60718293a4d\") since=ISODate(\"2024-05-06T07:08:09Z\")",
        ]
    );
    let types = "db.people.aggregate([{$match: {name: 'Cy'}}, {$group: {_id: {$type: '$_id'}, n: {$sum: 1}}}])";
    assert_eq!(text(&rows(&mut session, types, Window::ALL).await), ["_id string | n int", "objectId | 2500"]);
}

/// Values that neither JSON nor the usual filters and cells know.
#[tokio::test]
#[ignore = "needs docker compose up"]
async fn keeps_values_that_are_easy_to_lose() {
    let values = [
        "ISODate(\"9999-12-31T23:59:59.999Z\")",
        "ISODate(8640000000000000)",
        "Infinity",
        "NumberDecimal(\"1.50\")",
        "RegExp(\"^a/b\", \"i\")",
        "UUID(\"80e65132-a3a0-493a-8976-730cd0711494\")",
        "Timestamp(4294967295, 1)",
        "HexData(0, \"00ff\")",
        "Code(\"x\")",
        "MinKey()",
        "NumberLong(\"9007199254740993\")",
    ];
    let documents = values.iter().enumerate().map(|(id, value)| format!("{{_id: {id}, v: {value}, list: [{value}]}}"));
    let mut session = with_documents("unusual", &documents.collect::<Vec<_>>().join(",")).await;
    let all = rows(&mut session, "db.orders.find()", Window::ALL).await;
    let column = &all.columns[1];
    let catalog = session.introspect().await.unwrap();
    let info = &catalog.table(Some("unusual"), "orders").unwrap().1.columns;
    let target = EditTarget { engine: Engine::MongoDb, schema: "unusual".into(), table: "orders".into() };
    for row in &all.rows {
        let (id, value) = (row[0].display().unwrap(), &row[1]);
        let [same, others, ..] = &conditions(Engine::MongoDb, column, value)[..] else { panic!("no filter for {id}") };
        let found = rows(&mut session, &format!("db.orders.find({same})"), Window::ALL).await;
        assert_eq!(found.rows.iter().map(|row| &row[0]).collect::<Vec<_>>(), [&row[0]], "{same}");
        let found = rows(&mut session, &format!("db.orders.find({others})"), Window::ALL).await;
        assert_eq!(found.rows.len(), values.len() - 1, "{others}");

        // Typed again just as the cell shows it
        let typed = read_cell(&value.display().unwrap(), column, Some(value));
        let set = vec![("v".into(), NewValue::Value(exact(Engine::MongoDb, column, Some(value), &typed)))];
        let key = RowKey::new(info.iter().zip([&row[0]]));
        apply(&mut session, &[RowChange::Update { key, set }.to_sql(&target)]).await.unwrap();
    }
    assert_eq!(text(&rows(&mut session, "db.orders.find()", Window::ALL).await), text(&all));

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("orders.json");
    let mut exporter = FileExporter::create(&path, FileFormat::Text(Format::Json), Engine::MongoDb, "orders").unwrap();
    session.run("db.orders.find()", Window::ALL, &mut exporter).await.unwrap();
    exporter.finish().unwrap();
    import(&mut session, "unusual", &std::fs::read_to_string(path).unwrap()).await.unwrap();
    assert_eq!(text(&rows(&mut session, "db.people.find()", Window::ALL).await), text(&all));
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn a_failed_import_leaves_the_collection_as_it_was() {
    let mut session = with_documents("half", "").await;
    let many = |last: &str| format!("{}{last}", "{\"name\": \"Cy\"}\n".repeat(1500));
    let problem = import(&mut session, "half", &many("{\"name\": }")).await.unwrap_err();
    assert_eq!(problem, "Nothing was imported: Line 1501: expected value");
    assert!(rows(&mut session, "show collections", Window::ALL).await.rows.is_empty());

    run(&mut session, "db.people.insertMany([{_id: 1, name: 'Ada', code: 1}, {_id: 2, name: 'Ben', code: 2}])").await;
    let problem = import(&mut session, "half", &many("{\"_id\": 2}")).await.unwrap_err();
    assert_eq!(problem, "Nothing was imported: Line 1501: There already is a document with the _id 2");
    run(&mut session, "db.people.createIndex({code: 1}, {unique: true, sparse: true})").await;
    let problem = import(&mut session, "half", &many("{\"_id\": 3, \"code\": 1}")).await.unwrap_err();
    assert!(problem.starts_with("Nothing was imported: Line 1501: E11000 duplicate key"), "{problem}");
    assert_eq!(
        text(&rows(&mut session, "db.people.find({}, {code: 0})", Window::ALL).await)[1..],
        ["1 | Ada", "2 | Ben"]
    );
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn reads_and_changes_the_structure() {
    let mut session = with_documents("structure", "{email: 'a@b.org', orders: 1}, {email: null, tags: ['x']}").await;
    run(&mut session, "db.orders.createIndex({email: 1, orders: -1}, {name: 'by email', unique: true})").await;
    run(&mut session, "db.createView('with mail', 'orders', [{$match: {email: {$ne: null}}}])").await;
    let catalog = session.introspect().await.unwrap();
    let (schema, table) = catalog.table(None, "orders").unwrap();
    let columns = table.columns.iter().map(|c| (c.name.as_str(), c.type_name.as_str(), c.primary_key));
    let mut columns: Vec<_> = columns.collect();
    columns.sort();
    assert_eq!(
        columns,
        [("_id", "objectId", true), ("email", "string", false), ("orders", "int", false), ("tags", "array", false)]
    );
    let index = table.indexes.iter().find(|index| index.name == "by email").unwrap();
    assert!(index.unique && index.columns == ["email", "orders"], "{index:?}");
    assert_eq!(schema.tables.iter().find(|table| table.name == "with mail").unwrap().kind, TableKind::View);

    let completion = complete(Some(&catalog), Wishes::default(), Engine::MongoDb, "db.ord", 6);
    assert_eq!(completion.candidates[0].insert, "orders");
    let completion = complete(Some(&catalog), Wishes::default(), Engine::MongoDb, "db.orders.find({ema", 19);
    assert_eq!(completion.candidates[0].insert, "email");

    // The DDL makes the same collection again.
    let object = |name: &str| DbObject {
        schema: "structure".into(),
        name: name.into(),
        kind: ObjectKind::Table(TableKind::Table),
    };
    let ddl = session.ddl(&object("orders")).await.unwrap();
    for change in [
        change::rename(Engine::MongoDb, &change::Item::Object(object("orders")), "old").unwrap(),
        change::drop(Engine::MongoDb, &change::Item::Object(object("old")), false).unwrap(),
    ] {
        run(&mut session, &change).await;
    }
    for statement in ripgrip_sql::split(&ddl, ripgrip_sql::Dialect::Mongo) {
        run(&mut session, &ddl[statement.range]).await;
    }
    assert_eq!(session.ddl(&object("orders")).await.unwrap(), ddl);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn writes_statements_for_a_collection() {
    let documents =
        "{_id: 1, name: 'a', total: NumberDecimal('1.5'), placed: ISODate('2026-01-02T03:04:05Z'), tags: []}";
    let mut session = with_documents("statements", documents).await;
    let catalog = session.introspect().await.unwrap();
    let (schema, table) = catalog.table(None, "orders").unwrap();
    let write = |kind| statement(Engine::MongoDb, Some(&catalog), &schema.name, table, kind).unwrap();
    let insert = write(Statement::Insert).replace("_id: 0", "_id: 2");
    let update = write(Statement::Update).replace("_id: 0", "_id: 1").replace("name: \"\"", "name: \"b\"");
    run(&mut session, &insert).await;
    run(&mut session, &update).await;
    let found = rows(&mut session, &write(Statement::Select), Window::ALL).await;
    let mut names: Vec<_> = found.rows.iter().map(|row| (row[0].display(), row[1].display())).collect();
    names.sort();
    let row = |id: &str, name: &str| (Some(id.to_owned()), Some(name.to_owned()));
    assert_eq!(names, [row("1", "b"), row("2", "")], "{insert}{update}");
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn reads_all_documents_with_many_levels() {
    let document = format!("{}1{}", "{a: ".repeat(90), "}".repeat(90));
    let mut session = with_documents("deep", &format!("{{_id: 1, deep: {document}}}")).await;
    let found = rows(&mut session, "db.orders.find()", Window::ALL).await;
    assert_eq!(found.rows[0][1].display().unwrap(), format!("{}1{}", "{\"a\":".repeat(90), "}".repeat(90)));
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn takes_1_for_true_in_options() {
    let mut session = with_documents("switched", "{_id: 1}, {_id: 2}, {_id: 3}").await;
    for (change, expected) in [
        ("update({}, {$set: {a: 1}}, {multi: 1})", 3),
        // This one is only for one document, whatever the options say.
        ("updateOne({}, {$set: {a: 2}}, {multi: 1})", 1),
        ("updateOne({_id: 9}, {$set: {a: 2}}, {q: {}})", 0),
        ("bulkWrite([{updateOne: {filter: {}, update: {$set: {a: 3}}, multi: 1}}])", 1),
        ("updateOne({_id: 1}, {$set: {a: 4}}, {writeConcern: {w: 1}})", 1),
        ("deleteOne({_id: 9}, {limit: 0, q: {}, writeConcern: {w: 1}})", 0),
        ("remove({}, {justOne: 1})", 1),
    ] {
        let (_, finish) = session.query(&format!("db.orders.{change}"), Window::ALL).await.unwrap();
        assert_eq!(finish, Finish::Affected(expected), "{change}");
    }
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn counts_with_the_options_of_the_call() {
    let mut session = with_documents("counted", "{_id: 1}, {_id: 2}, {_id: 3}").await;
    for (count, expected) in [
        ("count({}, {limit: 2})", "2"),
        ("count({_id: {$gt: 1}}, {skip: 1})", "1"),
        ("estimatedDocumentCount({maxTimeMS: 5000})", "3"),
    ] {
        let found = rows(&mut session, &format!("db.orders.{count}"), Window::ALL).await;
        assert_eq!(text(&found)[1..], [expected], "{count}");
    }
    for (query, expected) in [
        ("find({_id: {$gt: 1}}).sort({_id: -1}); // these", 2),
        ("find().skip(1).limit(1)", 1),
        ("aggregate([{$match: {_id: {$lt: 3}}}])", 2),
        ("distinct('_id')", 3),
    ] {
        assert_eq!(session.count_rows(&format!("db.orders.{query}")).await.unwrap(), expected, "{query}");
    }
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn tells_which_documents_are_saved_if_one_is_refused() {
    let mut session = with_documents("refused", "{_id: 1}").await;
    for (insert, saved) in [
        ("[{_id: 2}, {_id: 1}, {_id: 3}]", "The 1 before it are saved, and the ones after it are not."),
        ("[{_id: 4}, {_id: 1}, {_id: 5}], {ordered: false}", "The 2 others are saved."),
    ] {
        let error = session.query(&format!("db.orders.insertMany({insert})"), Window::ALL).await.unwrap_err();
        assert!(error.message.starts_with("E11000 duplicate key") && error.message.ends_with(saved), "{error}");
    }
    for (operations, saved) in [
        ("[{insertOne: {document: {_id: 1}}}, {insertOne: {document: {_id: 6}}}]", "dup key: { _id: 1 }"),
        (
            "[{insertOne: {document: {_id: 1}}}, {insertOne: {document: {_id: 7}}}], {ordered: false}",
            "The 1 others are saved.",
        ),
    ] {
        let error = session.query(&format!("db.orders.bulkWrite({operations})"), Window::ALL).await.unwrap_err();
        assert!(error.message.starts_with("E11000 duplicate key") && error.message.ends_with(saved), "{error}");
    }
    let found = rows(&mut session, "db.orders.find().sort({_id: 1})", Window::ALL).await;
    assert_eq!(text(&found), ["_id int", "1", "2", "4", "5", "7"]);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn shows_only_as_many_fields_as_somebody_can_look_at() {
    let mut session = with_documents("wide", "").await;
    for user in 0..3 {
        let fields: Vec<String> = (0..600).map(|field| format!("user_{}: 1", user * 600 + field)).collect();
        run(&mut session, &format!("db.orders.insertOne({{_id: {user}, {}}})", fields.join(", "))).await;
    }
    let page = rows(&mut session, "db.orders.find()", Window::first(500)).await;
    assert_eq!((page.columns.len(), page.rows.len()), (1000, 3));
    assert_eq!(session.take_notices().last().unwrap(), "Only the first 1000 fields are shown");
    assert_eq!(rows(&mut session, "db.orders.find()", Window::ALL).await.columns.len(), 1801);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn explaining_leaves_everything_as_it_is() {
    let mut session = with_documents("explained", "{_id: 1}").await;
    for command in ["db.orders.explain().deleteMany({})", "db.orders.updateMany({}, {$set: {a: 1}}).explain()"] {
        assert_eq!(rows(&mut session, command, Window::ALL).await.columns[0].name, "explainVersion");
    }
    for command in ["db.orders.explain().drop()", "db.orders.explain().bulkWrite([{deleteMany: {filter: {}}}])"] {
        let error = session.query(command, Window::ALL).await.unwrap_err();
        assert!(error.message.ends_with("has no plan to explain, so nothing was run"), "{error}");
    }
    assert_eq!(text(&rows(&mut session, "db.orders.find()", Window::ALL).await), ["_id int", "1"]);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn stops_what_takes_too_long() {
    let mut session = with_documents("slow", "{_id: 1}").await;
    let slow = "db.orders.find({$where: 'sleep(20000) || true'})";
    let canceller = session.canceller();
    let mut other = connect(&source("slow")).await;
    let stopping = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        canceller.cancel().await.unwrap();
    });
    let started = Instant::now();
    let error = session.query(slow, Window::ALL).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Cancelled, "{error}");
    assert!(started.elapsed() < Duration::from_secs(10));
    stopping.await.unwrap();
    assert_eq!(rows(&mut session, "db.orders.find()", Window::ALL).await.rows.len(), 1);

    let running = tokio::spawn(async move { session.query(slow, Window::ALL).await.map(|_| ()).unwrap_err() });
    tokio::time::sleep(Duration::from_millis(500)).await;
    let status = other.status().await.unwrap();
    assert!(status.facts.iter().any(|fact| fact.name == "Version" && matches!(&fact.measure, Measure::Text(_))));
    let list = status.lists.iter().find(|list| list.name == "Operations").unwrap();
    let operations = list.rows.as_ref().unwrap();
    let read = |row: &Vec<Value>| ListedSession::read(Engine::MongoDb, &operations.columns, |column| &row[column]);
    let mut listed = operations.rows.iter().filter_map(read);
    let found = listed.find(|other| other.query.as_ref().is_some_and(|query| query.contains("sleep(20000)")));
    let found = found.expect("the operation is in the list");
    other.stop(&[found], Stop::Query).await.unwrap();
    assert!(running.await.unwrap().message.contains("interrupted"));
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn a_user_of_one_database_sees_the_status_of_it() {
    with_documents("status_of_one", "{_id: 1}, {_id: 2}").await;
    let mut admin = connect(&source("admin")).await;
    let _ = admin.query("db.runCommand({dropUser: 'reader_of_one'})", Window::ALL).await;
    let user = "{createUser: 'reader_of_one', pwd: 'ripgrip', roles: [{role: 'read', db: 'status_of_one'}]}";
    admin.query(&format!("db.runCommand({user})"), Window::ALL).await.unwrap();

    let mut session = connect(&DataSource { user: "reader_of_one".into(), ..source("status_of_one") }).await;
    let status = session.status().await.unwrap();
    assert_eq!(status.facts[0].name, "Version");
    let databases = status.lists[1].rows.as_ref().unwrap();
    let documents = databases.columns.iter().position(|column| column.name == "documents").unwrap();
    let [database] = &databases.rows[..] else { panic!("{databases:?}") };
    assert_eq!(
        [&database[0], &database[documents]].map(Value::display),
        ["status_of_one", "2"].map(|text| Some(text.into()))
    );
    admin.query("db.runCommand({dropUser: 'reader_of_one'})", Window::ALL).await.unwrap();
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn a_read_only_source_changes_nothing() {
    with_documents("reader", "{_id: 1}").await;
    let mut session = connect(&DataSource { read_only: true, ..source("reader") }).await;
    for change in [
        "db.orders.insertOne({_id: 2})",
        "db.orders.aggregate([{$match: {}}, {$out: 'copy'}])",
        "db.runCommand({drop: 'orders'})",
        "db.dropDatabase()",
    ] {
        assert_eq!(session.query(change, Window::ALL).await.unwrap_err().kind, ErrorKind::Query, "{change}");
    }
    assert_eq!(rows(&mut session, "db.orders.find()", Window::ALL).await.rows.len(), 1);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn sorts_like_the_heads_of_the_columns() {
    let mut session = with_documents("sorted", "{_id: 1, 'a b': 2}, {_id: 2, 'a b': 1}, {_id: 3, 'a b': 2}").await;
    let (field, id) = (|ascending| ("a b".to_owned(), ascending), ("_id".to_owned(), false));
    for (columns, first) in [(vec![field(true)], "2"), (vec![field(false), id], "3")] {
        let order = order_by(Engine::MongoDb, &columns);
        let sql = table_query(Engine::MongoDb, "sorted", "orders", "", &order);
        assert_eq!(rows(&mut session, &sql, Window::ALL).await.rows[0][0].display().unwrap(), first);
    }
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn summarizes_the_values_of_a_field() {
    let documents = (0..60).map(|n| {
        let status = match n % 3 {
            0 => "status: 'new', ",
            1 => "status: null, ",
            _ => "",
        };
        format!("{{n: {n}, {status}'a.b': {{x: 1}}, made: ISODate('2025-01-{:02}T10:00:00Z')}}", n % 30 + 1)
    });
    let mut session = with_documents("summary", &documents.collect::<Vec<_>>().join(", ")).await;
    let result = rows(&mut session, "db.orders.find()", Window::ALL).await;
    let mut summarize = async |name: &str, filter: &str| {
        let column = result.columns.iter().find(|column| column.name == name).unwrap().clone();
        let (schema, table, filter) = ("summary".into(), "orders".into(), filter.into());
        session.summarize(&Subject { schema, table, column, filter, reads_all: false }).await.unwrap()
    };

    let numbers = summarize("n", "n: {$gte: 20}").await;
    assert_eq!((numbers.rows, numbers.nulls, numbers.different), (40, 0, 40));
    assert_eq!(numbers.bars.iter().map(|bar| bar.count).sum::<u64>(), 40);
    assert!(matches!(&numbers.details, Details::Numbers { average: Some(average), .. } if average == "39.5"));

    let status = summarize("status", "").await;
    assert_eq!((status.rows, status.nulls, status.different), (60, 40, 1));
    assert_eq!(status.details, Details::Texts { shortest: 3, longest: 3, empty: 0 });
    assert_eq!(status.top, [(Value::Text("new".into()), 20)]);

    let days = summarize("made", "").await;
    assert!(matches!(days.details, Details::Times { .. }), "{days:?}");
    assert_eq!((days.bars[0].low.as_str(), days.bars[0].count), ("2025-01-01", 2));
    assert_eq!(summarize("a.b", "").await.different, 1);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn asks_again_for_a_wrong_password() {
    let credentials = Credentials { password: Some("wrong".into()), ..Credentials::default() };
    let error = Session::connect(&source(""), &credentials, &Tunnels::default()).await.err().unwrap();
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
    let mut own = with_documents("robot", r#"{_id: 1, status: "new"}, {_id: 2, status: "paid"}"#).await;
    let source = DataSource { read_only: true, ..source("robot") };
    let mut reader = Reader::new(connect(&source).await).unwrap();
    let found = read(&mut reader, r#"db.orders.find({status: "new"})"#, 100, time).await.unwrap().remove(0);
    assert_eq!(found.rows.len(), 1);
    let refused = [
        "db.orders.deleteMany({})",
        r#"db.orders.aggregate([{$out: "copied"}])"#,
        "db.dropDatabase()",
        "use other",
        r#"db.runCommand({delete: "orders", deletes: [{q: {}, limit: 0}]})"#,
    ];
    for command in refused {
        read(&mut reader, command, 100, time).await.expect_err(command);
    }
    assert_eq!(rows(&mut own, "db.orders.find()", Window::ALL).await.rows.len(), 2);
}

/// The connection to this port ends before the answer to a command with this name.
async fn port_that_loses_the_answer_to(command: &'static str) -> u16 {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (client, _) = listener.accept().await.unwrap();
        let server = tokio::net::TcpStream::connect(("127.0.0.1", 57017)).await.unwrap();
        let ((mut asks, mut hears), (mut answers, mut takes)) = (client.into_split(), server.into_split());
        let answering = tokio::spawn(async move { tokio::io::copy(&mut answers, &mut hears).await });
        let mut question = [0; 8192];
        while let Ok(length @ 1..) = asks.read(&mut question).await {
            let is_it = question[..length].windows(command.len()).any(|part| part == command.as_bytes());
            if is_it {
                answering.abort();
            }
            takes.write_all(&question[..length]).await.unwrap();
            if is_it {
                return;
            }
        }
    });
    port
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn a_submit_without_an_answer_says_that_it_may_be_saved() {
    with_documents("lost_answer", "").await;
    let insert = |id: u32| format!("db.items.insertOne({{_id: {id}}})");
    for (command, inserts) in [("insert\0", vec![insert(1)]), ("commitTransaction\0", vec![insert(2), insert(3)])] {
        let port = port_that_loses_the_answer_to(command).await;
        let mut session = connect(&DataSource { port, tls: TlsMode::Disable, ..source("lost_answer") }).await;
        let error = apply(&mut session, &inserts).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Connection);
        let hint = "The changes may already be saved. Reload before you try again.";
        assert!(error.message.ends_with(hint), "{command}: {error}");
    }
}

/// Three servers with the same data, of which one takes the changes. No test should lose the primary of another one.
static REPLICAS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn replicas(options: MongoOptions) -> DataSource {
    let host = "127.0.0.1,127.0.0.1:57019,127.0.0.1:57020".into();
    DataSource { host, port: 57018, mongo: options, ..source("replicas") }
}

async fn first_text(session: &mut Session, text: &str) -> String {
    rows(session, text, Window::ALL).await.rows[0][0].display().unwrap()
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn follows_the_primary_of_a_replica_set() {
    let _alone = REPLICAS.lock().await;
    let mut session = connect(&replicas(MongoOptions { replica_set: "rs1".into(), ..MongoOptions::default() })).await;
    run(&mut session, "db.moves.deleteMany({})").await;
    for id in 0..2 {
        run(&mut session, &format!("db.moves.insertOne({{_id: {id}}})")).await;
        run(&mut session, "db.adminCommand({replSetStepDown: 5, force: true})").await;
    }
    apply(&mut session, &["db.moves.insertOne({_id: 2})".into(), "db.moves.insertOne({_id: 3})".into()]).await.unwrap();
    assert_eq!(first_text(&mut session, "db.moves.countDocuments({})").await, "4");
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn reads_from_a_secondary_and_finds_its_own_changes_there() {
    let _alone = REPLICAS.lock().await;
    let options = MongoOptions { reads_from: ReadsFrom::Secondary, ..MongoOptions::default() };
    let mut session = connect(&replicas(options)).await;
    run(&mut session, "db.reads.deleteMany({})").await;
    let role = run(&mut session, "db.runCommand({hello: 1})").await.remove(0);
    let role = role.columns.iter().zip(&role.rows[0]).find(|(column, _)| column.name == "secondary");
    assert_eq!(role.unwrap().1.display().unwrap(), "true");
    for count in 1..=20 {
        run(&mut session, "db.reads.insertOne({})").await;
        assert_eq!(first_text(&mut session, "db.reads.countDocuments({})").await, count.to_string());
    }
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn logs_in_with_a_client_certificate() {
    let mut session = connect(&DataSource { database: "certs".into(), ..replicas(MongoOptions::default()) }).await;
    let folder = tempfile::tempdir().unwrap();
    let mut files = Vec::new();
    for name in ["ca.pem", "client.pem"] {
        let text = first_text(&mut session, &format!("db.files.find({{_id: '{name}'}}, {{_id: 0}})")).await;
        let path = folder.path().join(name);
        std::fs::write(&path, text).unwrap();
        files.push(path.to_string_lossy().into_owned());
    }
    let (ca, client) = (files[0].clone(), files[1].clone());
    let mut source = DataSource::new(Engine::MongoDb);
    let url = format!(
        "mongodb://127.0.0.1:57018/replicas?authMechanism=MONGODB-X509&tls=true&tlsCAFile={ca}\
         &tlsCertificateKeyFile={client}"
    );
    source.read_url(&url).unwrap();
    let mut session = Session::connect(&source, &Credentials::default(), &Tunnels::default()).await.unwrap();
    let status = run(&mut session, "db.runCommand({connectionStatus: 1})").await.remove(0);
    let status = format!("{:?}", status.rows);
    assert!(status.contains("CN=client"), "{status}");
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn finds_a_user_in_the_database_of_the_login() {
    let options = MongoOptions { login_database: "accounts".into(), ..MongoOptions::default() };
    let mut session = connect(&DataSource { user: "ada".into(), ..replicas(options) }).await;
    run(&mut session, "db.people.findOne()").await;
}

/// The free edition of the server knows no LDAP, so this one only looks at what arrives.
/// Stands in for a server, and returns the messages of a login after it has answered them.
async fn login_server(answers: Vec<bson::Document>) -> (u16, tokio::task::JoinHandle<Vec<bson::Document>>) {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let login = tokio::spawn(async move {
        let (mut client, _) = listener.accept().await.unwrap();
        let mut said = Vec::new();
        while said.len() < answers.len() {
            let mut header = [0; 21];
            client.read_exact(&mut header).await.unwrap();
            let mut command = vec![0; u32::from_le_bytes(header[..4].try_into().unwrap()) as usize - 21];
            client.read_exact(&mut command).await.unwrap();
            let command = bson::Document::from_reader(&command[..]).unwrap();
            let mut reply = bson::doc! { "ok": 1, "isWritablePrimary": true };
            if command.contains_key("saslStart") || command.contains_key("saslContinue") {
                let mut answer = answers[said.len()].clone();
                // What the client has made up is a part of the answer.
                if let Ok(own) = command.get_binary_generic("payload").map(|payload| payload.as_slice())
                    && let Ok(own) = bson::Document::from_reader(own)
                    && let (Ok(own), Ok(nonce)) = (own.get_binary_generic("r"), answer.get_binary_generic_mut("s"))
                {
                    nonce.splice(..0, own.clone());
                }
                reply.extend(bson::doc! {
                    "conversationId": 1,
                    "done": said.len() + 1 == answers.len(),
                    "payload": bson::Binary { subtype: bson::spec::BinarySubtype::Generic, bytes: answer.to_vec().unwrap() },
                });
                said.push(command);
            }
            let reply = reply.to_vec().unwrap();
            header[..4].copy_from_slice(&(21 + reply.len() as u32).to_le_bytes());
            client.write_all(&[&header[..], &reply].concat()).await.unwrap();
        }
        said
    });
    (port, login)
}

#[tokio::test]
async fn sends_the_password_for_ldap() {
    let (port, login) = login_server(vec![bson::Document::new()]).await;
    let options = MongoOptions { login: MongoLogin::Ldap, ..MongoOptions::default() };
    let source = DataSource { port, tls: TlsMode::Disable, mongo: options, user: "ada".into(), ..source("shop") };
    connect(&source).await;
    let login = &login.await.unwrap()[0];
    assert_eq!([login.get_str("mechanism").unwrap(), login.get_str("$db").unwrap()], ["PLAIN", "$external"]);
    assert_eq!(login.get_binary_generic("payload").unwrap(), b"\0ada\0ripgrip");
}

#[tokio::test]
async fn signs_a_login_for_aws() {
    let nonce = bson::Binary { subtype: bson::spec::BinarySubtype::Generic, bytes: vec![7; 32] };
    let first = bson::doc! { "s": nonce, "h": "sts.eu-west-1.amazonaws.com" };
    let (port, login) = login_server(vec![first, bson::Document::new()]).await;
    let options = MongoOptions { login: MongoLogin::Aws, ..MongoOptions::default() };
    let source =
        DataSource { port, tls: TlsMode::Disable, mongo: options, user: "AKIDEXAMPLE".into(), ..source("shop") };
    connect(&source).await;
    let login = login.await.unwrap();
    assert_eq!(
        [login[0].get_str("mechanism").unwrap(), login[0].get_str("$db").unwrap()],
        ["MONGODB-AWS", "$external"]
    );
    let proof = bson::Document::from_reader(login[1].get_binary_generic("payload").unwrap().as_slice()).unwrap();
    let (authorization, date) = (proof.get_str("a").unwrap(), proof.get_str("d").unwrap());
    let scope = format!("Credential=AKIDEXAMPLE/{}/eu-west-1/sts/aws4_request", &date[..8]);
    let names =
        "SignedHeaders=content-length;content-type;host;x-amz-date;x-mongodb-gs2-cb-flag;x-mongodb-server-nonce";
    assert!(authorization.starts_with("AWS4-HMAC-SHA256 "), "{authorization}");
    assert!(authorization.contains(&scope) && authorization.contains(names), "{authorization}");
}
