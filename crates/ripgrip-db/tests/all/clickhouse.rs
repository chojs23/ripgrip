//! What the app does with ClickHouse, which has no transactions and no key that only one row can have.
//!
//! The tests need `docker compose up -d --wait` and run with
//! `cargo test -p ripgrip-db -- --include-ignored`.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use futures_util::future::BoxFuture;
use ripgrip_db::{
    Collector, ColumnInfo, Credentials, DataSource, DbObject, Engine, ErrorKind, Finish, Language, ObjectKind, Reader,
    ResultSet, Session, Table, TableKind, TlsFiles, TlsMode, Tunnels, Value, Window,
    change::{self, Item, PartKind},
    choices::ChoicesFrom,
    copy::TableCopy,
    copy_result::{CopiedRows, ResultCopy},
    data_search::{DataSearch, Match, SearchedColumns},
    design::{Design, DesignedColumn},
    edit::{
        EditTarget, Edits, LoadedCell, LoadedCells, LoadedRow, NewValue, RowChange, RowKey, exact, misfit, new_value,
        table_query,
    },
    export::{Exporter, Format},
    generate::Generation,
    import::Import,
    joined::Reach,
    records::Preview,
    status::{ListedSession, Stop},
    summary::{Details, Subject, Summary},
    template::{self, Statement},
};
use uuid::Uuid;

const ENGINE: Engine = Engine::ClickHouse;

fn source(database: &str) -> DataSource {
    let (user, database) = ("ripgrip".into(), database.into());
    DataSource { host: "127.0.0.1".into(), port: 58123, user, database, ..DataSource::new(ENGINE) }
}

async fn connect(source: &DataSource) -> Session {
    let credentials = Credentials { password: Some("ripgrip".into()), ..Credentials::default() };
    Session::connect(source, &credentials, &Tunnels::default()).await.unwrap()
}

/// A database of its own for each test, with these tables.
async fn with_tables(tables: &[&str]) -> (Session, String) {
    let database = format!("t{}", Uuid::new_v4().simple());
    run(&mut connect(&source("")).await, &format!("CREATE DATABASE {database}")).await;
    let mut session = connect(&source(&database)).await;
    for sql in tables {
        run(&mut session, sql).await;
    }
    (session, database)
}

async fn run(session: &mut Session, sql: &str) -> Finish {
    session.query(sql, Window::ALL).await.unwrap_or_else(|error| panic!("{error}\n{sql}")).1
}

async fn result(session: &mut Session, sql: &str) -> ResultSet {
    let (results, _) = session.query(sql, Window::ALL).await.unwrap_or_else(|error| panic!("{error}\n{sql}"));
    results.into_iter().next().expect("a result")
}

/// A line per row.
async fn rows(session: &mut Session, sql: &str) -> Vec<String> {
    let cell = |value: &Value| value.display().unwrap_or("(null)".into());
    let result = result(session, sql).await;
    result.rows.iter().map(|row| row.iter().map(cell).collect::<Vec<_>>().join(" | ")).collect()
}

async fn table(session: &mut Session, name: &str) -> Table {
    session.introspect().await.unwrap().table(None, name).unwrap().1.clone()
}

fn target(database: &str, table: &str) -> EditTarget {
    EditTarget { engine: ENGINE, schema: database.into(), table: table.into() }
}

const CUSTOMERS: &str = "CREATE TABLE customers (id UInt32, name String COMMENT 'full name', email Nullable(String),
    city LowCardinality(String) DEFAULT 'Seoul', loud String MATERIALIZED upper(name))
    ENGINE = MergeTree ORDER BY id COMMENT 'people'";

const TYPES: [(&str, &str, &str); 24] = [
    ("UInt64", "18446744073709551615", "18446744073709551615"),
    ("Int256", "'-1234567890123456789012345678901234567890'", "-1234567890123456789012345678901234567890"),
    ("Decimal(38, 10)", "'1234567890123456789.0000000001'", "1234567890123456789.0000000001"),
    ("Float32", "0.1", "0.1"),
    ("Float64", "nan", "nan"),
    ("Float64", "-inf", "-inf"),
    ("Bool", "true", "true"),
    ("String", "'it''s \\\\ \\t a \"tab\"\\nand 한국어'", "it's \\ \t a \"tab\"\nand 한국어"),
    ("String", "X'00ff'", "0x00ff"),
    ("FixedString(5)", "'abc'", "abc"),
    ("LowCardinality(Nullable(String))", "'\\\\N'", "\\N"),
    ("Date32", "'1925-03-04'", "1925-03-04"),
    ("DateTime64(6, 'Asia/Seoul')", "'2024-02-29 23:59:59.123456'", "2024-02-29 23:59:59.123456"),
    ("UUID", "'61f0c404-5cb3-11e7-907b-a6006ad3dba0'", "61f0c404-5cb3-11e7-907b-a6006ad3dba0"),
    ("IPv6", "'2001:db8::1'", "2001:db8::1"),
    ("Enum8('a' = 1, 'it''s' = 2)", "'it''s'", "it's"),
    ("Array(Nullable(String))", "['a\\\\b', NULL, 'it''s']", "['a\\\\b',NULL,'it\\'s']"),
    ("Map(String, Array(Int8))", "map('k''s', [1, -2])", "{'k\\'s':[1,-2]}"),
    ("Tuple(a Int8, b String)", "(1, 'x')", "(1,'x')"),
    ("Nullable(Int8)", "NULL", "(null)"),
    ("IPv4", "'10.0.0.1'", "10.0.0.1"),
    ("Date", "'2024-02-29'", "2024-02-29"),
    ("DateTime('UTC')", "'2024-02-29 23:59:59'", "2024-02-29 23:59:59"),
    ("Array(Map(String, String))", "[map('a', 'b')]", "[{'a':'b'}]"),
];

/// A row without a key is found by all of its values, and a cell gets back what it has shown.
#[tokio::test]
#[ignore = "needs docker compose up"]
async fn keeps_the_values_of_every_type() {
    let columns: Vec<String> =
        TYPES.iter().enumerate().map(|(n, (type_name, ..))| format!("c{n} {type_name}")).collect();
    let create = format!("CREATE TABLE things (id Int32, {}) ENGINE = MergeTree ORDER BY id", columns.join(", "));
    let (mut session, database) = with_tables(&[&create]).await;
    let values: Vec<&str> = TYPES.iter().map(|(_, sql, _)| *sql).collect();
    run(&mut session, &format!("INSERT INTO things VALUES (1, {})", values.join(", "))).await;
    run(&mut session, "INSERT INTO things (id) VALUES (2)").await;

    let things = table(&mut session, "things").await;
    let sql = table_query(ENGINE, &database, "things", "", "id");
    let loaded = result(&mut session, &sql).await;
    for (index, (type_name, _, shown)) in TYPES.iter().enumerate() {
        let column = &loaded.columns[index + 1];
        assert_eq!(column.type_name.replace("\\'", "''"), *type_name);
        assert_eq!(loaded.rows[0][index + 1].display().as_deref().unwrap_or("(null)"), *shown, "{type_name}");
    }

    // The second row gets the values of the first one.
    let key = RowKey::new(things.columns.iter().zip(&loaded.rows[1]));
    let set = loaded.columns.iter().zip(&loaded.rows[0]).skip(1);
    let set = set.map(|(column, value)| (column.name.clone(), NewValue::Value(exact(ENGINE, column, None, value))));
    let change = RowChange::Update { key, set: set.collect() }.to_sql(&target(&database, "things"));
    apply(&mut session, &[change]).await.unwrap();
    let all = result(&mut session, &sql).await;
    assert_eq!(all.rows[1][1..], loaded.rows[0][1..]);

    // And a new row, too.
    let values = things.columns.iter().zip(&loaded.columns).zip(&loaded.rows[0]);
    let values =
        values.map(|((info, column), value)| (info.name.clone(), NewValue::Value(exact(ENGINE, column, None, value))));
    let insert = RowChange::Insert { values: values.collect(), sets_identity: false };
    let delete = RowChange::Delete { key: RowKey::new(things.columns.iter().zip(&loaded.rows[0])) };
    let changes = [delete, insert].map(|change| change.to_sql(&target(&database, "things")));
    apply(&mut session, &changes).await.unwrap();
    assert_eq!(result(&mut session, &sql).await.rows[0], loaded.rows[0]);
}

/// Submits statements that write over nothing that was loaded.
async fn apply(session: &mut Session, statements: &[String]) -> ripgrip_db::Result<()> {
    session.submit(&Edits { statements: statements.to_vec(), over: None }, None).await.map(|_| ())
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn describes_tables_and_views() {
    let (mut session, database) = with_tables(&[
        CUSTOMERS,
        "CREATE VIEW seoul AS SELECT id, name FROM customers WHERE city = 'Seoul'",
        "CREATE MATERIALIZED VIEW cities ENGINE = SummingMergeTree ORDER BY city
         AS SELECT city, count() AS people FROM customers GROUP BY city",
    ])
    .await;
    let catalog = session.introspect().await.unwrap();
    assert_eq!(catalog.default_schema.as_deref(), Some(&*database));
    let schema = catalog.schema(&database).unwrap();
    let kinds: Vec<_> = schema.tables.iter().map(|table| (table.name.as_str(), table.kind)).collect();
    assert_eq!(
        kinds,
        [("cities", TableKind::MaterializedView), ("customers", TableKind::Table), ("seoul", TableKind::View)]
    );
    let customers = &schema.tables[1];
    assert_eq!(customers.comment.as_deref(), Some("people"));
    let columns = customers.columns.iter().map(|info| {
        (info.name.as_str(), info.type_name.as_str(), info.not_null, info.default.as_deref(), info.generated)
    });
    assert_eq!(
        columns.collect::<Vec<_>>(),
        [
            ("id", "UInt32", true, None, false),
            ("name", "String", true, None, false),
            ("email", "Nullable(String)", false, None, false),
            ("city", "LowCardinality(String)", true, Some("'Seoul'"), false),
            ("loud", "String", true, None, true),
        ]
    );
    assert_eq!(customers.columns[1].comment.as_deref(), Some("full name"));
    // A page follows this order, as the server has none of its own.
    assert_eq!(customers.sorted_by.as_deref(), Some("id"));

    // Their definitions make them again.
    for table in &schema.tables {
        let object =
            DbObject { schema: database.clone(), name: table.name.clone(), kind: ObjectKind::Table(table.kind) };
        let sql = session.ddl(&object).await.unwrap();
        let drop = change::drop(ENGINE, &Item::Object(object.clone()), false).unwrap();
        session.execute(&[drop, sql.clone()]).await.unwrap();
        assert_eq!(session.ddl(&object).await.unwrap(), sql);
    }
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn saves_grid_edits() {
    let (mut session, database) = with_tables(&[
        CUSTOMERS,
        "INSERT INTO customers (id, name, email) VALUES (1, 'Ada', 'ada@example.com'), (2, 'Bob', NULL), (2, 'Bob', NULL),
         (3, 'Cleo', NULL)",
    ])
    .await;
    let customers = table(&mut session, "customers").await;
    let sql = table_query(ENGINE, &database, "customers", "", "id");
    let loaded = result(&mut session, &sql).await;
    let key = |row: usize| RowKey::new(customers.columns.iter().zip(&loaded.rows[row]));
    let text = |text: &str| NewValue::Value(Value::Text(text.into()));
    let target = target(&database, "customers");
    let changes = [
        RowChange::Update { key: key(0), set: vec![("name".into(), text("A\\da's")), ("email".into(), text(""))] },
        RowChange::Update { key: key(3), set: vec![("city".into(), text("Busan"))] },
        RowChange::Insert { values: vec![("name".into(), text("Dan"))], sets_identity: false },
    ]
    .map(|change| change.to_sql(&target));
    apply(&mut session, &changes).await.unwrap();
    assert_eq!(
        rows(&mut session, &sql).await,
        [
            "0 | Dan | (null) | Seoul",
            "1 | A\\da's |  | Seoul",
            "2 | Bob | (null) | Seoul",
            "2 | Bob | (null) | Seoul",
            "3 | Cleo | (null) | Busan"
        ]
    );

    // Two rows are the same, so nobody knows which of them is meant. What comes before it stays, and the user learns
    // about that.
    let insert = RowChange::Insert { values: vec![("name".into(), text("Eve"))], sets_identity: false };
    let statements = [insert, RowChange::Delete { key: key(1) }].map(|change| change.to_sql(&target));
    let error = apply(&mut session, &statements[1..]).await.unwrap_err();
    assert!(error.message.contains("matched 2 rows"), "{error}");
    let error = apply(&mut session, &statements).await.unwrap_err();
    assert!(error.message.contains("The 1 before it are saved"), "{error}");
    assert_eq!(
        rows(&mut session, "SELECT countIf(name = 'Bob'), countIf(name = 'Eve') FROM customers").await,
        ["2 | 1"]
    );
}

/// The server would try it again and again, and make no other change of the table.
#[tokio::test]
#[ignore = "needs docker compose up"]
async fn a_change_that_fails_does_not_stay() {
    let (mut session, database) =
        with_tables(&[CUSTOMERS, "INSERT INTO customers (id, name) VALUES (1, 'Ada'), (2, '12')"]).await;
    let customers = table(&mut session, "customers").await;
    let sql = table_query(ENGINE, &database, "customers", "", "id");
    let loaded = result(&mut session, &sql).await;
    let change = |row: usize, name: &str, value: NewValue| {
        let key = RowKey::new(customers.columns.iter().zip(&loaded.rows[row]));
        RowChange::Update { key, set: vec![(name.into(), value)] }.to_sql(&target(&database, "customers"))
    };
    let number = NewValue::sql(ENGINE, "city", "toString(toUInt8(name))").unwrap();
    let error = apply(&mut session, &[change(0, "city", number)]).await.unwrap_err();
    assert!(error.message.contains("Cannot parse"), "{error}");
    let city = NewValue::Value(Value::Text("Busan".into()));
    apply(&mut session, &[change(1, "city", city)]).await.unwrap();
    assert_eq!(rows(&mut session, "SELECT id, city FROM customers ORDER BY id").await, ["1 | Seoul", "2 | Busan"]);
}

/// The server would store another value without a word.
#[tokio::test]
#[ignore = "needs docker compose up"]
async fn refuses_values_beyond_their_type() {
    let (mut session, database) =
        with_tables(&["CREATE TABLE small (n Nullable(UInt8), wide Int128, day Date, at DateTime, rate Float32)
         ENGINE = MergeTree ORDER BY tuple()"])
        .await;
    let small = table(&mut session, "small").await;
    let result = result(&mut session, "SELECT * FROM small").await;
    for (place, fits, beyond) in [
        (0, &["255", "0", "-0"], "256"),
        (1, &["-170141183460469231731687303715884105728", "5", "007"], "170141183460469231731687303715884105728"),
        (2, &["2149-06-06", "1970-01-01", "2024-02-29"], "2150-01-01"),
        (3, &["2106-02-07 06:28:15", "1970-01-01 00:00:00", "1704070800"], "0000-00-00 00:00:00"),
        (4, &["3.4e38", "-inf", "nan"], "1e50"),
    ] {
        let check = |text: &str| misfit(ENGINE, &result.columns[place], None, &Value::Text(text.into()));
        for text in fits {
            assert_eq!(check(text), None);
        }
        assert!(check(beyond).unwrap().ends_with(&format!("so it cannot be: {beyond}")));
    }

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("small.csv");
    std::fs::write(&path, "n,day\n1,2024-01-01\n300,2024-01-01\n").unwrap();
    let preview = Preview::read(&path, None).unwrap();
    let import = Import {
        path,
        layout: preview.layout,
        fields: preview.fields.clone(),
        schema: database,
        table: "small".into(),
        create: Vec::new(),
        columns: vec![(small.columns[0].clone(), 0), (small.columns[2].clone(), 1)],
        empty_is_null: true,
    };
    let error = session.import(&import, |_| true).await.unwrap_err();
    let expected = "Line 2 and after: Line 3: n is a Nullable(UInt8) here, so it cannot be: 300";
    assert!(error.message.starts_with(expected), "{error}");
    assert_eq!(rows(&mut session, "SELECT count() FROM small").await, ["0"]);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn tells_which_cells_others_have_changed() {
    let (mut session, database) =
        with_tables(&[CUSTOMERS, "INSERT INTO customers (id, name) VALUES (1, 'Ada'), (2, 'Bob')"]).await;
    let customers = table(&mut session, "customers").await;
    let loaded = result(&mut session, &table_query(ENGINE, &database, "customers", "", "id")).await;
    run(&mut session, "ALTER TABLE customers UPDATE name = 'Grace' WHERE id = 1 SETTINGS mutations_sync = 1").await;

    let key = |row: usize| RowKey::new(customers.columns.iter().zip(&loaded.rows[row]));
    let new = Value::Text("new".into());
    let change = |row: usize| {
        let set = vec![("name".into(), NewValue::Value(new.clone()))];
        RowChange::Update { key: key(row), set }.to_sql(&target(&database, "customers"))
    };
    let cell = |row: usize| LoadedCell {
        place: (row, 1),
        name: "name".into(),
        column: loaded.columns[1].clone(),
        value: loaded.rows[row][1].clone(),
        new: Some(new.clone()),
    };
    let over = |row: usize| LoadedCells {
        target: target(&database, "customers"),
        rows: vec![LoadedRow { key: key(row), cells: vec![cell(row)] }],
    };
    // The row with the other name is not there any more.
    let edits = Edits { statements: vec![change(0)], over: Some(over(0)) };
    let error = session.submit(&edits, None).await.unwrap_err();
    assert!(error.message.contains("matched 0 rows"), "{error}");
    let edits = Edits { statements: vec![change(1)], over: Some(over(1)) };
    session.submit(&edits, None).await.unwrap();
    assert_eq!(rows(&mut session, "SELECT name FROM customers ORDER BY id").await, ["Grace", "new"]);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn creates_and_changes_a_table() {
    let (mut session, database) = with_tables(&[]).await;
    let column = |name: &str, type_name: &str, not_null: bool| DesignedColumn {
        info: ColumnInfo { name: name.into(), type_name: type_name.into(), not_null, ..ColumnInfo::default() },
        ..DesignedColumn::default()
    };
    let mut design = Design {
        schema: database.clone(),
        name: "visits".into(),
        comment: "Who was here".into(),
        columns: vec![
            column("id", "UInt64", true),
            column("state", "LowCardinality(String)", false),
            column("odd name", "Int32", true),
            column("tags", "Array(String)", false),
        ],
        ..Design::default()
    };
    design.columns[0].info.primary_key = true;
    design.columns[1].info.default = Some("'it''s new'".into());
    design.columns[1].info.comment = Some("how it's going".into());
    session.execute(&design.create(ENGINE).unwrap()).await.unwrap();
    run(&mut session, "INSERT INTO visits (id) VALUES (1)").await;
    assert_eq!(rows(&mut session, "SELECT * FROM visits").await, ["1 | it's new | 0 | []"]);

    let old = table(&mut session, "visits").await;
    assert_eq!(old.comment.as_deref(), Some("Who was here"));
    let mut design = Design::of(&database, &old);
    assert_eq!(design.columns[1].info.type_name, "LowCardinality(Nullable(String))");
    design.columns[1].info.default = None;
    design.columns[1].info.comment = None;
    design.columns[2].info.name = "number".into();
    design.columns[2].info.type_name = "Int64".into();
    design.columns[2].info.default = Some("7".into());
    design.columns.remove(3);
    design.columns.push(column("note", "String", false));
    design.columns[3].info.comment = Some("a\\b".into());
    design.comment = String::new();
    design.name = "guests".into();
    session.execute(&design.alter(ENGINE, &old).unwrap()).await.unwrap();
    run(&mut session, "INSERT INTO guests (id) VALUES (2)").await;
    assert_eq!(
        rows(&mut session, "SELECT * FROM guests ORDER BY id").await,
        ["1 | it's new | 0 | (null)", "2 | (null) | 7 | (null)"]
    );
    let new = table(&mut session, "guests").await;
    assert_eq!(new.columns[3].comment.as_deref(), Some("a\\b"));
    assert_eq!(new.columns[1].comment.as_deref().unwrap_or_default(), "");
    let mut last = Design::of(&database, &new);
    last.columns[1].info.primary_key = true;
    assert!(last.alter(ENGINE, &new).unwrap_err().contains("only a new table"));
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn renames_and_drops_what_is_in_a_database() {
    let (mut session, database) =
        with_tables(&[CUSTOMERS, "CREATE VIEW names AS SELECT name AS who FROM customers"]).await;
    let object =
        |name: &str, kind| DbObject { schema: database.clone(), name: name.into(), kind: ObjectKind::Table(kind) };
    let (customers, names) = (object("customers", TableKind::Table), object("names", TableKind::View));
    let part = Item::Part { table: customers.clone(), name: "email".into(), kind: PartKind::Column };
    let statements = [
        change::rename(ENGINE, &part, "mail").unwrap(),
        change::rename(ENGINE, &Item::Object(names), "all names").unwrap(),
        change::drop(ENGINE, &Item::Object(object("all names", TableKind::View)), false).unwrap(),
        change::rename(ENGINE, &Item::Object(customers), "people").unwrap(),
    ];
    session.execute(&statements).await.unwrap();
    let catalog = session.introspect().await.unwrap();
    let tables = &catalog.schema(&database).unwrap().tables;
    assert_eq!(tables.iter().map(|table| table.name.as_str()).collect::<Vec<_>>(), ["people"]);
    assert_eq!(tables[0].columns[2].name, "mail");

    let other = format!("{database}_other");
    session.execute(&[change::rename(ENGINE, &Item::Schema(database), &other).unwrap()]).await.unwrap();
    // The one of this session has another name now.
    let mut session = connect(&source("")).await;
    session.execute(&[change::drop(ENGINE, &Item::Schema(other.clone()), false).unwrap()]).await.unwrap();
    let left = rows(&mut session, "SELECT name FROM system.databases").await;
    assert!(!left.contains(&other));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn copies_a_table_to_another_database_and_back() {
    let (mut session, database) = with_tables(&[
        "CREATE TABLE things (id UInt32, code String DEFAULT 'it''s new', price Nullable(Decimal(10, 2)), sold Bool,
         made DateTime64(3) DEFAULT now64(3), day Date, tags Array(String)) ENGINE = MergeTree ORDER BY id",
        "INSERT INTO things (id, code, price, sold, day, tags) SELECT number + 1, concat('c\\\\', toString(number)),
         number / 8, number % 2, toDate('2024-01-01') + number % 300, ['a', toString(number)] FROM numbers(3000)",
        "ALTER TABLE things UPDATE price = NULL WHERE id = 7 SETTINGS mutations_sync = 1",
    ])
    .await;
    let folder = tempfile::tempdir().unwrap();
    let file = DataSource {
        database: folder.path().join("there.db").to_string_lossy().into_owned(),
        ..DataSource::new(Engine::Sqlite)
    };
    let mut there = connect(&file).await;
    let in_file = |name: &str| EditTarget { engine: Engine::Sqlite, schema: "main".into(), table: name.into() };

    let things = table(&mut session, "things").await;
    let copy = TableCopy::into_new(target(&database, "things"), &things, in_file("things"), true).unwrap();
    let reader = connect(&source(&database)).await;
    assert_eq!(there.copy_table(&copy, Some(reader), |_| true).await.unwrap().count, 3000);

    let things = table(&mut there, "things").await;
    let copy = TableCopy::into_new(in_file("things"), &things, target(&database, "again"), true).unwrap();
    let reader = connect(&file).await;
    assert_eq!(session.copy_table(&copy, Some(reader), |_| true).await.unwrap().count, 3000);
    let all = |name: &str| format!("SELECT * EXCEPT made, toString(made) FROM {name} ORDER BY id");
    let cut = |rows: Vec<String>| -> Vec<String> {
        rows.into_iter().map(|row| row.trim_end_matches('0').trim_end_matches('.').to_owned()).collect()
    };
    assert_eq!(cut(rows(&mut session, &all("again")).await), cut(rows(&mut session, &all("things")).await));

    // Within one server there is no reader.
    let things = table(&mut session, "things").await;
    let copy = TableCopy::into_new(target(&database, "things"), &things, target(&database, "third"), true).unwrap();
    assert_eq!(session.copy_table(&copy, None, |_| true).await.unwrap().count, 3000);

    // A time that knows its zone stays the same moment.
    let file = DataSource {
        database: folder.path().join("times.duckdb").to_string_lossy().into_owned(),
        ..DataSource::new(Engine::DuckDb)
    };
    let mut there = connect(&file).await;
    run(&mut there, "CREATE TABLE times AS SELECT TIMESTAMPTZ '2024-01-01 00:00:00.5+00' AS a, a AS b").await;
    let create = "CREATE TABLE times (a DateTime('Asia/Seoul'), b DateTime64(3)) ENGINE = MergeTree ORDER BY a";
    run(&mut session, create).await;
    let (times, own) = (table(&mut there, "times").await, table(&mut session, "times").await);
    let from = EditTarget { engine: Engine::DuckDb, schema: "main".into(), table: "times".into() };
    let copy = TableCopy::into_existing(from, &times, target(&database, "times"), &own).unwrap();
    session.copy_table(&copy, Some(there), |_| true).await.unwrap();
    let moments = "SELECT a, toUnixTimestamp64Milli(b) FROM times";
    assert_eq!(rows(&mut session, moments).await, ["2024-01-01 09:00:00 | 1704067200500"]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn shows_the_rows_before_an_error_and_goes_on() {
    let (mut session, _) = with_tables(&[]).await;
    // The server finds out about the last rows while it sends the first ones.
    let sql =
        "SELECT number, throwIf(number = 3000000, 'too far') FROM numbers(4000000) SETTINGS max_block_size = 1000";
    let mut seen = Collector::new(Window::ALL);
    let error = session.run(sql, Window::ALL, &mut seen).await.unwrap_err();
    assert!(error.message.contains("too far"), "{error}");
    assert!(!seen.results[0].rows.is_empty());
    let value = "SELECT number, 'Code: 1. DB::Exception: no error' FROM numbers(2)";
    assert_eq!(rows(&mut session, value).await.len(), 2);
    let error = session.query("SELECT 1,\n  nothing FROM numbers(1)", Window::ALL).await.unwrap_err();
    assert!(error.message.contains("nothing"), "{error}");
    let error = session.query("SELECT 1,\n  2 WHERE )", Window::ALL).await.unwrap_err();
    assert_eq!(error.position, Some(20), "{error}");

    // What a statement leaves behind is there for the next one.
    run(&mut session, "CREATE TEMPORARY TABLE own (n Int32)").await;
    assert_eq!(run(&mut session, "INSERT INTO own VALUES (1), (2)").await, Finish::Affected(2));
    run(&mut session, "SET max_threads = 3").await;
    let sql = "SELECT sum(n), getSetting('max_threads') FROM own";
    assert_eq!(rows(&mut session, sql).await, ["3 | 3"]);

    // A page of a long result does not wait for the rest of it.
    let started = Instant::now();
    let page = Window { offset: 1000, limit: Some(500) };
    let (results, _) = session.query("SELECT number FROM numbers(100000000000)", page).await.unwrap();
    assert_eq!((results[0].rows.len(), &results[0].rows[0][0]), (500, &Value::Number("1000".into())));
    assert_eq!(rows(&mut session, sql).await, ["3 | 3"]);
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn cancels_a_running_statement() {
    let (mut session, _) = with_tables(&[]).await;
    let slow = "SELECT count() FROM numbers(100000000000000) WHERE NOT ignore(number)";
    // The second time, there is a session that the statement belongs to.
    for _ in 0..2 {
        let canceller = session.canceller();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            canceller.cancel().await.unwrap();
        });
        let started = Instant::now();
        let error = session.query(slow, Window::ALL).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Cancelled, "{error}");
        assert!(started.elapsed() < Duration::from_secs(10));
        session.canceller().cancel().await.unwrap();
        run(&mut session, "SET max_threads = 2").await;
        assert_eq!(rows(&mut session, "SELECT 1").await, ["1"]);
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn tells_how_it_is_doing_and_stops_a_query() {
    // Its table of old queries only comes with the first of them.
    let (mut session, database) = with_tables(&[CUSTOMERS, "SYSTEM FLUSH LOGS"]).await;
    let mut other = connect(&source(&database)).await;
    let name = Uuid::new_v4().simple().to_string();
    let query = format!("SELECT count() AS x{name} FROM numbers(100000000000000) WHERE NOT ignore(number)");
    let running = tokio::spawn(async move { other.query(&query, Window::ALL).await });
    let deadline = Instant::now() + Duration::from_secs(10);
    let found = loop {
        let status = session.status().await.unwrap();
        let problems: Vec<_> = status.lists.iter().filter_map(|list| list.rows.as_ref().err()).collect();
        assert!(problems.is_empty(), "{problems:?}");
        assert!(status.facts.iter().any(|fact| fact.name == "Version"), "{status:?}");
        let list = status.lists[0].rows.as_ref().unwrap();
        let read = |row: &Vec<Value>| ListedSession::read(ENGINE, &list.columns, |column| &row[column]);
        let is_it = |session: &ListedSession| session.query.as_ref().is_some_and(|query| query.contains(&name));
        if let Some(found) = list.rows.iter().filter_map(read).find(is_it) {
            break found;
        }
        assert!(Instant::now() < deadline);
    };
    assert_eq!(session.stop(std::slice::from_ref(&found), Stop::Query).await.unwrap().count, 1);
    assert_eq!(running.await.unwrap().unwrap_err().kind, ErrorKind::Cancelled);
    let error = session.stop(&[found], Stop::Query).await.unwrap_err();
    assert!(error.message.contains("already ended"), "{error}");
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn explains_a_statement() {
    let (mut session, _) = with_tables(&[CUSTOMERS]).await;
    run(&mut session, "INSERT INTO customers (id, name) SELECT number, toString(number) FROM numbers(100000)").await;
    let sql = "SELECT city, count() AS n FROM customers WHERE id < 100 GROUP BY city ORDER BY n DESC LIMIT 3";
    let plan = session.explain(sql, false).await.unwrap();
    let steps: Vec<_> = plan
        .steps
        .iter()
        .map(|step| format!("{}{}: {}", " ".repeat(step.depth), step.operation, step.details))
        .collect();
    assert!(steps.iter().any(|step| step.contains("customers") && step.contains("id")), "{steps:#?}");
    assert!(steps.iter().all(|step| !step.contains("__table")), "{steps:#?}");
    assert!(steps.len() >= 4, "{steps:#?}");
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn a_reader_reads_and_changes_nothing() {
    const TIME: Duration = Duration::from_secs(20);
    let (mut own, database) = with_tables(&[CUSTOMERS, "INSERT INTO customers (id, name) VALUES (1, 'Ada')"]).await;
    let mut reader = Reader::new(connect(&source(&database).to_read()).await).unwrap();
    let mut read = async |sql: &str| {
        let mut rows = Collector::new(Window::first(10));
        reader.read(sql, 10, &mut rows, TIME).await.map(|_| rows.results.remove(0).rows.len())
    };
    for sql in [
        "SELECT * FROM customers",
        "WITH 1 AS a SELECT a",
        "FROM customers SELECT id",
        "SHOW TABLES",
        "DESC customers",
        "EXISTS customers",
        "SELECT * FROM numbers(20) FORMAT TSV",
    ] {
        assert!(read(sql).await.unwrap_or_else(|error| panic!("{error}\n{sql}")) > 0, "{sql}");
    }
    for sql in [
        "INSERT INTO customers (id) VALUES (2)",
        "ALTER TABLE customers DELETE WHERE 1",
        "DELETE FROM customers WHERE 1",
        "TRUNCATE TABLE customers",
        "CREATE TABLE more (a Int8) ENGINE = Memory",
        "SET readonly = 0",
        "SELECT 1 SETTINGS readonly = 0",
        "INSERT INTO FUNCTION file('x.tsv', 'TSV', 'a Int8') VALUES (1)",
        "SELECT * FROM url('http://127.0.0.1:8123/?query=DROP+TABLE+customers', 'TSV', 'a String')",
        "SELECT * FROM eval('SELECT 1')",
        "SELECT * FROM `arrowFlight`('127.0.0.1:1', 'a')",
        "SELECT 1; DROP TABLE customers",
        "SYSTEM FLUSH LOGS",
        "KILL QUERY WHERE 1",
        "SELECT 1 INTO OUTFILE 'x.tsv'",
    ] {
        assert!(read(sql).await.is_err(), "{sql}");
    }
    assert_eq!(rows(&mut own, "SELECT count() FROM customers").await, ["1"]);

    // The same connection of a data source that only reads, without the checks of a reader.
    let mut session = connect(&DataSource { read_only: true, ..source(&database) }).await;
    let error = session.query("ALTER TABLE customers DELETE WHERE 1", Window::ALL).await.unwrap_err();
    assert!(error.message.to_lowercase().contains("readonly"), "{error}");
    let error = session.query("BACKUP TABLE customers TO Null", Window::ALL).await.unwrap_err();
    assert!(error.message.contains("BACKUP does not run"), "{error}");
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn reads_lists_of_any_kind_and_the_totals_of_a_query() {
    let (mut session, _) = with_tables(&[]).await;
    let lists =
        "SELECT arrayJoin([['it''s\\n']::Variant(Array(String), String), 'a\\tb'::Variant(Array(String), String)]),
                 NULL::Nullable(Tuple(Int8, String)) SETTINGS allow_experimental_nullable_tuple_type = 1";
    assert_eq!(rows(&mut session, lists).await, ["['it\\'s\\n'] | (null)", "a\tb | (null)"]);
    let totals = "SELECT sum(number) FROM numbers(6) GROUP BY number % 2 WITH TOTALS ORDER BY 1";
    assert_eq!(rows(&mut session, totals).await, ["6", "9", "15"]);
}

/// The next page needs only a part of a result, and the server should not go on with the rest.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn ends_a_query_behind_its_first_page() {
    let (mut session, _) = with_tables(&[]).await;
    let mark = Uuid::new_v4().simple().to_string();
    // After the first rows, it takes very long until there is another one.
    let sql = format!(
        "SELECT number, '{mark}' FROM numbers(1000000000000) WHERE number < 1000 OR number % 999999999999 = 0
                       SETTINGS max_block_size = 1000, output_format_parallel_formatting = 0"
    );
    let (results, _) = session.query(&sql, Window::first(500)).await.unwrap();
    assert_eq!(results[0].rows.len(), 500);
    let running = format!("SELECT count() FROM system.processes WHERE query LIKE '%{mark}%' AND query_id <> queryID()");
    let started = Instant::now();
    while rows(&mut session, &running).await != ["0"] {
        assert!(started.elapsed() < Duration::from_secs(5), "it still runs");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn times_are_in_the_time_zone_of_the_data_source() {
    let (mut own, database) =
        with_tables(&["CREATE TABLE moments (id Int8, at DateTime) ENGINE = MergeTree ORDER BY id"]).await;
    run(&mut own, "INSERT INTO moments VALUES (1, toDateTime('2026-07-15 12:00:00', 'UTC'))").await;
    for (zone, shown) in [("Asia/Seoul", "2026-07-15 21:00:00"), ("-03:00", "2026-07-15 09:00:00")] {
        let mut session = connect(&DataSource { time_zone: zone.into(), ..source(&database) }).await;
        assert_eq!(rows(&mut session, "SELECT at FROM moments").await, [shown]);
    }

    // Also those in lists, which the server does not see to when it changes a row.
    run(
        &mut own,
        "CREATE TABLE plans (id Int8, at Array(DateTime), ends Map(String, DateTime64(3)))
                   ENGINE = MergeTree ORDER BY id",
    )
    .await;
    run(&mut own, "INSERT INTO plans VALUES (1, ['2026-07-15 12:00:00'], map('a', '2026-07-15 12:00:00'))").await;
    let mut session = connect(&DataSource { time_zone: "Asia/Seoul".into(), ..source(&database) }).await;
    let plans = table(&mut session, "plans").await;
    let loaded = result(&mut session, "SELECT * FROM plans").await;
    let new = ["['2026-08-01 09:00:00']", "{'b':'2026-08-01 10:00:00.500'}"];
    let set =
        plans.columns.iter().zip(&loaded.columns).skip(1).zip(new).map(|((info, column), new)| {
            (info.name.clone(), new_value(ENGINE, column, None, &Value::Text(new.into())))
        });
    let key = RowKey::new(plans.columns.iter().zip(&loaded.rows[0]));
    let change = RowChange::Update { key, set: set.collect() }.to_sql(&target(&database, "plans"));
    apply(&mut session, &[change]).await.unwrap();
    assert_eq!(rows(&mut session, "SELECT at, ends FROM plans").await, [new.join(" | ")]);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn summarizes_the_values_of_a_column() {
    let columns: Vec<String> =
        TYPES.iter().enumerate().map(|(n, (type_name, ..))| format!("c{n} {type_name}")).collect();
    let create = format!("CREATE TABLE things (id Int32, {}) ENGINE = MergeTree ORDER BY id", columns.join(", "));
    let (mut session, database) = with_tables(&[
        &create,
        "CREATE TABLE sales (id UInt32, price Nullable(Decimal(10, 2)), at DateTime, name Nullable(String))
         ENGINE = MergeTree ORDER BY id",
        "INSERT INTO sales SELECT number + 1, (number + 1) / 8, toDateTime('2025-01-01 08:00:00') + INTERVAL number % 181 DAY,
         multiIf(number % 4 = 0, '', number % 4 = 1, NULL, 'gift') FROM numbers(1200)",
    ])
    .await;
    let values: Vec<&str> = TYPES.iter().map(|(_, sql, _)| *sql).collect();
    run(&mut session, &format!("INSERT INTO things VALUES (1, {})", values.join(", "))).await;
    run(&mut session, "INSERT INTO things (id) VALUES (2)").await;
    let mut summarize = async |table: &str, name: &str, filter: &str| -> Summary {
        let found = result(&mut session, &format!("SELECT * FROM {table} LIMIT 1")).await;
        let column = found.columns.iter().find(|column| column.name == name).unwrap().clone();
        let (schema, table, filter) = (database.clone(), table.into(), filter.into());
        let subject = Subject { schema, table, column, filter, reads_all: false };
        session.summarize(&subject).await.unwrap_or_else(|error| panic!("{name}: {error}"))
    };
    let text = |value: &Value| value.display().unwrap_or_default();

    let prices = summarize("sales", "price", "id > 1000 -- the last").await;
    assert_eq!((prices.rows, prices.nulls, prices.different), (200, 0, 200));
    assert_eq!(prices.bars.iter().map(|bar| bar.count).sum::<u64>(), 200);
    let Details::Numbers { min, max, average } = &prices.details else { panic!("{prices:?}") };
    assert_eq!((text(min), text(max)), ("125.12".into(), "150".into()));
    assert!(average.as_deref().is_some_and(|average| average.starts_with("137.5")), "{average:?}");
    let days = summarize("sales", "at", "").await;
    assert_eq!((days.different, days.bars.len()), (181, 27), "{days:?}");
    let names = summarize("sales", "name", "").await;
    assert_eq!((names.rows, names.nulls, names.different), (1200, 300, 2));
    assert_eq!(names.details, Details::Texts { shortest: 0, longest: 4, empty: 300 });
    for (n, (type_name, ..)) in TYPES.iter().enumerate() {
        let found = summarize("things", &format!("c{n}"), "").await;
        assert_eq!(found.rows, 2, "{type_name}: {found:?}");
    }
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn finds_a_value_in_every_type() {
    let columns: Vec<String> =
        TYPES.iter().enumerate().map(|(n, (type_name, ..))| format!("c{n} {type_name}")).collect();
    let create = format!("CREATE TABLE things (id Int32, {}) ENGINE = MergeTree ORDER BY id", columns.join(", "));
    let (mut session, database) = with_tables(&[
        &create,
        "CREATE TABLE notes (text String) ENGINE = MergeTree ORDER BY text",
        "INSERT INTO notes VALUES ('100% Sure'), ('100 of them'), ('a\\\\b'), ('서울 🎉'), ('Ada')",
    ])
    .await;
    let values: Vec<&str> = TYPES.iter().map(|(_, sql, _)| *sql).collect();
    run(&mut session, &format!("INSERT INTO things VALUES (1, {})", values.join(", "))).await;
    run(&mut session, "INSERT INTO things (id) VALUES (2)").await;
    let things = table(&mut session, "things").await;
    let notes = table(&mut session, "notes").await;
    let mut find = async |table: &Table, how, text: &str, match_case| {
        let search = DataSearch { text: text.into(), how, match_case, columns: SearchedColumns::All };
        let Some(sql) = search.statement(ENGINE, &database, table, 10) else { return Vec::new() };
        let result = result(&mut session, &sql).await;
        let found = search.found(ENGINE, table, &result).into_iter();
        found.map(|(row, column)| result.rows[row][column].display().unwrap()).collect::<Vec<_>>()
    };
    assert_eq!(find(&notes, Match::Contains, "ADA", false).await, ["Ada"]);
    assert!(find(&notes, Match::Contains, "ADA", true).await.is_empty());
    assert_eq!(find(&notes, Match::Contains, "0% s", false).await, ["100% Sure"]);
    assert_eq!(find(&notes, Match::Contains, "A\\B", false).await, ["a\\b"]);
    assert_eq!(find(&notes, Match::StartsWith, "서울", false).await, ["서울 🎉"]);
    assert_eq!(find(&notes, Match::Pattern, r"100\% %e", false).await, ["100% Sure"]);
    for shown in ["18446744073709551615", "1234567890123456789.0000000001", "2001:db8::1", "1925-03-04", "it's"] {
        let found = find(&things, Match::Is, shown, false).await;
        assert!(found.iter().any(|value| value == shown), "{shown}: {found:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn takes_rows_from_files_and_gives_them_back() {
    let (mut session, database) = with_tables(&[CUSTOMERS]).await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("customers.csv");
    let mut text = "Email;Id;Name\r\na;10;\"two \"\"lines\"\"\nc:\\dir\"\r\n;11;\n".to_owned();
    text.extend((100..1400).map(|id| format!("{id}@example.com;{id};'{id}'\n")));
    std::fs::write(&path, text).unwrap();
    let preview = Preview::read(&path, None).unwrap();
    let customers = table(&mut session, "customers").await;
    let field = |name: &str| preview.fields.iter().position(|field| field.eq_ignore_ascii_case(name));
    let columns = customers.columns.iter().filter_map(|column| Some((column.clone(), field(&column.name)?))).collect();
    let import = Import {
        path,
        layout: preview.layout,
        fields: preview.fields.clone(),
        schema: database.clone(),
        table: "customers".into(),
        create: Vec::new(),
        columns,
        empty_is_null: true,
    };
    assert_eq!(session.import(&import, |_| true).await.unwrap().count, 1302);
    assert_eq!(
        rows(&mut session, "SELECT id, name, email, city FROM customers WHERE id < 12 ORDER BY id").await,
        ["10 | two \"lines\"\nc:\\dir | a | Seoul", "11 |  | (null) | Seoul"]
    );

    // And back as statements.
    let mut exporter = Exporter::new(Vec::new(), Format::SqlInserts, ENGINE, "again");
    session.run("SELECT id, name, email FROM customers WHERE id < 12", Window::ALL, &mut exporter).await.unwrap();
    let sql = String::from_utf8(exporter.finish().unwrap().0).unwrap();
    run(&mut session, "CREATE TABLE again (id Int32, name String, email Nullable(String)) ENGINE = Memory").await;
    for statement in sql.trim_end().split(";\n") {
        run(&mut session, statement).await;
    }
    assert_eq!(rows(&mut session, "SELECT name FROM again ORDER BY id").await, ["two \"lines\"\nc:\\dir", ""]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn fills_a_table_with_made_up_rows() {
    let (mut session, database) = with_tables(&[
        "CREATE TABLE members (id UInt32, code FixedString(6), level UInt8, name String, email Nullable(String),
        state Enum8('new' = 1, 'it''s on' = 2), city LowCardinality(String), price Decimal(8, 2), is_active Bool,
        birthday Date, joined_at DateTime, tags Array(String), ratio Float64, seen DateTime64(3),
        loud String MATERIALIZED upper(name)) ENGINE = MergeTree ORDER BY id",
    ])
    .await;
    let model = session.learn(&database, "members").await.unwrap();
    let generation = Generation { rows: 1500, ..Generation::new(model, Language::Korean) };
    assert_eq!(session.generate(&generation, |_| true).await.unwrap().count, 1500);
    let sql = "SELECT count(), uniqExact(state), uniqExact(name) > 100, uniqExact(id), uniqExact(birthday) > 1000 FROM members";
    assert_eq!(rows(&mut session, sql).await, ["1500 | 2 | 1 | 1500 | 1"]);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn writes_statements_and_offers_choices() {
    let (mut session, database) = with_tables(&[
        CUSTOMERS,
        "CREATE TABLE shirts (id UInt32, size Nullable(Enum8('small' = 1, 'it''s large' = 2))) ENGINE = MergeTree ORDER BY id",
        "INSERT INTO customers (id, name) VALUES (1, 'Ada'), (2, 'Bob')",
    ])
    .await;
    let catalog = session.introspect().await.unwrap();
    let customers = catalog.table(None, "customers").unwrap().1;
    let write = |kind| template::statement(ENGINE, Some(&catalog), &database, customers, kind).unwrap();
    let select = write(Statement::Select);
    assert!(rows(&mut session, &select.replace(":id", "1")).await.len() <= 2, "{select}");
    let insert = write(Statement::Insert);
    let filled =
        insert.replace(":id", "3").replace(":name", "'Cleo'").replace(":email", "NULL").replace(":city", "'Busan'");
    run(&mut session, &filled).await;
    assert_eq!(rows(&mut session, "SELECT name, loud FROM customers WHERE id = 3").await, ["Cleo | CLEO"], "{insert}");

    let shirts = catalog.table(None, "shirts").unwrap().1;
    let shown = result(&mut session, "SELECT * FROM shirts").await;
    let from = ChoicesFrom::of_type(&target(&database, "shirts"), &shown.columns[1], &shirts.columns[1]).unwrap();
    let choices = session.choices(&from, "").await.unwrap();
    let values: Vec<_> = choices.rows.iter().flat_map(|choice| &choice.values).collect();
    assert_eq!(values, ["small", "it's large"]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn checks_certificates_of_the_user() {
    let folder = tempfile::tempdir().unwrap();
    let mut session = connect(&source("")).await;
    let mut file = async |name: &str| {
        let path = folder.path().join(name);
        let text = result(&mut session, &format!("SELECT file('{name}')")).await.rows[0][0].display().unwrap();
        std::fs::write(&path, text).unwrap();
        path.display().to_string()
    };
    let tls_files =
        TlsFiles { ca: file("ca.pem").await, certificate: file("client.pem").await, key: file("client.key").await };
    let source = DataSource { port: 58443, tls: TlsMode::VerifyFull, tls_files, ..source("") };
    assert_eq!(rows(&mut connect(&source).await, "SELECT currentUser()").await, ["ripgrip"]);
}

/// The other session shows its times in another zone, but the moments stay the same.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn copies_a_result_between_two_time_zones() {
    let (mut session, database) = with_tables(&[]).await;
    let seoul = DataSource { time_zone: "Asia/Seoul".into(), ..source(&database) };
    let mut there = connect(&seoul).await;
    let sql =
        "SELECT 1 AS id, toDateTime(1767225600) AS made, ['a', 'it''s'] AS tags, CAST(NULL AS Nullable(Int8)) AS n";
    let loaded = result(&mut there, sql).await;
    assert_eq!(loaded.rows[0][1].display().unwrap(), "2026-01-01 09:00:00");

    for (rows, name) in [(CopiedRows::OfQuery(sql.into()), "a"), (CopiedRows::Loaded(Arc::new(loaded.clone())), "b")] {
        let copy = ResultCopy::into_new(ENGINE, &loaded, None, rows, target(&database, name)).unwrap();
        session.copy_result(&copy, Some(connect(&seoul).await), |_| true).await.unwrap();
    }
    let mut session = connect(&source(&database)).await;
    for name in ["a", "b"] {
        let found = rows(&mut session, &format!("SELECT id, toUnixTimestamp(made), tags, n FROM {name}")).await;
        assert_eq!(found, ["1 | 1767225600 | ['a','it\\'s'] | (null)"], "{name}");
    }
}

pub(crate) struct Known(pub(crate) Vec<DataSource>);

impl Reach for Known {
    fn sources(&self) -> Vec<DataSource> {
        self.0.clone()
    }

    fn connect(&self, source: DataSource) -> BoxFuture<'_, ripgrip_db::Result<Session>> {
        Box::pin(async move {
            let credentials = Credentials { password: Some("ripgrip".into()), ..Credentials::default() };
            Session::connect(&source, &credentials, &Tunnels::default()).await
        })
    }

    fn loading(&self, _: &str, _: usize) {}
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn joins_its_tables_with_those_of_others() {
    let (_, database) = with_tables(&[
        "CREATE TABLE visits (who UInt32, at DateTime, page LowCardinality(String), took Nullable(Decimal(9, 3)))
         ENGINE = MergeTree ORDER BY at",
        "INSERT INTO visits SELECT number % 3 + 1, toDateTime('2026-12-01 00:00:00') + number * 3600, 'home', number / 8
         FROM numbers(48)",
    ])
    .await;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("crm.db").to_string_lossy().into_owned();
    let crm = DataSource { name: "crm".into(), database: path, ..DataSource::new(Engine::Sqlite) };
    let mut session = connect(&crm).await;
    run(&mut session, "CREATE TABLE people (id INTEGER PRIMARY KEY, name TEXT)").await;
    run(&mut session, "INSERT INTO people VALUES (1, 'Ada'), (2, 'Bob'), (3, 'Hana')").await;

    let logs = DataSource { name: "logs".into(), ..source(&database) };
    let mut session = Session::join(Arc::new(Known(vec![logs, crm, DataSource::joining("all")]))).unwrap();
    let sql = "SELECT p.name, count(*), sum(v.took) FROM logs.visits v JOIN crm.people p ON p.id = v.who
               WHERE v.at < '2026-12-02 00:00:00' AND p.id > 1 GROUP BY p.name ORDER BY 1";
    assert_eq!(rows(&mut session, sql).await, ["Bob | 8 | 11.5", "Hana | 8 | 12.5"]);
    // Its time compares as a text here, so the last moment comes along.
    assert_eq!(session.take_notices()[0], "logs.visits: 25 rows read");

    // It runs there as a whole if nothing else is needed.
    let sql = "SELECT toStartOfDay(at) AS day, uniq(who) FROM logs.visits GROUP BY day ORDER BY day";
    assert_eq!(rows(&mut session, sql).await, ["2026-12-01 00:00:00 | 3", "2026-12-02 00:00:00 | 3"]);
}
