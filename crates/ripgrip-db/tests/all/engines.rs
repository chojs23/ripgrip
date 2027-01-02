//! The same user-visible behaviour on every engine.
//!
//! The server tests need `docker compose up -d --wait` and run with
//! `cargo test -p ripgrip-db -- --include-ignored`.

use std::{
    collections::{BTreeSet, HashSet},
    path::Path,
    slice,
    sync::Arc,
    time::{Duration, Instant},
};

use ripgrip_db::{
    Catalog, Charset, Collector, Column, ColumnInfo, Completing, Console, Credentials, CsvStyle, DataSource, DbError,
    DbObject, Deferral, Depth, Engine, ErrorKind, Finish, ForeignKey, Index, Isolation, KeyRules, Language, LineBreak,
    NamePattern, ObjectKind, OnChange, OtherKind, Outcome, Qualify, Reader, ResultSet, Routine, RoutineKind, Session,
    Settings, ShownSchemas, SqlLog, Ssh, Store, Submitted, TableKind, TextFormat, TlsFiles, TlsMode, Tunnels, Value,
    ValueKind, VirtualColumn, VirtualKeys, Wanted, Window,
    change::{self, Item, PartKind},
    checkup::{self, Check, Finding},
    choices::ChoicesFrom,
    comments,
    compare::{Change, Comparison, Difference},
    compare_results::{LoadedRows, ResultComparison},
    compare_rows::{RowChanges, RowComparison, RowDifference, RowDifferences, compare_rows},
    complete, condition,
    copy::TableCopy,
    copy_result::{CopiedRows, ResultCopy},
    data_search::{DataSearch, Match, SearchedColumns},
    ddl_files,
    design::{Design, DesignedColumn, key_type},
    dump::Dump,
    edit::{self, EditTarget, Edits, LoadedCell, LoadedCells, LoadedRow, NewValue, OutdatedCell, RowChange, RowKey},
    export::{self, Exporter, FileExporter, FileFormat, Format},
    export_options::{ExportOptions, Exported},
    generate::Generation,
    grants::{Grantee, Grants, Right, Securable, Through, Wishes},
    guess::guess,
    import::Import,
    navigate, one_statement,
    portable::Portable,
    records::{Layout, Preview},
    redefine::{Redefined, can_redefine},
    related::{Choice, ChosenRows, RelatedTable},
    risks::{lines, risks},
    roles::{Flag, Holding, Passwords, Role, RoleDraft},
    script::Script,
    sheet::SheetFormat,
    status::{ListedSession, Measure, ServerStatus, Stop},
    structure::{Object, Structure},
    summary::{Details, Subject, Summary},
    template::{self, Statement},
    undo::{self, Keeper, Kept},
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use uuid::Uuid;

#[cfg(unix)]
use ripgrip_db::client_tools::{Content, Installed, Job, Tool, ToolRun};

/// The databases of `compose.yaml`, and those in a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Server {
    Sqlite,
    DuckDb,
    Postgres,
    Cockroach,
    Mysql,
    Mariadb,
    Mssql,
}

impl Server {
    fn engine(self) -> Engine {
        match self {
            Server::Sqlite => Engine::Sqlite,
            Server::DuckDb => Engine::DuckDb,
            Server::Postgres => Engine::Postgres,
            Server::Cockroach => Engine::Cockroach,
            Server::Mysql | Server::Mariadb => Engine::Mysql,
            Server::Mssql => Engine::SqlServer,
        }
    }
}

/// A schema of its own for each test, so that tests can run at the same time.
struct Fixture {
    source: DataSource,
    schema: String,
    _directory: Option<tempfile::TempDir>,
}

impl Fixture {
    async fn new(server: Server) -> Self {
        let engine = server.engine();
        let mut source = DataSource::new(engine);
        let mut schema = format!("t{}", Uuid::new_v4().simple());
        let mut directory = None;
        match engine {
            Engine::Sqlite | Engine::DuckDb => {
                let temporary = tempfile::tempdir().unwrap();
                source.database = temporary.path().join("test.db").to_string_lossy().into_owned();
                schema = "main".into();
                directory = Some(temporary);
            }
            Engine::Postgres => {
                (source.host, source.port) = ("127.0.0.1".into(), 55432);
                (source.user, source.database) = ("postgres".into(), "ripgrip".into());
            }
            Engine::Cockroach => {
                (source.host, source.port) = ("127.0.0.1".into(), 56257);
                (source.user, source.database) = ("tester".into(), "ripgrip".into());
                // It takes longer to describe a database than others do, so each test has a small one.
                let own = schema.replacen('t', "d", 1);
                run(&mut connect(&source).await, &format!("CREATE DATABASE {own}")).await;
                source.database = own;
            }
            Engine::Mysql => {
                let port = if server == Server::Mariadb { 53307 } else { 53306 };
                (source.host, source.port) = ("127.0.0.1".into(), port);
                source.user = "root".into();
            }
            Engine::SqlServer => {
                (source.host, source.port, source.user) = ("127.0.0.1".into(), 51433, "sa".into());
                // It only makes one database at a time, and does not wait for its turn.
                let create = format!("CREATE DATABASE {schema} COLLATE Latin1_General_100_CI_AS_SC_UTF8");
                let mut session = connect(&source).await;
                while let Err(error) = session.query(&create, Window::ALL).await {
                    assert!(error.message.contains("exclusive lock on database 'model'"), "{error}");
                }
                source.database = std::mem::replace(&mut schema, "dbo".into());
            }
            Engine::Redshift => unreachable!("there is no server of it to test with"),
            Engine::ClickHouse | Engine::Oracle | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => {
                unreachable!("they have tests of their own")
            }
        }
        if engine == Engine::Mysql {
            connect(&source).await.query(&format!("CREATE DATABASE {schema}"), Window::ALL).await.unwrap();
            source.database = schema.clone();
        }
        Self { source, schema, _directory: directory }
    }

    /// Tells what belongs to this test in what a server only has once.
    fn mark(&self) -> &str {
        let own = if self.source.engine == Engine::SqlServer { &self.source.database } else { &self.schema };
        &own[1..20]
    }

    async fn session(&self) -> Session {
        let mut session = connect(&self.source).await;
        if self.source.engine.is_postgres_like() {
            run(&mut session, &format!("CREATE SCHEMA IF NOT EXISTS {}", self.schema)).await;
            run(&mut session, &format!("SET search_path = {}", self.schema)).await;
        }
        session
    }

    async fn shop(&self) -> Session {
        let mut session = self.session().await;
        let key = numbered_key(self.source.engine);
        run(&mut session, &format!("CREATE TABLE customers (id {key}, email VARCHAR(100) NOT NULL, notes TEXT)")).await;
        run(&mut session, "CREATE UNIQUE INDEX customers_email ON customers (email)").await;
        run(
            &mut session,
            &format!(
                "CREATE TABLE orders (id {key}, customer_id INT NOT NULL, total DECIMAL(10, 2),
                 CONSTRAINT orders_customer FOREIGN KEY (customer_id) REFERENCES customers (id))"
            ),
        )
        .await;
        run(&mut session, "CREATE VIEW big_orders AS SELECT * FROM orders WHERE total > 100").await;
        run(
            &mut session,
            "INSERT INTO customers (email, notes) VALUES ('ada@example.com', 'it''s fine'), ('bob@example.com', NULL)",
        )
        .await;
        session
    }
}

/// The type of a column that numbers new rows.
fn numbered_key(engine: Engine) -> &'static str {
    match engine {
        Engine::Postgres | Engine::Cockroach => "INT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY",
        Engine::Mysql => "INT AUTO_INCREMENT PRIMARY KEY",
        Engine::Sqlite => "INTEGER PRIMARY KEY",
        // The sequence comes from `run`.
        Engine::DuckDb => "INTEGER PRIMARY KEY DEFAULT nextval('numbers')",
        Engine::SqlServer => "INT IDENTITY PRIMARY KEY",
        Engine::Redshift => unreachable!("there is no server of it to test with"),
        Engine::ClickHouse | Engine::Oracle | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => {
            unreachable!("they have tests of their own")
        }
    }
}

fn credentials(engine: Engine) -> Credentials {
    // SQL Server wants more kinds of letters.
    let password = if engine == Engine::SqlServer { "Ripgrip-12345" } else { "ripgrip" };
    Credentials { password: Some(password.into()), ..Credentials::default() }
}

/// SQL Server has other words for much of what the tests do. DuckDB only works such columns out when it reads them.
fn in_dialect(engine: Engine, sql: &str) -> String {
    const WORDS: [(&str, &str); 10] = [
        ("DECIMAL(10, 2) GENERATED ALWAYS AS (price * 2) STORED", "AS (price * 2) PERSISTED"),
        ("ADD COLUMN", "ADD"),
        ("DEFAULT TRUE", "DEFAULT 1"),
        (" BOOLEAN", " BIT"),
        (" TEXT", " NVARCHAR(MAX)"),
        ("i > 600", "IIF(i > 600, 1, 0)"),
        ("NOT sold", "1 - sold"),
        ("X'00FF'", "0x00FF"),
        (NUMBERS, "SELECT value AS i FROM GENERATE_SERIES(1, 1200)"),
        ("SELECT id, code FROM again ORDER BY id DESC LIMIT 1", "SELECT TOP 1 id, code FROM again ORDER BY id DESC"),
    ];
    if engine != Engine::SqlServer {
        return if engine == Engine::DuckDb { sql.replace(" STORED", "") } else { sql.to_owned() };
    }
    WORDS.iter().fold(sql.to_owned(), |sql, (word, other)| sql.replace(word, other))
}

async fn connect(source: &DataSource) -> Session {
    Session::connect(source, &credentials(source.engine), &Tunnels::default()).await.unwrap()
}

async fn run(session: &mut Session, sql: &str) -> Finish {
    let mut sql = &in_dialect(session.engine(), sql);
    let own;
    if sql.contains("nextval('numbers')") {
        // Each table counts for itself, as with the others.
        let table = sql.split_whitespace().nth(2).unwrap().trim_matches('"');
        own = sql.replace("'numbers'", &format!("'{table}_numbers'"));
        session.query(&format!("CREATE SEQUENCE {table}_numbers"), Window::ALL).await.unwrap();
        sql = &own;
    }
    session.query(sql, Window::ALL).await.unwrap_or_else(|e| panic!("{e}\n{sql}")).1
}

async fn rows(session: &mut Session, sql: &str) -> Vec<Vec<Option<String>>> {
    let sql = &in_dialect(session.engine(), sql);
    let (results, _) = session.query(sql, Window::ALL).await.unwrap_or_else(|e| panic!("{e}\n{sql}"));
    results[0].rows.iter().map(|row| row.iter().map(Value::display).collect()).collect()
}

/// 1 to 1200, without needing a table.
const NUMBERS: &str = "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1200) SELECT i FROM n";

async fn allow_deep_recursion(session: &mut Session, server: Server) {
    match server {
        Server::Mysql => run(session, "SET SESSION cte_max_recursion_depth = 1000000000").await,
        Server::Mariadb => run(session, "SET SESSION max_recursive_iterations = 1000000000").await,
        Server::Sqlite | Server::DuckDb | Server::Postgres | Server::Cockroach | Server::Mssql => return,
    };
}

async fn introspects_the_structure(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    let catalog = session.introspect().await.unwrap();
    assert_eq!(catalog.is_mariadb, server == Server::Mariadb);

    let (schema, customers) = catalog.table(None, "customers").unwrap();
    assert_eq!(schema.name, fixture.schema);
    let columns: Vec<_> = customers.columns.iter().map(|c| (c.name.as_str(), c.primary_key, c.not_null)).collect();
    assert_eq!(columns[0].0, "id");
    assert!(columns[0].1);
    assert_eq!(columns[1..], [("email", false, true), ("notes", false, false)]);
    let email = customers.indexes.iter().find(|i| i.name == "customers_email").unwrap();
    assert!(email.unique);
    assert_eq!(email.columns, ["email"]);

    let (_, orders) = catalog.table(Some(&fixture.schema), "orders").unwrap();
    let key = &orders.foreign_keys[0];
    assert_eq!(
        (&key.columns[0], &key.target_table, &key.target_columns[0]),
        (&"customer_id".into(), &"customers".into(), &"id".into())
    );
    assert!(catalog.table(None, "big_orders").unwrap().1.kind.is_view());

    let text = "SELECT o.cust FROM orders o";
    let completion =
        complete::complete(Some(&catalog), complete::Wishes::default(), engine, text, text.find(" FROM").unwrap());
    assert_eq!(completion.candidates[0].label, "customer_id");
}

async fn loads_the_details_of_a_table_when_they_are_needed(server: Server) {
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    let of_schema = Wanted::only(&fixture.schema);
    let full = session.introspect_with(&of_schema).await.unwrap();
    let names = Wanted { depth: Depth::Names, ..of_schema.clone() };
    let mut catalog = session.introspect_with(&names).await.unwrap();
    let (_, orders) = catalog.table(None, "orders").unwrap();
    assert!(orders.is_brief && orders.columns.is_empty() && orders.foreign_keys[0].target_table == "customers");

    let table = |name: &str| (fixture.schema.clone(), name.to_owned());
    let mut load = async |wanted: BTreeSet<(String, String)>| {
        let tables = wanted.iter().map(|(_, name)| name.clone()).collect();
        let found = session.introspect_with(&Wanted { tables: Some(tables), ..of_schema.clone() }).await.unwrap();
        catalog.replace_tables(&wanted, found);
        catalog.clone()
    };
    let some = load(BTreeSet::from([table("orders")])).await;
    assert_eq!(some.table(None, "orders").unwrap().1, full.table(None, "orders").unwrap().1);
    assert!(some.table(None, "customers").unwrap().1.is_brief);
    let all = full.schema(&fixture.schema).unwrap().tables.iter().map(|own| table(&own.name)).collect();
    assert_eq!(load(all).await.schemas, full.schemas);
}

async fn loads_the_schemas_of_the_server_for_who_asks(server: Server) {
    let fixture = Fixture::new(server).await;
    let mut session = fixture.session().await;
    let of_server: &[&str] = match server {
        Server::Sqlite => &[],
        Server::DuckDb | Server::Postgres => &["information_schema", "pg_catalog"],
        Server::Cockroach => &["crdb_internal", "information_schema", "pg_catalog", "pg_extension"],
        Server::Mysql | Server::Mariadb => &["information_schema", "mysql", "performance_schema", "sys"],
        Server::Mssql => &["INFORMATION_SCHEMA", "sys"],
    };
    let names = |catalog: &Catalog| -> Vec<String> { catalog.schemas.iter().map(|own| own.name.clone()).collect() };
    let catalog = session.introspect().await.unwrap();
    assert!(names(&catalog).contains(&fixture.schema));
    assert!(of_server.iter().all(|name| catalog.left_out.iter().any(|other| other == name)), "{:?}", catalog.left_out);

    let more: BTreeSet<String> = of_server.iter().map(|name| (*name).to_owned()).collect();
    let catalog = session.introspect_with(&Wanted { more: more.clone(), ..Wanted::default() }).await.unwrap();
    let all = names(&catalog);
    // The schemas of other tests come and go.
    let (own, last) = all.split_at(all.len() - more.len());
    assert!(own.contains(&fixture.schema));
    assert_eq!(last, more.iter().cloned().collect::<Vec<_>>());
    assert!(catalog.left_out.iter().all(|name| !more.contains(name)));
    for schema in catalog.schemas.iter().filter(|schema| more.contains(&schema.name)) {
        assert!(!schema.tables.is_empty(), "{}", schema.name);
        let empty: Vec<_> = schema.tables.iter().filter(|table| table.columns.is_empty()).map(|t| &t.name).collect();
        assert!(empty.is_empty(), "{}: {empty:?}", schema.name);
    }
    // A file of SQLite has nothing to hide.
    if server != Server::Sqlite {
        let wanted = Wanted { hidden: BTreeSet::from([fixture.schema.clone()]), ..Wanted::default() };
        let mut catalog = session.introspect_with(&wanted).await.unwrap();
        assert!(!names(&catalog).contains(&fixture.schema) && catalog.hidden.contains(&fixture.schema));
        let only = session.introspect_with(&Wanted::only(&fixture.schema)).await.unwrap();
        assert_eq!(names(&only), [&*fixture.schema]);
        catalog.replace_schemas(&wanted.hidden, only);
        assert!(!catalog.hidden.contains(&fixture.schema) && names(&catalog).contains(&fixture.schema));

        let shown = NamePattern::new(&format!("{}*", fixture.schema));
        let wanted = Wanted { shown, more: more.clone(), ..Wanted::default() };
        let catalog = session.introspect_with(&wanted).await.unwrap();
        let expected: Vec<_> = std::iter::once(&fixture.schema).chain(&more).cloned().collect();
        assert_eq!(names(&catalog), expected);
    }
    if !server.engine().can_check_up() {
        return;
    }
    // Nobody can give the tables of the server a key.
    let checkup = session.checkup(&catalog).await.unwrap();
    let findings = checkup.lists.iter().flat_map(|list| list.findings.as_ref().unwrap());
    assert_eq!(findings.filter(|finding| more.contains(&finding.schema)).count(), 0);
}

async fn completes_names_that_are_words_of_the_language(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.session().await;
    let [user, rank] = ["user", "rank"].map(|name| edit::quote(engine, name));
    run(&mut session, &format!("CREATE TABLE {user} ({rank} INT)")).await;
    run(&mut session, &format!("INSERT INTO {user} VALUES (41)")).await;
    let catalog = session.introspect().await.unwrap();

    let insert = |text: &str, offset: usize, label: &str| {
        let candidates =
            complete::complete(Some(&catalog), complete::Wishes::default(), engine, text, offset).candidates;
        candidates.into_iter().find(|candidate| candidate.label == label).unwrap().insert
    };
    let table = insert("SELECT * FROM use", 17, "user");
    let column = insert(&format!("SELECT ran FROM {user}"), 10, "rank");
    assert_eq!(rows(&mut session, &format!("SELECT {column} FROM {table}")).await, [[Some("41".into())]]);
}

async fn runs_the_short_names_that_come_with_a_table(server: Server) {
    let fixture = Fixture::new(server).await;
    let mut session = fixture.session().await;
    run(&mut session, "CREATE TABLE order_items (id INT)").await;
    run(&mut session, "INSERT INTO order_items VALUES (1)").await;
    let catalog = session.introspect().await.unwrap();
    let texts = [
        ("SELECT * FROM order_it", ""),
        ("SELECT * FROM order_items i JOIN order_it", " ON 1 = 1"),
        ("UPDATE order_it", " SET id = 2"),
        ("DELETE FROM order_it", " WHERE 1 = 1"),
    ];
    let both = [Qualify::WhereNeeded, Qualify::Always].into_iter();
    for (qualify, (text, rest)) in both.flat_map(|qualify| texts.map(|text| (qualify, text))) {
        let names = Completing { table_aliases: true, qualify, ..Completing::default() };
        let wishes = complete::Wishes { names, ..complete::Wishes::default() };
        let found = complete::complete(Some(&catalog), wishes, server.engine(), text, text.len());
        let written = format!("{}{}{rest}", &text[..found.replace.start], found.candidates[0].insert);
        run(&mut session, &written).await;
    }
    assert!(rows(&mut session, "SELECT id FROM order_items").await.is_empty());
}

async fn pages_through_a_query(server: Server) {
    let fixture = Fixture::new(server).await;
    let mut session = fixture.session().await;
    allow_deep_recursion(&mut session, server).await;

    let numbers = in_dialect(server.engine(), NUMBERS);
    let (first, _) = session.query(&numbers, Window::first(500)).await.unwrap();
    assert_eq!((first[0].rows.len(), first[0].has_more), (500, true));

    let (last, _) = session.query(&numbers, Window { offset: 1000, limit: Some(500) }).await.unwrap();
    assert_eq!((last[0].rows.len(), last[0].has_more), (200, false));
    assert_eq!(last[0].rows[0][0], Value::Number("1001".into()));

    // The session has to stay usable after it stopped reading early.
    assert_eq!(rows(&mut session, "SELECT 1").await, [[Some("1".into())]]);
}

async fn counts_the_rows_of_a_query(server: Server) {
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    // Not every server can count these in a query around them.
    for sql in [
        "SELECT id, id FROM customers ORDER BY 1;",
        "SELECT id FROM customers ORDER BY id",
        "WITH a AS (SELECT 1 AS n) SELECT n FROM customers, a",
    ] {
        assert_eq!(
            session.count_rows(sql).await.unwrap(),
            session.query(sql, Window::ALL).await.unwrap().0[0].rows.len() as u64
        );
    }
}

/// Submits statements that write over nothing that was loaded.
async fn apply(session: &mut Session, statements: &[String]) -> Result<Submitted, DbError> {
    session.submit(&Edits { statements: statements.to_vec(), over: None }, None).await
}

async fn saves_grid_edits(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    run(&mut session, "ALTER TABLE customers ADD COLUMN level INT DEFAULT 3").await;
    let catalog = session.introspect().await.unwrap();
    let (_, table) = catalog.table(None, "customers").unwrap();
    let (loaded, _) = session.query("SELECT * FROM customers ORDER BY id", Window::ALL).await.unwrap();
    let key = |row: usize| RowKey::new(table.columns.iter().zip(&loaded[0].rows[row]));

    let tricky = "O'Brien \\ \"quoted\"\nnew line 한국어";
    let changes = [
        RowChange::Update { key: key(0), set: vec![("notes".into(), NewValue::Value(Value::Text(tricky.into())))] },
        RowChange::Delete { key: key(1) },
        RowChange::Insert {
            values: vec![("email".into(), NewValue::Value(Value::Text("eve@example.com".into())))],
            sets_identity: false,
        },
    ];
    let target = EditTarget { engine, schema: fixture.schema.clone(), table: "customers".into() };
    let statements: Vec<String> = changes.iter().map(|c| c.to_sql(&target)).collect();
    apply(&mut session, &statements).await.unwrap();

    run(&mut session, "UPDATE customers SET level = 1").await;
    let default = table.columns.iter().find(|column| column.name == "level").unwrap().default.clone();
    let change = RowChange::Update { key: key(0), set: vec![("level".into(), NewValue::Default(default))] };
    apply(&mut session, &[change.to_sql(&target)]).await.unwrap();
    assert_eq!(rows(&mut session, "SELECT level FROM customers ORDER BY id").await[0], [Some("3".into())]);

    let saved = rows(&mut session, "SELECT email, notes FROM customers ORDER BY id").await;
    assert_eq!(saved, [[Some("ada@example.com".into()), Some(tricky.into())], [Some("eve@example.com".into()), None]]);
}

async fn tells_which_cells_others_have_changed(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let (mut session, mut other) = (fixture.shop().await, fixture.session().await);
    let catalog = Arc::new(session.introspect().await.unwrap());
    let (_, table) = catalog.table(None, "customers").unwrap();
    let loaded = session.query("SELECT * FROM customers ORDER BY id", Window::ALL).await.unwrap().0.remove(0);
    run(&mut other, "UPDATE customers SET notes = 'theirs' WHERE id = 1").await;
    run(&mut other, "UPDATE customers SET email = 'theirs' WHERE id = 2").await;

    let target = EditTarget { engine, schema: fixture.schema.clone(), table: "customers".into() };
    let notes = loaded.columns.iter().position(|column| column.name == "notes").unwrap();
    let new = Value::Text("mine".into());
    let edits = |rows: &[Vec<Value>]| {
        let key = |row: usize| RowKey::new(table.columns.iter().zip(&rows[row]));
        let update =
            |row| RowChange::Update { key: key(row), set: vec![("notes".into(), NewValue::Value(new.clone()))] };
        let cell = |row: usize| LoadedCell {
            place: (row, notes),
            name: "notes".into(),
            column: loaded.columns[notes].clone(),
            value: rows[row][notes].clone(),
            new: Some(new.clone()),
        };
        let rows = [0, 1].map(|row| LoadedRow { key: key(row), cells: vec![cell(row)] }).into();
        let statements = [0, 1].map(|row| update(row).to_sql(&target)).into();
        Edits { statements, over: Some(LoadedCells { target: target.clone(), rows }) }
    };
    let now = Value::Text("theirs".into());
    let submitted = session.submit(&edits(&loaded.rows), None).await.unwrap();
    assert_eq!(submitted, Submitted::Outdated(vec![OutdatedCell { place: (0, notes), now: now.clone() }]));
    let count = "SELECT COUNT(*) FROM customers WHERE notes = 'mine'";
    assert_eq!(rows(&mut other, count).await, [[Some("0".into())]]);

    // Whoever knows the other value may write over it.
    let mut known = loaded.rows.clone();
    known[0][notes] = now;
    let directory = tempfile::tempdir().unwrap();
    let keeper = Keeper::new(Store::new(directory.path()), fixture.source.clone(), Some(catalog.clone()));
    let submitted = session.submit(&edits(&known), Some(&keeper)).await.unwrap();
    assert_eq!(submitted, Submitted::Saved(Some(Kept::Rows { count: 2, missed: 0 })));
    let count = "SELECT COUNT(*) FROM customers WHERE notes = 'mine' AND (id = 1 OR email = 'theirs')";
    assert_eq!(rows(&mut other, count).await, [[Some("2".into())]]);
}

/// The server computes the cells, and their results are what the way back starts from.
async fn saves_cells_with_sql(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    run(&mut session, "INSERT INTO orders (customer_id, total) VALUES (1, 10)").await;
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path());
    let catalog = Arc::new(session.introspect().await.unwrap());
    let keeper = Keeper::new(store.clone(), fixture.source.clone(), Some(catalog.clone()));
    let table = catalog.table(None, "orders").unwrap().1;
    let target = EditTarget { engine, schema: fixture.schema.clone(), table: "orders".into() };
    let key = RowKey::new([(&table.columns[0], &Value::Number("1".into()))].into_iter());
    let sql = |column: &str, sql: &str| (column.to_owned(), NewValue::sql(engine, column, sql).unwrap());
    let edits = [
        RowChange::Update {
            key,
            set: vec![sql("total", "total * 1.5"), sql("customer_id", "SELECT MAX(id) FROM customers")],
        },
        RowChange::Insert {
            values: vec![sql("customer_id", "SELECT MIN(id) FROM customers"), sql("total", "ABS(-2) + 3 -- five\n")],
            sets_identity: false,
        },
    ];
    let edits = Edits { statements: edits.map(|edit| edit.to_sql(&target)).into(), over: None };
    let submitted = session.submit(&edits, Some(&keeper)).await.unwrap();
    assert_eq!(submitted, Submitted::Saved(Some(Kept::Rows { count: 1, missed: 0 })));
    let computed = "SELECT COUNT(*) FROM orders WHERE customer_id = 2 AND total = 15 OR customer_id = 1 AND total = 5";
    assert_eq!(rows(&mut session, computed).await, [[Some("2".into())]]);

    let change = &store.changes(fixture.source.id).unwrap()[0];
    let undo = session.find_undo(&store, &fixture.source, change, table, false).await.unwrap();
    assert_eq!((undo.found.rows.len(), undo.newer), (1, 0));
}

async fn rolls_back_a_manual_transaction(server: Server) {
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    session.set_manual(true).await.unwrap();
    assert_eq!(run(&mut session, "DELETE FROM customers").await, Finish::Affected(2));
    assert!(session.in_transaction());
    // Reading must not end the transaction that is open.
    assert_eq!(rows(&mut session, "SELECT COUNT(*) FROM customers").await, [[Some("0".into())]]);
    session.rollback().await.unwrap();
    assert_eq!(rows(&mut session, "SELECT COUNT(*) FROM customers").await, [[Some("2".into())]]);
}

async fn a_manual_transaction_goes_on_after_an_error(server: Server) {
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    session.set_manual(true).await.unwrap();
    run(&mut session, "DELETE FROM customers WHERE id = 1").await;
    session.query("SELECT nothing FROM customers", Window::ALL).await.unwrap_err();
    // Only a mistake in the SQL leaves the transaction of DuckDB as it is.
    if server != Server::DuckDb {
        session.query("INSERT INTO customers (id) VALUES (2)", Window::ALL).await.unwrap_err();
    }
    run(&mut session, "UPDATE customers SET notes = 'kept' WHERE id = 2").await;
    // Its own savepoints are for the user.
    if server.engine().is_postgres_like() {
        run(&mut session, "SAVEPOINT before").await;
        run(&mut session, "DELETE FROM customers").await;
        session.query("SELECT nothing FROM customers", Window::ALL).await.unwrap_err();
        run(&mut session, "ROLLBACK TO SAVEPOINT before").await;
    }
    session.commit().await.unwrap();
    assert_eq!(rows(&mut session, "SELECT id, notes FROM customers").await, [[Some("2".into()), Some("kept".into())]]);
}

async fn chooses_how_much_a_transaction_sees(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let source = DataSource { isolation: engine.isolations().last().copied(), ..fixture.source.clone() };
    let mut session = connect(&source).await;
    let question = match server {
        Server::Mysql => "SELECT @@transaction_isolation",
        Server::Mariadb => "SELECT @@tx_isolation",
        Server::Mssql => "SELECT transaction_isolation_level FROM sys.dm_exec_sessions WHERE session_id = @@SPID",
        Server::Postgres | Server::Cockroach => "SHOW transaction_isolation",
        _ => return,
    };
    let now = async |session: &mut Session| rows(session, question).await[0][0].clone().unwrap().to_lowercase();
    let strict = if server == Server::Mssql { "4" } else { "serializable" };
    assert_eq!(now(&mut session).await, strict);
    session.set_isolation(Some(Isolation::ReadCommitted)).await.unwrap();
    session.set_manual(true).await.unwrap();
    let committed = if server == Server::Mssql { "2" } else { "read committed" };
    assert_eq!(now(&mut session).await.replace('-', " "), committed);
    session.rollback().await.unwrap();
    session.set_isolation(None).await.unwrap();
    let usual = match server {
        Server::Mssql => "2",
        Server::Mysql | Server::Mariadb => "repeatable read",
        Server::Cockroach => "serializable",
        _ => "read committed",
    };
    assert_eq!(now(&mut session).await.replace('-', " "), usual);
}

async fn finds_the_table_behind_a_query(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    let catalog = session.introspect().await.unwrap();
    let sql = "SELECT c.email AS mail, c.id, upper(notes) AS notes FROM customers c WHERE id > 0";
    let (results, _) = session.query(sql, Window::ALL).await.unwrap();
    let (target, columns) = edit::query_target(sql, &results[0], engine, &catalog).unwrap();
    assert_eq!(target, EditTarget { engine, schema: fixture.schema.clone(), table: "customers".into() });
    let names: Vec<_> = columns.iter().map(|c| c.as_ref().map(|c| c.name.as_str())).collect();
    assert_eq!(names, [Some("email"), Some("id"), None]);
}

/// The test of a definition is that it creates the same table again.
async fn shows_how_to_create_a_table(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    run(&mut session, "CREATE INDEX orders_by_total ON orders (total, customer_id)").await;
    let before = session.introspect().await.unwrap();

    let kind = ObjectKind::Table(TableKind::Table);
    let object = DbObject { schema: fixture.schema.clone(), name: "orders".into(), kind };
    let ddl = session.ddl(&object).await.unwrap();
    run(&mut session, "DROP VIEW big_orders").await;
    run(&mut session, "DROP TABLE orders").await;
    for statement in ripgrip_sql::split(&ddl, engine.dialect()) {
        run(&mut session, &ddl[statement.range]).await;
    }
    let after = session.introspect().await.unwrap();
    let orders = |catalog: &Catalog| {
        let mut table = catalog.table(None, "orders").unwrap().1.clone();
        // SQL Server makes up a new name for a key without one.
        table.indexes.iter_mut().filter(|index| index.name.starts_with("PK__")).for_each(|index| index.name.clear());
        table
    };
    assert_eq!(orders(&after), orders(&before), "{ddl}");
}

/// Each table and view goes away and comes back from its own definition.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_definition_of_postgres_makes_the_same_object_again() {
    let fixture = Fixture::new(Server::Postgres).await;
    let mut session = fixture.session().await;
    for sql in [
        "CREATE TABLE notes (id SERIAL PRIMARY KEY, \"Big one\" BIGSERIAL)",
        "CREATE TABLE logs (id INT, day DATE) PARTITION BY LIST (id)",
        "CREATE TABLE logs_1 PARTITION OF logs FOR VALUES IN (1)",
        "ALTER TABLE logs_1 ADD CONSTRAINT late CHECK (day > '2020-01-01')",
        "CREATE INDEX \"logs ON ONLY day\" ON logs (day)",
        "CREATE INDEX logs_late ON logs_1 (day) WHERE id::text <> 'TURN ON ONLY NOW'",
        "CREATE VIEW safe WITH (security_invoker = true) AS SELECT * FROM logs WHERE id = 1 WITH CHECK OPTION",
    ] {
        run(&mut session, sql).await;
    }
    let before = session.structure(&fixture.schema).await.unwrap();
    let mut definitions = Vec::new();
    for (name, kind) in [
        ("notes", TableKind::Table),
        ("logs", TableKind::Table),
        ("logs_1", TableKind::Table),
        ("safe", TableKind::View),
    ] {
        let object = DbObject { schema: fixture.schema.clone(), name: name.into(), kind: ObjectKind::Table(kind) };
        definitions.push(session.ddl(&object).await.unwrap());
    }
    run(&mut session, "DROP TABLE notes, logs CASCADE").await;
    for ddl in &definitions {
        for statement in ripgrip_sql::split(ddl, Engine::Postgres.dialect()) {
            run(&mut session, &ddl[statement.range]).await;
        }
    }
    let after = session.structure(&fixture.schema).await.unwrap();
    assert_eq!(Comparison::new(before, after).differences, [], "{definitions:#?}");
    let indexes =
        "SELECT pg_get_expr(indpred, indrelid) FROM pg_index WHERE indrelid = 'logs_1'::regclass AND indisvalid
                   ORDER BY 1 NULLS FIRST";
    let condition = "((id)::text <> 'TURN ON ONLY NOW'::text)";
    assert_eq!(rows(&mut session, indexes).await, [[None], [Some(condition.into())]]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_domain_of_postgres_is_copied_with_its_collation() {
    let (model, target) = (Fixture::new(Server::Postgres).await, Fixture::new(Server::Postgres).await);
    let (mut from, mut to) = (model.session().await, target.session().await);
    run(&mut from, "CREATE DOMAIN code AS text COLLATE \"C\" DEFAULT 'x' NOT NULL").await;
    let wanted = from.structure(&model.schema).await.unwrap();
    let comparison = Comparison::new(wanted, to.structure(&target.schema).await.unwrap());
    to.execute(&comparison.migration(|_| true)).await.unwrap();
    let collation = "SELECT l.collname FROM pg_type t JOIN pg_collation l ON l.oid = t.typcollation
                     WHERE t.oid = 'code'::regtype";
    assert_eq!(rows(&mut to, collation).await, [[Some("C".into())]]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_definition_of_mysql_has_the_triggers_in_the_order_in_which_they_run() {
    for server in [Server::Mysql, Server::Mariadb] {
        let fixture = Fixture::new(server).await;
        let mut session = connect(&fixture.source).await;
        run(&mut session, "CREATE TABLE sums (total INT)").await;
        for (name, sql) in [("set_it", "SET new.total = 1"), ("double_it", "SET new.total = new.total * 2")] {
            run(&mut session, &format!("CREATE TRIGGER {name} BEFORE INSERT ON sums FOR EACH ROW {sql}")).await;
        }
        let object =
            DbObject { schema: fixture.schema.clone(), name: "sums".into(), kind: ObjectKind::Table(TableKind::Table) };
        let ddl = session.ddl(&object).await.unwrap();
        assert!(ddl.find("set_it") < ddl.find("double_it"), "{ddl}");
    }
}

async fn explains_a_statement(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    let plan = session.explain("SELECT email FROM customers ORDER BY notes", false).await.unwrap();
    assert!(plan.steps.iter().any(|step| step.details.contains("customers")), "{plan:?}");

    let plan = session.explain("DELETE FROM customers WHERE id = 1", false).await.unwrap();
    assert!(plan.steps.iter().any(|step| step.details.contains("customers")), "{plan:?}");

    if engine.can_analyze() {
        let join = "SELECT * FROM customers c JOIN big_orders o ON o.customer_id = c.id";
        let plan = session.explain(join, true).await.unwrap();
        assert!(plan.steps.len() > 2 && plan.steps[0].actual.is_some(), "{plan:?}");
        assert!((plan.shares().iter().sum::<f64>() - 1.).abs() < 0.001, "{:?}", plan.shares());
    }
}

async fn keeps_edits_in_a_manual_transaction(server: Server) {
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    session.set_manual(true).await.unwrap();
    let edit = "UPDATE customers SET notes = 'edited' WHERE id = 1".to_owned();
    apply(&mut session, &[edit]).await.unwrap();
    let notes = "SELECT notes FROM customers WHERE id = 1";
    assert_eq!(rows(&mut session, notes).await, [[Some("edited".into())]]);
    session.rollback().await.unwrap();
    assert_eq!(rows(&mut session, notes).await, [[Some("it's fine".into())]]);
}

/// Takes far longer than any test.
fn slow_query(engine: Engine) -> &'static str {
    match engine {
        Engine::Postgres | Engine::Cockroach => "SELECT pg_sleep(30)",
        Engine::SqlServer => "SELECT COUNT_BIG(*) FROM GENERATE_SERIES(1, 2000000000)",
        _ => {
            "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 900000000) SELECT COUNT(*) FROM n"
        }
    }
}

async fn cancels_a_running_statement(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.session().await;
    allow_deep_recursion(&mut session, server).await;
    let canceller = session.canceller();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        canceller.cancel().await.unwrap();
    });
    let started = Instant::now();
    let error = session.query(slow_query(engine), Window::ALL).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Cancelled, "{error}");
    assert!(started.elapsed() < Duration::from_secs(10));
    for _ in 0..5 {
        assert_eq!(rows(&mut session, "SELECT 1").await, [[Some("1".into())]]);
        // This is too late, and must not stop the next one.
        session.canceller().cancel().await.unwrap();
    }
}

async fn gives_up_a_server_that_does_not_answer(server: Server) {
    // Nothing is between the app and a file.
    if server.engine().is_file() {
        return;
    }
    let fixture = Fixture::new(server).await;
    let mut session = fixture.session().await;
    if server == Server::Postgres {
        // Otherwise it would not notice, and the index of another test would wait for the end of the query.
        run(&mut session, "SET client_connection_check_interval = '100ms'").await;
    }
    let canceller = session.canceller();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        canceller.give_up();
    });
    let query = match server.engine() {
        // Unlike a query that works, this one ends with its connection, and does not keep the server busy.
        Engine::Mysql => "SELECT SLEEP(30)",
        engine => slow_query(engine),
    };
    let started = Instant::now();
    let error = session.query(query, Window::ALL).await.unwrap_err();
    assert_eq!(error.message, "Stopped by closing the connection, as the server did not answer");
    assert_eq!(error.kind, ErrorKind::Connection);
    assert!(started.elapsed() < Duration::from_secs(10));
}

async fn finds_a_value_in_every_table(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    let texts = ["100% Sure", "100 of them", r"a\b", "it''s [here]", "서울 🎉", "Ada"];
    for (index, text) in texts.iter().enumerate() {
        let text = if engine == Engine::Mysql { text.replace('\\', r"\\") } else { (*text).to_owned() };
        run(&mut session, &format!("INSERT INTO customers (email, notes) VALUES ('{index}@x.org', '{text}')")).await;
    }
    run(&mut session, "INSERT INTO orders (customer_id, total) VALUES (1, 12.50), (2, 125)").await;
    let catalog = session.introspect().await.unwrap();
    let schema = catalog.schemas.iter().find(|schema| schema.name == fixture.schema).unwrap();
    let mut find = async |how, text: &str, match_case| {
        let search = DataSearch { text: text.into(), how, match_case, columns: SearchedColumns::All };
        let mut found = Vec::new();
        for table in schema.tables.iter().filter(|table| !table.kind.is_view()) {
            let Some(sql) = search.statement(engine, &fixture.schema, table, 10) else { continue };
            let result =
                session.query(&sql, Window::first(10)).await.unwrap_or_else(|e| panic!("{e}\n{sql}")).0.remove(0);
            for (row, column) in search.found(engine, table, &result) {
                let (name, value) = (&result.columns[column].name, result.rows[row][column].display().unwrap());
                found.push(format!("{}.{name} {value}", table.name));
            }
        }
        found
    };
    let ada = ["customers.email ada@example.com", "customers.notes Ada"];
    assert_eq!(find(Match::Contains, "ADA", false).await, ada);
    assert_eq!(find(Match::Contains, "Ada", true).await, ada[1..]);
    assert_eq!(find(Match::Contains, "0% s", false).await, ["customers.notes 100% Sure"]);
    assert_eq!(find(Match::Contains, r"A\B", false).await, [r"customers.notes a\b"]);
    assert_eq!(find(Match::EndsWith, "'s [here]", true).await, ["customers.notes it's [here]"]);
    assert_eq!(find(Match::StartsWith, "서울", false).await, ["customers.notes 서울 🎉"]);
    assert_eq!(find(Match::Contains, "🎉", false).await, ["customers.notes 서울 🎉"]);
    assert_eq!(find(Match::Pattern, r"100\% %e", false).await, ["customers.notes 100% Sure"]);
    let total = find(Match::Is, "12.5", false).await;
    assert!(total == ["orders.total 12.50"] || total == ["orders.total 12.5"], "{total:?}");
    assert_eq!(
        find(Match::StartsWith, "125", false).await,
        ["orders.total 125.00"].map(|total| match engine {
            Engine::Sqlite => total.trim_end_matches(".00"),
            _ => total,
        })
    );

    // A cell can be copied into the search as it is, with the spaces that fill it.
    run(&mut session, "CREATE TABLE codes (code CHAR(5))").await;
    run(&mut session, "INSERT INTO codes VALUES ('ab')").await;
    let result = session.query("SELECT code FROM codes", Window::ALL).await.unwrap().0.remove(0);
    let catalog = session.introspect().await.unwrap();
    let (_, codes) = catalog.table(Some(&fixture.schema), "codes").unwrap();
    let text = result.rows[0][0].display().unwrap();
    let search = DataSearch { text, how: Match::Is, ..DataSearch::default() };
    let sql = search.statement(engine, &fixture.schema, codes, 10).unwrap();
    assert_eq!(session.query(&sql, Window::ALL).await.unwrap().0[0].rows, result.rows);

    allow_deep_recursion(&mut session, server).await;
    let error = session.query_within(Duration::from_secs(1), slow_query(engine), Window::ALL).await.unwrap_err();
    assert_eq!((error.kind, error.message.as_str()), (ErrorKind::Cancelled, "Not done after 1 s"));
    assert_eq!(rows(&mut session, "SELECT 1").await, [[Some("1".into())]]);
}

async fn works_out_virtual_columns(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.session().await;
    run(&mut session, "CREATE TABLE items (id INT PRIMARY KEY, price INT, amount INT)").await;
    run(&mut session, "INSERT INTO items VALUES (1, 5, 2), (2, 3, 1), (3, 7, 3)").await;
    let column = |name: &str, expression: &str| VirtualColumn { name: name.into(), expression: expression.into() };
    let columns = [column("Total sum", "price * amount"), column("abs", "price - 6")];
    let filter = format!("{} > 5 AND abs(abs) = 1", edit::quote(engine, "Total sum"));
    let order = format!("{} DESC", edit::quote(engine, "Total sum"));
    let query = edit::table_query_with(engine, &fixture.schema, "items", &columns, &filter, &order);
    let expected = [["3", "7", "3", "21", "1"], ["1", "5", "2", "10", "-1"]];
    assert_eq!(rows(&mut session, &query).await, expected.map(|row| row.map(|value| Some(value.to_owned()))));
}

async fn exports_every_row(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    let query = edit::table_query(engine, &fixture.schema, "customers", "id > 0 -- all", "id");
    let mut export = async |format| {
        let mut exporter = Exporter::new(Vec::new(), format, engine, "customers");
        session.run(&query, Window::ALL, &mut exporter).await.unwrap();
        String::from_utf8(exporter.finish().unwrap().0).unwrap()
    };
    assert_eq!(export(Format::Csv).await, "id,email,notes\n1,ada@example.com,it's fine\n2,bob@example.com,\n");
    let json: serde_json::Value = serde_json::from_str(&export(Format::Json).await).unwrap();
    assert_eq!(json[0]["id"], 1);
    assert_eq!(json[1]["notes"], serde_json::Value::Null);
    let texts = "'ada@example.com', 'it''s fine'";
    let texts =
        if engine == Engine::SqlServer { texts.replace("'ada", "N'ada").replace("'it", "N'it") } else { texts.into() };
    let inserts = export(Format::SqlInserts).await;
    assert!(inserts.contains(&format!("VALUES (1, {texts});")), "{inserts}");

    // SQLite gives a calculated column no type, but its numbers stay numbers.
    let (calculated, _) = session.query("SELECT 1 + 1 AS n", Window::ALL).await.unwrap();
    let json = export::to_string(&calculated[0], Format::Json, engine, "t").unwrap();
    assert_eq!(serde_json::from_str::<serde_json::Value>(&json).unwrap(), serde_json::json!([{ "n": 2 }]));
}

async fn exports_statements_that_write_the_rows_again(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    run(&mut session, "CREATE TABLE copies (id INT PRIMARY KEY, email VARCHAR(100), notes VARCHAR(100))").await;
    let catalog = session.introspect().await.unwrap();
    let (_, customers) = catalog.table(Some(&fixture.schema), "customers").unwrap();
    let columns: Vec<_> = customers.columns.iter().cloned().map(Some).collect();
    let query = "SELECT id, email, notes FROM customers ORDER BY id";
    let expected = rows(&mut session, query).await;

    let formats = Format::all_for(engine, &[], &columns).into_iter();
    let formats = formats.filter(|format| matches!(format, Format::SqlLongInserts | Format::SqlUpdates(_)));
    for format in formats {
        let mut exporter = Exporter::new(Vec::new(), format, engine, "copies");
        session.run(query, Window::ALL, &mut exporter).await.unwrap();
        let sql = String::from_utf8(exporter.finish().unwrap().0).unwrap();
        run(&mut session, "UPDATE copies SET email = 'old', notes = 'old'").await;
        for statement in sql.trim_end().split(";\n") {
            run(&mut session, statement).await;
        }
        assert_eq!(rows(&mut session, "SELECT id, email, notes FROM copies ORDER BY id").await, expected, "{sql}");
    }
}

async fn exports_a_table_with_its_definition(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.session().await;
    let (number, twice) = match engine {
        Engine::Postgres | Engine::Cockroach => ("INT GENERATED BY DEFAULT AS IDENTITY", "INT GENERATED ALWAYS AS"),
        Engine::Mysql => ("INT AUTO_INCREMENT", "INT AS"),
        Engine::SqlServer => ("INT IDENTITY", "AS"),
        Engine::DuckDb => ("INTEGER DEFAULT nextval('numbers')", "INT AS"),
        _ => ("INTEGER", "INT AS"),
    };
    let stored = if engine == Engine::SqlServer { "" } else { " STORED" };
    let columns = "name VARCHAR(20) DEFAULT 'none' NOT NULL, price INT";
    let create = format!("CREATE TABLE items (id {number} PRIMARY KEY, {columns}, twice {twice} (price * 2){stored})");
    run(&mut session, &create).await;
    run(&mut session, "INSERT INTO items (name, price) VALUES ('nut', 3)").await;
    run(&mut session, "INSERT INTO items (name, price) VALUES ('bolt', NULL)").await;
    let catalog = session.introspect().await.unwrap();
    let (_, items) = catalog.table(Some(&fixture.schema), "items").unwrap();

    let options = ExportOptions { definition: true, skips_computed: true, ..ExportOptions::default() };
    let known = items.columns.iter().cloned().map(Some).collect();
    let exports = [("SELECT * FROM items", known), ("SELECT id, upper(name) AS loud, price FROM items", Vec::new())];
    for (query, columns) in exports {
        let without = query.replace('*', "id, name, price");
        let expected = rows(&mut session, &format!("{without} ORDER BY id")).await;
        let table = Exported { name: "copies".into(), columns, options };
        let mut exporter = Exporter::new(Vec::new(), Format::SqlInserts, engine, table);
        session.run(query, Window::ALL, &mut exporter).await.unwrap();
        let sql = String::from_utf8(exporter.finish().unwrap().0).unwrap();
        for statement in sql.trim_end().split(";\n") {
            run(&mut session, statement).await;
        }
        assert_eq!(rows(&mut session, "SELECT * FROM copies ORDER BY id").await, expected, "{sql}");
        run(&mut session, "DROP TABLE copies").await;
    }
}

async fn imports_a_file(server: Server) {
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    let catalog = session.introspect().await.unwrap();
    let (_, table) = catalog.table(Some(&fixture.schema), "customers").unwrap();

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("customers.csv");
    let mut text = "Email;Id;Notes\r\n\"a;b@example.com\";10;\"two \"\"lines\"\"\nc:\\dir\"\r\nc@example.com;11;\n\
                    d@example.com;12;\"\"\n"
        .to_owned();
    // Enough for several statements.
    text.extend((100..1400).map(|id| format!("{id}@example.com;{id};'{id}'\n")));
    std::fs::write(&path, text).unwrap();

    let preview = Preview::read(&path, None).unwrap();
    assert_eq!(preview.fields, ["Email", "Id", "Notes"]);
    let field = |name: &str| preview.fields.iter().position(|field| field.eq_ignore_ascii_case(name)).unwrap();
    let import = Import {
        path,
        layout: preview.layout,
        fields: preview.fields.clone(),
        schema: fixture.schema.clone(),
        table: "customers".into(),
        create: Vec::new(),
        columns: table.columns.iter().map(|column| (column.clone(), field(&column.name))).collect(),
        empty_is_null: true,
    };
    assert_eq!(session.import(&import, |_| true).await.unwrap(), Outcome { count: 1303, warning: None });

    let found =
        rows(&mut session, "SELECT email, notes FROM customers WHERE id IN (10, 11, 12, 1399) ORDER BY id").await;
    let expected = [
        ("a;b@example.com", Some("two \"lines\"\nc:\\dir")),
        ("c@example.com", None),
        ("d@example.com", Some("")),
        ("1399@example.com", Some("'1399'")),
    ];
    assert_eq!(found, expected.map(|(email, notes)| [Some(email.to_owned()), notes.map(str::to_owned)]));
}

/// The types come from the values in the file, so the database has to take all of them.
async fn imports_a_file_into_a_new_table(server: Server) {
    let fixture = Fixture::new(server).await;
    let engine = fixture.source.engine;
    let mut session = fixture.session().await;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("visits.csv");
    let text = "id,zip,price,ratio,day,at,seen,zoned,open,token,note\n\
                1,01234,1.50,1e-3,2024-02-29,08:30,2024-02-29T08:30,2024-01-01T10:00:00Z,true,\
                6f1f2c1e-0d0a-4b0a-9a51-0d6b6c1f9f10,x\n\
                3000000000,99999,-20,2,1999-12-31,23:59:59.5,2024-02-29,2024-01-01 10:00:00+09:00,FALSE,\
                6f1f2c1e-0d0a-4b0a-9a51-0d6b6c1f9f11,\n";
    std::fs::write(&path, text).unwrap();

    let preview = Preview::read(&path, None).unwrap();
    let guesses = guess(&path, &preview.layout, || true).unwrap();
    let column = |(name, guess): (&String, &ripgrip_db::guess::FieldGuess)| {
        let is_key = name == "id";
        let type_name = guess.type_name(engine, true, is_key);
        ColumnInfo { name: name.clone(), type_name, primary_key: is_key, not_null: is_key, ..ColumnInfo::default() }
    };
    let columns: Vec<ColumnInfo> = preview.fields.iter().zip(&guesses).map(column).collect();
    let designed = columns.iter().map(|info| DesignedColumn { origin: None, info: info.clone() }).collect();
    let design =
        Design { schema: fixture.schema.clone(), name: "visits".into(), columns: designed, ..Design::default() };
    let import = Import {
        path,
        layout: preview.layout,
        fields: preview.fields,
        schema: fixture.schema.clone(),
        table: "visits".into(),
        create: design.create(engine).unwrap(),
        columns: columns.into_iter().enumerate().map(|(field, column)| (column, field)).collect(),
        empty_is_null: true,
    };
    assert_eq!(session.import(&import, |_| true).await.unwrap(), Outcome { count: 2, warning: None });
    let found = rows(&mut session, "SELECT id, zip FROM visits WHERE price < 1.6 AND day > '2000-01-01'").await;
    assert_eq!(found, [[Some("1".to_owned()), Some("01234".to_owned())]]);
}

/// A sheet has numbers for days and times, and only the look of a cell tells them apart.
async fn imports_a_sheet_of_excel(server: Server) {
    use rust_xlsxwriter::{Format, Workbook};

    let fixture = Fixture::new(server).await;
    let engine = fixture.source.engine;
    let mut session = fixture.session().await;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("visits.xlsx");
    let mut book = Workbook::new();
    book.add_worksheet().set_name("Notes").unwrap().write(0, 0, "Nothing here").unwrap();
    let sheet = book.add_worksheet().set_name("Visits").unwrap();
    // The first row is free, as in many sheets.
    for (column, name) in ["id", "price", "day", "clock", "seen", "note"].into_iter().enumerate() {
        sheet.write(1, column as u16, name).unwrap();
    }
    for (row, (id, day, at, note)) in [(1., 45351., 0.5, "x"), (2., 45352., 0., "")].into_iter().enumerate() {
        let row = row as u32 + 2;
        let time = |code: &str| Format::new().set_num_format(code);
        sheet.write(row, 0, id).unwrap();
        sheet.write(row, 1, 0.1 + 0.2).unwrap();
        sheet.write_with_format(row, 2, day, &time("yyyy-mm-dd")).unwrap();
        sheet.write_with_format(row, 3, at, &time("hh:mm")).unwrap();
        sheet.write_with_format(row, 4, day + at, &time("yyyy-mm-dd hh:mm")).unwrap();
        sheet.write(row, 5, note).unwrap();
    }
    book.save(&path).unwrap();

    let preview = Preview::read(&path, None).unwrap();
    assert_eq!(preview.sheets, ["Notes", "Visits"]);
    let layout = Layout::Sheet(SheetFormat { sheet: 1, has_header: true });
    let preview = Preview::read(&path, Some(layout.clone())).unwrap();
    let guesses = guess(&path, &layout, || true).unwrap();
    let columns = preview.fields.iter().zip(&guesses).map(|(name, guess)| ColumnInfo {
        name: name.clone(),
        type_name: guess.type_name(engine, true, false),
        ..ColumnInfo::default()
    });
    let columns: Vec<ColumnInfo> = columns.collect();
    let designed = columns.iter().map(|info| DesignedColumn { origin: None, info: info.clone() }).collect();
    let design =
        Design { schema: fixture.schema.clone(), name: "visits".into(), columns: designed, ..Design::default() };
    let import = Import {
        path,
        layout,
        fields: preview.fields,
        schema: fixture.schema.clone(),
        table: "visits".into(),
        create: design.create(engine).unwrap(),
        columns: columns.into_iter().enumerate().map(|(field, column)| (column, field)).collect(),
        empty_is_null: true,
    };
    assert_eq!(session.import(&import, |_| true).await.unwrap(), Outcome { count: 2, warning: None });
    let sql = "SELECT count(*) FROM visits WHERE price = 0.3 AND (id = 1 AND day = '2024-02-29' AND clock = '12:00:00' \
               AND seen = '2024-02-29 12:00:00' AND note = 'x' OR id = 2 AND seen = '2024-03-01 00:00:00' \
               AND clock = '00:00:00' AND note IS NULL)";
    assert_eq!(rows(&mut session, sql).await, [[Some("2".to_owned())]]);
}

async fn exports_to_excel(server: Server) {
    use calamine::{Data, Reader as _};

    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.session().await;
    let moment = if matches!(engine, Engine::Mysql | Engine::SqlServer) { "DATETIME" } else { "TIMESTAMP" };
    run(&mut session, &format!("CREATE TABLE sales (id BIGINT, price DECIMAL(10, 2), sold {moment}, code TEXT)")).await;
    let values = "(1234567890123456789, 12.50, '2024-02-29 12:00:00', '=1+1'), (2, 3, NULL, '007')";
    run(&mut session, &format!("INSERT INTO sales VALUES {values}")).await;

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("sales.xlsx");
    let mut exporter = FileExporter::create(&path, FileFormat::Excel, engine, "sales").unwrap();
    session.run("SELECT * FROM sales ORDER BY price DESC", Window::ALL, &mut exporter).await.unwrap();
    assert_eq!(exporter.finish().unwrap(), Outcome { count: 2, warning: None });

    let mut book: calamine::Xlsx<_> = calamine::open_workbook(&path).unwrap();
    let sheet = book.worksheet_range("sales").unwrap();
    let text = |text: &str| Data::String(text.to_owned());
    let sold = sheet.get((1, 2)).unwrap();
    assert!(matches!(sold, Data::DateTime(moment) if moment.as_f64() == 45351.5), "{sold:?}");
    let expected = [
        [text("id"), text("price"), text("sold"), text("code")],
        // Excel would make zeros of the last digits.
        [text("1234567890123456789"), Data::Float(12.5), sold.clone(), text("=1+1")],
        [Data::Float(2.0), Data::Float(3.0), Data::Empty, text("007")],
    ];
    assert_eq!(sheet.rows().collect::<Vec<_>>(), expected);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn an_import_tells_which_rows_stay_in_a_table_without_transactions() {
    let fixture = Fixture::new(Server::Mysql).await;
    let mut session = fixture.session().await;
    run(&mut session, "CREATE TABLE notes (note VARCHAR(5)) ENGINE = MyISAM").await;
    let catalog = session.introspect().await.unwrap();
    let (_, table) = catalog.table(Some(&fixture.schema), "notes").unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("notes.csv");
    std::fs::write(&path, "note\nshort\ntoo long\n").unwrap();
    let import = Import {
        layout: Layout::guess(&path).unwrap(),
        fields: Preview::read(&path, None).unwrap().fields,
        path,
        schema: fixture.schema.clone(),
        table: "notes".into(),
        create: Vec::new(),
        columns: vec![(table.columns[0].clone(), 0)],
        empty_is_null: true,
    };
    let error = session.import(&import, |_| true).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Partial, "{error}");
    assert_eq!(rows(&mut session, "SELECT note FROM notes").await, [[Some("short".to_owned())]]);

    std::fs::write(&import.path, "note\nfirst\n").unwrap();
    let id = rows(&mut session, "SELECT CONNECTION_ID()").await[0][0].clone().unwrap();
    let mut other = fixture.session().await;
    let lose_connection = |_| {
        let handle = tokio::runtime::Handle::current();
        tokio::task::block_in_place(|| handle.block_on(run(&mut other, &format!("KILL {id}"))));
        true
    };
    let error = session.import(&import, lose_connection).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Partial, "{error}");
    assert_eq!(rows(&mut other, "SELECT count(*) FROM notes").await, [[Some("2".to_owned())]]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_failed_script_tells_what_is_left_of_it() {
    // One server undoes everything because of the error, and the other has ended the transaction before it.
    let scripts = [
        (
            Server::Mssql,
            "CREATE TABLE notes (id INT PRIMARY KEY)\nGO\nSET XACT_ABORT ON\nBEGIN TRANSACTION\nGO
             INSERT INTO notes VALUES (1)\nGO\nINSERT INTO notes VALUES (1)\nGO\nCOMMIT\n",
            ("The open transaction was undone.", "0"),
        ),
        (
            Server::Mysql,
            "CREATE TABLE notes (id INT PRIMARY KEY);\nBEGIN;\nINSERT INTO notes VALUES (1);\nCREATE TABLE notes (id INT);\n",
            ("What the 3 statements before that did stays.", "1"),
        ),
    ];
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("notes.sql");
    for (server, text, (left, count)) in scripts {
        let fixture = Fixture::new(server).await;
        let mut session = fixture.session().await;
        std::fs::write(&path, text).unwrap();
        let script = Script { paths: vec![path.clone()], schema: Some(fixture.schema.clone()), keep_going: false };
        let error = session.run_script(&script, |_| true).await.unwrap_err();
        assert!(error.message.ends_with(left), "{error}");
        assert_eq!(rows(&mut session, "SELECT count(*) FROM notes").await, [[Some(count.to_owned())]]);
    }
}

/// In a statement with many rows, they would all get the type of one of them.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn each_sql_variant_keeps_its_own_value() {
    let (from, to) = (Fixture::new(Server::Mssql).await, Fixture::new(Server::Mssql).await);
    let (mut session, mut target) = (from.session().await, to.session().await);
    run(&mut session, "CREATE TABLE things (id INT PRIMARY KEY, thing SQL_VARIANT)").await;
    run(&mut session, "INSERT INTO things VALUES (1, 0x00FF)").await;
    run(&mut session, "INSERT INTO things VALUES (2, N'text')").await;
    run(&mut session, "INSERT INTO things VALUES (3, 12.50)").await;
    let all = "SELECT id, thing, SQL_VARIANT_PROPERTY(thing, 'BaseType') FROM things ORDER BY id";
    let expected = session.query(all, Window::ALL).await.unwrap().0.remove(0).rows;
    let catalog = session.introspect().await.unwrap();
    let (_, table) = catalog.table(Some(&from.schema), "things").unwrap();
    let place = |fixture: &Fixture| EditTarget {
        engine: Engine::SqlServer,
        schema: fixture.schema.clone(),
        table: "things".into(),
    };
    let copy = TableCopy::into_new(place(&from), table, place(&to), true).unwrap();
    target.copy_table(&copy, Some(from.session().await), |_| true).await.unwrap();
    assert_eq!(target.query(all, Window::ALL).await.unwrap().0[0].rows, expected);

    let keys = expected.iter().map(|row| RowKey::new(table.columns.iter().zip(row))).collect();
    let chosen = ChosenRows { target: place(&from), keys };
    let related = session.find_related(&chosen, &VirtualKeys::new(), |_| true).await.unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("things.sql");
    related.write(&Choice::default(), &path).unwrap();
    run(&mut session, "DELETE FROM things").await;
    let script = Script { paths: vec![path], schema: Some(from.schema.clone()), keep_going: false };
    session.run_script(&script, |_| true).await.unwrap();
    assert_eq!(session.query(all, Window::ALL).await.unwrap().0[0].rows, expected);
}

/// MySQL has no type of its own for yes and no, so a column for them can hold any small number.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_number_that_is_no_flag_stops_a_copy() {
    let (from, to) = (Fixture::new(Server::Mysql).await, Fixture::new(Server::Mssql).await);
    let (mut session, mut target) = (from.session().await, to.session().await);
    run(&mut session, "CREATE TABLE films (seen TINYINT(1))").await;
    run(&mut session, "INSERT INTO films VALUES (0), (1), (5)").await;
    let catalog = session.introspect().await.unwrap();
    let (_, table) = catalog.table(Some(&from.schema), "films").unwrap();
    let [old, new] = [&from, &to].map(|fixture| EditTarget {
        engine: fixture.source.engine,
        schema: fixture.schema.clone(),
        table: "films".into(),
    });
    let copy = TableCopy::into_new(old, table, new, true).unwrap();
    let error = target.copy_table(&copy, Some(from.session().await), |_| true).await.unwrap_err();
    assert!(error.message.contains("'5 is not 0 or 1'"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_copy_fits_values_into_the_types_of_an_old_table() {
    let (from, to) = (Fixture::new(Server::Postgres).await, Fixture::new(Server::Mssql).await);
    let (mut session, mut target) = (from.session().await, to.session().await);
    run(&mut session, "CREATE TABLE films (seen numeric(3, 2), at text)").await;
    run(&mut session, "INSERT INTO films VALUES (0, '2024-02-03 10:00'), (1, 'Feb 3 2024 10:00AM')").await;
    run(&mut target, "CREATE TABLE films (seen bit, at datetime)").await;
    let (old, new) = (session.introspect().await.unwrap(), target.introspect().await.unwrap());
    let copy = TableCopy::into_existing(
        EditTarget { engine: Engine::Postgres, schema: from.schema.clone(), table: "films".into() },
        old.table(Some(&from.schema), "films").unwrap().1,
        EditTarget { engine: Engine::SqlServer, schema: to.schema.clone(), table: "films".into() },
        new.table(Some(&to.schema), "films").unwrap().1,
    )
    .unwrap();
    target.copy_table(&copy, Some(session), |_| true).await.unwrap();
    let time = || Some("2024-02-03 10:00:00.000".to_owned());
    let copied = rows(&mut target, "SELECT seen, at FROM films ORDER BY seen").await;
    assert_eq!(copied, [[Some("false".into()), time()], [Some("true".into()), time()]]);
}

/// For MySQL, a 0 usually is a wish for the next free number.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn mysql_imports_a_zero_into_a_numbered_column() {
    let fixture = Fixture::new(Server::Mysql).await;
    let mut session = fixture.shop().await;
    let catalog = session.introspect().await.unwrap();
    let (_, table) = catalog.table(Some(&fixture.schema), "customers").unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("customers.csv");
    std::fs::write(&path, "id,email\n0,nobody@example.com\n").unwrap();
    let import = Import {
        layout: Layout::guess(&path).unwrap(),
        fields: Preview::read(&path, None).unwrap().fields,
        path,
        schema: fixture.schema.clone(),
        table: "customers".into(),
        create: Vec::new(),
        columns: table.columns[..2].iter().cloned().enumerate().map(|(field, column)| (column, field)).collect(),
        empty_is_null: true,
    };
    session.import(&import, |_| true).await.unwrap();
    let found = rows(&mut session, "SELECT id FROM customers WHERE email = 'nobody@example.com'").await;
    assert_eq!(found, [[Some("0".to_owned())]]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn new_rows_are_numbered_after_the_imported_ones() {
    let fixture = Fixture::new(Server::Postgres).await;
    let mut session = fixture.session().await;
    // The ways in which a column can get its numbers. The last one is far ahead already.
    run(&mut session, "CREATE SEQUENCE own").await;
    run(&mut session, "CREATE SEQUENCE ahead START 500").await;
    let create = "CREATE TABLE numbers (serial serial, \"Identity\" int GENERATED BY DEFAULT AS IDENTITY, \
                  own int DEFAULT nextval('own'), ahead int DEFAULT nextval('ahead'))";
    run(&mut session, create).await;
    let catalog = session.introspect().await.unwrap();
    let (_, table) = catalog.table(Some(&fixture.schema), "numbers").unwrap();

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("numbers.csv");
    std::fs::write(&path, "1,7,20,3\n4,6,10,2\n").unwrap();
    let layout = Layout::guess(&path).unwrap().with_header(false);
    let import = Import {
        fields: Preview::read(&path, Some(layout.clone())).unwrap().fields,
        layout,
        path,
        schema: fixture.schema.clone(),
        table: "numbers".into(),
        create: Vec::new(),
        columns: table.columns.iter().cloned().enumerate().map(|(field, column)| (column, field)).collect(),
        empty_is_null: true,
    };
    assert_eq!(session.import(&import, |_| true).await.unwrap(), Outcome { count: 2, warning: None });
    let numbers = rows(&mut session, "INSERT INTO numbers DEFAULT VALUES RETURNING *").await;
    assert_eq!(numbers, [["5", "8", "21", "500"].map(|number| Some(number.to_owned()))]);
}

async fn finds_the_rows_that_belong_to_a_row(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    run(&mut session, "INSERT INTO orders (customer_id, total) VALUES (2, 5)").await;
    let catalog = session.introspect().await.unwrap();

    let sql = "SELECT o.total, o.customer_id, c.id FROM orders o JOIN customers c ON c.id = o.customer_id";
    let (results, _) = session.query(sql, Window::ALL).await.unwrap();
    let links = navigate::links(&results[0], engine, &catalog);
    let found = links.iter().map(|link| {
        let condition = link.condition(|column| &results[0].rows[0][column]).unwrap();
        format!("{} WHERE {condition}", link.table)
    });
    assert_eq!(found.collect::<Vec<_>>(), ["customers WHERE id = 2", "orders WHERE customer_id = 2"]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn foreign_keys_of_floats_and_times_lead_to_their_rows() {
    for (server, startup, type_name, keys) in [
        (Server::Postgres, "SELECT 1", "real", "(0.1), (0.2)"),
        (Server::Mysql, "SELECT 1", "float", "(0.1), (0.2)"),
        (Server::Mssql, "SELECT 1", "real", "(1.1754944e-38), (0.2)"),
        (Server::Mssql, "SET LANGUAGE British", "datetime", "('2024-02-03T10:00:00'), ('2024-03-02T10:00:00')"),
    ] {
        let fixture = Fixture::new(server).await;
        let mut session = fixture.session().await;
        run(&mut session, startup).await;
        run(&mut session, &format!("CREATE TABLE a (v {type_name} NOT NULL PRIMARY KEY)")).await;
        run(&mut session, &format!("CREATE TABLE b (v {type_name}, FOREIGN KEY (v) REFERENCES a (v))")).await;
        run(&mut session, &format!("INSERT INTO a VALUES {keys}")).await;
        run(&mut session, "INSERT INTO b SELECT v FROM a").await;

        let catalog = session.introspect().await.unwrap();
        let result = session.query("SELECT v FROM b", Window::ALL).await.unwrap().0.remove(0);
        let link = navigate::links(&result, server.engine(), &catalog).remove(0);
        for row in &result.rows {
            let condition = link.condition(|column| &row[column]).unwrap();
            let found = rows(&mut session, &format!("SELECT v FROM a WHERE {condition}")).await;
            assert_eq!(found, [[row[0].display()]], "{server:?} {condition}");
            assert_eq!(count_related(&mut session, &fixture, "a", row, &VirtualKeys::new()).await, 2, "{server:?}");
        }
    }
}

/// How many rows are exported if someone chooses this one.
async fn count_related(
    session: &mut Session,
    fixture: &Fixture,
    table: &str,
    row: &[Value],
    keys: &VirtualKeys,
) -> usize {
    let catalog = session.introspect().await.unwrap();
    let (schema, info) = catalog.table(Some(&fixture.schema), table).unwrap();
    let target = EditTarget { engine: fixture.source.engine, schema: schema.name.clone(), table: table.into() };
    let chosen = ChosenRows { target, keys: vec![RowKey::new(info.columns.iter().zip(row))] };
    let related = session.find_related(&chosen, keys, |_| true).await.unwrap();
    let directory = tempfile::tempdir().unwrap();
    related.write(&Choice::default(), &directory.path().join("rows.sql")).unwrap().count
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_virtual_foreign_key_leads_from_a_number_to_a_text() {
    for server in [Server::Postgres, Server::Cockroach, Server::Mysql, Server::Mssql] {
        let fixture = Fixture::new(server).await;
        let mut session = fixture.session().await;
        run(&mut session, "CREATE TABLE a (code varchar(9) NOT NULL PRIMARY KEY)").await;
        run(&mut session, "CREATE TABLE b (v int)").await;
        run(&mut session, "INSERT INTO a VALUES ('7'), ('07'), ('x')").await;
        run(&mut session, "INSERT INTO b VALUES (7)").await;

        let mut catalog = session.introspect().await.unwrap();
        let schema = catalog.table(None, "b").unwrap().0.name.clone();
        let key = ForeignKey {
            name: "b_v_fk".into(),
            columns: vec!["v".into()],
            target_schema: schema.clone(),
            target_table: "a".into(),
            target_columns: vec!["code".into()],
            ..ForeignKey::default()
        };
        let keys = VirtualKeys::from([(schema, [("b".to_owned(), vec![key])].into())]);
        catalog.set_virtual_keys(&keys);
        let result = session.query("SELECT v FROM b", Window::ALL).await.unwrap().0.remove(0);
        let link = navigate::links(&result, server.engine(), &catalog).remove(0);
        let condition = link.condition(|column| &result.rows[0][column]).unwrap();
        let found = rows(&mut session, &format!("SELECT code FROM a WHERE {condition}")).await;
        assert_eq!(found, [[Some("7".to_owned())]], "{server:?} {condition}");
        let row = [Value::Number("7".into())];
        assert_eq!(count_related(&mut session, &fixture, "b", &row, &keys).await, 2, "{server:?}");
    }
}

async fn offers_what_can_stand_in_a_column(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    // The last type of PostgreSQL is an enum below a domain.
    let (types, size, other_size): (&[&str], _, _) = match server {
        Server::Postgres => {
            (&["CREATE TYPE size AS ENUM ('small', 'it''s large')", "CREATE DOMAIN fit AS size"], "size", "fit")
        }
        Server::Cockroach | Server::DuckDb => (&["CREATE TYPE size AS ENUM ('small', 'it''s large')"], "size", "size"),
        Server::Mysql | Server::Mariadb => (&[], "ENUM('small', 'it''s large')", "ENUM('small', 'it''s large')"),
        Server::Sqlite | Server::Mssql => (&[], "VARCHAR(20)", "VARCHAR(20)"),
    };
    for sql in types {
        run(&mut session, sql).await;
    }
    let shirts = format!(
        "CREATE TABLE shirts (id INT PRIMARY KEY, size {size}, fit {other_size}, buyer INT,
             CONSTRAINT bought_by FOREIGN KEY (buyer) REFERENCES customers (id))"
    );
    run(&mut session, &shirts).await;

    let catalog = session.introspect().await.unwrap();
    let sql = "SELECT * FROM shirts";
    let result = session.query(sql, Window::ALL).await.unwrap().0.remove(0);
    let (target, columns) = edit::query_target(sql, &result, engine, &catalog).unwrap();
    for column in [1, 2] {
        let from = ChoicesFrom::of_type(&target, &result.columns[column], columns[column].as_ref().unwrap());
        assert_eq!(from.is_some(), !matches!(server, Server::Sqlite | Server::Mssql));
        if let Some(from) = from {
            let choices = session.choices(&from, "").await.unwrap();
            let values: Vec<_> = choices.rows.iter().flat_map(|choice| &choice.values).collect();
            assert_eq!(values, ["small", "it's large"]);
        }
    }

    let links = navigate::links(&result, engine, &catalog);
    let from = links.into_iter().find(|link| link.uses(3)).and_then(|link| link.choices).unwrap();
    let mut find = async |search: &str| {
        let choices = session.choices(&from, search).await.unwrap();
        choices.rows.into_iter().map(|choice| (choice.values.join(", "), choice.note)).collect::<Vec<_>>()
    };
    let (ada, bob) = (("1".into(), "ada@example.com".into()), ("2".into(), "bob@example.com".into()));
    assert_eq!(find("").await, [ada, bob.clone()]);
    assert_eq!(find("EXAMPLE bo").await, slice::from_ref(&bob));
    assert_eq!(find("2").await, [bob]);
}

/// What a check says about the indexes of the tables that `sql` creates.
async fn checked(server: Server, sql: &[&str], check: Check) -> (Fixture, Session, Catalog, Vec<Finding>) {
    let fixture = Fixture::new(server).await;
    let mut session = fixture.session().await;
    for sql in sql {
        run(&mut session, sql).await;
    }
    let mut catalog = session.introspect().await.unwrap();
    catalog.schemas.retain(|schema| schema.name == fixture.schema);
    let lists = session.checkup(&catalog).await.unwrap().lists;
    let list = lists.into_iter().find(|list| list.check == check).unwrap();
    (fixture, session, catalog, list.findings.unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn indexes_for_foreign_keys_get_free_names() {
    let sql = [
        "CREATE TABLE people (id INTEGER PRIMARY KEY)",
        "CREATE TABLE a_b (c INT REFERENCES people)",
        "CREATE TABLE a (b_c INT REFERENCES people)",
    ];
    let (_fixture, mut session, catalog, keys) = checked(Server::Sqlite, &sql, Check::ForeignKeys).await;
    let statements = checkup::create_indexes(Engine::Sqlite, Some(&catalog), &keys, false);
    session.execute(&statements).await.unwrap();
    let indexes = "SELECT name FROM sqlite_master WHERE type = 'index' ORDER BY name";
    let names = ["a_b_c_idx", "a_b_c_idx1"].map(|name| vec![Some(name.to_owned())]);
    assert_eq!(rows(&mut session, indexes).await, names);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn an_index_with_a_task_of_its_own_is_not_needless() {
    let postgres = [
        "CREATE TABLE people (id INT PRIMARY KEY, code INT, name TEXT)",
        "CREATE UNIQUE INDEX for_replicas ON people (id)",
        "ALTER TABLE people REPLICA IDENTITY USING INDEX for_replicas",
        "CREATE UNIQUE INDEX codes ON people (code)",
        "CREATE UNIQUE INDEX one_empty_code ON people (code) NULLS NOT DISTINCT",
        "CREATE INDEX names ON people (name)",
        "CREATE INDEX names_and_codes ON people (name, code)",
    ];
    let mysql = [
        "CREATE TABLE people (id INT PRIMARY KEY, code INT, name TEXT, notes TEXT)",
        "CREATE FULLTEXT INDEX in_names ON people (name)",
        "CREATE FULLTEXT INDEX in_all ON people (name, notes)",
        "CREATE INDEX names ON people (name(9))",
        "CREATE INDEX names_and_codes ON people (name(9), code)",
    ];
    let cases = [
        (Server::Postgres, &postgres[..], &["codes", "names"][..]),
        (Server::Mysql, &mysql, &["names"]),
        (Server::Mariadb, &mysql, &["names"]),
    ];
    for (server, sql, expected) in cases {
        let (.., mut found) = checked(server, sql, Check::DuplicateIndexes).await;
        found.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(found.iter().map(|finding| finding.name.as_str()).collect::<Vec<_>>(), expected, "{server:?}");
    }
}

async fn finds_missing_and_needless_indexes(server: Server) {
    let engine = server.engine();
    if !engine.can_check_up() {
        return;
    }
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    for sql in [
        "CREATE TABLE visits (day INT)",
        "CREATE INDEX orders_total ON orders (total)",
        "CREATE INDEX orders_total_customer ON orders (total, customer_id)",
    ] {
        run(&mut session, sql).await;
    }
    let found = async |session: &mut Session| {
        let catalog = session.introspect().await.unwrap();
        let checkup = session.checkup(&catalog).await.unwrap();
        let own = |finding: &Finding| finding.schema == fixture.schema;
        let lists = checkup
            .lists
            .into_iter()
            .map(|list| (list.check, list.findings.unwrap().into_iter().filter(own).collect::<Vec<_>>()));
        lists.collect::<Vec<_>>()
    };
    let names = |lists: &[(Check, Vec<Finding>)], check| {
        let list = lists.iter().find(|(other, _)| *other == check);
        let name = |finding: &Finding| [&finding.table, &finding.name, &finding.other].map(String::clone).join(" ");
        list.map(|(_, findings)| findings.iter().map(name).collect::<Vec<_>>())
    };

    let lists = found(&mut session).await;
    let keys = &lists.iter().find(|(check, _)| *check == Check::ForeignKeys).unwrap().1;
    // MySQL makes such an index by itself.
    let expected = if engine == Engine::Mysql { 0 } else { 1 };
    assert_eq!(keys.len(), expected, "{keys:?}");
    assert!(keys.iter().all(|key| key.columns == ["customer_id"] && key.other == "customers"), "{keys:?}");
    let duplicates = names(&lists, Check::DuplicateIndexes).unwrap();
    assert_eq!(duplicates, ["orders orders_total orders_total_customer"]);
    assert_eq!(names(&lists, Check::PrimaryKeys).unwrap(), ["visits  "]);
    let unused = names(&lists, Check::UnusedIndexes);
    match engine {
        // It does not count.
        Engine::Sqlite => assert_eq!(unused, None),
        _ => assert_eq!(
            unused.map(HashSet::from_iter),
            Some(HashSet::from(["orders orders_total ".to_owned(), "orders orders_total_customer ".to_owned()]))
        ),
    }

    let mut statements = checkup::create_indexes(engine, None, keys, engine == Engine::Postgres);
    let duplicates = &lists.iter().find(|(check, _)| *check == Check::DuplicateIndexes).unwrap().1;
    statements.extend(duplicates.iter().map(|finding| change::drop(engine, &finding.index(), false).unwrap()));
    session.execute(&statements).await.unwrap();
    let lists = found(&mut session).await;
    for check in [Check::ForeignKeys, Check::DuplicateIndexes] {
        assert_eq!(names(&lists, check), Some(Vec::new()));
    }
}

async fn summarizes_the_values_of_a_column(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.session().await;
    allow_deep_recursion(&mut session, server).await;
    // Many of these cannot be compared as they are.
    let (time, others): (&str, &[(&str, &str)]) = match engine {
        Engine::Postgres => (
            "TIMESTAMPTZ",
            &[
                ("JSON", "'[1]'"),
                ("XML", "'<a/>'"),
                ("POINT", "'(1,2)'"),
                ("UUID", "gen_random_uuid()"),
                ("BYTEA", "'x'"),
                ("OID", "7"),
                ("INT[]", "'{1}'"),
                ("MONEY", "5"),
                ("BOOL", "true"),
                ("INTERVAL", "'1 day'"),
                ("TIME", "'09:30'"),
            ],
        ),
        Engine::Cockroach => (
            "TIMESTAMPTZ",
            &[
                ("JSONB", "'[1]'"),
                ("UUID", "gen_random_uuid()"),
                ("BYTES", "'x'"),
                ("INT[]", "ARRAY[1]"),
                ("BOOL", "true"),
                ("GEOMETRY", "'POINT(1 2)'"),
                ("INTERVAL", "'1 day'"),
                ("TIME", "'09:30'"),
            ],
        ),
        Engine::Mysql => (
            "DATETIME(3)",
            &[
                ("JSON", "'[1]'"),
                ("BLOB", "'x'"),
                ("GEOMETRY", "ST_GeomFromText('POINT(1 2)')"),
                ("BIT(5)", "3"),
                ("ENUM('x', 'y')", "'x'"),
                ("BOOL", "1"),
                ("TIME", "'09:30'"),
                ("YEAR", "2024"),
            ],
        ),
        Engine::Sqlite => ("TIMESTAMP", &[("JSON", "'[1]'"), ("BLOB", "x'01'"), ("INT", "'x'"), ("BOOL", "1")]),
        Engine::DuckDb => (
            "TIMESTAMP",
            &[
                ("JSON", "'[1]'"),
                ("BLOB", "x'01'"),
                ("UUID", "uuid()"),
                ("INT[]", "[1]"),
                ("STRUCT(a INT)", "{'a': 1}"),
                ("MAP(VARCHAR, INT)", "MAP {'a': 1}"),
                ("ENUM('x', 'y')", "'x'"),
                ("BOOL", "true"),
                ("BIT", "'0101'"),
                ("HUGEINT", "5"),
                ("INTERVAL", "'1 day'"),
                ("TIME", "'09:30'"),
            ],
        ),
        Engine::SqlServer => (
            "DATETIME",
            &[
                ("XML", "'<a/>'"),
                ("GEOMETRY", "geometry::Point(1, 2, 0)"),
                ("UNIQUEIDENTIFIER", "NEWID()"),
                ("VARBINARY(9)", "0x01"),
                ("NTEXT COLLATE Latin1_General_CI_AS", "'x'"),
                ("BIT", "1"),
                ("SQL_VARIANT", "5"),
                ("IMAGE", "0x01"),
                ("TIME", "'09:30'"),
                ("HIERARCHYID", "'/1/'"),
                ("DATETIMEOFFSET", "'2025-01-01'"),
                ("MONEY", "5"),
            ],
        ),
        Engine::Redshift => unreachable!("there is no server of it to test with"),
        Engine::ClickHouse | Engine::Oracle | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => {
            unreachable!("they have tests of their own")
        }
    };
    let columns = |text: fn(usize, &str, &str) -> String| {
        let others = others.iter().enumerate().map(|(index, (type_name, value))| text(index, type_name, value));
        others.collect::<Vec<_>>().join(", ")
    };
    let created = columns(|index, type_name, _| format!("other{index} {type_name}"));
    let create = format!("CREATE TABLE things (n INT, price DECIMAL(10, 2), made {time}, name VARCHAR(20), {created})");
    run(&mut session, &create).await;
    let name = "CASE WHEN i % 4 = 0 THEN '' WHEN i % 4 = 1 THEN NULL ELSE 'gift' END";
    // Half a year with something on each day.
    let day = match engine {
        Engine::Postgres | Engine::Cockroach => "TIMESTAMPTZ '2025-01-01' + (i % 181) * INTERVAL '1 day'",
        Engine::Mysql => "DATE_ADD('2025-01-01', INTERVAL i % 181 DAY)",
        Engine::Sqlite => "datetime('2025-01-01', (i % 181) || ' days')",
        Engine::DuckDb => "TIMESTAMP '2025-01-01' + (i % 181) * INTERVAL '1 day'",
        _ => "DATEADD(day, i % 181, '20250101')",
    };
    let rows = format!("INSERT INTO things (n, price, made, name) SELECT i, i / 8.0, {day}, {name} FROM ({NUMBERS}) n");
    run(&mut session, &in_dialect(engine, &rows)).await;
    let set = columns(|index, _, value| format!("other{index} = {value}"));
    run(&mut session, &format!("UPDATE things SET {set} WHERE n = 1")).await;

    let (table, _) = session.query("SELECT * FROM things", Window::first(1)).await.unwrap();
    let summarize = async |session: &mut Session, name: &str, filter: &str| -> Summary {
        let column = table[0].columns.iter().find(|column| column.name == name).unwrap().clone();
        let (schema, table, filter) = (fixture.schema.clone(), "things".into(), filter.into());
        let subject = Subject { schema, table, column, filter, reads_all: false };
        session.summarize(&subject).await.unwrap_or_else(|error| panic!("{name}: {error}"))
    };
    let text = |value: &Value| value.display().unwrap_or_default();

    let numbers = summarize(&mut session, "n", "").await;
    assert_eq!((numbers.rows, numbers.nulls, numbers.different, numbers.top.len()), (1200, 0, 1200, 0));
    let Details::Numbers { min, max, average } = &numbers.details else { panic!("{numbers:?}") };
    assert_eq!((text(min), text(max), average.as_deref()), ("1".into(), "1200".into(), Some("600.5")));
    let bars = |summary: &Summary| {
        let bars = summary.bars.iter().map(|bar| (bar.low.clone(), bar.high.clone(), bar.count));
        bars.collect::<Vec<_>>()
    };
    assert_eq!(bars(&numbers)[..2], [("0".into(), "50".into(), 49), ("50".into(), "100".into(), 50)]);
    let prices = summarize(&mut session, "price", "n > 1000 -- the last").await;
    assert_eq!((prices.rows, prices.bars.iter().map(|bar| bar.count).sum::<u64>()), (200, 200));

    let days = summarize(&mut session, "made", "").await;
    assert_eq!(days.different, 181);
    assert!(matches!(&days.details, Details::Times { min, .. } if text(min).starts_with("2025-01-01")), "{days:?}");
    let weeks = bars(&days);
    assert_eq!(weeks.len(), 27, "{weeks:?}");
    assert_eq!(weeks[1], ("2025-01-06".into(), "2025-01-13".into(), 49));

    let names = summarize(&mut session, "name", "").await;
    assert_eq!((names.rows, names.nulls, names.different), (1200, 300, 2));
    assert_eq!(names.details, Details::Texts { shortest: 0, longest: 4, empty: 300 });
    assert_eq!(names.top, [(Value::Text("gift".into()), 600), (Value::Text(String::new()), 300)]);
    for column in &table[0].columns[4..] {
        let other = summarize(&mut session, &column.name, "").await;
        assert_eq!((other.nulls, other.different), (1199, 1), "{column:?}");
    }
}

async fn warns_about_changes_of_large_tables(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    allow_deep_recursion(&mut session, server).await;
    run(&mut session, "CREATE TABLE numbers (i INT)").await;
    run(&mut session, &format!("INSERT INTO numbers {NUMBERS}")).await;
    // The others let everybody go on while they build an index.
    let doublings = if matches!(engine, Engine::Postgres | Engine::SqlServer) { 7 } else { 0 };
    for _ in 0..doublings {
        run(&mut session, "INSERT INTO numbers SELECT i FROM numbers").await;
    }
    let said = async |session: &mut Session, sql: &str| {
        let catalog = session.introspect().await.unwrap();
        let risks = risks([sql], engine, Some(&catalog));
        let tables: Vec<_> = risks.iter().filter_map(|risk| risk.table.clone()).collect();
        let sizes = session.table_sizes(&tables).await.unwrap();
        let lines = lines(&risks, &sizes);
        lines.into_iter().map(|line| (line.message, line.rows)).collect::<Vec<_>>()
    };

    let index = "CREATE INDEX by_number ON numbers (i)";
    let found = said(&mut session, index).await;
    match engine {
        Engine::Postgres | Engine::SqlServer => {
            assert_eq!(found.len(), 1, "{found:?}");
            assert_eq!(found[0].0, "Nobody can write to numbers while the index is built.");
        }
        _ => assert_eq!(found, []),
    }
    // The index is there at once.
    assert_eq!(said(&mut session, &index.replace("numbers", "customers")).await, []);

    let found = said(&mut session, "DROP TABLE customers").await;
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "Drops customers with all its rows.");
    // There is nothing to lose. CockroachDB does not tell.
    if engine != Engine::Cockroach {
        assert_eq!(said(&mut session, "DROP TABLE orders").await, []);
    }
    assert_eq!(said(&mut session, "DROP TABLE IF EXISTS missing").await, []);
}

async fn renames_and_drops_what_is_in_a_database(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    let table = |name: &str, kind| DbObject {
        schema: fixture.schema.clone(),
        name: name.into(),
        kind: ObjectKind::Table(kind),
    };
    let (orders, sales) = (table("orders", TableKind::Table), table("sales", TableKind::Table));
    let part = |name: &str, kind| Item::Part { table: orders.clone(), name: name.into(), kind };
    run(&mut session, "CREATE INDEX orders_total ON orders (total)").await;

    let view = Item::Object(table("big_orders", TableKind::View));
    let mut statements = vec![
        change::drop(engine, &view, false).unwrap(),
        change::drop(engine, &part("orders_total", PartKind::Index), false).unwrap(),
        change::rename(engine, &part("total", PartKind::Column), "Sum of all").unwrap(),
        change::rename(engine, &Item::Object(orders.clone()), "sales").unwrap(),
    ];
    statements.extend(change::truncate(engine, std::slice::from_ref(&sales), None, false));
    // SQLite and DuckDB have no statement for this.
    if let Some(sql) = change::drop(engine, &part("orders_customer", PartKind::ForeignKey), false) {
        statements.insert(0, sql);
    }
    session.execute(&statements).await.unwrap();

    let catalog = session.introspect().await.unwrap();
    let tables: Vec<&str> = catalog.schema(&fixture.schema).unwrap().tables.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(tables, ["customers", "sales"]);
    let (_, sales) = catalog.table(Some(&fixture.schema), "sales").unwrap();
    assert_eq!(sales.columns.last().unwrap().name, "Sum of all");
    assert!(sales.indexes.iter().all(|index| index.name != "orders_total"), "{:?}", sales.indexes);
    assert_eq!(sales.foreign_keys.is_empty(), !matches!(engine, Engine::Sqlite | Engine::DuckDb));
}

/// Orders refer to customers. By name, customers would come first.
async fn empties_tables_that_refer_to_each_other(server: Server) {
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    run(&mut session, "INSERT INTO orders (customer_id, total) VALUES (1, 5)").await;
    let table = |name: &str| DbObject {
        schema: fixture.schema.clone(),
        name: name.into(),
        kind: ObjectKind::Table(TableKind::Table),
    };
    let catalog = session.introspect().await.unwrap();
    let tables = [table("customers"), table("orders")];
    let statements = change::truncate(server.engine(), &tables, Some(&catalog), false);
    session.execute(&statements).await.unwrap_or_else(|error| panic!("{error}\n{statements:#?}"));
    let counts = "SELECT (SELECT count(*) FROM customers), (SELECT count(*) FROM orders)";
    assert_eq!(rows(&mut session, counts).await, [[Some("0".into()), Some("0".into())]]);

    let ordered = change::targets_first(vec![table("orders"), table("customers")], Some(&catalog));
    assert_eq!(ordered, tables);
}

/// Those that hold on to each other come in the order of their names, as they are selected.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn drops_what_hangs_together_at_once() {
    for (server, cascade) in [(Server::Postgres, false), (Server::Postgres, true), (Server::Cockroach, false)] {
        let fixture = Fixture::new(server).await;
        let mut session = fixture.session().await;
        run(&mut session, "CREATE TABLE day (id INT PRIMARY KEY, other INT)").await;
        run(&mut session, "CREATE TABLE night (id INT PRIMARY KEY, other INT REFERENCES day)").await;
        run(&mut session, "ALTER TABLE day ADD FOREIGN KEY (other) REFERENCES night").await;
        run(&mut session, "CREATE VIEW a_view AS SELECT id FROM day").await;
        run(&mut session, "CREATE VIEW b_view AS SELECT id FROM a_view").await;
        if server == Server::Postgres {
            run(&mut session, "CREATE TABLE logs (id INT) PARTITION BY LIST (id)").await;
            run(&mut session, "CREATE TABLE logs_1 PARTITION OF logs FOR VALUES IN (1)").await;
        }
        if cascade {
            run(&mut session, "CREATE MATERIALIZED VIEW c_view AS SELECT id FROM day").await;
            run(&mut session, "CREATE VIEW d_view AS SELECT id FROM c_view").await;
        }
        let catalog = session.introspect().await.unwrap();
        let tables = &catalog.schema(&fixture.schema).unwrap().tables;
        let item = |table: &ripgrip_db::Table| {
            Item::Object(DbObject {
                schema: fixture.schema.clone(),
                name: table.name.clone(),
                kind: ObjectKind::Table(table.kind),
            })
        };
        let items: Vec<_> = tables.iter().map(item).collect();
        let statements = change::drop_all(server.engine(), &items, Some(&catalog), cascade).unwrap();
        session.execute(&statements).await.unwrap_or_else(|error| panic!("{error}\n{statements:#?}"));
        assert_eq!(session.introspect().await.unwrap().schema(&fixture.schema).unwrap().tables, []);
    }
}

async fn creates_and_changes_a_table(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    let column = |name: &str, type_name: &str| DesignedColumn {
        origin: None,
        info: ColumnInfo { name: name.into(), type_name: type_name.into(), ..ColumnInfo::default() },
    };
    let key = ColumnInfo { primary_key: true, identity: engine.has_identity_columns(), ..ColumnInfo::default() };
    let id = ColumnInfo { name: "id".into(), type_name: key_type(engine).into(), ..key };
    let mut state = column("state", "varchar(10)");
    (state.info.not_null, state.info.default) = (true, Some("'it''s new'".into()));
    let mut design = Design {
        schema: fixture.schema.clone(),
        name: "visits".into(),
        columns: vec![
            DesignedColumn { origin: None, info: id },
            column("customer_id", "int"),
            state,
            column("Seen at", if engine == Engine::SqlServer { "datetime2" } else { "timestamp" }),
        ],
        indexes: vec![Index { columns: vec!["state".into(), "seen at".into()], ..Index::default() }],
        foreign_keys: vec![ForeignKey {
            name: "visits_customer".into(),
            columns: vec!["customer_id".into()],
            target_table: "customers".into(),
            target_columns: vec!["id".into()],
            ..ForeignKey::default()
        }],
        ..Design::default()
    };
    session.execute(&design.create(engine).unwrap()).await.unwrap();
    let insert = |customer: i32| match engine {
        // It has no columns that number the rows.
        Engine::DuckDb => format!("INSERT INTO visits (id, customer_id) VALUES ({customer}, {customer})"),
        _ => format!("INSERT INTO visits (customer_id) VALUES ({customer})"),
    };
    run(&mut session, &insert(1)).await;
    assert_eq!(rows(&mut session, "SELECT id, state FROM visits").await, [[Some("1".into()), Some("it's new".into())]]);

    // What the catalog says about the table has to be enough to change it.
    let read = async |session: &mut Session| {
        session.introspect().await.unwrap().table(Some(&fixture.schema), "visits").unwrap().1.clone()
    };
    let old = read(&mut session).await;
    assert_eq!(old.indexes.iter().filter(|index| index.name == "visits_state_Seen_at_idx").count(), 1);
    design = Design::of(&fixture.schema, &old);
    design.columns[2].info.name = "status".into();
    design.columns.push(column("note", "varchar(50)"));
    design.indexes.clear();
    let status = &mut design.columns[2].info;
    (status.type_name, status.not_null) = ("varchar(20)".into(), false);
    design.foreign_keys.clear();
    let has_comments = engine != Engine::Sqlite;
    if has_comments {
        design.columns[2].info.comment = Some("how it's going".into());
        design.comment = "Who was here".into();
    }
    let statements = if !engine.replaces_tables() {
        design.alter(engine, &old)
    } else {
        let structure = session.structure(&fixture.schema).await.unwrap();
        design.rebuild(engine, &old, structure.objects.iter().find(|object| object.name == "visits").unwrap())
    };
    session.execute(&statements.unwrap()).await.unwrap();

    let new = read(&mut session).await;
    let names: Vec<&str> = new.columns.iter().map(|column| column.name.as_str()).collect();
    assert_eq!(names, ["id", "customer_id", "status", "Seen at", "note"]);
    let status = &new.columns[2];
    // DuckDB takes any length, and forgets it.
    assert!(status.type_name.ends_with("(20)") || engine == Engine::DuckDb, "{status:?}");
    assert!(!status.not_null);
    assert!(new.foreign_keys.is_empty());
    if has_comments {
        assert_eq!(status.comment.as_deref(), Some("how it's going"));
        assert_eq!(new.comment.as_deref(), Some("Who was here"));
    }
    run(&mut session, &insert(2)).await;
    assert_eq!(rows(&mut session, "SELECT status FROM visits WHERE id = 2").await, [[Some("it's new".into())]]);

    // Then there is nothing left to do.
    assert!(Design::of(&fixture.schema, &new).alter(engine, &new).is_err());
}

/// The definition of each one makes the same one again.
async fn lists_triggers_and_other_objects(server: Server) {
    use OtherKind::*;
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    let (statements, expected): (&[&str], &[(OtherKind, &str, &str)]) = match server {
        Server::Sqlite => (
            &["CREATE TRIGGER late AFTER INSERT ON orders BEGIN UPDATE orders SET total = 0; END"],
            &[(Trigger, "late", "orders")],
        ),
        Server::DuckDb => (
            &[
                "CREATE TRIGGER late AFTER INSERT ON orders FOR EACH STATEMENT UPDATE customers SET notes = 'it''s late'",
                "CREATE SEQUENCE numbers INCREMENT 5",
                "CREATE TYPE mood AS ENUM ('sad', 'it''s ok')",
                "CREATE TYPE \"Place\" AS STRUCT(street VARCHAR, \"No\" INT)",
            ],
            &[
                (Trigger, "late", "orders"),
                (Sequence, "customers_numbers", ""),
                (Sequence, "numbers", ""),
                (Sequence, "orders_numbers", ""),
                (Type, "Place", ""),
                (Type, "mood", ""),
            ],
        ),
        Server::Postgres => (
            &[
                "CREATE FUNCTION stamp() RETURNS trigger LANGUAGE plpgsql AS $$BEGIN RETURN NEW; END$$",
                "CREATE TRIGGER late BEFORE INSERT OR UPDATE ON orders FOR EACH ROW EXECUTE FUNCTION stamp()",
                "ALTER TABLE orders DISABLE TRIGGER late",
                "COMMENT ON TRIGGER late ON orders IS 'It''s 5 % late'",
                "ALTER TABLE orders ADD CONSTRAINT \"Real id\" CHECK (id > 0)",
                "CREATE RULE calm AS ON DELETE TO orders DO INSTEAD NOTHING",
                "CREATE POLICY own ON orders AS RESTRICTIVE FOR UPDATE USING (id > 0) WITH CHECK (id > 1)",
                "CREATE SEQUENCE numbers AS smallint INCREMENT 5",
                "CREATE TYPE mood AS ENUM ('sad', 'it''s ok')",
                "CREATE TYPE \"Place\" AS (street text, number integer)",
                "CREATE DOMAIN code AS varchar(5) CHECK (VALUE <> '')",
                "CREATE TYPE span AS RANGE (SUBTYPE = float8, SUBTYPE_DIFF = float8mi)",
                "DROP EXTENSION IF EXISTS tcn",
                "CREATE EXTENSION tcn",
            ],
            &[
                (Check, "Real id", "orders"),
                (Trigger, "late", "orders"),
                (Rule, "calm", "orders"),
                (Policy, "own", "orders"),
                (Sequence, "numbers", ""),
                (Type, "Place", ""),
                (Type, "code", ""),
                (Type, "mood", ""),
                (Type, "span", ""),
                (Extension, "tcn", ""),
            ],
        ),
        Server::Cockroach => (
            &[
                "CREATE FUNCTION stamp() RETURNS trigger LANGUAGE plpgsql AS $$BEGIN RETURN NEW; END$$",
                "CREATE TRIGGER late BEFORE INSERT ON orders FOR EACH ROW EXECUTE FUNCTION stamp()",
                "ALTER TABLE orders ADD CONSTRAINT real_id CHECK (id > 0)",
                "CREATE SEQUENCE numbers INCREMENT 5",
                "CREATE TYPE mood AS ENUM ('sad', 'ok')",
            ],
            &[(Check, "real_id", "orders"), (Trigger, "late", "orders"), (Sequence, "numbers", ""), (Type, "mood", "")],
        ),
        Server::Mysql | Server::Mariadb => (
            &[
                "CREATE TRIGGER late BEFORE INSERT ON orders FOR EACH ROW SET NEW.id = NEW.id",
                "CREATE EVENT nightly ON SCHEDULE EVERY 1 DAY DISABLE DO DELETE FROM orders WHERE id < 0",
                "ALTER TABLE orders ADD CONSTRAINT real_id CHECK (total > 0)",
            ],
            &[(Check, "real_id", "orders"), (Trigger, "late", "orders"), (Event, "nightly", "")],
        ),
        Server::Mssql => (
            &[
                "CREATE TRIGGER late ON orders AFTER INSERT, UPDATE AS SET NOCOUNT ON",
                "DISABLE TRIGGER late ON orders",
                "ALTER TABLE orders ADD CONSTRAINT real_id CHECK (id > 0)",
                "CREATE SEQUENCE numbers AS int INCREMENT BY 5",
                "CREATE TYPE code FROM varchar(5) NOT NULL",
                "CREATE TYPE ids AS TABLE (id int NOT NULL PRIMARY KEY, note nvarchar(20) DEFAULT '-', CHECK (id > 0))",
                "CREATE SYNONYM purchases FOR dbo.orders",
            ],
            &[
                (Check, "real_id", "orders"),
                (Trigger, "late", "orders"),
                (Sequence, "numbers", ""),
                (Type, "code", ""),
                (Type, "ids", ""),
                (Synonym, "purchases", ""),
            ],
        ),
    };
    for sql in statements {
        run(&mut session, sql).await;
    }
    if server == Server::Mariadb {
        run(&mut session, "CREATE SEQUENCE numbers INCREMENT BY 5").await;
        run(&mut session, "CREATE PACKAGE tools FUNCTION twice(n INT) RETURNS INT; END").await;
        let body = "CREATE PACKAGE BODY tools FUNCTION twice(n INT) RETURNS INT BEGIN RETURN n * 2; END; END";
        run(&mut session, body).await;
    }
    let mut expected = expected.to_vec();
    if server == Server::Mariadb {
        expected.extend([(Sequence, "numbers", ""), (Package, "tools", "")]);
    }
    expected.sort_unstable();

    let only = Wanted::only(&fixture.schema);
    let before = session.introspect_with(&only).await.unwrap();
    let schema = before.schema(&fixture.schema).unwrap();
    assert_eq!(before.schemas.len(), 1);
    let found: Vec<_> = schema.others.iter().map(|other| (other.kind, &*other.name, &*other.table)).collect();
    assert_eq!(found, expected);
    assert!(schema.tables.iter().all(|table| table.name != "numbers"));

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("object.sql");
    let script = Script { paths: vec![path.clone()], schema: Some(fixture.schema.clone()), keep_going: false };
    // The tables of the shop need the sequences that number their rows.
    for other in schema.others.iter().filter(|other| !other.name.ends_with("_numbers")) {
        let object = other.object(&fixture.schema);
        let sql = session.ddl(&object).await.unwrap();
        let drop = change::drop(engine, &Item::Object(object.clone()), false).unwrap();
        run(&mut session, &drop).await;
        assert!(session.ddl(&object).await.is_err() || engine == Engine::Mysql, "{drop}");
        std::fs::write(&path, &sql).unwrap();
        session.run_script(&script, |_| true).await.unwrap_or_else(|error| panic!("{sql}: {error}"));
        assert_eq!(session.ddl(&object).await.unwrap(), sql);
    }
    let after = session.introspect_with(&only).await.unwrap();
    assert_eq!(after.schema(&fixture.schema).unwrap().others, schema.others);
}

/// What belongs to an object stays when its definition changes, and a wrong definition changes nothing.
async fn changes_objects_by_their_definition(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    let (function, trigger): (&[&str], &[&str]) = match server {
        Server::Sqlite => (&[], &["CREATE TRIGGER first AFTER INSERT ON orders BEGIN SELECT 1020304; END"]),
        Server::DuckDb => (
            &["CREATE FUNCTION answer(a) AS a + 1020304"],
            &["CREATE TRIGGER first AFTER INSERT ON orders FOR EACH STATEMENT UPDATE customers SET id = id + 1020304"],
        ),
        Server::Postgres | Server::Cockroach => (
            &["CREATE FUNCTION answer(a INT) RETURNS INT LANGUAGE SQL AS $$SELECT 1020304$$"],
            &[
                "CREATE FUNCTION stamp() RETURNS trigger LANGUAGE plpgsql AS $$BEGIN RETURN NEW; END$$",
                "CREATE TRIGGER first BEFORE INSERT ON orders FOR EACH ROW WHEN ((NEW).id > 1020304) EXECUTE FUNCTION stamp()",
            ],
        ),
        Server::Mysql | Server::Mariadb => (
            &[
                "SET SESSION sql_mode = 'PIPES_AS_CONCAT'",
                "CREATE FUNCTION answer(a INT) RETURNS INT DETERMINISTIC RETURN 1020304",
                "SET SESSION sql_mode = DEFAULT",
            ],
            &[
                "CREATE TRIGGER first BEFORE INSERT ON orders FOR EACH ROW SET NEW.id = NEW.id + 1020304",
                "CREATE TRIGGER second BEFORE INSERT ON orders FOR EACH ROW SET NEW.id = NEW.id",
            ],
        ),
        Server::Mssql => (
            &[
                "SET QUOTED_IDENTIFIER OFF",
                "CREATE FUNCTION answer(@a INT) RETURNS INT AS BEGIN RETURN \"1020304\" END",
                "SET QUOTED_IDENTIFIER ON",
            ],
            &["CREATE TRIGGER first ON orders AFTER INSERT AS SELECT 1020304 AS a", "DISABLE TRIGGER first ON orders"],
        ),
    };
    let view = match server {
        Server::Mssql => "CREATE VIEW big WITH SCHEMABINDING AS SELECT id, id + 1020304 AS more FROM {}.orders",
        _ => "CREATE VIEW big AS SELECT id, id + 1020304 AS more FROM orders",
    };
    let view = view.replace("{}", &fixture.schema);
    for sql in std::iter::once(&*view).chain(function.iter().chain(trigger).copied()) {
        run(&mut session, sql).await;
    }
    let schema = fixture.schema.clone();
    match server {
        Server::Postgres => {
            run(&mut session, "COMMENT ON TRIGGER first ON orders IS 'early'").await;
            run(&mut session, "ALTER TABLE orders DISABLE TRIGGER first").await;
        }
        Server::Mysql | Server::Mariadb => {
            run(&mut session, &format!("CREATE USER '{}'@'%'", fixture.mark())).await;
            run(&mut session, &format!("GRANT EXECUTE ON FUNCTION answer TO '{}'@'%'", fixture.mark())).await;
        }
        Server::Mssql => {
            run(&mut session, "CREATE UNIQUE CLUSTERED INDEX big_id ON big (id)").await;
            run(&mut session, &format!("EXEC sp_settriggerorder '{schema}.first', 'First', 'INSERT'")).await;
        }
        Server::Sqlite => {
            run(&mut session, "CREATE TRIGGER typed INSTEAD OF INSERT ON big BEGIN SELECT 1; END").await;
        }
        Server::Cockroach | Server::DuckDb => {}
    }

    let catalog = session.introspect_with(&Wanted::only(&schema)).await.unwrap();
    let found = catalog.schema(&schema).unwrap();
    let routine = found.routines.iter().find(|routine| routine.name == "answer");
    let of_routine =
        |routine: &Routine| ObjectKind::Routine { kind: routine.kind, arguments: routine.arguments.clone() };
    let mut objects =
        vec![DbObject { schema: schema.clone(), name: "big".into(), kind: ObjectKind::Table(TableKind::View) }];
    objects.extend(routine.map(|routine| DbObject {
        schema: schema.clone(),
        name: "answer".into(),
        kind: of_routine(routine),
    }));
    objects.push(found.others.iter().find(|other| other.name == "first").unwrap().object(&schema));
    assert_eq!(objects.len(), if server == Server::Sqlite { 2 } else { 3 });

    for object in &objects {
        assert!(can_redefine(engine, &object.kind));
        let old = session.ddl(object).await.unwrap();
        assert!(old.contains("1020304"), "{old}");
        let new = old.replacen("1020304", "5060708", 1);
        let done = fixture.session().await.redefine(object, &old, &new, false).await;
        assert_eq!(done.unwrap_or_else(|error| panic!("{new}: {}", error.message)), Redefined::Done(None));
        assert_eq!(session.ddl(object).await.unwrap(), new);

        // Whoever still has the old text learns what is there now.
        let late = fixture.session().await.redefine(object, &old, &old, false).await.unwrap();
        assert_eq!(late, Redefined::Outdated(new.clone()));

        let wrong = match engine {
            // It takes any names, and only looks at them when the view is used.
            Engine::Sqlite => new.replacen("SELECT", "SELECT FROM", 1),
            Engine::SqlServer => new.replacen(" AS ", " AS AS ", 1),
            _ => new.replacen("5060708", "5060708 +* 1", 1),
        };
        let error = fixture.session().await.redefine(object, &new, &wrong, false).await.unwrap_err();
        assert!(error.position.is_none_or(|place| place > wrong.find(['2', 'S']).unwrap()), "{error:?}");
        assert_eq!(session.ddl(object).await.unwrap(), new, "{}", error.message);
    }

    let kept: &[&str] = match server {
        Server::Mysql | Server::Mariadb => &[
            "SELECT count(*) FROM mysql.procs_priv WHERE Db = DATABASE() AND Proc_priv = 'Execute'",
            "SELECT SQL_MODE = 'PIPES_AS_CONCAT' FROM information_schema.ROUTINES WHERE ROUTINE_SCHEMA = DATABASE()",
            "SELECT ACTION_ORDER FROM information_schema.TRIGGERS
             WHERE TRIGGER_SCHEMA = DATABASE() AND TRIGGER_NAME = 'first'",
        ],
        Server::Mssql => &["SELECT CAST(is_first AS INT) FROM sys.trigger_events WHERE object_id = OBJECT_ID('first')"],
        _ => &[],
    };
    for sql in kept {
        assert_eq!(rows(&mut session, sql).await, [[Some("1".to_owned())]], "{sql}");
    }
    if engine == Engine::Mysql {
        run(&mut session, &format!("DROP USER '{}'@'%'", fixture.mark())).await;
    }
}

async fn makes_new_objects_from_templates(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    let mut templates = template::new_objects(engine, server == Server::Mariadb, &fixture.schema);
    // The query of a view is for the user to write.
    templates[0].1 += "orders";
    if server == Server::DuckDb {
        run(&mut session, "CREATE TABLE log (made TIMESTAMP WITH TIME ZONE)").await;
    }
    let table =
        DbObject { schema: fixture.schema.clone(), name: "orders".into(), kind: ObjectKind::Table(TableKind::Table) };
    templates.push(("Trigger", template::trigger(engine, &table).unwrap()));
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("new.sql");
    let script = Script { paths: vec![path.clone()], schema: Some(fixture.schema.clone()), keep_going: false };
    for (name, sql) in &templates {
        std::fs::write(&path, sql).unwrap();
        session.run_script(&script, |_| true).await.unwrap_or_else(|error| panic!("{name}: {error}\n{sql}"));
    }
    let catalog = session.introspect_with(&Wanted::only(&fixture.schema)).await.unwrap();
    let schema = catalog.schema(&fixture.schema).unwrap();
    // DuckDB has no procedures, and sequences that number the rows of the shop.
    let (routines, more) = match server {
        Server::Sqlite => (0, 0),
        Server::DuckDb => (1, 2),
        _ => (2, 0),
    };
    assert!(schema.tables.iter().any(|table| table.name == "new_view"));
    assert_eq!(schema.routines.iter().filter(|routine| routine.name != "new_trigger").count(), routines);
    assert_eq!(schema.others.len(), templates.len() - 1 - routines + more);
}

async fn changes_the_rules_of_a_table(server: Server) {
    let engine = server.engine();
    let on_change =
        if engine.on_changes().contains(&OnChange::Cascade) { OnChange::Cascade } else { OnChange::NoAction };
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    let column = |name: &str, type_name: &str| DesignedColumn {
        origin: None,
        info: ColumnInfo { name: name.into(), type_name: type_name.into(), not_null: true, ..ColumnInfo::default() },
    };
    let index = |name: &str, columns: &[&str]| Index {
        name: name.into(),
        columns: columns.iter().map(|column| (*column).to_owned()).collect(),
        ..Index::default()
    };
    let mut design = Design {
        schema: fixture.schema.clone(),
        name: "visits".into(),
        columns: vec![column("id", "int"), column("customer_id", "int"), column("Code", "varchar(20)")],
        key_name: "visits_key".into(),
        indexes: vec![
            index("by_customer", &["customer_id"]),
            Index { unique: true, constraint: true, ..index("one_code", &["Code"]) },
        ],
        foreign_keys: vec![ForeignKey {
            name: "visits_customer".into(),
            columns: vec!["customer_id".into()],
            target_table: "customers".into(),
            target_columns: vec!["id".into()],
            rules: KeyRules { on_delete: on_change, ..KeyRules::default() },
            ..ForeignKey::default()
        }],
        checks: vec![ripgrip_db::Check { name: "real_id".into(), condition: "id > 0".into(), ..Default::default() }],
        ..Design::default()
    };
    design.columns[0].info.primary_key = true;
    session.execute(&design.create(engine).unwrap()).await.unwrap();

    let read = async |session: &mut Session| {
        let catalog = session.introspect().await.unwrap();
        let table = catalog.table(Some(&fixture.schema), "visits").unwrap().1.clone();
        session.details(&fixture.schema, table).await.unwrap()
    };
    let old = read(&mut session).await;
    assert_eq!(old.fixed, [""; 0]);
    let mut next = Design::of(&fixture.schema, &old.table);
    assert!(next.alter(engine, &old.table).is_err_and(|error| error == "Nothing has changed yet"));
    assert_eq!(next.foreign_keys[0].rules.on_delete, on_change);
    // Each server lays out a condition in its own way.
    let plain = |condition: &str| condition.replace([' ', '(', ')'], "");
    assert!(plain(&next.checks[0].condition).starts_with("id>0"), "{:?}", next.checks);

    if engine.names_primary_keys() {
        assert_eq!(next.key_name, "visits_key");
        next.key_name = "visits_id".into();
    }
    next.columns[2].info.name = "label".into();
    let by_customer = next.indexes.iter_mut().find(|index| index.name == "by_customer").unwrap();
    // The indexes of DuckDB have no order.
    let first = if engine == Engine::DuckDb { "customer_id" } else { "customer_id DESC" };
    by_customer.columns = vec![first.into(), "id".into()];
    if engine.can_include_columns() {
        by_customer.details.include = vec!["label".into()];
    }
    if engine.has_partial_indexes() {
        by_customer.details.filter = "id > 1".into();
    }
    if engine.has_index_comments() {
        by_customer.details.comment = "who's here".into();
    }
    let changed = by_customer.clone();
    next.foreign_keys[0].rules =
        KeyRules { on_delete: OnChange::NoAction, on_update: on_change, ..KeyRules::default() };
    if engine.can_defer_keys() {
        next.foreign_keys[0].rules.deferral = Deferral::Deferred;
    }
    next.checks[0].condition = "id > 10".into();
    next.checks.push(ripgrip_db::Check {
        name: "has_label".into(),
        condition: "label <> ''".into(),
        ..Default::default()
    });
    let statements = match next.needs_rebuild(engine, &old.table) {
        true => next.rebuild(engine, &old.table, old.stored.as_ref().unwrap()),
        false => next.alter(engine, &old.table),
    };
    session.execute(&statements.unwrap()).await.unwrap();

    let new = read(&mut session).await;
    let found = Design::of(&fixture.schema, &new.table);
    let by_customer = found.indexes.iter().find(|index| index.name == "by_customer").unwrap();
    assert_eq!(by_customer.columns, changed.columns);
    assert_eq!(by_customer.details.include, changed.details.include);
    assert!(plain(&by_customer.details.filter).starts_with(&plain(&changed.details.filter)), "{by_customer:?}");
    assert_eq!(by_customer.details.comment, changed.details.comment);
    assert_eq!(found.key_name, next.key_name);
    assert_eq!(found.foreign_keys[0].rules, next.foreign_keys[0].rules);
    // DuckDB forgets the names of constraints.
    let is_it = |index: &&Index| index.name == "one_code" || engine == Engine::DuckDb && index.columns == ["label"];
    let one_code = found.indexes.iter().find(is_it).unwrap();
    assert_eq!((one_code.unique, one_code.columns.as_slice()), (true, ["label".to_owned()].as_slice()));

    let error = async |session: &mut Session, sql: &str| session.execute(&[sql.to_owned()]).await.is_err();
    run(&mut session, "INSERT INTO visits VALUES (11, 1, 'a')").await;
    assert!(error(&mut session, "INSERT INTO visits VALUES (9, 1, 'b')").await);
    assert!(error(&mut session, "INSERT INTO visits VALUES (12, 1, '')").await);
    assert!(error(&mut session, "INSERT INTO visits VALUES (13, 1, 'a')").await);

    // All of them can go away again.
    let mut last = found.clone();
    last.indexes.clear();
    last.foreign_keys.clear();
    last.checks.clear();
    let statements = match last.needs_rebuild(engine, &new.table) {
        true => last.rebuild(engine, &new.table, new.stored.as_ref().unwrap()),
        false => last.alter(engine, &new.table),
    };
    session.execute(&statements.unwrap()).await.unwrap();
    run(&mut session, "INSERT INTO visits VALUES (9, 77, '')").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn mariadb_keeps_the_check_of_a_column_that_changes() {
    let fixture = Fixture::new(Server::Mariadb).await;
    let mut session = connect(&fixture.source).await;
    run(&mut session, "CREATE TABLE people (name varchar(20) CHECK (name <> 'name'), extra json)").await;
    let catalog = session.introspect().await.unwrap();
    let old = catalog.table(Some(&fixture.schema), "people").unwrap().1;
    let mut design = Design::of(&fixture.schema, old);
    let [name, extra] = &mut design.columns[..] else { panic!("{design:?}") };
    (name.info.name, name.info.type_name) = ("full name".into(), "varchar(40)".into());
    extra.info.comment = Some("anything".into());
    session.execute(&design.alter(Engine::Mysql, old).unwrap()).await.unwrap();

    let created = rows(&mut session, "SHOW CREATE TABLE people").await[0][1].clone().unwrap();
    assert!(created.contains("varchar(40) DEFAULT NULL CHECK (`full name` <> 'name')"), "{created}");
    assert!(created.contains("COMMENT 'anything' CHECK (json_valid(`extra`))"), "{created}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn mysql_changes_the_comment_of_a_column_and_keeps_the_rest() {
    let fixture = Fixture::new(Server::Mysql).await;
    let mut session = connect(&fixture.source).await;
    let create =
        "CREATE TABLE places (at point NOT NULL SRID 4326, mark varbinary(4) DEFAULT 0x00FF, SPATIAL INDEX (at))";
    run(&mut session, create).await;
    let created = async |session: &mut Session| rows(session, "SHOW CREATE TABLE places").await[0][1].clone().unwrap();
    let before = created(&mut session).await;

    let catalog = session.introspect().await.unwrap();
    let old = catalog.table(Some(&fixture.schema), "places").unwrap().1;
    let mut design = Design::of(&fixture.schema, old);
    design.columns.iter_mut().for_each(|column| column.info.comment = Some("new".into()));
    session.execute(&design.alter(Engine::Mysql, old).unwrap()).await.unwrap();
    assert_eq!(created(&mut session).await.replace(" COMMENT 'new'", ""), before);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn sql_server_goes_on_masking_a_column_that_changes() {
    let fixture = Fixture::new(Server::Mssql).await;
    let mut session = fixture.session().await;
    let create = "CREATE TABLE people (id INT, phone VARCHAR(20) MASKED WITH (FUNCTION = 'partial(1, \"it''s\", 0)'),
                      pin VARCHAR(4) MASKED WITH (FUNCTION = 'default()') NOT NULL DEFAULT '1')";
    run(&mut session, create).await;
    let object = DbObject { schema: "dbo".into(), name: "people".into(), kind: ObjectKind::Table(TableKind::Table) };
    let ddl = session.ddl(&object).await.unwrap();
    run(&mut session, "DROP TABLE people").await;
    run(&mut session, &ddl).await;

    let catalog = session.introspect().await.unwrap();
    let old = catalog.table(Some("dbo"), "people").unwrap().1;
    let mut design = Design::of("dbo", old);
    design.columns[1].info.not_null = true;
    design.columns[2].info.type_name = "int".into();
    session.execute(&design.alter(Engine::SqlServer, old).unwrap()).await.unwrap();
    let masks = "SELECT name, masking_function FROM sys.masked_columns ORDER BY 1";
    let expected = [["phone", "partial(1, \"it''s\", 0)"], ["pin", "default()"]];
    assert_eq!(rows(&mut session, masks).await, expected.map(|row| row.map(|text| Some(text.to_owned()))));
}

/// The new table of SQLite is made from the text of the old one, as the catalog does not know all of it.
#[tokio::test(flavor = "multi_thread")]
async fn sqlite_changes_columns_and_keeps_the_rest_of_a_table() {
    let fixture = Fixture::new(Server::Sqlite).await;
    let mut session = fixture.session().await;
    for sql in [
        "CREATE TABLE people (id INTEGER PRIMARY KEY)",
        "CREATE TABLE stock (
            id INTEGER PRIMARY KEY AUTOINCREMENT, -- never used twice
            code TEXT COLLATE NOCASE UNIQUE,
            amount TEXT DEFAULT '1' CHECK (amount <> ''),
            seller INTEGER REFERENCES people ON DELETE SET NULL,
            parent INTEGER, twice INTEGER GENERATED ALWAYS AS (amount * 2),
            FOREIGN KEY (parent) REFERENCES stock (id) ON DELETE CASCADE
        ) STRICT",
        "CREATE TABLE sales (id INTEGER PRIMARY KEY, stock INT REFERENCES stock ON DELETE CASCADE)",
        "CREATE INDEX stock_amount ON stock (abs(amount)) WHERE amount > 0",
        "CREATE VIEW codes AS SELECT code, amount FROM stock",
        "CREATE TRIGGER sold AFTER INSERT ON sales BEGIN UPDATE stock SET amount = amount - 1 WHERE id = new.stock; END",
        "CREATE TRIGGER named AFTER INSERT ON Stock BEGIN UPDATE stock SET code = 'new' WHERE code IS NULL; END",
        "INSERT INTO people VALUES (1)",
        "INSERT INTO stock (id, code, amount, seller) VALUES (1, 'a', '5', 1), (2, 'b', '6', NULL), (9, 'c', '7', NULL)",
        "DELETE FROM stock WHERE id = 9",
        "INSERT INTO sales VALUES (1, 1), (2, 2)",
    ] {
        run(&mut session, sql).await;
    }
    let structure = session.structure("main").await.unwrap();
    let stored = structure.objects.iter().find(|object| object.name == "stock").unwrap();
    let old = structure.schema.tables.iter().find(|table| table.name == "stock").unwrap();
    let mut design = Design::of("main", old);
    let amount = &mut design.columns[2].info;
    (amount.name, amount.type_name, amount.not_null) = ("pieces".into(), "INTEGER".into(), true);
    amount.default = Some("1 + 1".into());
    design.foreign_keys.retain(|key| key.target_table != "people");
    assert!(design.needs_rebuild(Engine::Sqlite, old));
    session.execute(&design.rebuild(Engine::Sqlite, old, stored).unwrap()).await.unwrap();

    let sql = rows(&mut session, "SELECT sql FROM sqlite_master WHERE name = 'stock'").await;
    let expected = "CREATE TABLE \"stock\" (
            id INTEGER PRIMARY KEY AUTOINCREMENT, -- never used twice
            code TEXT COLLATE NOCASE UNIQUE,
            pieces INTEGER DEFAULT (1 + 1) CHECK (pieces <> '') NOT NULL,
            seller INTEGER,
            parent INTEGER, twice INTEGER GENERATED ALWAYS AS (pieces * 2),
            FOREIGN KEY (parent) REFERENCES stock (id) ON DELETE CASCADE
        ) STRICT";
    assert_eq!(sql, [[Some(expected.to_owned())]]);
    // Everything around the table goes on with it, and the numbers go on where they were.
    run(&mut session, "INSERT INTO stock (code) VALUES (NULL)").await;
    run(&mut session, "INSERT INTO sales VALUES (3, 1)").await;
    let found = rows(&mut session, "SELECT group_concat(id || code || pieces || typeof(pieces)) FROM stock").await;
    assert_eq!(found, [[Some("1a3integer,2b5integer,10new2integer".to_owned())]]);
    let found = rows(&mut session, "SELECT count(*) FROM codes JOIN sales ON true WHERE codes.pieces > 0").await;
    assert_eq!(found, [[Some("9".to_owned())]]);
    let names =
        "SELECT group_concat(name) FROM (SELECT name FROM sqlite_master WHERE lower(tbl_name) = 'stock' ORDER BY name)";
    let found = rows(&mut session, names).await;
    assert_eq!(found, [[Some("named,sqlite_autoindex_stock_1,stock,stock_amount".to_owned())]]);
}

#[tokio::test(flavor = "multi_thread")]
async fn foreign_keys_of_sqlite_lead_to_the_real_names() {
    let fixture = Fixture::new(Server::Sqlite).await;
    let mut session = fixture.session().await;
    run(&mut session, "CREATE TABLE people (id INTEGER PRIMARY KEY, code TEXT UNIQUE)").await;
    run(&mut session, "CREATE TABLE pets (id INTEGER PRIMARY KEY, owner TEXT REFERENCES People (Code))").await;
    let catalog = session.introspect().await.unwrap();
    let (_, pets) = catalog.table(None, "pets").unwrap();
    let [key] = pets.foreign_keys.as_slice() else { panic!("{:?}", pets.foreign_keys) };
    assert_eq!((key.target_table.as_str(), key.target_columns.as_slice()), ("people", ["code".to_owned()].as_slice()));
}

#[tokio::test(flavor = "multi_thread")]
async fn sqlite_lets_go_of_a_foreign_key_that_rows_break() {
    let fixture = Fixture::new(Server::Sqlite).await;
    let mut session = fixture.session().await;
    for sql in [
        "PRAGMA foreign_keys = OFF",
        "CREATE TABLE people (id INTEGER PRIMARY KEY)",
        "CREATE TABLE pets (id INTEGER PRIMARY KEY, owner INT REFERENCES people)",
        "INSERT INTO pets VALUES (1, 7)",
    ] {
        run(&mut session, sql).await;
    }
    let structure = session.structure("main").await.unwrap();
    let stored = structure.objects.iter().find(|object| object.name == "pets").unwrap();
    let old = structure.schema.tables.iter().find(|table| table.name == "pets").unwrap();
    let design = Design { foreign_keys: Vec::new(), ..Design::of("main", old) };
    session.execute(&design.rebuild(Engine::Sqlite, old, stored).unwrap()).await.unwrap();
    assert_eq!(rows(&mut session, "SELECT owner FROM pets").await, [[Some("7".into())]]);
    assert_eq!(rows(&mut session, "SELECT * FROM pragma_foreign_key_list('pets')").await, [[None; 0]; 0]);
}

/// Goes to SQLite and back, so each database is both the old and the new place.
#[tokio::test(flavor = "multi_thread")]
async fn a_copied_table_keeps_the_order_of_its_key() {
    let (from, to) = (Fixture::new(Server::Sqlite).await, Fixture::new(Server::Sqlite).await);
    let (mut session, mut there) = (from.session().await, to.session().await);
    run(&mut session, "CREATE TABLE things (id INT, tenant INT, name TEXT, PRIMARY KEY (tenant, id))").await;
    let things = session.introspect().await.unwrap().table(None, "things").unwrap().1.clone();
    let target = |fixture: &Fixture| EditTarget {
        engine: Engine::Sqlite,
        schema: fixture.schema.clone(),
        table: "things".into(),
    };
    let copy = TableCopy::into_new(target(&from), &things, target(&to), true).unwrap();
    there.copy_table(&copy, Some(from.session().await), |_| true).await.unwrap();
    let keys = rows(&mut there, "SELECT name FROM pragma_table_info('things') WHERE pk > 0 ORDER BY pk").await;
    assert_eq!(keys, [[Some("tenant".into())], [Some("id".into())]]);
}

async fn copies_a_table_to_another_database(server: Server) {
    let engine = server.engine();
    let (fixture, file) = (Fixture::new(server).await, Fixture::new(Server::Sqlite).await);
    let mut session = fixture.session().await;
    let (key, time, bytes) = match engine {
        Engine::Postgres | Engine::Cockroach => {
            ("INT GENERATED ALWAYS AS IDENTITY PRIMARY KEY", "TIMESTAMPTZ", "BYTEA")
        }
        Engine::Mysql => ("INT AUTO_INCREMENT PRIMARY KEY", "DATETIME", "BLOB"),
        Engine::Sqlite => ("INTEGER PRIMARY KEY", "TIMESTAMP", "BLOB"),
        Engine::DuckDb => (numbered_key(engine), "TIMESTAMP", "BLOB"),
        Engine::SqlServer => ("INT IDENTITY PRIMARY KEY", "DATETIME2", "VARBINARY(MAX)"),
        Engine::Redshift => unreachable!("there is no server of it to test with"),
        Engine::ClickHouse | Engine::Oracle | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => {
            unreachable!("they have tests of their own")
        }
    };
    let create = format!(
        "CREATE TABLE things (id {key}, code VARCHAR(20) NOT NULL DEFAULT 'it''s new', price DECIMAL(10, 2), sold BOOLEAN
         DEFAULT TRUE, made {time} DEFAULT CURRENT_TIMESTAMP, picture {bytes},
         twice DECIMAL(10, 2) GENERATED ALWAYS AS (price * 2) STORED)"
    );
    run(&mut session, &create).await;
    run(&mut session, "CREATE UNIQUE INDEX things_code ON things (code)").await;
    allow_deep_recursion(&mut session, server).await;
    run(
        &mut session,
        &format!("INSERT INTO things (code, price, sold) SELECT CONCAT('c', i), i, i > 600 FROM ({NUMBERS}) n"),
    )
    .await;
    let image = if engine.is_postgres_like() { "'\\x00ff'" } else { "X'00FF'" };
    run(&mut session, &format!("UPDATE things SET picture = {image}, code = 'a \"b\" 한' WHERE id = 7")).await;

    let mut there = file.session().await;
    let find = async |session: &mut Session, name: &str| {
        session.introspect().await.unwrap().table(None, name).unwrap().1.clone()
    };
    let target = |fixture: &Fixture, table: &str| EditTarget {
        engine: fixture.source.engine,
        schema: fixture.schema.clone(),
        table: table.into(),
    };
    let things = find(&mut session, "things").await;
    let copy = TableCopy::into_new(target(&fixture, "things"), &things, target(&file, "things"), true).unwrap();
    let reader = fixture.session().await;
    let copied = there.copy_table(&copy, Some(reader), |_| true).await.unwrap();
    assert_eq!(copied, Outcome { count: 1200, warning: None });

    let things = find(&mut there, "things").await;
    let copy = TableCopy::into_new(target(&file, "things"), &things, target(&fixture, "again"), true).unwrap();
    let reader = file.session().await;
    assert_eq!(session.copy_table(&copy, Some(reader), |_| true).await.unwrap().count, 1200);
    let all = |table: &str| format!("SELECT id, code, price, sold, picture, twice FROM {table} ORDER BY id");
    assert_eq!(rows(&mut session, &all("again")).await, rows(&mut session, &all("things")).await);

    // Its defaults and numbers came along too.
    let insert = match engine {
        // The column of SQLite numbers the rows by itself, and there is nothing like that in DuckDB.
        Engine::DuckDb => "INSERT INTO again (id, price) VALUES (1201, 5)",
        _ => "INSERT INTO again (price) VALUES (5)",
    };
    run(&mut session, insert).await;
    let last = rows(&mut session, "SELECT id, code FROM again ORDER BY id DESC LIMIT 1").await;
    assert_eq!(last, [[Some("1201".into()), Some("it's new".into())]]);

    // Within one database there is no reader, and the table can be there already.
    run(&mut session, "DELETE FROM again").await;
    let (things, again) = (find(&mut session, "things").await, find(&mut session, "again").await);
    let copy =
        TableCopy::into_existing(target(&fixture, "things"), &things, target(&fixture, "again"), &again).unwrap();
    assert_eq!(session.copy_table(&copy, None, |_| true).await.unwrap().count, 1200);
}

/// Calculated columns have no table that tells their type, and names can be there twice.
async fn copies_a_result_to_another_database(server: Server) {
    let (fixture, file) = (Fixture::new(server).await, Fixture::new(Server::Sqlite).await);
    let engine = fixture.source.engine;
    let (mut session, mut there) = (fixture.session().await, file.session().await);
    let moment = match engine {
        Engine::Postgres | Engine::Cockroach => "TIMESTAMPTZ '2026-07-01 12:00:00.5+00'",
        Engine::Mysql => "CAST('2026-07-01 12:00:00.5' AS DATETIME(1))",
        Engine::SqlServer => "CAST('2026-07-01 12:00:00.5' AS DATETIME2(1))",
        _ => "'2026-07-01 12:00:00.5'",
    };
    let sql = format!(
        "SELECT 7 AS id, 12.25 * 2 AS price, {moment} AS sold, 'it''s 한' AS id, NULL AS blank UNION ALL \
         SELECT 8, 0.5, NULL, '', NULL"
    );
    let target = |fixture: &Fixture, table: &str| EditTarget {
        engine: fixture.source.engine,
        schema: fixture.schema.clone(),
        table: table.into(),
    };
    let result = |mut results: Vec<ResultSet>| results.remove(0);
    let all = "SELECT id, price, sold, id_2, blank FROM copied ORDER BY id";

    // Reads in one database, and writes in the other.
    let loaded = result(session.query(&sql, Window::ALL).await.unwrap().0);
    let rows_of = CopiedRows::OfQuery(sql.clone());
    let copy = ResultCopy::into_new(engine, &loaded, None, rows_of, target(&file, "copied")).unwrap();
    let copied = there.copy_result(&copy, Some(fixture.session().await), |_| true).await.unwrap();
    assert_eq!(copied, Outcome { count: 2, warning: None });

    // The way back starts with rows that are loaded, and the last one stays in the database.
    let loaded = result(there.query(all, Window::ALL).await.unwrap().0);
    let rows_of = CopiedRows::Loaded(Arc::new(loaded.clone()));
    let copy = ResultCopy::into_new(Engine::Sqlite, &loaded, None, rows_of, target(&fixture, "copied")).unwrap();
    session.copy_result(&copy, None, |_| true).await.unwrap();
    let table = session.introspect().await.unwrap().table(None, "copied").unwrap().1.clone();
    let more = "SELECT 9 AS id, 'x' AS unknown, 1.5 AS price -- the last";
    let loaded = result(session.query(more, Window::ALL).await.unwrap().0);
    let rows_of = CopiedRows::OfQuery(more.into());
    let copy = ResultCopy::into_existing(engine, &loaded, rows_of, target(&fixture, "copied"), &table).unwrap();
    session.copy_result(&copy, None, |_| true).await.unwrap();

    let found = rows(&mut session, "SELECT id, price + 0.0, id_2 FROM copied ORDER BY id").await;
    let number = |text: &Option<String>| text.as_deref().unwrap().parse::<f64>().unwrap();
    let found: Vec<_> = found.iter().map(|row| (number(&row[0]), number(&row[1]), row[2].as_deref())).collect();
    assert_eq!(found, [(7.0, 24.5, Some("it's 한")), (8.0, 0.5, Some("")), (9.0, 1.5, None)]);
    let sold = rows(&mut session, "SELECT sold FROM copied WHERE id = 7").await[0][0].clone().unwrap();
    assert!(sold.starts_with("2026-07-01 12:00:00.5"), "{sold}");
}

/// What the app makes of differences, if the user takes all of them.
pub(crate) fn changes_for(found: &RowDifferences, columns: &[ColumnInfo], target: &EditTarget) -> RowChanges {
    let name = |index: usize| columns[index].name.clone();
    let key = |row: &[Value]| RowKey::new(columns.iter().zip(row).collect::<Vec<_>>().into_iter());
    let change = |found: &RowDifference| match found {
        RowDifference::Extra(row) => RowChange::Delete { key: key(row) },
        RowDifference::Changed { row, changes } => RowChange::Update {
            key: key(row),
            set: changes.iter().map(|(index, value)| (name(*index), NewValue::Value(value.clone()))).collect(),
        },
        RowDifference::Missing(row) => RowChange::Insert {
            values: row.iter().enumerate().map(|(index, v)| (name(index), NewValue::Value(v.clone()))).collect(),
            sets_identity: columns.iter().any(|column| column.identity),
        },
    };
    RowChanges {
        statements: found.rows.iter().map(|found| change(found).to_sql(target)).collect(),
        target: target.clone(),
        columns: columns.iter().map(|column| column.name.clone()).collect(),
        time_zone: None,
    }
}

/// The copy of a table in another kind of database has the same rows, until some change. The
/// differences bring them back.
async fn makes_the_rows_of_a_table_like_another(server: Server) {
    let engine = server.engine();
    let (fixture, file) = (Fixture::new(server).await, Fixture::new(Server::Sqlite).await);
    let (mut session, mut there) = (fixture.session().await, file.session().await);
    let (key, time, json) = match engine {
        Engine::Postgres => ("INT GENERATED ALWAYS AS IDENTITY PRIMARY KEY", "TIMESTAMPTZ", "JSONB"),
        // It has no way to put a row into a table that numbers its rows always.
        Engine::Cockroach => ("INT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY", "TIMESTAMPTZ", "JSONB"),
        Engine::Mysql => ("INT AUTO_INCREMENT PRIMARY KEY", "DATETIME(3)", "JSON"),
        Engine::Sqlite => ("INTEGER PRIMARY KEY", "TIMESTAMP", "JSON"),
        Engine::DuckDb => (numbered_key(engine), "TIMESTAMP", "JSON"),
        Engine::SqlServer => ("INT IDENTITY PRIMARY KEY", "DATETIME2(3)", "NVARCHAR(MAX)"),
        Engine::Redshift => unreachable!("there is no server of it to test with"),
        Engine::ClickHouse | Engine::Oracle | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => {
            unreachable!("they have tests of their own")
        }
    };
    let create = format!(
        "CREATE TABLE things (id {key}, code VARCHAR(20), price DECIMAL(10, 2), sold BOOLEAN, made {time}, about {json},
         twice DECIMAL(10, 2) GENERATED ALWAYS AS (price * 2) STORED)"
    );
    run(&mut session, &create).await;
    allow_deep_recursion(&mut session, server).await;
    let insert = "INSERT INTO things (code, price, sold, made, about)";
    run(&mut session, &format!("{insert} SELECT CONCAT('c', i), i, i > 600, NULL, NULL FROM ({NUMBERS}) n")).await;
    run(&mut session, "UPDATE things SET made = '2024-03-01 00:30:00.500', about = '{\"a\": [1, 2]}' WHERE id < 9")
        .await;

    let find = async |session: &mut Session, name: &str| {
        session.introspect().await.unwrap().table(None, name).unwrap().1.clone()
    };
    let target = |fixture: &Fixture| EditTarget {
        engine: fixture.source.engine,
        schema: fixture.schema.clone(),
        table: "things".into(),
    };
    let things = find(&mut session, "things").await;
    let copy = TableCopy::into_new(target(&fixture), &things, target(&file), true).unwrap();
    there.copy_table(&copy, Some(fixture.session().await), |_| true).await.unwrap();

    let copied = find(&mut there, "things").await;
    let comparison = RowComparison::new(target(&file), &copied, target(&fixture), &things).unwrap();
    assert_eq!(comparison.left_out, ["twice"]);
    let compare = async |comparison: &RowComparison| -> RowDifferences {
        compare_rows(comparison, file.session().await, fixture.session().await, |_| true).await.unwrap()
    };
    let found = compare(&comparison).await;
    assert_eq!((found.rows, found.same), (vec![], 1200));

    run(&mut session, "DELETE FROM things WHERE id = 3 OR id > 1198").await;
    run(&mut session, "UPDATE things SET sold = NOT sold, code = 'it''s' WHERE id = 5").await;
    run(&mut session, "UPDATE things SET code = NULL WHERE id = 1000").await;
    run(&mut there, "DELETE FROM things WHERE id = 10").await;
    let found = compare(&comparison).await;
    assert_eq!([found.missing, found.changed, found.extra, found.same], [3, 2, 1, 1194]);
    let mut part = comparison.clone();
    part.ignored.insert("code".into());
    part.filter = "id BETWEEN 4 AND 1000 -- some".into();
    let part = compare(&part).await;
    assert_eq!([part.missing, part.changed, part.extra, part.same], [0, 1, 1, 995]);

    let changes = changes_for(&found, &comparison.columns(), comparison.target());
    let done = session.change_rows(&changes, |_| true).await.unwrap();
    assert_eq!(done, Outcome { count: 6, warning: None });
    let found = compare(&comparison).await;
    assert_eq!((found.rows, found.same), (vec![], 1199));
}

/// Databases write the same values in different ways.
async fn compares_a_result_with_one_of_another_engine(server: Server) {
    let load = async |server: Server| {
        let (engine, fixture) = (server.engine(), Fixture::new(server).await);
        let mut session = fixture.session().await;
        let (code, time, json) = match engine {
            Engine::Postgres | Engine::Cockroach => ("CHAR(5)", "TIMESTAMP", "JSONB"),
            Engine::Mysql => ("CHAR(5)", "DATETIME(3)", "JSON"),
            // It sends a `char` as `nvarchar` if the database has UTF-8.
            Engine::SqlServer => ("NCHAR(5)", "DATETIME2(3)", "NVARCHAR(MAX)"),
            _ => ("CHAR(5)", "TIMESTAMP", "JSON"),
        };
        let columns =
            format!("code {code}, price DECIMAL(10, 2), made {time}, about {json}, sold BOOLEAN DEFAULT TRUE");
        run(&mut session, &format!("CREATE TABLE things ({columns})")).await;
        let row = "2.50, '2024-03-01 00:30:00.500', '{\"a\":[1, 2]}'";
        let insert = "INSERT INTO things (code, price, made, about) VALUES";
        run(&mut session, &format!("{insert} ('one', {row}), ('two', {row})")).await;
        let (mut results, _) = session.query("SELECT * FROM things ORDER BY code", Window::ALL).await.unwrap();
        LoadedRows { engine, result: results.remove(0), primary_key: Vec::new() }
    };
    let comparison = ResultComparison::new([load(server).await, load(Server::Sqlite).await]).unwrap();
    assert_eq!(comparison.key, [0]);
    let found = comparison.compare(false);
    assert_eq!((found.rows, found.same), (vec![], 2));
}

/// The newer schema has another type, a check, a view of a view and a routine. The older
/// one has a row that has to stay.
async fn makes_a_schema_like_another(server: Server) {
    let engine = server.engine();
    let (newer, older) = (Fixture::new(server).await, Fixture::new(server).await);
    let (mut model, mut target) = (newer.shop().await, older.shop().await);
    // DuckDB cannot take a column away from a table that another one refers to.
    let with_old = if engine == Engine::DuckDb { "orders" } else { "customers" };
    run(&mut target, &format!("ALTER TABLE {with_old} ADD COLUMN old INT")).await;
    if engine == Engine::Postgres {
        run(&mut target, "CREATE TABLE gone (id INT PRIMARY KEY) PARTITION BY LIST (id)").await;
        run(&mut target, "CREATE TABLE gone_1 PARTITION OF gone DEFAULT").await;
    } else {
        run(&mut target, "CREATE TABLE gone (id INT PRIMARY KEY)").await;
    }
    if engine == Engine::Cockroach {
        run(&mut target, "CREATE FUNCTION those() RETURNS INT LANGUAGE sql AS 'SELECT count(*) FROM gone'").await;
    }
    run(&mut model, "ALTER TABLE customers ADD COLUMN level INT DEFAULT 3").await;
    run(&mut model, "CREATE VIEW biggest AS SELECT id FROM big_orders WHERE total > 1000").await;
    run(&mut model, "CREATE TABLE tags (name VARCHAR(20) PRIMARY KEY, CONSTRAINT named CHECK (name <> ''))").await;
    if engine != Engine::Sqlite {
        let change = match engine {
            Engine::Postgres | Engine::Cockroach | Engine::DuckDb => "ALTER COLUMN total TYPE",
            Engine::SqlServer => "ALTER COLUMN total",
            _ => "MODIFY COLUMN total",
        };
        run(&mut model, "DROP VIEW biggest").await;
        run(&mut model, "DROP VIEW big_orders").await;
        run(&mut model, &format!("ALTER TABLE orders {change} DECIMAL(14, 2)")).await;
        run(&mut model, "CREATE VIEW big_orders AS SELECT * FROM orders WHERE total > 500").await;
        run(&mut model, "CREATE VIEW biggest AS SELECT id FROM big_orders WHERE total > 1000").await;
        let routine = match engine {
            Engine::Postgres | Engine::Cockroach => {
                "CREATE FUNCTION twice(n INT) RETURNS INT LANGUAGE sql AS 'SELECT n * 2'"
            }
            Engine::SqlServer => "CREATE FUNCTION twice(@n INT) RETURNS INT AS BEGIN RETURN @n * 2 END",
            Engine::DuckDb => "CREATE FUNCTION twice(n) AS n * 2",
            _ => "CREATE FUNCTION twice(n INT) RETURNS INT DETERMINISTIC RETURN n * 2",
        };
        run(&mut model, routine).await;
    } else {
        // These need a new table.
        run(&mut model, "CREATE TABLE stock (id INTEGER PRIMARY KEY, code TEXT NOT NULL, CHECK (code <> ''))").await;
        run(&mut model, "CREATE INDEX stock_code ON stock (code)").await;
        run(&mut target, "CREATE TABLE stock (id INTEGER PRIMARY KEY, old INT UNIQUE, code INT)").await;
        run(&mut target, "CREATE INDEX stock_code ON stock (code)").await;
        run(&mut target, "INSERT INTO stock VALUES (4, 1, 12)").await;
    }

    run(&mut model, "CREATE INDEX orders_total ON orders (total)").await;

    let wanted = model.structure(&newer.schema).await.unwrap();
    let comparison = Comparison::new(wanted.clone(), target.structure(&older.schema).await.unwrap());
    let names: Vec<_> = comparison.differences.iter().map(|found| (found.change, &*found.name)).collect();
    for expected in [
        (Change::Alter, "customers"),
        (Change::Drop, "gone"),
        (Change::Alter, "orders"),
        (Change::Create, "tags"),
        (Change::Create, "biggest"),
    ] {
        assert!(names.contains(&expected), "{expected:?} is not in {names:?}");
    }

    target.execute(&comparison.migration(|_| true)).await.unwrap();
    let after = target.structure(&older.schema).await.unwrap();
    assert_eq!(Comparison::new(wanted, after).differences, []);
    let kept = rows(&mut target, "SELECT email, level FROM customers WHERE id = 1").await;
    // Only SQL Server leaves the rows that are there without the default.
    let level = (engine != Engine::SqlServer).then(|| "3".to_owned());
    assert_eq!(kept, [[Some("ada@example.com".into()), level]]);
    if engine == Engine::Sqlite {
        let kept = rows(&mut target, "SELECT id || code || typeof(code) FROM stock").await;
        assert_eq!(kept, [[Some("412text".into())]]);
    }
}

/// Both are in the same schema, where the names of the one are not free for the other.
async fn a_table_becomes_like_another(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.session().await;
    let numbered = match engine {
        Engine::Postgres => "SERIAL PRIMARY KEY",
        Engine::Cockroach => "INT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY",
        Engine::Mysql => "INT AUTO_INCREMENT PRIMARY KEY",
        Engine::SqlServer => "INT IDENTITY PRIMARY KEY",
        engine => numbered_key(engine),
    };
    let old = format!(
        "CREATE TABLE clients (id {numbered}, name VARCHAR(20), age VARCHAR(5), note VARCHAR(20), boss INT,
             CONSTRAINT clients_name UNIQUE (name))"
    );
    let new = format!(
        "CREATE TABLE customers (id {numbered}, name VARCHAR(20) NOT NULL, note VARCHAR(80), boss INT, level INT DEFAULT 3,
             CONSTRAINT customers_name UNIQUE (name), CONSTRAINT customers_level CHECK (level > 0),
             CONSTRAINT customers_boss FOREIGN KEY (boss) REFERENCES customers (id))"
    );
    for sql in
        [&old, &new, "CREATE INDEX by_level ON customers (level)", "CREATE INDEX clients_old ON clients (id, boss)"]
    {
        run(&mut session, sql).await;
    }
    run(&mut session, "INSERT INTO clients (name) VALUES ('ada')").await;

    let compare = async |session: &mut Session| {
        let [model, target] =
            [session.structure(&fixture.schema).await.unwrap(), session.structure(&fixture.schema).await.unwrap()];
        let [wanted, changed] = ["customers", "clients"].map(|name| DbObject {
            schema: fixture.schema.clone(),
            name: name.into(),
            kind: ObjectKind::Table(TableKind::Table),
        });
        Comparison::of_objects(model, &wanted, target, &changed).unwrap()
    };
    let comparison = compare(&mut session).await;
    let [found] = comparison.differences.as_slice() else { panic!("{:#?}", comparison.differences) };
    assert_eq!((found.change, found.name.as_str()), (Change::Alter, "clients"));
    let dropped = found.details.iter().filter(|detail| detail.change == Change::Drop);
    let dropped = dropped.map(|detail| detail.text.split([' ', '(']).nth(1).unwrap_or_default());
    // The unique constraint only has another name in the model, so it stays.
    let dropped: BTreeSet<_> = dropped.map(ripgrip_sql::unquote).collect();
    assert_eq!(dropped, BTreeSet::from(["age".into(), "clients_old".into()]));

    let statements = comparison.migration(|_| true);
    session.execute(&statements).await.unwrap_or_else(|error| panic!("{error}\n{}", statements.join("\n")));
    assert_eq!(compare(&mut session).await.differences, []);
    assert_eq!(rows(&mut session, "SELECT name FROM clients").await, [[Some("ada".into())]]);
}

/// The server drops the body of a package that is replaced.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_package_of_mariadb_changes_with_its_body() {
    let fixture = Fixture::new(Server::Mariadb).await;
    let mut session = fixture.session().await;
    for sql in [
        "SET SESSION sql_mode = 'ORACLE'",
        "CREATE PACKAGE tools AS FUNCTION twice(n INT) RETURN INT; END",
        "CREATE PACKAGE BODY tools AS FUNCTION twice(n INT) RETURN INT AS BEGIN RETURN n * 2; END; END",
        "SET SESSION sql_mode = DEFAULT",
    ] {
        run(&mut session, sql).await;
    }
    let kind = ObjectKind::Other { kind: OtherKind::Package, table: String::new() };
    let package = DbObject { schema: fixture.schema.clone(), name: "tools".into(), kind };
    let call = async |session: &mut Session| rows(session, "SELECT tools.twice(5)").await[0][0].clone().unwrap();

    let first = session.ddl(&package).await.unwrap();
    let second = first.replace("n * 2", "n * 3");
    session.redefine(&package, &first, &second, false).await.unwrap();
    assert_eq!(call(&mut session).await, "15");

    let third = session.ddl(&package).await.unwrap().replace("RETURN INT;", "RETURN INT; /* a number */");
    session.redefine(&package, &second, &third, false).await.unwrap();
    assert_eq!(call(&mut session).await, "15");
    assert_eq!(session.ddl(&package).await.unwrap(), third);

    // Both parts change, and the second one has a mistake.
    let wrong = third.replace("a number", "any").replace("n * 3", "n *");
    session.redefine(&package, &third, &wrong, false).await.unwrap_err();
    assert_eq!(session.ddl(&package).await.unwrap(), third);
}

async fn changes_the_comments_of_views_and_routines(server: Server) {
    let engine = server.engine();
    let function = match server {
        Server::Postgres => "CREATE FUNCTION answer(a INT) RETURNS INT LANGUAGE SQL AS $$SELECT 1$$",
        Server::Mysql | Server::Mariadb => "CREATE FUNCTION answer(a INT) RETURNS INT DETERMINISTIC RETURN 1",
        Server::Mssql => "CREATE FUNCTION answer(@a INT) RETURNS INT AS BEGIN RETURN 1 END",
        Server::DuckDb => "CREATE FUNCTION answer(a) AS a + 1",
        // They have no comments for these.
        Server::Sqlite | Server::Cockroach => return,
    };
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    run(&mut session, "CREATE VIEW ids AS SELECT id, total FROM orders").await;
    run(&mut session, function).await;
    let schema = session.introspect().await.unwrap().schema(&fixture.schema).unwrap().clone();
    let routine = &schema.routines[0];
    let kind = ObjectKind::Routine { kind: routine.kind, arguments: routine.arguments.clone() };
    let routine = DbObject { schema: fixture.schema.clone(), name: routine.name.clone(), kind };
    let view =
        DbObject { schema: fixture.schema.clone(), name: "ids".into(), kind: ObjectKind::Table(TableKind::View) };

    for object in [view, routine].into_iter().filter(|object| comments::can_comment(engine, &object.kind)) {
        let mut before = session.comments(&object).await.unwrap();
        // MySQL cannot remove one.
        let last = if server == Server::Mysql { "last" } else { "" };
        for text in ["it's 가 \\ new", "another", last] {
            let mut after = before.clone();
            after.own = text.into();
            after.columns.iter_mut().skip(1).for_each(|(name, comment)| *comment = format!("{text}{name}"));
            session.execute(&comments::change(engine, &object, &before, &after).unwrap()).await.unwrap();
            before = session.comments(&object).await.unwrap();
            assert_eq!(before, after);
        }
    }
}

/// All of them are in one schema, and another view reads the one that changes.
async fn views_and_routines_become_like_others(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    run(&mut session, "CREATE VIEW all_orders AS SELECT id, total FROM orders WHERE total > 5").await;
    run(&mut session, "CREATE VIEW ids AS SELECT id FROM big_orders").await;
    let view = |name: &str| DbObject {
        schema: fixture.schema.clone(),
        name: name.into(),
        kind: ObjectKind::Table(TableKind::View),
    };
    let mut pairs = vec![[view("all_orders"), view("big_orders")]];
    if engine != Engine::Sqlite {
        let functions = match engine {
            Engine::Postgres | Engine::Cockroach => [
                "CREATE FUNCTION old_price(n INT) RETURNS INT LANGUAGE sql AS 'SELECT n * 2'",
                "CREATE FUNCTION new_price(n INT, more INT) RETURNS INT LANGUAGE sql AS 'SELECT n * 3 + more'",
            ],
            Engine::SqlServer => [
                "CREATE FUNCTION old_price(@n INT) RETURNS INT AS BEGIN RETURN @n * 2 END",
                "CREATE FUNCTION new_price(@n INT, @more INT) RETURNS INT AS BEGIN RETURN @n * 3 + @more END",
            ],
            Engine::DuckDb => {
                ["CREATE FUNCTION old_price(n) AS n * 2", "CREATE FUNCTION new_price(n, more) AS n * 3 + more"]
            }
            _ => [
                "CREATE FUNCTION old_price(n INT) RETURNS INT DETERMINISTIC RETURN n * 2",
                "CREATE FUNCTION new_price(n INT, more INT) RETURNS INT DETERMINISTIC RETURN n * 3 + more",
            ],
        };
        for sql in functions {
            run(&mut session, sql).await;
        }
        let catalog = session.introspect().await.unwrap();
        let routines = &catalog.schema(&fixture.schema).unwrap().routines;
        pairs.push(["new_price", "old_price"].map(|name| {
            let routine = routines.iter().find(|routine| routine.name == name).unwrap();
            DbObject {
                schema: fixture.schema.clone(),
                name: name.into(),
                kind: ObjectKind::Routine { kind: routine.kind, arguments: routine.arguments.clone() },
            }
        }));
    }
    for [wanted, changed] in &pairs {
        let model = session.structure(&fixture.schema).await.unwrap();
        let target = session.structure(&fixture.schema).await.unwrap();
        let comparison = Comparison::of_objects(model, wanted, target, changed).unwrap();
        let [found] = comparison.differences.as_slice() else { panic!("{:#?}", comparison.differences) };
        assert_eq!((found.change, &found.name), (Change::Alter, &changed.name));
        let statements = comparison.migration(|_| true);
        session.execute(&statements).await.unwrap_or_else(|error| panic!("{error}\n{}", statements.join("\n")));
    }
    run(&mut session, "INSERT INTO orders (customer_id, total) VALUES (1, 7)").await;
    assert_eq!(rows(&mut session, "SELECT id FROM ids").await, [[Some("1".into())]]);
    if engine != Engine::Sqlite {
        let call = if engine == Engine::SqlServer { "dbo.old_price" } else { "old_price" };
        assert_eq!(rows(&mut session, &format!("SELECT {call}(5, 1)")).await, [[Some("16".into())]]);
    }
}

/// The server only takes this as a new column, together with the index on it.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_computed_column_of_mysql_is_stored_like_in_another_schema() {
    for server in [Server::Mysql, Server::Mariadb] {
        let (newer, older) = (Fixture::new(server).await, Fixture::new(server).await);
        let (mut model, mut target) = (connect(&newer.source).await, connect(&older.source).await);
        for (session, how) in [(&mut model, "STORED"), (&mut target, "VIRTUAL")] {
            let create = format!("CREATE TABLE t (a INT, b INT AS (a * 2) {how} COMMENT 'not stored', INDEX by_b (b))");
            run(session, &create).await;
            run(session, "INSERT INTO t (a) VALUES (4)").await;
        }
        let wanted = model.structure(&newer.schema).await.unwrap();
        let comparison = Comparison::new(wanted.clone(), target.structure(&older.schema).await.unwrap());
        target.execute(&comparison.migration(|_| true)).await.unwrap();
        let after = target.structure(&older.schema).await.unwrap();
        assert_eq!(Comparison::new(wanted, after).differences, []);
        assert_eq!(rows(&mut target, "SELECT b FROM t").await, [[Some("8".into())]]);
    }
}

/// Before, only new columns got it.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_new_character_set_of_a_table_of_mysql_reaches_its_columns() {
    for server in [Server::Mysql, Server::Mariadb] {
        let (newer, older) = (Fixture::new(server).await, Fixture::new(server).await);
        let (mut model, mut target) = (connect(&newer.source).await, connect(&older.source).await);
        for (session, charset) in [(&mut model, "utf8mb4"), (&mut target, "latin1")] {
            let columns = "id INT PRIMARY KEY, name VARCHAR(20), code CHAR(2) CHARACTER SET ascii, size ENUM('a', 'b')";
            run(session, &format!("CREATE TABLE t ({columns}) DEFAULT CHARSET={charset}")).await;
        }
        let wanted = model.structure(&newer.schema).await.unwrap();
        let comparison = Comparison::new(wanted.clone(), target.structure(&older.schema).await.unwrap());
        target.execute(&comparison.migration(|_| true)).await.unwrap();
        run(&mut target, "INSERT INTO t (id, name) VALUES (1, '한')").await;
        let after = target.structure(&older.schema).await.unwrap();
        assert_eq!(Comparison::new(wanted, after).differences, []);
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_new_value_of_an_enum_can_be_the_default_at_once() {
    let (newer, older) = (Fixture::new(Server::Postgres).await, Fixture::new(Server::Postgres).await);
    let (mut model, mut target) = (newer.session().await, older.session().await);
    for (session, schema, values, default) in
        [(&mut model, &newer.schema, "'a', 'b', 'c'", "c"), (&mut target, &older.schema, "'a', 'b'", "a")]
    {
        run(session, &format!("CREATE TYPE {schema}.mood AS ENUM ({values})")).await;
        let column = format!("feels {schema}.mood DEFAULT '{default}'");
        run(session, &format!("CREATE TABLE {schema}.people (id INT, {column})")).await;
    }
    let wanted = model.structure(&newer.schema).await.unwrap();
    let comparison = Comparison::new(wanted.clone(), target.structure(&older.schema).await.unwrap());
    target.execute(&comparison.migration(|_| true)).await.unwrap();
    let after = target.structure(&older.schema).await.unwrap();
    assert_eq!(Comparison::new(wanted, after).differences, []);
}

/// Everything here has a name with its schema in it, constraints without a name, and columns that keys,
/// indexes and other tables hold on to.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_schema_of_sql_server_becomes_like_another() {
    let fixture = Fixture::new(Server::Mssql).await;
    let mut session = fixture.session().await;
    let old = [
        "CREATE SCHEMA {s}",
        "CREATE SEQUENCE {s}.numbers AS int START WITH 5 INCREMENT BY 1 CYCLE",
        "CREATE TABLE {s}.customers (id INT IDENTITY PRIMARY KEY, code VARCHAR(10) UNIQUE, level INT DEFAULT 1,
             twice AS (level * 2), CHECK (code <> ''))",
        "CREATE INDEX by_level ON {s}.customers (level) INCLUDE (code)",
        "CREATE TABLE {s}.orders (id INT PRIMARY KEY, customer INT NOT NULL REFERENCES {s}.customers,
             gone INT DEFAULT 3)",
        "CREATE VIEW {s}.everyone AS SELECT * FROM {s}.customers",
        "CREATE VIEW {s}.codes AS SELECT code FROM {s}.customers",
        "CREATE PROCEDURE {s}.count_them AS SELECT COUNT(*) FROM {s}.customers",
        "CREATE TRIGGER {s}.watch ON {s}.orders AFTER INSERT AS UPDATE {s}.customers SET level = 2",
        "EXEC sp_addextendedproperty N'MS_Description', N'old', N'SCHEMA', N'{s}', N'TABLE', N'orders'",
    ];
    let new = [
        "ALTER SEQUENCE {s}.numbers INCREMENT BY 10 NO CYCLE",
        "DROP VIEW {s}.everyone",
        "DROP TABLE {s}.orders",
        "DROP TABLE {s}.customers",
        "CREATE TABLE {s}.customers (id BIGINT IDENTITY PRIMARY KEY, code NVARCHAR(20) NOT NULL UNIQUE,
             level BIGINT CONSTRAINT normal DEFAULT 2, twice AS (level * 2), CHECK (code <> ''), born DATE)",
        "CREATE INDEX by_level ON {s}.customers (level) INCLUDE (code)",
        "CREATE TABLE {s}.orders (id INT PRIMARY KEY, customer BIGINT NOT NULL REFERENCES {s}.customers,
             number INT DEFAULT NEXT VALUE FOR {s}.numbers)",
        "CREATE VIEW {s}.everyone AS SELECT * FROM {s}.customers",
        "ALTER VIEW {s}.codes AS SELECT code, born FROM {s}.customers",
        "ALTER PROCEDURE {s}.count_them AS SELECT COUNT(*) FROM {s}.orders",
        "CREATE TRIGGER {s}.watch ON {s}.orders AFTER INSERT AS UPDATE {s}.customers SET level = 3",
        "EXEC sp_addextendedproperty N'MS_Description', N'new', N'SCHEMA', N'{s}', N'TABLE', N'orders'",
    ];
    for (schema, statements) in [("live", &old[..]), ("planned", &old[..]), ("planned", &new[..])] {
        for sql in statements {
            run(&mut session, &sql.replace("{s}", schema)).await;
        }
        if schema == "planned" && statements.len() == old.len() {
            let same =
                Comparison::new(session.structure(schema).await.unwrap(), session.structure("live").await.unwrap());
            assert_eq!(same.differences, []);
        }
    }
    run(&mut session, "INSERT INTO live.customers (code) VALUES ('ada')").await;
    run(&mut session, "INSERT INTO live.orders (id, customer) VALUES (1, 1)").await;
    run(&mut session, "CREATE USER reader WITHOUT LOGIN; GRANT SELECT ON live.codes TO reader").await;

    let wanted = session.structure("planned").await.unwrap();
    let comparison = Comparison::new(wanted.clone(), session.structure("live").await.unwrap());
    assert!(comparison.differences.iter().all(|found| found.problems.is_empty()), "{:?}", comparison.differences);
    let statements = comparison.migration(|_| true);
    session.execute(&statements).await.unwrap_or_else(|error| panic!("{error}\n{}", statements.join("\n")));

    let after = session.structure("live").await.unwrap();
    assert_eq!(Comparison::new(wanted, after).differences, []);
    let found = rows(&mut session, "SELECT code, level, twice, born FROM live.everyone").await;
    assert_eq!(found, [[Some("ada".into()), Some("2".into()), Some("4".into()), None]]);
    let rights = "SELECT count(*) FROM sys.database_permissions WHERE major_id = OBJECT_ID('live.codes')";
    assert_eq!(rows(&mut session, rights).await, [[Some("1".into())]]);
}

/// The name also stands in the text that the server keeps, and an index of a view would get lost.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn views_and_routines_of_sql_server_get_other_names() {
    let fixture = Fixture::new(Server::Mssql).await;
    let mut session = fixture.shop().await;
    for sql in [
        "CREATE VIEW dbo.[per customer] WITH SCHEMABINDING AS
             SELECT customer_id, COUNT_BIG(*) AS orders FROM dbo.orders GROUP BY customer_id",
        "CREATE UNIQUE CLUSTERED INDEX fast ON dbo.[per customer] (customer_id)",
        "CREATE OR ALTER PROC count_them AS SELECT COUNT(*) AS n FROM customers",
        "CREATE USER reader WITHOUT LOGIN; GRANT EXECUTE ON count_them TO reader",
    ] {
        run(&mut session, sql).await;
    }
    let routine = ObjectKind::Routine { kind: RoutineKind::Procedure, arguments: String::new() };
    for (old, new, kind) in
        [("per customer", "totals", ObjectKind::Table(TableKind::View)), ("count_them", "how many", routine)]
    {
        let object = DbObject { schema: "dbo".into(), name: old.into(), kind };
        let text = session.module_text(&object).await.unwrap();
        session.execute(&change::rename_with_text(&object, new, &text)).await.unwrap();
        let ddl = session.ddl(&DbObject { name: new.into(), ..object }).await.unwrap();
        assert!(ddl.contains(new) && !ddl.contains(old), "{ddl}");
    }
    assert_eq!(rows(&mut session, "EXECUTE AS USER = 'reader'; EXEC [how many]").await, [[Some("2".into())]]);
    run(&mut session, "REVERT").await;
    let index = "SELECT name FROM sys.indexes WHERE object_id = OBJECT_ID('dbo.totals')";
    assert_eq!(rows(&mut session, index).await, [[Some("fast".into())]]);
}

/// It hides the number of each row, takes another key only in one step, and has indexes for constraints.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn keys_of_cockroachdb_are_described_and_changed() {
    let (newer, older) = (Fixture::new(Server::Cockroach).await, Fixture::new(Server::Cockroach).await);
    let (mut model, mut target) = (newer.session().await, older.session().await);
    let types = "CREATE TYPE mood AS ENUM ('sad', 'it''s ok')";
    for session in [&mut model, &mut target] {
        run(session, types).await;
        run(session, "CREATE TABLE people (id INT PRIMARY KEY, code TEXT NOT NULL UNIQUE)").await;
    }
    run(
        &mut model,
        "CREATE TABLE orders (id INT GENERATED ALWAYS AS IDENTITY, day DATE NOT NULL, person INT, how mood DEFAULT 'sad',
             note TEXT, marks INT[] DEFAULT ARRAY[1, 2], CONSTRAINT days PRIMARY KEY (day, id), CONSTRAINT owner FOREIGN KEY (person) REFERENCES people (id),
             INDEX noted (note) STORING (how) WHERE note <> '', INDEX spread (person) USING HASH)",
    )
    .await;
    run(&mut model, "COMMENT ON COLUMN orders.note IS 'it''s'").await;
    run(&mut model, "CREATE TABLE logs (text TEXT, at TIMESTAMPTZ DEFAULT now())").await;
    run(&mut model, "INSERT INTO people VALUES (1, 'a')").await;
    run(&mut model, "INSERT INTO orders (day, person, note) VALUES ('2026-01-01', 1, 'x')").await;
    run(
        &mut target,
        "CREATE TABLE orders (id INT GENERATED ALWAYS AS IDENTITY PRIMARY KEY, day DATE NOT NULL, person INT,
             how mood DEFAULT 'sad', note TEXT, CONSTRAINT notes UNIQUE (note), INDEX noted (note))",
    )
    .await;
    run(&mut target, "INSERT INTO orders (day, note) VALUES ('2026-01-01', 'kept')").await;

    let catalog = model.introspect().await.unwrap();
    let names = |table: &str| {
        let (_, table) = catalog.table(Some(&newer.schema), table).unwrap();
        let columns: Vec<_> = table.columns.iter().map(|column| (column.name.clone(), column.primary_key)).collect();
        (columns, table.indexes.iter().map(|index| index.name.clone()).collect::<Vec<_>>())
    };
    assert_eq!(names("logs"), (vec![("text".into(), false), ("at".into(), false)], vec![]));
    assert_eq!(names("orders").1, ["days", "noted", "spread"]);

    let wanted = model.structure(&newer.schema).await.unwrap();
    let comparison = Comparison::new(wanted.clone(), target.structure(&older.schema).await.unwrap());
    let statements = comparison.migration(|_| true);
    target.execute(&statements).await.unwrap_or_else(|error| panic!("{error}\n{statements:#?}"));
    let after = target.structure(&older.schema).await.unwrap();
    assert_eq!(Comparison::new(wanted.clone(), after).differences, []);
    assert_eq!(rows(&mut target, "SELECT id, note FROM orders").await, [[Some("1".into()), Some("kept".into())]]);

    // The same change by hand, and back.
    let read = async |session: &mut Session| {
        session.introspect().await.unwrap().table(Some(&older.schema), "orders").unwrap().1.clone()
    };
    let old = read(&mut target).await;
    let mut design = Design::of(&older.schema, &old);
    design.columns.iter_mut().for_each(|column| column.info.primary_key = column.info.name == "id");
    let people = Index { unique: true, columns: vec!["person".into()], ..design.indexes[0].clone() };
    design.indexes = vec![Index { name: "one_each".into(), ..people }];
    target.execute(&design.alter(Engine::Cockroach, &old).unwrap()).await.unwrap();
    let new = read(&mut target).await;
    let keys: Vec<_> = new.columns.iter().filter(|column| column.primary_key).map(|column| &*column.name).collect();
    assert_eq!(keys, ["id"]);
    assert!(new.indexes.iter().any(|index| index.name == "one_each" && index.unique), "{:?}", new.indexes);

    // Rows can only get back their numbers while the server does not insist on its own.
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("orders.sql");
    let (schema, empty) = (newer.schema.clone(), Fixture::new(Server::Cockroach).await);
    let dump = Dump { schema, tables: Vec::new(), with_structure: true, with_rows: true, path: path.clone() };
    model.dump(&dump, |_| true).await.unwrap();
    let mut restored = empty.session().await;
    let script = Script { paths: vec![path], schema: Some(empty.schema.clone()), keep_going: false };
    restored.run_script(&script, |_| true).await.unwrap();
    assert_eq!(Comparison::new(wanted, restored.structure(&empty.schema).await.unwrap()).differences, []);
    let all = "SELECT * FROM orders";
    assert_eq!(rows(&mut restored, all).await, rows(&mut model, all).await);
}

/// Each server writes a table in its own way, so the files say the same with other words.
async fn sql_files_are_like_the_schema_they_create(server: Server) {
    let script = match server {
        Server::Sqlite => include_str!("ddl/sqlite.sql"),
        Server::DuckDb => include_str!("ddl/duckdb.sql"),
        Server::Postgres => include_str!("ddl/postgres.sql"),
        Server::Cockroach => include_str!("ddl/cockroach.sql"),
        Server::Mysql | Server::Mariadb => include_str!("ddl/mysql.sql"),
        Server::Mssql => include_str!("ddl/mssql.sql"),
    };
    let fixture = Fixture::new(server).await;
    let schema = fixture.schema.as_str();
    let mut session = fixture.session().await;
    let directory = tempfile::tempdir().unwrap();
    let written = directory.path().join("written");
    std::fs::create_dir(&written).unwrap();
    std::fs::write(written.join("shop.sql"), script).unwrap();
    let paths = vec![written.join("shop.sql")];
    let script = Script { paths, schema: Some(schema.to_owned()), keep_going: false };
    assert_eq!(session.run_script(&script, |_| true).await.unwrap().warning, None);

    let files = |folder: &Path| DataSource {
        files: vec![folder.to_owned()],
        database: schema.to_owned(),
        ..DataSource::new(server.engine())
    };
    let read = async |source: &DataSource| connect(source).await.structure(schema).await.unwrap();
    let differences = |model: Structure, target: Structure| -> Vec<String> {
        let both = [model.clone(), target.clone()];
        let sql = |found: &Difference| {
            let is_it = |object: &&Object| (object.kind, &object.name) == (found.kind, &found.name);
            both.iter()
                .filter_map(|side| Some(side.objects.iter().find(is_it)?.sql.clone()))
                .collect::<Vec<_>>()
                .join("\n--- and\n")
        };
        let of = |found: &Difference| {
            let details: Vec<_> =
                found.details.iter().map(|detail| format!("{:?} {}", detail.change, detail.text)).collect();
            let details = details.join("\n  ");
            format!("{:?} {}\n  {details}\n{}", found.change, found.name, sql(found))
        };
        Comparison::new(model, target).differences.iter().map(of).collect()
    };
    let source = files(&written);
    let on_server = session.structure(schema).await.unwrap();
    assert_eq!(differences(read(&source).await, on_server.clone()).join("\n\n"), "");
    assert_eq!(differences(on_server.clone(), read(&source).await).join("\n\n"), "");

    // The files follow the server, and what did not change stays as somebody has written it.
    run(&mut session, "ALTER TABLE customers ADD COLUMN level INT").await;
    run(&mut session, "DROP VIEW big_orders").await;
    run(&mut session, "CREATE TABLE tags (name VARCHAR(20) NOT NULL PRIMARY KEY)").await;
    let on_server = session.structure(schema).await.unwrap();
    let model = ddl_files::read(&source).await.unwrap();
    let comparison = Comparison::new(on_server.clone(), read(&source).await);
    for change in ddl_files::changes(&source, &model, &comparison, |_| true).unwrap() {
        change.write().unwrap();
    }
    assert_eq!(differences(on_server.clone(), read(&source).await).join("\n\n"), "");
    let text = std::fs::read_to_string(written.join("shop.sql")).unwrap();
    assert!(
        text.contains("level") && text.contains("customer_id int not null") && !text.contains("big_orders"),
        "{text}"
    );

    // A whole schema becomes one file for each object.
    let exported = files(&directory.path().join("exported"));
    for change in ddl_files::export(&exported, &on_server).await.unwrap() {
        change.write().unwrap();
    }
    assert!(ddl_files::export(&exported, &on_server).await.unwrap().is_empty());
    assert_eq!(differences(on_server, read(&exported).await).join("\n\n"), "");
}

async fn dumps_a_schema_and_restores_it(server: Server) {
    let engine = server.engine();
    let (shop, empty) = (Fixture::new(server).await, Fixture::new(server).await);
    let mut session = shop.shop().await;
    run(&mut session, "CREATE TABLE logs (id INT, text VARCHAR(50))").await;
    let trigger = match engine {
        Engine::Postgres | Engine::Cockroach => {
            let function = "CREATE FUNCTION log_it() RETURNS trigger LANGUAGE plpgsql AS
                            $$ BEGIN INSERT INTO logs VALUES ((NEW).id, 'new;'); RETURN NEW; END $$";
            run(&mut session, function).await;
            run(
                &mut session,
                "CREATE TABLE tens (id INT GENERATED ALWAYS AS IDENTITY (START WITH 100 INCREMENT BY 10))",
            )
            .await;
            "CREATE TRIGGER logged AFTER INSERT ON customers FOR EACH ROW EXECUTE FUNCTION log_it()"
        }
        Engine::DuckDb => {
            "CREATE TRIGGER logged AFTER INSERT ON customers REFERENCING NEW TABLE AS fresh
             FOR EACH STATEMENT INSERT INTO logs SELECT id, 'new;' FROM fresh"
        }
        Engine::SqlServer => {
            "CREATE TRIGGER logged ON customers AFTER INSERT AS
             BEGIN INSERT INTO logs SELECT id, 'new;' FROM inserted; END"
        }
        _ => {
            "CREATE TRIGGER logged AFTER INSERT ON customers FOR EACH ROW
             BEGIN INSERT INTO logs VALUES (NEW.id, 'new;'); END"
        }
    };
    run(&mut session, trigger).await;
    let insert = "INSERT INTO customers (id, email, notes) VALUES (40, 'a;b''\"c', '-- 한\n\\\\.')";
    if engine == Engine::SqlServer {
        let own = "SET IDENTITY_INSERT customers";
        run(&mut session, &format!("{own} ON; {insert}; {own} OFF")).await;
    } else {
        run(&mut session, insert).await;
    }

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("shop.sql");
    let schema = shop.schema.clone();
    let dump = Dump { schema, tables: Vec::new(), with_structure: true, with_rows: true, path: path.clone() };
    let dumped = session.dump(&dump, |_| true).await.unwrap();
    assert!(dumped.count > 3, "{dumped:?}");

    let mut restored = empty.session().await;
    let script = Script { paths: vec![path], schema: Some(empty.schema.clone()), keep_going: false };
    assert_eq!(restored.run_script(&script, |_| true).await.unwrap().warning, None);
    let (before, after) =
        (session.structure(&shop.schema).await.unwrap(), restored.structure(&empty.schema).await.unwrap());
    assert_eq!(Comparison::new(before, after).differences, []);
    for table in ["customers", "orders", "logs"] {
        let all = format!("SELECT * FROM {table} ORDER BY id");
        assert_eq!(rows(&mut restored, &all).await, rows(&mut session, &all).await);
    }
    // The next row gets the same number in both, and the trigger is there again.
    for session in [&mut session, &mut restored] {
        run(session, "INSERT INTO customers (email) VALUES ('last@example.com')").await;
    }
    let logs = "SELECT * FROM logs ORDER BY id";
    assert_eq!(rows(&mut restored, logs).await, rows(&mut session, logs).await);
    if engine.is_postgres_like() {
        run(&mut restored, "INSERT INTO tens DEFAULT VALUES").await;
        run(&mut restored, "INSERT INTO tens DEFAULT VALUES").await;
        let tens = rows(&mut restored, "SELECT id FROM tens ORDER BY id").await;
        assert_eq!(tens, [[Some("100".into())], [Some("110".into())]]);
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn identity_columns_of_postgres_count_like_others() {
    let (newer, older) = (Fixture::new(Server::Postgres).await, Fixture::new(Server::Postgres).await);
    let (mut model, mut target) = (newer.session().await, older.session().await);
    let create = async |session: &mut Session, a: &str, b: &str, c: &str| {
        run(session, &format!("CREATE TABLE tens (a int NOT NULL {a}, b int {b}, c smallint {c})")).await;
    };
    let identity = |options: &str| format!("GENERATED ALWAYS AS IDENTITY {options}");
    let (by_tens, cycle) = (identity("(START WITH 100 INCREMENT BY 10)"), identity("(MAXVALUE 9 CACHE 3 CYCLE)"));
    create(&mut model, &by_tens, &by_tens, &identity("")).await;
    create(&mut target, "", &identity("(START WITH 7)"), &cycle).await;
    let wanted = model.structure(&newer.schema).await.unwrap();
    let comparison = Comparison::new(wanted.clone(), target.structure(&older.schema).await.unwrap());
    let statements = comparison.migration(|_| true);
    target.execute(&statements).await.unwrap_or_else(|error| panic!("{error}\n{statements:#?}"));
    assert_eq!(Comparison::new(wanted, target.structure(&older.schema).await.unwrap()).differences, []);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_dump_of_postgres_has_the_comments_of_everything() {
    let (shop, empty) = (Fixture::new(Server::Postgres).await, Fixture::new(Server::Postgres).await);
    let mut session = shop.session().await;
    for sql in [
        "CREATE TYPE mood AS ENUM ('sad')",
        "CREATE DOMAIN price AS numeric CONSTRAINT positive CHECK (VALUE > 0)",
        "CREATE SEQUENCE numbers",
        "CREATE TABLE goods (id int CONSTRAINT one PRIMARY KEY, cost price)",
        "CREATE INDEX by_cost ON goods (cost)",
        "CREATE FUNCTION f(a int, OUT b text) LANGUAGE sql AS $$ SELECT 'x' $$",
        "CREATE FUNCTION t() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RETURN NEW; END $$",
        "CREATE TRIGGER touched BEFORE UPDATE ON goods FOR EACH ROW EXECUTE FUNCTION t()",
    ] {
        run(&mut session, sql).await;
    }
    for what in [
        "TYPE mood",
        "DOMAIN price",
        "CONSTRAINT positive ON DOMAIN price",
        "SEQUENCE numbers",
        "CONSTRAINT one ON goods",
        "INDEX by_cost",
        "FUNCTION f(int)",
        "TRIGGER touched ON goods",
    ] {
        run(&mut session, &format!("COMMENT ON {what} IS 'it''s {}'", what.to_lowercase())).await;
    }
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("shop.sql");
    let schema = shop.schema.clone();
    let dump = Dump { schema, tables: Vec::new(), with_structure: true, with_rows: true, path: path.clone() };
    session.dump(&dump, |_| true).await.unwrap();
    let mut restored = empty.session().await;
    let script = Script { paths: vec![path], schema: Some(empty.schema.clone()), keep_going: false };
    assert_eq!(restored.run_script(&script, |_| true).await.unwrap().warning, None);
    let comments = "SELECT description FROM pg_description d WHERE classoid::regclass::text IN
        ('pg_type', 'pg_class', 'pg_constraint', 'pg_proc', 'pg_trigger') AND description LIKE 'it''s %'
        AND (SELECT count(*) FROM pg_depend p WHERE p.objid = d.objoid AND p.refobjid = current_schema()::regnamespace) +
            (SELECT count(*) FROM pg_constraint c WHERE c.oid = d.objoid AND c.connamespace = current_schema()::regnamespace) +
            (SELECT count(*) FROM pg_index i JOIN pg_class c ON c.oid = i.indexrelid
             WHERE c.oid = d.objoid AND c.relnamespace = current_schema()::regnamespace) +
            (SELECT count(*) FROM pg_trigger g JOIN pg_class c ON c.oid = g.tgrelid
             WHERE g.oid = d.objoid AND c.relnamespace = current_schema()::regnamespace) > 0 ORDER BY 1";
    let wanted = rows(&mut session, comments).await;
    assert_eq!((wanted.len(), rows(&mut restored, comments).await), (8, wanted));
}

/// Teams and staff refer to each other, and staff also to itself.
async fn fills_tables_with_made_up_rows(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.session().await;
    let key = numbered_key(engine);
    let flag = if engine == Engine::SqlServer { "BIT" } else { "BOOLEAN" };
    let moment = if engine == Engine::SqlServer { "DATETIME" } else { "TIMESTAMP" };
    for sql in [
        format!(
            "CREATE TABLE members (id {key}, name VARCHAR(30) NOT NULL, email VARCHAR(40) NOT NULL, phone VARCHAR(20),
                 birthday DATE, is_active {flag} NOT NULL, joined_at {moment} NOT NULL,
                 CONSTRAINT one_address UNIQUE (email))"
        ),
        "CREATE TABLE profiles (member_id INT PRIMARY KEY, bio VARCHAR(100), CONSTRAINT of_member FOREIGN KEY
             (member_id) REFERENCES members (id))"
            .to_owned(),
        "CREATE TABLE products (code CHAR(7) PRIMARY KEY, price DECIMAL(8, 2) NOT NULL, stars SMALLINT NOT NULL,
             CONSTRAINT not_free CHECK (price > 0), CONSTRAINT few_stars CHECK (stars BETWEEN 1 AND 5))"
            .to_owned(),
        "CREATE TABLE visits (member_id INT NOT NULL, product CHAR(7) NOT NULL, state VARCHAR(10) NOT NULL,
             PRIMARY KEY (member_id, product),
             CONSTRAINT by_member FOREIGN KEY (member_id) REFERENCES members (id),
             CONSTRAINT to_product FOREIGN KEY (product) REFERENCES products (code),
             CONSTRAINT known_state CHECK (state IN ('seen', 'liked')))"
            .to_owned(),
        // Two foreign keys share columns, and nobody can be a boss yet.
        "CREATE TABLE guides (member_id INT NOT NULL, product CHAR(7) NOT NULL, place INT NOT NULL, boss INT,
             PRIMARY KEY (member_id, product, place),
             CONSTRAINT of_visit FOREIGN KEY (member_id, product) REFERENCES visits (member_id, product),
             CONSTRAINT to_boss FOREIGN KEY (member_id, product, boss)
                 REFERENCES guides (member_id, product, place))"
            .to_owned(),
    ] {
        run(&mut session, &sql).await;
    }
    let schema = fixture.schema.as_str();
    let fill = async |session: &mut Session, table: &str, rows: usize| {
        let model = session.learn(schema, table).await.unwrap();
        let generation = Generation { rows, ..Generation::new(model, Language::Korean) };
        let first = generation.preview(1).unwrap().remove(0);
        assert_eq!(session.generate(&generation, |_| true).await.unwrap().count, rows, "{table}");
        first
    };
    let first = fill(&mut session, "members", 700).await;
    // It goes on with other addresses.
    fill(&mut session, "members", 700).await;
    fill(&mut session, "profiles", 1400).await;
    fill(&mut session, "products", 50).await;
    fill(&mut session, "visits", 900).await;
    fill(&mut session, "guides", 300).await;

    let (name, email) = (first[1].as_deref().unwrap(), first[2].as_deref().unwrap());
    let shown = format!("SELECT count(*) FROM members WHERE name = {} AND email = '{email}'", {
        let prefix = if engine == Engine::SqlServer { "N" } else { "" };
        format!("{prefix}'{name}'")
    });
    assert_eq!(rows(&mut session, &shown).await, [[Some("1".into())]], "{name}");
    let counts = "SELECT (SELECT count(*) FROM members WHERE email LIKE '%@example.com' AND birthday < '2012-01-01'),
             (SELECT count(*) FROM profiles), (SELECT count(*) FROM products), (SELECT count(*) FROM visits)";
    let counts = rows(&mut session, counts).await.remove(0);
    assert_eq!(counts, ["1400", "1400", "50", "900"].map(|count| Some(count.to_owned())));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_shared_sequence_goes_on_behind_related_rows() {
    let (full, other) = (Fixture::new(Server::Postgres).await, Fixture::new(Server::Postgres).await);
    let (mut session, mut target) = (full.session().await, other.session().await);
    for session in [&mut session, &mut target] {
        run(session, "CREATE SEQUENCE numbers").await;
        run(session, "CREATE TABLE notes (id INT PRIMARY KEY DEFAULT nextval('numbers'), note TEXT)").await;
    }
    run(&mut session, "INSERT INTO notes (note) VALUES ('a'), ('b'), ('c')").await;
    let catalog = session.introspect().await.unwrap();
    let (_, table) = catalog.table(Some(&full.schema), "notes").unwrap();
    let all = session.query("SELECT * FROM notes", Window::ALL).await.unwrap().0.remove(0).rows;
    let keys = all.iter().map(|row| RowKey::new(table.columns.iter().zip(row))).collect();
    let place = EditTarget { engine: Engine::Postgres, schema: full.schema.clone(), table: "notes".into() };
    let chosen = ChosenRows { target: place, keys };
    let related = session.find_related(&chosen, &VirtualKeys::new(), |_| true).await.unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("notes.sql");
    related.write(&Choice::default(), &path).unwrap();
    let script = Script { paths: vec![path], schema: Some(other.schema.clone()), keep_going: false };
    target.run_script(&script, |_| true).await.unwrap();
    run(&mut target, "INSERT INTO notes (note) VALUES ('d')").await;
    assert_eq!(rows(&mut target, "SELECT max(id) FROM notes").await, [[Some("4".to_owned())]]);
}

async fn rows_bring_along_what_belongs_to_them(server: Server) {
    let engine = server.engine();
    let (full, other) = (Fixture::new(server).await, Fixture::new(server).await);
    let (mut session, mut target) = (full.session().await, other.session().await);
    let head = "CONSTRAINT leads FOREIGN KEY (head) REFERENCES staff (id)";
    // SQLite cannot add a key later, and only looks for the other table when there are rows. In DuckDB, tables cannot
    // refer to each other at all.
    let is_late = !matches!(engine, Engine::Sqlite | Engine::DuckDb);
    for session in [&mut session, &mut target] {
        let own = if engine == Engine::Sqlite { format!(", {head}") } else { String::new() };
        run(session, &format!("CREATE TABLE teams (id INT PRIMARY KEY, name VARCHAR(40), head INT{own})")).await;
        let staff = format!(
            "CREATE TABLE staff (id {}, boss INT, team INT NOT NULL, phone VARCHAR(20) NOT NULL, born DATE,
                 CONSTRAINT follows FOREIGN KEY (boss) REFERENCES staff (id),
                 CONSTRAINT works_in FOREIGN KEY (team) REFERENCES teams (id))",
            numbered_key(engine)
        );
        run(session, &staff).await;
        if is_late {
            run(session, &format!("ALTER TABLE teams ADD {head}")).await;
        }
        let visits =
            "CREATE TABLE visits (staff INT, day INT, CONSTRAINT made FOREIGN KEY (staff) REFERENCES staff (id))";
        run(session, visits).await;
    }
    run(&mut session, "INSERT INTO teams (id, name) VALUES (1, 'north'), (2, 'it''s south')").await;
    for row in [
        "NULL, 1, '010-1', '1990-01-01'",
        "1, 1, '010-2', NULL",
        "2, 2, '010-3', '1991-02-03'",
        "3, 2, '010-4', NULL",
        "1, 1, '010-5', NULL",
    ] {
        run(&mut session, &format!("INSERT INTO staff (boss, team, phone, born) VALUES ({row})")).await;
    }
    run(&mut session, "UPDATE teams SET head = id * 2 - 1").await;
    run(&mut session, "INSERT INTO visits VALUES (3, 1), (3, 2), (5, 1)").await;
    run(&mut target, "INSERT INTO teams (id, name) VALUES (1, 'has another name here')").await;

    let catalog = session.introspect().await.unwrap();
    let (_, staff) = catalog.table(Some(&full.schema), "staff").unwrap();
    let (results, _) = session.query("SELECT * FROM staff WHERE id = 3", Window::ALL).await.unwrap();
    let key = RowKey::new(staff.columns.iter().zip(&results[0].rows[0]));
    let place = EditTarget { engine, schema: full.schema.clone(), table: "staff".into() };
    let chosen = ChosenRows { target: place, keys: vec![key] };
    let related = session.find_related(&chosen, &VirtualKeys::new(), |_| true).await.unwrap();
    let place = |name: &str| {
        let is_it = |table: &RelatedTable| table.schema == full.schema && table.info.name == name;
        related.tables().iter().position(is_it).unwrap()
    };
    let [teams, staff, visits] = ["teams", "staff", "visits"].map(place);
    let count = |left_out: &[usize]| {
        let counts = related.counts(&left_out.iter().copied().collect());
        [teams, staff, visits].map(|table| counts[table])
    };
    // The fifth one has nothing to do with the third.
    assert_eq!(count(&[]), [2, 4, 2]);
    assert_eq!(count(&[visits]), [2, 4, 0]);
    // The boss, the boss of the boss and their teams are needed anyway.
    assert_eq!(count(&[teams, staff, visits]), [2, 3, 0]);

    let column = |name: &str| related.tables()[staff].info.columns.iter().position(|c| c.name == name).unwrap();
    let masked = HashSet::from([(staff, column("phone")), (staff, column("born"))]);
    let choice = Choice { masked, skips_existing: true, ..Choice::default() };
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("rows.sql");
    assert_eq!(related.write(&choice, &path).unwrap().count, 8);
    let script = Script { paths: vec![path.clone()], schema: Some(other.schema.clone()), keep_going: false };
    // The second time, all of the rows are there except for the visits, which have no key.
    for _ in 0..2 {
        let done = target.run_script(&script, |_| true).await;
        done.unwrap_or_else(|error| panic!("{error}\n{}", std::fs::read_to_string(&path).unwrap()));
    }

    let some = |text: &str| Some(text.to_owned());
    let names = rows(&mut target, "SELECT id, name, head FROM teams ORDER BY id").await;
    assert_eq!(names[1], [some("2"), some("it's south"), some("3")]);
    assert_eq!(names[0][1], some("has another name here"));
    let bosses = rows(&mut target, "SELECT id, boss, team, born FROM staff ORDER BY id").await;
    let expected = [("1", None, "1"), ("2", some("1"), "1"), ("3", some("2"), "2"), ("4", some("3"), "2")];
    assert_eq!(bosses, expected.map(|(id, boss, team)| [some(id), boss, some(team), None]));
    for row in rows(&mut target, "SELECT id, phone FROM staff").await {
        let [Some(id), Some(phone)] = row.as_slice() else { panic!("{row:?}") };
        assert!(phone.len() == 5 && phone.find('-') == Some(3) && *phone != format!("010-{id}"), "{phone}");
    }
    // The next number is a free one.
    run(&mut target, "INSERT INTO staff (team, phone) VALUES (1, 'new')").await;
    assert_eq!(rows(&mut target, "SELECT count(*) FROM staff").await, [[some("5")]]);
}

async fn tells_how_it_is_doing(server: Server) {
    let fixture = Fixture::new(server).await;
    let mut other = fixture.shop().await;
    // Only the slowest statements are listed, so those of earlier tests have to go.
    match server {
        Server::Postgres => {
            // Another test can make it at the same time.
            let _ = other.query("CREATE EXTENSION IF NOT EXISTS pg_stat_statements SCHEMA public", Window::ALL).await;
            run(&mut other, "SELECT public.pg_stat_statements_reset()").await;
            // The time of a plain SELECT counts for the FETCH that reads its rows.
            run(&mut other, "CREATE TABLE visits AS SELECT pg_sleep(0.3)::text").await;
        }
        Server::Sqlite | Server::DuckDb => {}
        Server::Mssql => _ = run(&mut other, "DBCC FREEPROCCACHE").await,
        Server::Cockroach => {
            run(&mut other, "SELECT crdb_internal.reset_sql_stats()").await;
            run(&mut other, "SELECT pg_sleep(0.3) AS visits").await;
        }
        _ => {
            run(&mut other, "TRUNCATE TABLE performance_schema.events_statements_summary_by_digest").await;
            run(&mut other, "SELECT sleep(0.3) AS visits").await;
        }
    }

    let mut session = fixture.session().await;
    let mut status = session.status().await.unwrap();
    let knows_visits = |status: &ServerStatus| {
        let statements = status.lists[2].rows.as_ref().unwrap();
        let query = statements.columns.iter().position(|column| column.name == "query").unwrap();
        statements.rows.iter().any(|row| row[query].display().unwrap().contains("visits"))
    };
    for _ in 0..20 {
        if !matches!(server, Server::Mssql | Server::Cockroach) || knows_visits(&status) {
            break;
        }
        if server == Server::Mssql {
            // It forgets a statement as soon as it needs the memory for something else.
            run(&mut other, "SELECT COUNT_BIG(*) AS visits FROM GENERATE_SERIES(1, 20000000)").await;
        } else {
            // CockroachDB counts a statement some time after it has run.
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        status = session.status().await.unwrap();
    }
    let fact = |name: &str| status.facts.iter().find(|fact| fact.name == name).map(|fact| fact.measure.clone());
    if matches!(server, Server::Sqlite | Server::DuckDb) {
        assert_eq!(fact("Tables"), Some(Measure::Count(2)));
        return;
    }
    let (connections, most) = match fact("Connections") {
        Some(Measure::CountOf(connections, most)) => (connections, most),
        // It has no limit, unless somebody sets one.
        Some(Measure::Count(connections)) if server == Server::Cockroach => (connections, connections),
        _ => panic!("{:?}", status.facts),
    };
    assert!((2..=most).contains(&connections));
    assert!(!status.lists[0].rows.as_ref().unwrap().rows.is_empty());
    assert!(knows_visits(&status), "{:?}", status.lists);
}

async fn shows_who_is_in_the_way(server: Server) {
    if matches!(server, Server::Sqlite | Server::DuckDb) {
        return;
    }
    let fixture = Fixture::new(server).await;
    let mut own = fixture.shop().await;
    let mut first = fixture.session().await;
    first.set_manual(true).await.unwrap();
    // Other tests use the server too, so the statements have a name in them. SQL Server would replace the
    // texts of simpler ones by parameters.
    let mark = fixture.mark();
    let update = |text: &str| format!("UPDATE customers SET notes = '{text}{mark}' WHERE id IN (SELECT 1)");
    run(&mut first, &update("a")).await;
    let mut statements = vec![update("b")];
    // CockroachDB changes the structure in the background, without waiting for a lock.
    if server != Server::Cockroach {
        statements.push(format!("ALTER TABLE customers ADD COLUMN b{mark} INT"));
    }
    let wanted = format!("b{mark}");
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut waiting = Vec::new();
    let (mut locks, mut found) = (ResultSet::default(), Vec::new());
    for sql in &statements {
        let (mut other, sql) = (fixture.session().await, in_dialect(server.engine(), sql));
        waiting.push(tokio::spawn(async move { other.query(&sql, Window::ALL).await.map(|_| ()) }));
        // The next one comes when this one waits. The other way round, the change of the structure would be in
        // the way of the update.
        while found.len() < waiting.len() {
            assert!(Instant::now() < deadline, "{locks:?}");
            locks = own.status().await.unwrap().lists.remove(1).rows.unwrap();
            let query = locks.columns.iter().position(|column| column.name == "query").unwrap();
            let is_wanted = |row: &&Vec<Value>| row[query].display().is_some_and(|query| query.contains(&wanted));
            found = locks.rows.iter().filter(is_wanted).cloned().collect();
        }
    }
    let update =
        found.iter().find(|row| row.iter().any(|value| value.display().unwrap_or_default().contains("UPDATE")));
    let [_, blocked_by, _, table, ..] = &update.unwrap()[..] else { unreachable!() };
    assert!(table.display().unwrap().ends_with("customers"), "{table:?}");
    let first = locks.rows.iter().position(|row| row[0].display() == blocked_by.display()).unwrap();
    // MariaDB does not tell who is in the way of a change of the structure.
    let count = if server == Server::Mariadb { 1 } else { statements.len() };
    // `CREATE INDEX CONCURRENTLY` of another test can wait for its transaction too.
    let waits = locks.rows[first][2].display().unwrap().parse::<usize>().unwrap();
    assert!(locks.rows[first][1] == Value::Null && waits >= count, "{:?}", locks.rows[first]);
    assert!(locks.rows.iter().position(|row| row == &found[0]) > Some(first));

    let session = ListedSession::read(server.engine(), &locks.columns, |column| &locks.rows[first][column]).unwrap();
    assert_eq!(own.stop(&[session], Stop::Session).await.unwrap().count, 1);
    for waiting in waiting {
        waiting.await.unwrap().unwrap();
    }
}

async fn read(reader: &mut Reader, sql: &str, limit: usize, time: Duration) -> ripgrip_db::Result<Vec<ResultSet>> {
    let mut rows = Collector::new(Window::first(limit));
    reader.read(sql, limit, &mut rows, time).await?;
    Ok(rows.results)
}

/// The servers count some of these as no change, such as the settings that all sessions share.
async fn a_read_only_source_leaves_the_server_as_it_is(server: Server) {
    let fixture = Fixture::new(server).await;
    let mut own = fixture.shop().await;
    let is_mysql = matches!(server, Server::Mysql | Server::Mariadb);
    // This only reads what is set for all sessions.
    let startup = if is_mysql { "SET @global = 1, @mode = @@GLOBAL.sql_mode" } else { "" };
    let mut session = connect(&DataSource { read_only: true, startup: startup.into(), ..fixture.source.clone() }).await;
    let customers = match server {
        Server::Sqlite | Server::DuckDb | Server::Mysql | Server::Mariadb => "customers".to_owned(),
        _ => format!("{}.customers", fixture.schema),
    };
    let more: &[&str] = match server {
        Server::Sqlite => &["VACUUM"],
        Server::DuckDb => &["CHECKPOINT", "VACUUM ANALYZE {}", "ATTACH 'other.db' AS other", "COPY {} TO 'other.csv'"],
        Server::Postgres => &[
            "ALTER SYSTEM RESET work_mem",
            "VACUUM {}",
            "ANALYZE {}",
            "REINDEX TABLE {}",
            "CHECKPOINT",
            "COMMIT PREPARED 'nobody'",
            "COPY {} TO PROGRAM 'cat'",
        ],
        Server::Cockroach => &["SET CLUSTER SETTING sql.log.slow_query.latency_threshold = '1s'", "ANALYZE {}"],
        Server::Mysql | Server::Mariadb => &[
            "SET GLOBAL max_connections = 160",
            "SET sql_mode = '', @@global.max_connections = 160",
            "FLUSH STATUS",
            "ANALYZE TABLES {}",
            "KILL 1",
            "STOP REPLICA",
            "XA COMMIT 'nobody'",
            "SELECT 1 INTO OUTFILE '/var/lib/mysql/written_by_a_test'",
            // The server runs what is in such a comment.
            "/*!50000 FLUSH STATUS */",
            "SET /*!50000 GLOBAL */ max_connections = 160",
            // With another delimiter, both are one text.
            "SELECT 1; FLUSH STATUS",
            "SET STATEMENT max_statement_time = 100 FOR FLUSH STATUS",
        ],
        Server::Mssql => &["UPDATE STATISTICS {}", "KILL 1", "EXEC sp_configure 'show advanced options', 1"],
    };
    for sql in ["DELETE FROM {}", "ALTER TABLE {} ADD extra INT"].iter().chain(more) {
        let error = session.query(&sql.replace("{}", &customers), Window::ALL).await.unwrap_err().message;
        let error = error.to_lowercase().replace(['-', ' '], "");
        assert!(error.contains("readonly"), "{sql}: {error}");
    }
    assert_eq!(rows(&mut session, &format!("SELECT COUNT(*) FROM {customers}")).await[0][0].as_deref(), Some("2"));
    assert_eq!(rows(&mut own, "SELECT COUNT(*) FROM customers").await[0][0].as_deref(), Some("2"));
}

/// What an AI tool may do. Each statement in the way of the user would do something if it ran.
async fn a_reader_reads_and_changes_nothing(server: Server) {
    const TIME: Duration = Duration::from_secs(20);
    let fixture = Fixture::new(server).await;
    let mut own = fixture.shop().await;
    let mut source = fixture.source.to_read();
    if source.engine.is_postgres_like() {
        source.startup = format!("SET search_path = {}", fixture.schema);
    }
    if source.engine == Engine::Mysql {
        // One of the statements below is a single text for others, and two statements with this.
        source.startup = "SET sql_mode = 'NO_BACKSLASH_ESCAPES'".into();
    }
    let log = SqlLog::default();
    let mut session = connect(&source).await;
    session.log_to(&log, &source);
    let mut reader = Reader::new(session).unwrap();
    reader.on_behalf_of("robot");

    let sql = "SELECT id, email FROM customers ORDER BY id;";
    run(&mut own, "INSERT INTO orders (customer_id, total) VALUES (1, 500)").await;
    let found = read(&mut reader, sql, 1, TIME).await.unwrap().remove(0);
    assert_eq!((found.rows[0][1].display(), found.has_more), (Some("ada@example.com".into()), true));
    assert!(reader.catalog(TIME).await.unwrap().table(None, "big_orders").is_some());
    let plan = reader.plan("SELECT * FROM orders WHERE total > 5", TIME).await.unwrap();
    assert!(plan.text.contains("orders"), "{}", plan.text);

    let write = "INSERT INTO customers (email) VALUES ('x')";
    let mut refused = vec![write.to_owned(), "DELETE FROM customers".into(), format!("SELECT 1; {write}")];
    let more: &[&str] = match server {
        Server::Sqlite => &["PRAGMA user_version = 5", "ATTACH 'other.db' AS other"],
        // Its queries can also read the files of the user, which are none of the business of an AI tool.
        Server::DuckDb => &[
            "ATTACH 'other.db' AS other",
            "COPY customers TO 'customers.csv'",
            "INSTALL httpfs",
            "SET memory_limit = '1GB'",
            "SELECT nextval('orders_numbers')",
            "SELECT * FROM read_text('/etc/hosts')",
            "FROM read_csv('/etc/hosts')",
            "SELECT (SELECT content FROM '/etc/hosts') AS hosts",
            "DESCRIBE SELECT * FROM '/etc/hosts'",
            "SUMMARIZE '/etc/hosts'",
            "WITH csv AS (SELECT 1) SELECT * FROM \"/etc/hosts\".csv",
            "SELECT * FROM histogram_values('/etc/hosts', content)",
            "WITH f AS (COPY customers TO 'customers.csv') SELECT * FROM f",
        ],
        Server::Postgres | Server::Cockroach => {
            let body = "INSERT INTO customers (email) VALUES ('x') RETURNING id";
            run(&mut own, &format!("CREATE FUNCTION add_one() RETURNS INT LANGUAGE sql AS $$ {body} $$")).await;
            run(&mut own, "CREATE SEQUENCE numbers").await;
            &[
                "SELECT add_one()",
                "SELECT nextval('numbers')",
                "WITH gone AS (DELETE FROM customers RETURNING id) SELECT * FROM gone",
                "SELECT * INTO copied FROM customers",
                "SELECT * FROM customers FOR UPDATE",
                "SELECT set_config('default_transaction_read_only', 'off', false)",
                "SET default_transaction_read_only = off",
                "SELECT pg_catalog . \"pg_terminate_backend\" /* */ (1)",
                "SELECT U&\"pg\\005fterminate_backend\"(1)",
                "SELECT pg_advisory_lock(1)",
                "COMMIT",
            ]
        }
        Server::Mysql | Server::Mariadb => {
            let body = "BEGIN INSERT INTO customers (email) VALUES ('x'); RETURN 1; END";
            run(&mut own, &format!("CREATE FUNCTION add_one() RETURNS INT READS SQL DATA {body}")).await;
            &[
                "SELECT add_one()",
                "SELECT 1 /*!; DELETE FROM customers */",
                "SELECT '\\'; DELETE FROM customers; -- '",
                "SELECT * FROM customers INTO OUTFILE '/tmp/customers'",
                "SELECT * FROM customers FOR UPDATE",
                "SELECT get_lock('a', 1)",
                "KILL (SELECT 1)",
                "SET SESSION TRANSACTION READ WRITE",
            ]
        }
        Server::Mssql => &[
            "SELECT 1 DELETE FROM customers",
            "SELECT 1 COMMIT DELETE FROM customers",
            "SELECT * INTO copied FROM customers",
            "SELECT * FROM customers WITH (XLOCK)",
            "SELECT 1 EXEC sp_configure",
            "SELECT 1 REVERT",
            "SELECT * FROM OPENQUERY(other, 'DELETE FROM customers')",
        ],
    };
    refused.extend(more.iter().map(|sql| (*sql).to_owned()));
    for sql in &refused {
        let result = read(&mut reader, sql, 100, TIME).await;
        assert!(result.is_err(), "{sql}\n{result:?}");
    }
    assert_eq!(rows(&mut own, "SELECT COUNT(*) FROM customers").await[0][0].as_deref(), Some("2"));
    assert_eq!(read(&mut reader, sql, 100, TIME).await.unwrap()[0].rows.len(), 2);

    let entries = log.entries();
    let of_robot: Vec<_> = entries.iter().filter(|entry| entry.asker.as_deref() == Some("robot")).collect();
    for sql in &refused {
        assert!(of_robot.iter().any(|entry| entry.sql.contains(sql.trim_end_matches(';'))), "{sql}");
    }

    let slow = match server {
        Server::Sqlite | Server::DuckDb => "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT count(*) FROM n",
        Server::Mssql => "SELECT COUNT_BIG(*) FROM sys.all_columns a, sys.all_columns b, sys.all_columns c",
        // `SLEEP` has an answer when it is stopped, and no error.
        Server::Mysql | Server::Mariadb => {
            "SELECT COUNT(a.id + b.id + c.id + d.id) FROM information_schema.collations a, information_schema.collations b,
             information_schema.collations c, information_schema.collations d"
        }
        Server::Postgres | Server::Cockroach => "SELECT pg_sleep(30)",
    };
    let started = Instant::now();
    read(&mut reader, slow, 100, Duration::from_millis(300)).await.unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(10));
}

/// What an AI tool may do after the user has allowed it.
async fn an_allowed_statement_counts_at_once(server: Server) {
    let fixture = Fixture::new(server).await;
    let mut own = fixture.shop().await;
    let mut source = fixture.source.clone();
    if source.engine.is_postgres_like() {
        source.startup = format!("SET search_path = {}", fixture.schema);
    }
    let once = async |sql: &str| {
        let sql = one_statement(sql, source.engine)?;
        connect(&source).await.run_once("robot", sql, 10, None, Duration::from_secs(20)).await
    };
    let (_, finish) = once("UPDATE customers SET email = 'new' WHERE id = 1;").await.unwrap();
    assert_eq!(finish, Finish::Affected(1));
    let begin = if server == Server::Mssql { "BEGIN TRANSACTION" } else { "BEGIN" };
    once(begin).await.unwrap_err();
    once("DELETE FROM orders; DELETE FROM customers").await.unwrap_err();
    assert_eq!(rows(&mut own, "SELECT email FROM customers WHERE id = 1").await, [[Some("new".into())]]);
}

/// Two statements of a console and one of a grid. Somebody else changes a row again before the user wants all
/// of them back.
async fn puts_back_the_rows_that_statements_have_changed(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.session().await;
    let (key, time, bytes) = match engine {
        Engine::Postgres | Engine::Cockroach => {
            ("INT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY", "TIMESTAMPTZ", "BYTEA")
        }
        Engine::Mysql => ("INT AUTO_INCREMENT PRIMARY KEY", "TIMESTAMP", "VARBINARY(9)"),
        Engine::SqlServer => ("INT IDENTITY PRIMARY KEY", "DATETIME2(3)", "VARBINARY(9)"),
        Engine::DuckDb => (numbered_key(engine), "TIMESTAMP", "BLOB"),
        _ => ("INTEGER PRIMARY KEY", "TIMESTAMP", "BLOB"),
    };
    let create = format!(
        "CREATE TABLE things (id {key}, chief INT, name VARCHAR(20), price DECIMAL(10, 2), made {time} NULL, raw {bytes},
         twice DECIMAL(10, 2) GENERATED ALWAYS AS (price * 2) STORED,
         CONSTRAINT things_chief FOREIGN KEY (chief) REFERENCES things (id))"
    );
    run(&mut session, &create).await;
    let insert = "INSERT INTO things (name, price, made) VALUES";
    let new = |id: i32| format!("('it''s {id}', {id}.5, '2026-07-01 12:00:0{id}')");
    run(&mut session, &format!("{insert} {}", (1..8).map(new).collect::<Vec<_>>().join(", "))).await;
    let raw = if engine.is_postgres_like() { "'\\x00ff'" } else { "X'00FF'" };
    // DuckDB does not delete rows together that refer to each other.
    let chief = if engine == Engine::DuckDb { "NULL" } else { "4" };
    run(&mut session, &format!("UPDATE things SET raw = {raw}, chief = {chief} WHERE id = 3")).await;
    let all = "SELECT * FROM things ORDER BY id";
    let before = rows(&mut session, all).await;

    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path());
    let catalog = Arc::new(session.introspect().await.unwrap());
    let keeper = Keeper::new(store.clone(), fixture.source.clone(), Some(catalog.clone()));
    let kept = |count| Some(Kept::Rows { count, missed: 0 });
    let mut own = fixture.session().await;
    if engine == Engine::Mysql {
        run(&mut own, "SET time_zone = '+09:00'").await;
    }
    let update = "UPDATE things SET price = price + 1, made = NULL WHERE id < 3";
    let (done, rows_kept) = own.query_keeping(update, Window::ALL, &keeper).await.unwrap();
    assert_eq!((done.1, rows_kept), (Finish::Affected(2), kept(2)));
    let delete = "DELETE FROM things WHERE id IN (3, 4)";
    assert_eq!(own.query_keeping(delete, Window::ALL, &keeper).await.unwrap().1, kept(2));
    let target = EditTarget { engine, schema: fixture.schema.clone(), table: "things".into() };
    let columns = &catalog.table(None, "things").unwrap().1.columns;
    let key = |id: &str| RowKey::new([(&columns[0], &Value::Number(id.into()))].into_iter());
    let name = ("name".to_owned(), NewValue::Value(Value::Text("new".into())));
    let edits = [
        RowChange::Delete { key: key("5") },
        RowChange::Update { key: key("6"), set: vec![name.clone()] },
        RowChange::Insert { values: vec![name], sets_identity: false },
    ];
    let edits = Edits { statements: edits.map(|edit| edit.to_sql(&target)).into(), over: None };
    assert_eq!(own.submit(&edits, Some(&keeper)).await.unwrap(), Submitted::Saved(kept(2)));
    run(&mut session, "UPDATE things SET price = 100 WHERE id = 1").await;
    run(&mut session, "DELETE FROM things WHERE name = 'new' AND price IS NULL").await;

    let changes = store.changes(fixture.source.id).unwrap();
    let counts: Vec<_> = changes.iter().map(|change| (change.changed, change.deleted)).collect();
    assert_eq!(counts, [(1, 1), (0, 2), (2, 0)]);
    assert_eq!((changes[1].sql.as_str(), changes[1].table.as_str()), (delete, "things"));
    let catalog = session.introspect().await.unwrap();
    let table = catalog.table(None, "things").unwrap().1;
    let find = async |change: &undo::Change, with_newer| {
        fixture.session().await.find_undo(&store, &fixture.source, change, table, with_newer).await.unwrap()
    };
    assert_eq!((find(&changes[2], false).await.found.rows.len(), find(&changes[2], false).await.newer), (1, 1));
    for change in &changes {
        let undo = find(change, true).await;
        assert_eq!(undo.found.columns.len(), undo.columns.len());
        let back = changes_for(&undo.found, &undo.columns, &undo.target);
        let back = RowChanges { time_zone: change.time_zone.clone(), ..back };
        fixture.session().await.change_rows(&back, |_| true).await.unwrap();
        assert_eq!(find(change, true).await.found.rows, []);
    }
    assert_eq!(rows(&mut session, all).await, before);
}

async fn forgets_the_rows_of_a_transaction_that_was_undone(server: Server) {
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path());
    let catalog = Arc::new(session.introspect().await.unwrap());
    let keeper = Keeper::new(store.clone(), fixture.source.clone(), Some(catalog));
    session.set_manual(true).await.unwrap();
    for (end, left) in [("ROLLBACK", 0), ("COMMIT", 1)] {
        let delete = "DELETE FROM customers WHERE email LIKE 'ada%'";
        let kept = session.query_keeping(delete, Window::ALL, &keeper).await.unwrap().1;
        assert_eq!(kept, Some(Kept::Rows { count: 1, missed: 0 }));
        assert!(session.in_transaction());
        run(&mut session, end).await;
        assert_eq!(store.changes(fixture.source.id).unwrap().len(), left);
    }
}

async fn stops_queries_and_sessions(server: Server) {
    if server.engine().is_file() {
        return;
    }
    let fixture = Fixture::new(server).await;
    let (mut own, mut other) = (fixture.session().await, fixture.session().await);
    let name = Uuid::new_v4().simple().to_string();
    let query = match server {
        Server::Cockroach => format!("SELECT pg_sleep(30) AS x{name}"),
        // A `SELECT` is read through a cursor, and the server only lists the `FETCH`.
        Server::Postgres => format!("DO $x{name}$ BEGIN PERFORM pg_sleep(30); END $x{name}$"),
        Server::Mssql => format!("SELECT COUNT_BIG(*) AS x{name} FROM GENERATE_SERIES(1, 2000000000)"),
        _ => format!("SELECT sleep(30) AS x{name}"),
    };
    let running = tokio::spawn(async move { (other.query(&query, Window::ALL).await, other) });

    let is_other = |session: &ListedSession| session.query.as_ref().is_some_and(|query| query.contains(&name));
    let deadline = Instant::now() + Duration::from_secs(10);
    let found = loop {
        let list = own.status().await.unwrap().lists.remove(0).rows.unwrap();
        let read = |row: &Vec<Value>| ListedSession::read(server.engine(), &list.columns, |column| &row[column]);
        if let Some(found) = list.rows.iter().filter_map(read).find(is_other) {
            break found;
        }
        assert!(Instant::now() < deadline);
    };
    // There the query of someone else only ends together with the session.
    if server == Server::Mssql {
        assert_eq!(own.stop(&[found], Stop::Session).await.unwrap().count, 1);
        assert_eq!(running.await.unwrap().0.unwrap_err().kind, ErrorKind::Connection);
        return;
    }
    assert_eq!(own.stop(std::slice::from_ref(&found), Stop::Query).await.unwrap().count, 1);
    let (stopped, mut other) = running.await.unwrap();
    // MySQL lets `sleep` return a value in place of an error.
    assert!(stopped.is_err() || server != Server::Postgres);

    run(&mut other, "SELECT 1").await;
    assert_eq!(own.stop(&[found], Stop::Session).await.unwrap().count, 1);
    let deadline = Instant::now() + Duration::from_secs(10);
    while other.query("SELECT 1", Window::ALL).await.is_ok() {
        assert!(Instant::now() < deadline);
    }
}

/// A moment of winter and one of summer, when the clocks of Berlin are an hour ahead.
const MOMENTS: [&str; 2] = ["2026-01-15 12:00:00", "2026-07-15 12:00:00"];

async fn sessions_start_with_the_sql_of_their_data_source(server: Server) {
    let mut fixture = Fixture::new(server).await;
    let (startup, query) = match fixture.source.engine {
        Engine::Postgres => ("SET search_path TO main; SET statement_timeout = '7s';", "SHOW statement_timeout"),
        Engine::Cockroach => ("SELECT 1; SET application_name = '7s'", "SHOW application_name"),
        Engine::Mysql => ("SELECT 1; SET @a = '7s'", "SELECT @a"),
        Engine::SqlServer => ("SET LOCK_TIMEOUT 7", "SELECT CONCAT(@@LOCK_TIMEOUT, 's')"),
        Engine::DuckDb => ("SELECT 1; SET VARIABLE a = '7s'", "SELECT getvariable('a')"),
        _ => ("PRAGMA busy_timeout = 7", "SELECT timeout || 's' FROM pragma_busy_timeout"),
    };
    fixture.source.startup = startup.into();
    let mut session = connect(&fixture.source).await;
    assert_eq!(rows(&mut session, query).await, [[Some("7s".to_owned())]]);

    fixture.source.startup = "SELECT nothing".into();
    let error = Session::connect(&fixture.source, &credentials(fixture.source.engine), &Tunnels::default())
        .await
        .err()
        .unwrap();
    assert!(error.message.starts_with("The startup SQL has failed: "), "{error:?}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_role_of_mariadb_has_rights_on_the_whole_server() {
    let fixture = Fixture::new(Server::Mariadb).await;
    let mut session = connect(&fixture.source).await;
    let name = format!("r{}", fixture.mark());
    run(&mut session, &format!("CREATE ROLE {name}")).await;
    let role = Grantee::Role(name.clone());
    for right in [Right::Yes, Right::No] {
        let wishes = ["SELECT", "BINLOG ADMIN", "GRANT OPTION"].map(|name| ((role.clone(), name.to_owned()), right));
        let wishes = Wishes::from(wishes);
        let statements = session.grants(&Securable::Server).await.unwrap().statements(Engine::Mysql, &wishes);
        session.execute(&statements).await.unwrap();
        let grants = session.grants(&Securable::Server).await.unwrap();
        assert!(wishes.keys().all(|(role, name)| grants.right(role, name) == right), "{statements:?}");
    }
    run(&mut session, &format!("DROP ROLE {name}")).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn every_right_that_sql_server_offers_can_be_given() {
    let fixture = Fixture::new(Server::Mssql).await;
    let mut session = fixture.shop().await;
    let name = format!("u{}", fixture.mark());
    run(&mut session, &format!("CREATE USER {name} WITHOUT LOGIN")).await;
    run(&mut session, "CREATE VIEW all_orders AS SELECT * FROM orders").await;
    run(&mut session, "CREATE FUNCTION ids() RETURNS @ids TABLE (id int) AS BEGIN RETURN END").await;
    let user = Grantee::Role(name);
    let object =
        |name: &str, kind| Securable::Object(DbObject { schema: fixture.schema.clone(), name: name.into(), kind });
    let function = ObjectKind::Routine { kind: RoutineKind::Function, arguments: String::new() };
    let places = [
        Securable::Database(fixture.source.database.clone()),
        Securable::Schema(fixture.schema.clone()),
        object("orders", ObjectKind::Table(TableKind::Table)),
        object("all_orders", ObjectKind::Table(TableKind::View)),
        object("ids", function),
    ];
    for place in places {
        let grants = session.grants(&place).await.unwrap();
        let wishes = grants.privileges.iter().map(|name| ((user.clone(), name.clone()), Right::Yes));
        let wishes: Wishes = wishes.collect();
        session.execute(&grants.statements(Engine::SqlServer, &wishes)).await.unwrap();
        let grants = session.grants(&place).await.unwrap();
        assert!(wishes.keys().all(|(user, name)| grants.right(user, name) == Right::Yes), "{place:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn sql_server_refuses_with_a_notice() {
    let fixture = Fixture::new(Server::Mssql).await;
    let mut session = connect(&fixture.source).await;
    let error = session.query("GRANT CREATE DATABASE TO public", Window::ALL).await.unwrap_err();
    assert_eq!(error.message, "[4619] CREATE DATABASE permission can only be granted in the master database.");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn gives_and_takes_rights() {
    for server in [Server::Postgres, Server::Cockroach, Server::Mysql, Server::Mariadb, Server::Mssql] {
        let fixture = Fixture::new(server).await;
        let mut session = fixture.shop().await;
        let engine = fixture.source.engine;
        // Users belong to the whole server, so each run has its own.
        let name = format!("u{}", fixture.mark());
        let (user, quoted) = match engine {
            Engine::Postgres | Engine::Cockroach | Engine::SqlServer => (Grantee::Role(name.clone()), name),
            _ => (Grantee::User { name: name.clone(), host: "%".into() }, format!("'{name}'@'%'")),
        };
        let create = if engine.is_postgres_like() { "ROLE" } else { "USER" };
        let without = if engine == Engine::SqlServer { "WITHOUT LOGIN" } else { "" };
        run(&mut session, &format!("CREATE {create} {quoted} {without}")).await;
        let body = match engine {
            Engine::Postgres | Engine::Cockroach => "LANGUAGE sql AS 'SELECT 1'",
            Engine::SqlServer => "AS BEGIN RETURN 1 END",
            _ => "DETERMINISTIC RETURN 1",
        };
        run(&mut session, &format!("CREATE FUNCTION one() RETURNS INT {body}")).await;

        let schema = fixture.schema.clone();
        let object = |name: &str, kind| Securable::Object(DbObject { schema: schema.clone(), name: name.into(), kind });
        let function = ObjectKind::Routine { kind: RoutineKind::Function, arguments: String::new() };
        let (first, second) = match engine {
            Engine::Postgres | Engine::Cockroach => ("USAGE", "CREATE"),
            Engine::SqlServer => ("SELECT", "CREATE SEQUENCE"),
            _ => ("SELECT", "CREATE VIEW"),
        };
        let mut places = vec![
            (Securable::Schema(schema.clone()), first, second),
            (object("orders", ObjectKind::Table(TableKind::Table)), "SELECT", "INSERT"),
            (object("one", function), "EXECUTE", "EXECUTE"),
        ];
        match engine {
            Engine::Postgres | Engine::Cockroach => {
                let other = if engine == Engine::Cockroach { "BACKUP" } else { "TEMPORARY" };
                places.push((Securable::TablesOf(schema.clone()), "SELECT", "UPDATE"));
                places.push((Securable::Database(fixture.source.database.clone()), "CREATE", other));
            }
            Engine::SqlServer => {
                places.push((Securable::Database(fixture.source.database.clone()), "SELECT", "CREATE TABLE"));
            }
            _ => places.push((Securable::Server, "SELECT", "PROCESS")),
        }
        for (place, first, second) in places {
            let mut change = async |first_right, second_right| {
                let wish = |privilege: &str, right| ((user.clone(), privilege.to_owned()), right);
                let mut wishes = Wishes::from([wish(second, second_right)]);
                wishes.extend([wish(first, first_right)]);
                let statements = session.grants(&place).await.unwrap().statements(engine, &wishes);
                session.execute(&statements).await.unwrap_or_else(|error| panic!("{error} {statements:?}"));
                let grants = session.grants(&place).await.unwrap();
                assert!(grants.privileges.iter().any(|name| name == second), "{:?}", grants.privileges);
                assert_eq!(grants.right(&user, first), first_right, "{statements:?}");
                assert_eq!(grants.statements(engine, &wishes), [""; 0]);
            };
            change(Right::Yes, Right::Yes).await;
            if Grants::can_pass_on(engine) {
                change(Right::WithGrant, Right::Yes).await;
                change(Right::Yes, Right::Yes).await;
            }
            change(Right::No, Right::No).await;
        }

        // A right on more than the table
        let on = match engine {
            Engine::Postgres | Engine::Cockroach => "orders TO PUBLIC".to_owned(),
            Engine::SqlServer => format!("SCHEMA::{schema} TO {quoted}"),
            _ => format!("{schema}.* TO {quoted}"),
        };
        run(&mut session, &format!("GRANT DELETE ON {on}")).await;
        let table = object("orders", ObjectKind::Table(TableKind::Table));
        let grants = session.grants(&table).await.unwrap();
        assert_eq!(grants.right(&user, "DELETE"), Right::No);
        let through = if engine.is_postgres_like() { Through::Everyone } else { Through::Schema(schema.clone()) };
        assert_eq!(grants.through(&user, "DELETE").collect::<Vec<_>>(), [&through]);

        run(&mut session, &format!("DROP {create} {quoted}")).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_denied_right_of_sql_server_is_shown_and_changed() {
    let fixture = Fixture::new(Server::Mssql).await;
    let mut session = fixture.shop().await;
    for sql in [
        "CREATE USER ada WITHOUT LOGIN; CREATE ROLE readers; ALTER ROLE readers ADD MEMBER ada",
        "ALTER ROLE db_datareader ADD MEMBER ada; DENY INSERT ON orders TO readers; DENY UPDATE (total) ON orders TO ada",
    ] {
        run(&mut session, sql).await;
    }
    let ada = Grantee::Role("ada".into());
    let kind = ObjectKind::Table(TableKind::Table);
    let orders = Securable::Object(DbObject { schema: "dbo".into(), name: "orders".into(), kind });
    let may_read = "EXECUTE AS USER = 'ada'; SELECT HAS_PERMS_BY_NAME('dbo.orders', 'OBJECT', 'SELECT'); REVERT";
    for (wish, may) in [(Right::Denied, "0"), (Right::No, "1")] {
        let grants = session.grants(&orders).await.unwrap();
        let wishes = Wishes::from([((ada.clone(), "SELECT".to_owned()), wish)]);
        session.execute(&grants.statements(Engine::SqlServer, &wishes)).await.unwrap();
        let grants = session.grants(&orders).await.unwrap();
        assert_eq!(grants.right(&ada, "SELECT"), wish);
        assert_eq!(rows(&mut session, may_read).await, [[Some(may.into())]]);
    }
    let grants = session.grants(&orders).await.unwrap();
    let through = |privilege: &str| grants.through(&ada, privilege).cloned().collect::<Vec<_>>();
    assert_eq!(through("SELECT"), [Through::Role("db_datareader".into())]);
    assert_eq!(through("INSERT"), [Through::Denied(Box::new(Through::Role("readers".into())))]);
    assert_eq!(through("UPDATE"), [Through::Denied(Box::new(Through::Columns))]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn makes_and_changes_users() {
    for server in [Server::Postgres, Server::Cockroach, Server::Mysql, Server::Mariadb, Server::Mssql] {
        let fixture = Fixture::new(server).await;
        let mut session = fixture.shop().await;
        let engine = fixture.source.engine;
        let named = |start: &str| format!("{start}{}", fixture.mark());
        let user = |name: String| match engine {
            Engine::Postgres | Engine::Cockroach | Engine::SqlServer => Grantee::Role(name),
            _ => Grantee::User { name, host: "%".into() },
        };
        let mut reader = RoleDraft { grantee: user(named("r")), ..RoleDraft::new(engine) };
        reader.flags.remove(&Flag::Login);
        let password = "It's \\ 1 secret";
        let ada = RoleDraft { grantee: user(named("a")), password: password.into(), ..RoleDraft::new(engine) };

        // Changes the roles, and returns them as they are then.
        let change = async |session: &mut Session, drafts: &[RoleDraft]| {
            let roles = session.roles().await.unwrap();
            let shown = roles.statements(engine, drafts, Passwords::Hidden);
            assert!(!shown.concat().contains("secret"), "{shown:?}");
            session.execute(&roles.statements(engine, drafts, Passwords::Real)).await.unwrap();
            let roles = session.roles().await.unwrap().list;
            let ours = |role: &&Role| role.grantee.label().contains(fixture.mark());
            let mut ours: Vec<_> = roles.iter().filter(ours).map(RoleDraft::from).collect();
            ours.sort_by_key(|draft| draft.grantee.label());
            ours
        };
        let source = DataSource { user: named("a"), ..fixture.source.clone() };
        let login = async |password: &str| {
            // A new user of MySQL may not use any database yet.
            let database = if engine == Engine::Mysql { String::new() } else { source.database.clone() };
            let credentials = Credentials { password: Some(password.into()), ..Credentials::default() };
            let source = DataSource { database, ..source.clone() };
            Session::connect(&source, &credentials, &Tunnels::default()).await.map(|_| ())
        };

        let mut drafts = change(&mut session, &[reader, ada]).await;
        assert_eq!(drafts.len(), 2);
        assert!(!drafts[1].flags.contains(&Flag::Login));
        login(password).await.unwrap();

        let role = drafts[1].grantee.clone();
        drafts[0].member_of.insert(role.clone());
        drafts[0].password = "Another-1".into();
        drafts[0].flags.remove(&Flag::Login);
        let mut drafts = change(&mut session, &drafts).await;
        assert!(drafts[0].member_of.contains(&role));
        login("Another-1").await.unwrap_err();

        drafts[0].member_of.clear();
        drafts[0].flags.insert(Flag::Login);
        let mut drafts = change(&mut session, &drafts).await;
        assert!(drafts[0].member_of.is_empty());
        login("Another-1").await.unwrap();

        let schema = Securable::Schema(fixture.schema.clone());
        let right = if engine.is_postgres_like() { "CREATE" } else { "SELECT" };
        for (wish, count) in [(Right::Yes, 1), (Right::No, 0)] {
            let wishes = Wishes::from([((drafts[0].grantee.clone(), right.to_owned()), wish)]);
            let grants = session.grants(&schema).await.unwrap();
            session.execute(&grants.statements(engine, &wishes)).await.unwrap();
            let holdings = session.holdings(&drafts[0].grantee).await.unwrap();
            let start = format!("GRANT {right} ON ");
            let given =
                holdings.iter().filter(|holding| matches!(holding, Holding::Grant(sql) if sql.starts_with(&start)));
            assert_eq!(given.count(), count, "{holdings:?}");
        }

        drafts.iter_mut().for_each(|draft| draft.is_dropped = true);
        assert!(change(&mut session, &drafts).await.is_empty());

        // The login is still there, and can have a user again.
        if engine == Engine::SqlServer {
            assert!(session.roles().await.unwrap().logins.contains(&named("a")));
            let again = RoleDraft { grantee: user(named("a")), ..RoleDraft::new(engine) };
            assert!(change(&mut session, &[again]).await[0].flags.contains(&Flag::Login));
            let name = named("a");
            run(&mut session, &format!("DROP USER {name}; DROP LOGIN {name}")).await;
        }
    }
}

/// Runs a program in the container of its server, where it always has the right version. It
/// reaches the server at another port there, and writes to its output instead of a file.
#[cfg(unix)]
fn tool_in_container(folder: &Path, server: Server, name: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let (service, port) = match server {
        Server::Postgres => ("postgres", 5432),
        Server::Mysql => ("mysql", 3306),
        _ => ("mariadb", 3306),
    };
    let script = format!(
        r#"#!/bin/sh
out=/dev/stdout
for argument; do
  shift
  case $argument in
    --file=-) set -- "$@" "$argument" ;;
    --file=* | --result-file=*) out=${{argument#*=}} ;;
    --defaults-file=*) OPTIONS=$(sed 's/^port=.*/port={port}/' "${{argument#*=}}") && export OPTIONS ;;
    *) set -- "$@" "$argument" ;;
  esac
done
run='exec {name} "$@"'
[ -z "$OPTIONS" ] || run='exec {name} --defaults-file=<(echo "$OPTIONS") "$@"'
exec docker exec -i -e OPTIONS -e PGPASSWORD -e PGUSER -e PGDATABASE -e PGHOST -e PGPORT={port} \
  ripgrip-test-{service}-1 bash -c "$run" {name} "$@" > "$out"
"#
    );
    let path = folder.join(name);
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    path
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn backs_up_and_restores_with_the_programs_of_the_server() {
    let folder = tempfile::tempdir().unwrap();
    // The sockets are those in the containers.
    for (server, is_archive, host) in [
        (Server::Postgres, false, "127.0.0.1"),
        (Server::Postgres, true, "/var/run/postgresql"),
        (Server::Mysql, false, "/var/run/mysqld/mysqld.sock"),
        (Server::Mariadb, false, "127.0.0.1"),
    ] {
        let fixture = Fixture::new(server).await;
        let engine = fixture.source.engine;
        let mut session = fixture.shop().await;
        run(&mut session, "INSERT INTO orders (customer_id, total) VALUES (1, 250)").await;
        let run_tool = async |tool: Tool, job: Job, path: &Path| {
            let name = match (server, tool) {
                (Server::Mariadb, Tool::MysqlDump) => "mariadb-dump",
                (Server::Mariadb, _) => "mariadb",
                _ => tool.name(),
            };
            let program = Installed::ask(&tool_in_container(folder.path(), server, name)).await.unwrap();
            let (more, path) = (String::new(), path.to_owned());
            let run = ToolRun { tool, program, job, replaces: true, with_owners: true, more, path };
            let source = DataSource { host: host.into(), ..fixture.source.clone() };
            let done = run.run(&source, &credentials(source.engine), None, &Tunnels::default(), |_| true).await;
            done.unwrap_or_else(|error| panic!("{error} {}", run.text()))
        };

        let path = folder.path().join("shop.dump");
        let schema = Some(fixture.schema.clone());
        let (content, with_routines) = (Content::Everything, true);
        let backup = Job::Backup {
            schema: schema.clone(),
            table: None,
            content,
            is_archive,
            with_inserts: false,
            with_routines,
        };
        let outcome = run_tool(Tool::dump(engine).unwrap(), backup, &path).await;
        assert!(outcome.count > 0 && outcome.warning.is_none(), "{outcome:?}");

        run(&mut session, "DELETE FROM orders").await;
        run(&mut session, "DROP VIEW big_orders").await;
        let tool = Tool::restore(engine, &path).unwrap().unwrap();
        assert_eq!(tool == Tool::PgRestore, is_archive);
        run_tool(tool, Job::Restore { schema, is_together: true }, &path).await;
        let total = rows(&mut session, "SELECT total FROM big_orders").await;
        assert_eq!(total, [[Some("250.00".to_owned())]]);
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn sessions_are_in_the_time_zone_of_their_data_source() {
    for server in [Server::Postgres, Server::Mysql, Server::Mariadb] {
        let fixture = Fixture::new(server).await;
        let mut session = fixture.session().await;
        let time = if server == Server::Postgres { "TIMESTAMPTZ" } else { "TIMESTAMP" };
        let table = format!("{}.moments", fixture.schema);
        run(&mut session, &format!("CREATE TABLE {table} (made {time} NULL)")).await;
        run(&mut session, &format!("INSERT INTO {table} VALUES ('{}')", MOMENTS[1])).await;
        for (zone, hour) in [("Asia/Seoul", "21"), ("+09:00", "21"), ("-03:30", "08")] {
            let source = DataSource { time_zone: zone.into(), read_only: true, ..fixture.source.clone() };
            let shown = rows(&mut connect(&source).await, &format!("SELECT made FROM {table}")).await;
            let shown = shown[0][0].as_deref().unwrap();
            assert!(shown.starts_with(&format!("2026-07-15 {hour}:")), "{server:?} {zone} {shown}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_copy_keeps_moments_in_another_time_zone() {
    let (from, mut to) = (Fixture::new(Server::Mysql).await, Fixture::new(Server::Mariadb).await);
    to.source.time_zone = "Europe/Berlin".into();
    let (mut old, mut new) = (from.session().await, to.session().await);
    run(&mut old, "CREATE TABLE moments (id INT PRIMARY KEY, made TIMESTAMP NULL)").await;
    run(&mut old, &format!("INSERT INTO moments VALUES (1, '{}'), (2, '{}')", MOMENTS[0], MOMENTS[1])).await;
    let target = |fixture: &Fixture| EditTarget {
        engine: fixture.source.engine,
        schema: fixture.schema.clone(),
        table: "moments".into(),
    };
    let moments = old.introspect().await.unwrap().table(None, "moments").unwrap().1.clone();
    let copy = TableCopy::into_new(target(&from), &moments, target(&to), true).unwrap();
    new.copy_table(&copy, Some(from.session().await), |_| true).await.unwrap();
    let seconds = "SELECT UNIX_TIMESTAMP(made) + 0 FROM moments ORDER BY id";
    assert_eq!(rows(&mut new, seconds).await, rows(&mut old, seconds).await);
}

/// A `timestamp` of MySQL follows the time zone of the session, and the columns here know their own.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn moments_stay_the_same_between_mysql_and_columns_with_a_zone() {
    for (server, with_zone) in [(Server::Postgres, "TIMESTAMPTZ"), (Server::Mssql, "DATETIMEOFFSET")] {
        let (mut from, to) = (Fixture::new(Server::Mysql).await, Fixture::new(server).await);
        from.source.time_zone = "+09:00".into();
        let (mut old, mut new) = (from.session().await, to.session().await);
        let target = |fixture: &Fixture, table: &str| EditTarget {
            engine: fixture.source.engine,
            schema: fixture.schema.clone(),
            table: table.into(),
        };
        run(&mut old, "CREATE TABLE moments (id INT PRIMARY KEY, made TIMESTAMP NULL)").await;
        run(&mut old, "CREATE TABLE results (id INT PRIMARY KEY, made TIMESTAMP NULL)").await;
        run(&mut old, &format!("INSERT INTO moments VALUES (1, '{}'), (2, NULL)", MOMENTS[0])).await;
        run(&mut new, &format!("CREATE TABLE moments (id INT PRIMARY KEY, made {with_zone})")).await;
        run(&mut new, &format!("CREATE TABLE results (id INT PRIMARY KEY, made {with_zone})")).await;
        let tables = [old.introspect().await.unwrap(), new.introspect().await.unwrap()];
        let [there, here] = tables.map(|catalog| catalog.table(None, "moments").unwrap().1.clone());

        let copy = TableCopy::into_existing(target(&from, "moments"), &there, target(&to, "moments"), &here).unwrap();
        new.copy_table(&copy, Some(from.session().await), |_| true).await.unwrap();
        let query = "SELECT * FROM moments";
        let loaded = old.query(query, Window::ALL).await.unwrap().0.remove(0);
        let rows_of = CopiedRows::Loaded(Arc::new(loaded.clone()));
        let results = target(&to, "results");
        let copy = ResultCopy::into_existing(Engine::Mysql, &loaded, rows_of, results, &here).unwrap();
        new.copy_result(&copy, Some(from.session().await), |_| true).await.unwrap();
        for table in ["moments", "results"] {
            let comparison = RowComparison::new(target(&to, table), &here, target(&from, "results"), &there).unwrap();
            let found = compare_rows(&comparison, to.session().await, from.session().await, |_| true).await.unwrap();
            let changes = changes_for(&found, &comparison.columns(), comparison.target());
            let changes = RowChanges { time_zone: comparison.time_zone(), ..changes };
            from.session().await.change_rows(&changes, |_| true).await.unwrap();
            let seconds = |table: &str| format!("SELECT UNIX_TIMESTAMP(made) + 0 FROM {table} ORDER BY id");
            let expected = rows(&mut old, &seconds("moments")).await;
            assert_eq!(rows(&mut old, &seconds("results")).await, expected, "{with_zone} {table}");
            run(&mut old, "DELETE FROM results").await;
        }
    }
}

/// The page only shows the first rows, but the procedure also does what comes after them. And it tells what fails.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn procedures_run_to_their_end() {
    for server in [Server::Mysql, Server::Mariadb, Server::Mssql] {
        let fixture = Fixture::new(server).await;
        let mut session = fixture.session().await;
        allow_deep_recursion(&mut session, server).await;
        let (open, close, call) = match server {
            Server::Mssql => ("report AS", "", "EXEC report"),
            _ => ("report() BEGIN", " END", "CALL report()"),
        };
        run(&mut session, "CREATE TABLE numbers (id INT PRIMARY KEY)").await;
        run(&mut session, &format!("INSERT INTO numbers SELECT i FROM ({NUMBERS}) n")).await;
        run(&mut session, "CREATE TABLE done (id INT PRIMARY KEY)").await;
        let body = "SELECT a.id FROM numbers a, numbers b WHERE b.id < 20; INSERT INTO done VALUES (1);";
        run(&mut session, &format!("CREATE PROCEDURE {open} {body}{close}")).await;

        let (results, _) = session.query(call, Window::first(500)).await.unwrap();
        assert_eq!((results[0].rows.len(), results[0].has_more), (500, true), "{server:?}");
        assert_eq!(rows(&mut session, "SELECT id FROM done").await, [[Some("1".into())]], "{server:?}");
        let error = session.query(call, Window::first(500)).await.unwrap_err();
        assert!(error.message.to_lowercase().contains("duplicate"), "{}", error.message);
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_copy_tells_how_many_numbers_were_rounded() {
    let (from, to) = (Fixture::new(Server::Postgres).await, Fixture::new(Server::Mssql).await);
    let (mut old, mut new) = (from.session().await, to.session().await);
    run(&mut old, "CREATE TABLE amounts (id INT PRIMARY KEY, amount NUMERIC)").await;
    run(&mut old, "INSERT INTO amounts VALUES (1, 0.12345678901), (2, 0.1234567890), (3, 1e-20), (4, NULL)").await;
    let target = |fixture: &Fixture| EditTarget {
        engine: fixture.source.engine,
        schema: fixture.schema.clone(),
        table: "amounts".into(),
    };
    let amounts = old.introspect().await.unwrap().table(None, "amounts").unwrap().1.clone();
    let copy = TableCopy::into_new(target(&from), &amounts, target(&to), true).unwrap();
    let copied = new.copy_table(&copy, Some(from.session().await), |_| true).await.unwrap();
    let warning = "2 numbers were rounded, as the new columns have fewer digits".to_owned();
    assert_eq!(copied, Outcome { count: 4, warning: Some(warning) });
}

#[tokio::test(flavor = "multi_thread")]
async fn each_column_of_a_new_statement_has_its_own_parameter() {
    let fixture = Fixture::new(Server::Sqlite).await;
    let mut session = fixture.session().await;
    run(&mut session, "CREATE TABLE visits (id INTEGER PRIMARY KEY, \"first day\" TEXT, first_day TEXT)").await;
    let catalog = session.introspect().await.unwrap();
    let (_, visits) = catalog.table(None, "visits").unwrap();
    let insert = template::statement(Engine::Sqlite, Some(&catalog), "main", visits, Statement::Insert).unwrap();
    assert_eq!(insert, "INSERT INTO visits (\"first day\", first_day)\nVALUES (:first_day, :first_day_);\n");
}

/// The statements that the user starts with run as soon as their parameters have values.
async fn writes_statements_for_a_table(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.shop().await;
    let catalog = session.introspect().await.unwrap();
    let write = |name: &str, kind| {
        let table = catalog.table(Some(&fixture.schema), name).unwrap().1;
        template::statement(engine, Some(&catalog), &fixture.schema, table, kind)
    };
    let insert = write("customers", Statement::Insert).unwrap();
    let insert = insert.replace(":email", "'eve@example.com'").replace(":notes", "'new'");
    let update = write("customers", Statement::Update).unwrap();
    let update = update.replace(":email", "'ada@example.org'").replace(":notes", "NULL").replace(":id", "1");
    for sql in [insert, update] {
        run(&mut session, sql.trim_end().trim_end_matches(';')).await;
    }
    let select = write("customers", Statement::Select).unwrap();
    let mut found = rows(&mut session, select.trim_end().trim_end_matches(';')).await;
    found.sort();
    let emails: Vec<_> = found.iter().map(|row| row[1].as_deref().unwrap()).collect();
    assert_eq!(emails, ["ada@example.org", "bob@example.com", "eve@example.com"]);
    assert_eq!(write("big_orders", Statement::Update), None);
}

macro_rules! for_each_engine {
    ($($test:ident),* $(,)?) => {
        mod sqlite {
            $(#[tokio::test(flavor = "multi_thread")] async fn $test() { super::$test(super::Server::Sqlite).await })*
        }
        mod duckdb {
            $(#[tokio::test(flavor = "multi_thread")] async fn $test() { super::$test(super::Server::DuckDb).await })*
        }
        mod postgres {
            $(#[tokio::test(flavor = "multi_thread")] #[ignore = "needs docker compose up"]
            async fn $test() { super::$test(super::Server::Postgres).await })*
        }
        mod cockroach {
            $(#[tokio::test(flavor = "multi_thread")] #[ignore = "needs docker compose up"]
            async fn $test() { super::$test(super::Server::Cockroach).await })*
        }
        mod mysql {
            $(#[tokio::test(flavor = "multi_thread")] #[ignore = "needs docker compose up"]
            async fn $test() { super::$test(super::Server::Mysql).await })*
        }
        mod mariadb {
            $(#[tokio::test(flavor = "multi_thread")] #[ignore = "needs docker compose up"]
            async fn $test() { super::$test(super::Server::Mariadb).await })*
        }
        mod mssql {
            $(#[tokio::test(flavor = "multi_thread")] #[ignore = "needs docker compose up"]
            async fn $test() { super::$test(super::Server::Mssql).await })*
        }
    };
}

/// Values that a server shows in one way and wants in another one. A cell of each finds its row again, and its
/// value is still the same after a trip through a file, into another table, and back from a change.
async fn keeps_values_that_are_easy_to_lose(server: Server) {
    let engine = server.engine();
    let fixture = Fixture::new(server).await;
    let mut session = fixture.session().await;
    let values: &[(&str, &str)] = match server {
        Server::Sqlite => &[("TEXT", "CAST(X'610062' AS TEXT)"), ("REAL", "-9e999"), ("", "7")],
        Server::DuckDb => &[
            ("REAL", "0.1"),
            ("DOUBLE", "'-0'::DOUBLE"),
            ("DOUBLE", "'inf'::DOUBLE"),
            ("HUGEINT", "-170141183460469231731687303715884105727"),
            ("INT[]", "[1, NULL]"),
            ("STRUCT(a INT, \"b c\" VARCHAR[])", "{'a': 1, 'b c': ['x, y', 'it''s']}"),
            ("MAP(VARCHAR, DATE)", "MAP {'a=b': '2024-02-29'::DATE}"),
            ("BIT", "'0101'"),
            ("INTERVAL", "'1 month -3 days 04:05:06.5'"),
            ("TIMESTAMP_NS", "'2024-02-29 23:59:59.123456789'"),
            ("TIMESTAMPTZ", "'2024-02-29 23:59:59.5+05:30'"),
            ("TIMETZ", "'09:30:00+05:30'"),
            ("DATE", "'0044-03-15 (BC)'"),
            ("UUID", "'3f53d9f5-0833-4dd5-a391-f9c99cc5a7ac'"),
            ("JSON", "'{\"a\": [1, 2]}'"),
        ],
        Server::Postgres => &[
            ("REAL", "0.1"),
            ("CHAR(5)", "'ab'"),
            ("INET", "'10.0.0.1'"),
            ("JSON", "'{\"a\": [1, 2]}'"),
            ("POINT", "'(1,2)'"),
            ("DOUBLE PRECISION", "'-0'"),
        ],
        Server::Cockroach => &[("REAL", "0.1"), ("STRING(5)", "'abcde'"), ("INET", "'10.0.0.1'"), ("FLOAT8", "'-0'")],
        Server::Mysql | Server::Mariadb => &[
            ("BIT(1)", "1"),
            ("BIT(64)", "18446744073709551615"),
            ("FLOAT", "123456.79"),
            ("FLOAT", "3.40282346e38"),
            ("DATE", "'0000-00-00'"),
            ("POINT", "ST_GeomFromText('POINT(1 2)')"),
        ],
        Server::Mssql => &[
            ("XML", "'<a b=\"1\"/>'"),
            ("REAL", "123456.79"),
            ("NVARCHAR(20)", r"CONCAT(N'a\', CHAR(10), N'b\', CHAR(13), CHAR(10), N'c')"),
            ("IMAGE", "0x00FF41"),
            ("NTEXT COLLATE Latin1_General_CI_AS", "N'한'"),
            ("GEOMETRY", "geometry::Point(1, 2, 0)"),
            ("DATETIME", "'2024-02-29T23:59:59.997'"),
            ("MONEY", "-0.0001"),
        ],
    };
    if engine == Engine::Mysql {
        // The older servers, which still have such dates, were not strict.
        run(&mut session, "SET SESSION sql_mode = ''").await;
    }
    let columns: Vec<String> = values.iter().enumerate().map(|(n, (kind, _))| format!("c{n} {kind} NULL")).collect();
    for table in ["odd", "from_file"] {
        run(&mut session, &format!("CREATE TABLE {table} ({})", columns.join(", "))).await;
    }
    let literals: Vec<&str> = values.iter().map(|(_, literal)| *literal).collect();
    run(&mut session, &format!("INSERT INTO odd VALUES ({})", literals.join(", "))).await;
    run(&mut session, "INSERT INTO odd (c0) VALUES (NULL)").await;

    let catalog = session.introspect().await.unwrap();
    let find = |name: &str| catalog.table(Some(&fixture.schema), name).unwrap().1.clone();
    let place = |table: &str| EditTarget { engine, schema: fixture.schema.clone(), table: table.into() };
    let all = |table: &str| edit::table_query(engine, &fixture.schema, table, "c0 IS NOT NULL", "");
    let shown = session.query(&all("odd"), Window::ALL).await.unwrap().0.remove(0);
    for (index, (column, value)) in shown.columns.iter().zip(&shown.rows[0]).enumerate() {
        if column.kind == ValueKind::Json {
            // Its menu only offers NULL.
            continue;
        }
        let condition = &condition::conditions(engine, column, value)[0];
        let found = session.query(&edit::table_query(engine, &fixture.schema, "odd", condition, ""), Window::ALL).await;
        assert_eq!(found.unwrap().0[0].rows, shown.rows, "{condition}");
        if matches!(values[index].0, "DATETIME" | "MONEY" | "REAL" | "BIT(64)") {
            let text = value.display().unwrap();
            let search = DataSearch { text: text.clone(), ..DataSearch::default() };
            let query = search.statement(engine, &fixture.schema, &find("odd"), 9).unwrap();
            assert_eq!(session.query(&query, Window::ALL).await.unwrap().0[0].rows, shown.rows, "{text}");
        }
    }

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("odd.csv");
    let mut exporter = FileExporter::create(&path, FileFormat::Text(Format::Csv), engine, "odd").unwrap();
    session.run(&all("odd"), Window::ALL, &mut exporter).await.unwrap();
    exporter.finish().unwrap();
    let import = Import {
        layout: Preview::read(&path, None).unwrap().layout,
        fields: Preview::read(&path, None).unwrap().fields,
        path,
        schema: fixture.schema.clone(),
        table: "from_file".into(),
        create: Vec::new(),
        columns: find("from_file").columns.into_iter().enumerate().map(|(field, column)| (column, field)).collect(),
        empty_is_null: true,
    };
    if engine == Engine::Mysql {
        // A new session is strict again, and still has to take the old dates.
        run(&mut session, "SET SESSION sql_mode = DEFAULT").await;
    }
    session.import(&import, |_| true).await.unwrap();
    let copy = TableCopy::into_new(place("odd"), &find("odd"), place("copied"), true).unwrap();
    session.copy_table(&copy, None, |_| true).await.unwrap();
    for table in ["from_file", "copied"] {
        let texts = |rows: &[Vec<Value>]| rows[0].iter().map(Value::display).collect::<Vec<_>>();
        let rows = session.query(&all(table), Window::ALL).await.unwrap().0.remove(0).rows;
        assert_eq!(texts(&rows), texts(&shown.rows), "{table}");
    }
    if engine == Engine::Mysql {
        // A cell shows six digits, and the others must still be there.
        assert_eq!(rows(&mut session, "SELECT c2 > 123456.78 FROM copied WHERE c0 = 1").await, [[Some("1".into())]]);
    }

    let table = find("odd");
    let key = RowKey::new(table.columns.iter().zip(&shown.rows[0]));
    apply(&mut session, &[RowChange::Delete { key }.to_sql(&place("odd"))]).await.unwrap();
    assert_eq!(session.query(&all("odd"), Window::ALL).await.unwrap().0[0].rows, Vec::<Vec<Value>>::new());
}

for_each_engine!(
    changes_the_comments_of_views_and_routines,
    introspects_the_structure,
    loads_the_details_of_a_table_when_they_are_needed,
    loads_the_schemas_of_the_server_for_who_asks,
    completes_names_that_are_words_of_the_language,
    runs_the_short_names_that_come_with_a_table,
    pages_through_a_query,
    counts_the_rows_of_a_query,
    saves_grid_edits,
    tells_which_cells_others_have_changed,
    saves_cells_with_sql,
    rolls_back_a_manual_transaction,
    a_manual_transaction_goes_on_after_an_error,
    chooses_how_much_a_transaction_sees,
    finds_the_table_behind_a_query,
    imports_a_file,
    keeps_values_that_are_easy_to_lose,
    imports_a_file_into_a_new_table,
    imports_a_sheet_of_excel,
    sessions_start_with_the_sql_of_their_data_source,
    finds_the_rows_that_belong_to_a_row,
    renames_and_drops_what_is_in_a_database,
    finds_missing_and_needless_indexes,
    warns_about_changes_of_large_tables,
    summarizes_the_values_of_a_column,
    offers_what_can_stand_in_a_column,
    creates_and_changes_a_table,
    lists_triggers_and_other_objects,
    changes_objects_by_their_definition,
    makes_new_objects_from_templates,
    changes_the_rules_of_a_table,
    copies_a_table_to_another_database,
    empties_tables_that_refer_to_each_other,
    copies_a_result_to_another_database,
    dumps_a_schema_and_restores_it,
    sql_files_are_like_the_schema_they_create,
    a_table_becomes_like_another,
    views_and_routines_become_like_others,
    works_out_virtual_columns,
    rows_bring_along_what_belongs_to_them,
    fills_tables_with_made_up_rows,
    makes_a_schema_like_another,
    makes_the_rows_of_a_table_like_another,
    compares_a_result_with_one_of_another_engine,
    writes_statements_for_a_table,
    shows_how_to_create_a_table,
    explains_a_statement,
    keeps_edits_in_a_manual_transaction,
    cancels_a_running_statement,
    gives_up_a_server_that_does_not_answer,
    finds_a_value_in_every_table,
    exports_every_row,
    exports_statements_that_write_the_rows_again,
    exports_a_table_with_its_definition,
    exports_to_excel,
    tells_how_it_is_doing,
    shows_who_is_in_the_way,
    a_read_only_source_leaves_the_server_as_it_is,
    a_reader_reads_and_changes_nothing,
    an_allowed_statement_counts_at_once,
    puts_back_the_rows_that_statements_have_changed,
    forgets_the_rows_of_a_transaction_that_was_undone,
    stops_queries_and_sessions,
);

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_definition_tells_what_it_leaves_out() {
    let postgres: &[&str] = &[
        "CREATE FUNCTION stamp() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RETURN NEW; END'",
        "CREATE TRIGGER audit BEFORE UPDATE ON orders FOR EACH ROW EXECUTE FUNCTION stamp()",
        "ALTER TABLE orders DISABLE TRIGGER audit",
        "CREATE TABLE logs (id INT) PARTITION BY LIST (id)",
        "CREATE TABLE logs_1 PARTITION OF logs FOR VALUES IN (1)",
        "CREATE TRIGGER note AFTER UPDATE ON logs FOR EACH ROW EXECUTE FUNCTION stamp()",
        "ALTER TABLE logs_1 DISABLE TRIGGER note",
    ];
    let mssql: &[&str] = &[
        "CREATE TRIGGER audit ON orders AFTER UPDATE AS SET NOCOUNT ON",
        "DISABLE TRIGGER audit ON orders",
        "ALTER TABLE orders ADD CONSTRAINT is_paid CHECK (total > 0)",
        "ALTER TABLE orders NOCHECK CONSTRAINT is_paid",
        "CREATE UNIQUE INDEX once ON orders (id, total) WITH (IGNORE_DUP_KEY = ON)",
        "ALTER TABLE orders ADD
             since datetime2 GENERATED ALWAYS AS ROW START DEFAULT SYSUTCDATETIME(),
             until datetime2 GENERATED ALWAYS AS ROW END DEFAULT CONVERT(datetime2, '9999-12-31 23:59:59.9999999'),
             PERIOD FOR SYSTEM_TIME (since, until)",
        "ALTER TABLE orders SET (SYSTEM_VERSIONING = ON)",
    ];
    let trigger = "disabled state of trigger audit on orders";
    let constraint = "disabled state of constraint is_paid on orders";
    let states = [trigger, constraint, "IGNORE_DUP_KEY of index once on orders", "system versioning on orders"];
    for (server, statements, mut expected) in
        [(Server::Postgres, postgres, vec![trigger]), (Server::Mssql, mssql, states.to_vec())]
    {
        let fixture = Fixture::new(server).await;
        let mut session = fixture.shop().await;
        for sql in statements {
            run(&mut session, sql).await;
        }
        let kind = ObjectKind::Table(TableKind::Table);
        let object = DbObject { schema: fixture.schema.clone(), name: "orders".into(), kind };
        let ddl = session.ddl(&object).await.unwrap();
        let mut notes: Vec<_> = ddl.lines().filter_map(|line| line.strip_prefix("-- Left out: ")).collect();
        let mut left_out = session.structure(&fixture.schema).await.unwrap().left_out;
        // Only a table without versions can be dropped.
        if server == Server::Mssql {
            run(&mut session, "ALTER TABLE orders SET (SYSTEM_VERSIONING = OFF)").await;
        }
        notes.sort_unstable();
        expected.sort_unstable();
        assert_eq!(notes, expected);
        // Only one of its partitions leaves the trigger out.
        expected.extend((server == Server::Postgres).then_some("disabled state of trigger note on logs_1"));
        expected.sort_unstable();
        left_out.sort_unstable();
        assert_eq!(left_out, expected);
    }
}

/// There a statement can open a transaction that the app has not started. Starting another one would commit it.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn keeping_rows_leaves_transactions_of_the_user_open() {
    for (server, setting) in [
        (Server::Mysql, "SET autocommit = 0"),
        (Server::Mariadb, "SET autocommit = 0"),
        (Server::Mssql, "SET IMPLICIT_TRANSACTIONS ON"),
    ] {
        let fixture = Fixture::new(server).await;
        let mut session = fixture.shop().await;
        let folder = tempfile::tempdir().unwrap();
        let catalog = Arc::new(session.introspect().await.unwrap());
        let keeper = Keeper::new(Store::new(folder.path()), fixture.source.clone(), Some(catalog));
        run(&mut session, setting).await;
        for name in ["ada", "bob"] {
            let delete = format!("DELETE FROM customers WHERE email LIKE '{name}%'");
            session.query_keeping(&delete, Window::ALL, &keeper).await.unwrap();
        }
        run(&mut session, "ROLLBACK").await;
        assert_eq!(rows(&mut session, "SELECT email FROM customers").await.len(), 2, "{server:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_waits_for_its_commit_after_sqlite_has_ended_the_transaction() {
    let fixture = Fixture::new(Server::Sqlite).await;
    let mut session = fixture.shop().await;
    session.set_manual(true).await.unwrap();
    session
        .query("INSERT OR ROLLBACK INTO customers (email) VALUES ('ada@example.com')", Window::ALL)
        .await
        .unwrap_err();
    assert!(!session.in_transaction());
    run(&mut session, "DELETE FROM customers").await;
    session.rollback().await.unwrap();
    assert_eq!(rows(&mut session, "SELECT email FROM customers").await.len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn changes_are_saved_after_sqlite_has_refused_a_submit_at_its_end() {
    let fixture = Fixture::new(Server::Sqlite).await;
    let mut session = fixture.shop().await;
    run(&mut session, "PRAGMA foreign_keys = ON").await;
    let refers = "INTEGER REFERENCES customers DEFERRABLE INITIALLY DEFERRED";
    run(&mut session, &format!("CREATE TABLE visits (id INTEGER PRIMARY KEY, customer_id {refers})")).await;
    run(&mut session, "INSERT INTO visits VALUES (1, 1)").await;
    apply(&mut session, &["DELETE FROM customers WHERE id = 1".into()]).await.unwrap_err();
    run(&mut session, "DELETE FROM customers WHERE id = 2").await;
    let emails = rows(&mut connect(&fixture.source).await, "SELECT email FROM customers").await;
    assert_eq!(emails, [[Some("ada@example.com".into())]]);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn a_measured_change_is_undone_when_it_is_stopped_at_the_end() {
    let fixture = Fixture::new(Server::Postgres).await;
    let mut near = fixture.shop().await;
    let port = address_of_a_far_server(fixture.source.port).await;
    let mut session = connect(&DataSource { port, tls: TlsMode::Disable, ..fixture.source.clone() }).await;
    let canceller = session.canceller();
    tokio::spawn(async move {
        // The server has the answer by now, and the change waits to be undone.
        tokio::time::sleep(Duration::from_millis(2200)).await;
        canceller.cancel().await.unwrap();
    });
    let customers = format!("{}.customers", fixture.schema);
    let _ = session.explain(&format!("DELETE FROM {customers}"), true).await;
    // The wish to stop has passed by then.
    tokio::time::sleep(Duration::from_secs(1)).await;
    rows(&mut session, "SELECT 1").await;
    assert_eq!(rows(&mut near, "SELECT email FROM customers").await.len(), 2);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn a_commit_tells_that_an_error_has_undone_the_transaction() {
    for server in [Server::Postgres, Server::Cockroach] {
        let fixture = Fixture::new(server).await;
        let mut session = fixture.shop().await;
        run(&mut session, "BEGIN").await;
        run(&mut session, "DELETE FROM customers").await;
        session.query("SELECT 1 / 0", Window::ALL).await.unwrap_err();
        let error = session.commit().await.unwrap_err();
        assert_eq!(error.message, "There was an error in the transaction, so the server has undone it instead");
        assert_eq!(rows(&mut session, "SELECT email FROM customers").await.len(), 2, "{server:?}");
    }
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn a_change_waits_for_its_commit_after_postgres_has_refused_one() {
    let fixture = Fixture::new(Server::Postgres).await;
    let mut session = fixture.shop().await;
    let refers = "INT REFERENCES customers DEFERRABLE INITIALLY DEFERRED";
    run(&mut session, &format!("CREATE TABLE visits (id INT PRIMARY KEY, customer_id {refers})")).await;
    session.set_manual(true).await.unwrap();
    run(&mut session, "INSERT INTO visits VALUES (1, 77)").await;
    session.commit().await.unwrap_err();
    run(&mut session, "DELETE FROM customers").await;
    session.rollback().await.unwrap();
    assert_eq!(rows(&mut session, "SELECT email FROM customers").await.len(), 2);
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn a_transaction_is_open_after_the_one_before_was_chained_to_it() {
    for server in [Server::Postgres, Server::Mysql, Server::Mariadb] {
        let fixture = Fixture::new(server).await;
        let mut session = fixture.shop().await;
        run(&mut session, "BEGIN").await;
        run(&mut session, "COMMIT AND CHAIN").await;
        assert!(session.in_transaction(), "{server:?}");
        run(&mut session, "DELETE FROM customers").await;
        session.rollback().await.unwrap();
        assert_eq!(rows(&mut session, "SELECT email FROM customers").await.len(), 2, "{server:?}");
    }
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn a_query_of_postgres_can_have_no_columns() {
    let fixture = Fixture::new(Server::Postgres).await;
    let mut session = fixture.shop().await;
    let (results, _) = session.query("SELECT FROM customers", Window::ALL).await.unwrap();
    assert!(results.is_empty());
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn mysql_tells_whether_a_transaction_is_open() {
    for server in [Server::Mysql, Server::Mariadb] {
        let fixture = Fixture::new(server).await;
        let mut session = fixture.shop().await;
        run(&mut session, "SET autocommit = 0").await;
        run(&mut session, "DELETE FROM customers").await;
        assert!(session.in_transaction(), "{server:?}");
        run(&mut session, "CREATE TABLE visits (id INT)").await;
        assert!(!session.in_transaction(), "{server:?} commits what is open before that");
    }
}

/// Copies the certificates of a server into files. `read` is the SQL for the content of `?`.
async fn certificates(folder: &Path, read: &str, names: [&str; 3], session: &mut Session) -> TlsFiles {
    let mut paths = Vec::new();
    for name in names {
        let text = rows(session, &format!("SELECT {}", read.replace('?', name))).await[0][0].clone().unwrap();
        let path = folder.join(Path::new(name).file_name().unwrap());
        std::fs::write(&path, text).unwrap();
        paths.push(path.display().to_string());
    }
    let [ca, certificate, key] = paths.try_into().unwrap();
    TlsFiles { ca, certificate, key }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn postgres_checks_certificates_of_the_user() {
    let folder = tempfile::tempdir().unwrap();
    let fixture = Fixture::new(Server::Postgres).await;
    let names = ["/certs/ca.pem", "/certs/client.pem", "/certs/client.key"];
    let tls_files = certificates(folder.path(), "pg_read_file('?')", names, &mut fixture.session().await).await;
    let source = DataSource { host: "127.0.0.1".into(), tls: TlsMode::VerifyFull, tls_files, ..fixture.source.clone() };
    let user = "SELECT client_dn FROM pg_stat_ssl WHERE pid = pg_backend_pid()";
    assert_eq!(rows(&mut connect(&source).await, user).await, [[Some("/CN=client".to_owned())]]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn mysql_checks_certificates_of_the_user() {
    let folder = tempfile::tempdir().unwrap();
    let fixture = Fixture::new(Server::Mysql).await;
    let mut session = fixture.session().await;
    let names = ["ca.pem", "client-cert.pem", "client-key.pem"].map(|name| format!("/var/lib/mysql/{name}"));
    let names = names.each_ref().map(String::as_str);
    let tls_files = certificates(folder.path(), "CONVERT(LOAD_FILE('?') USING utf8mb4)", names, &mut session).await;
    run(&mut session, "CREATE USER IF NOT EXISTS certified IDENTIFIED BY 'ripgrip' REQUIRE X509").await;
    let user = "certified".into();
    let source =
        DataSource { user, database: String::new(), tls: TlsMode::VerifyCa, tls_files, ..fixture.source.clone() };
    assert_eq!(rows(&mut connect(&source).await, "SELECT 1").await, [[Some("1".to_owned())]]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn connects_through_an_ssh_server() {
    let directory = tempfile::tempdir().unwrap();
    let (config, known_hosts) = (directory.path().join("config"), directory.path().join("known_hosts"));
    let keys = std::process::Command::new("ssh-keyscan").args(["-p", "52222", "127.0.0.1"]).output().unwrap();
    std::fs::write(&known_hosts, keys.stdout).unwrap();
    let known_hosts = known_hosts.display();
    let text = format!(
        "Host bastion\n HostName 127.0.0.1\n Port 52222\n User tunnel\n UserKnownHostsFile \"{known_hosts}\"\n"
    );
    std::fs::write(&config, text).unwrap();

    let tunnels = Tunnels::with_config(config);
    let servers = [
        (Engine::Postgres, "postgres", "postgres", "SELECT 1"),
        (Engine::Mysql, "mysql", "root", "SELECT 1"),
        (Engine::Redis, "redis", "", "ECHO 1"),
        (Engine::Oracle, "oracle", "system", "SELECT 1"),
    ];
    for (engine, host, user, statement) in servers {
        // These host names only exist in the network of the containers.
        let ssh = Some(Ssh { server: "bastion".into(), ..Ssh::default() });
        let source = DataSource { host: host.into(), user: user.into(), ssh, ..DataSource::new(engine) };
        let mut session = Session::connect(&source, &credentials(source.engine), &tunnels).await.unwrap();
        assert_eq!(rows(&mut session, statement).await, [[Some("1".to_owned())]]);
    }

    // The addresses that these servers have for each other lead nowhere from there, but the names do. Any of them
    // can be the one that takes the change.
    let host = "mongo-replicas,mongo-replicas:57019,mongo-replicas:57020".into();
    let ssh = Some(Ssh { server: "bastion".into(), ..Ssh::default() });
    let source = DataSource {
        host,
        port: 57018,
        user: "root".into(),
        database: "tunnel".into(),
        ssh,
        ..DataSource::new(Engine::MongoDb)
    };
    let mut session = Session::connect(&source, &credentials(source.engine), &tunnels).await.unwrap();
    run(&mut session, "db.ways.insertOne({})").await;

    // These servers name themselves 127.0.0.1, which the bastion is as well. Each of them has one of the keys.
    let ssh = Some(Ssh { server: "bastion".into(), ..Ssh::default() });
    let source = DataSource { host: "redis-cluster".into(), port: 57001, ssh, ..DataSource::new(Engine::Redis) };
    let mut session = Session::connect(&source, &credentials(source.engine), &tunnels).await.unwrap();
    run(&mut session, "MSET tunnel:{a} 1 tunnel:{b} 2 tunnel:{c} 3").await;
    let found = rows(&mut session, "MGET tunnel:{a} tunnel:{b} tunnel:{c}").await;
    assert_eq!(found, ["1", "2", "3"].map(|value| [Some(value.to_owned())]));

    // Other programs can use a tunnel whose port the user has chosen.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let ssh = Some(Ssh { server: "bastion".into(), local_port: Some(port), ..Ssh::default() });
    let source =
        DataSource { host: "postgres".into(), user: "postgres".into(), ssh, ..DataSource::new(Engine::Postgres) };
    let _session = Session::connect(&source, &credentials(source.engine), &tunnels).await.unwrap();
    let beside = DataSource { host: "127.0.0.1".into(), port, ssh: None, ..source.clone() };
    let mut beside = Session::connect(&beside, &credentials(source.engine), &tunnels).await.unwrap();
    assert_eq!(rows(&mut beside, "SELECT 1").await, [[Some("1".to_owned())]]);
}

/// Docker cannot share a socket with macOS, so this one leads to the port of a server. That of CockroachDB takes
/// nobody without encryption.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn connects_through_a_socket() {
    for server in [Server::Postgres, Server::Mysql, Server::Mariadb] {
        let fixture = Fixture::new(server).await;
        let folder = tempfile::tempdir().unwrap();
        let (file, host) = match server.engine() {
            Engine::Mysql => (folder.path().join("mysql.sock"), folder.path().join("mysql.sock")),
            _ => (folder.path().join(format!(".s.PGSQL.{}", fixture.source.port)), folder.path().to_owned()),
        };
        let listener = tokio::net::UnixListener::bind(file).unwrap();
        let port = fixture.source.port;
        tokio::spawn(async move {
            while let Ok((mut client, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut server = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
                    let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
                });
            }
        });
        // What is chosen for the network does not matter here.
        let ssh = Some(Ssh { server: "nowhere".into(), ..Ssh::default() });
        let host = host.to_string_lossy().into_owned();
        let source = DataSource { host, tls: TlsMode::VerifyFull, ssh, ..fixture.source.clone() };
        let mut session = connect(&source).await;
        assert_eq!(rows(&mut session, "SELECT 1").await, [[Some("1".to_owned())]], "{server:?}");
        let canceller = session.canceller();
        let sleep = if server.engine() == Engine::Mysql { "SELECT sleep(20)" } else { "SELECT pg_sleep(20)" };
        let running = tokio::spawn(async move { session.query(sleep, Window::ALL).await });
        tokio::time::sleep(Duration::from_millis(300)).await;
        canceller.cancel().await.unwrap();
        let stopped = tokio::time::timeout(Duration::from_secs(10), running).await;
        assert!(stopped.is_ok(), "{server:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn a_copy_without_a_file_leaves_the_transaction_open() {
    let fixture = Fixture::new(Server::Postgres).await;
    let mut session = fixture.session().await;
    run(&mut session, "CREATE TABLE notes (id int)").await;
    run(&mut session, "BEGIN").await;
    run(&mut session, "INSERT INTO notes VALUES (1)").await;
    for sql in ["COPY notes FROM stdin", "COPY (SELECT 1) TO STDOUT"] {
        let error = session.query(sql, Window::ALL).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Query, "{error}");
    }
    run(&mut session, "COMMIT").await;
    assert_eq!(rows(&mut session, "SELECT id FROM notes").await, [[Some("1".into())]]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn runs_a_file_of_pg_dump() {
    let fixture = Fixture::new(Server::Postgres).await;
    let mut session = fixture.session().await;
    let file = tempfile::NamedTempFile::new().unwrap();
    let text = "\\restrict abc\nCREATE TABLE notes (id int, text text);\n\nCOPY notes (id, text) FROM stdin;\n\
                1\tone; 'quoted\n2\t\\N\n\\.\n\nALTER TABLE notes ADD PRIMARY KEY (id);\n\\unrestrict abc\n";
    std::fs::write(file.path(), text).unwrap();
    let script = Script { paths: vec![file.path().into()], schema: Some(fixture.schema.clone()), keep_going: false };
    assert_eq!(session.run_script(&script, |_| true).await.unwrap(), Outcome { count: 3, warning: None });
    let notes = rows(&mut session, "SELECT * FROM notes ORDER BY id").await;
    assert_eq!(notes, [[Some("1".into()), Some("one; 'quoted".into())], [Some("2".into()), None]]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn postgres_shows_any_type_as_text() {
    let mut session = Fixture::new(Server::Postgres).await.session().await;
    let sql =
        "SELECT 12345678901234567890.1234::numeric AS n, '{\"a\": 1}'::jsonb AS j, true AS b, '\\x00ff'::bytea AS y,
               ARRAY[1, 2] AS a, '10.0.0.1'::inet AS i, '2024-02-29 12:00:00+00'::timestamptz AT TIME ZONE 'UTC' AS t";
    let (results, _) = session.query(sql, Window::ALL).await.unwrap();
    let cells: Vec<_> = results[0].rows[0].iter().map(|v| v.display().unwrap()).collect();
    assert_eq!(
        cells,
        ["12345678901234567890.1234", "{\"a\": 1}", "true", "0x00ff", "{1,2}", "10.0.0.1", "2024-02-29 12:00:00"]
    );
    let kinds: Vec<_> = results[0].columns.iter().map(|c| c.kind).collect();
    assert_eq!(kinds[..4], [ValueKind::Number, ValueKind::Json, ValueKind::Bool, ValueKind::Binary]);
    assert_eq!(results[0].columns[4].type_name, "int4[]");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn calls_routines() {
    let postgres = vec![
        "CREATE FUNCTION half(n int, OUT h int) LANGUAGE sql AS 'SELECT n / 2'",
        "CREATE PROCEDURE add_up(a int, INOUT b int) LANGUAGE plpgsql AS 'BEGIN b := a + b; END'",
        "CREATE FUNCTION fifths(\"of, by\" int) RETURNS int LANGUAGE sql AS 'SELECT $1 / 5'",
    ];
    // By default, a server of MySQL cuts a list of parameters that is as long as this one.
    let parameters: Vec<String> = (1..=90).map(|number| format!("a_longer_name_{number} int")).collect();
    let long = format!("CREATE FUNCTION many({}) RETURNS int DETERMINISTIC RETURN 7", parameters.join(", "));
    let mysql = vec![
        "CREATE FUNCTION half(n int) RETURNS int DETERMINISTIC RETURN n DIV 2",
        "CREATE PROCEDURE add_up(a int, INOUT b int) SET b = a + b",
        &long,
    ];
    let mssql = vec![
        "CREATE FUNCTION half(@n int) RETURNS int AS BEGIN RETURN @n / 2 END",
        "CREATE FUNCTION thirds(@n int) RETURNS TABLE AS RETURN (SELECT @n / 3 AS third)",
        "CREATE PROCEDURE add_up @a int, @b int OUTPUT AS SET @b = @a + 20",
    ];
    let servers = [
        (Server::Postgres, postgres),
        (Server::Mysql, mysql.clone()),
        (Server::Mariadb, mysql),
        (Server::Mssql, mssql),
    ];
    for (server, create) in servers {
        let engine = server.engine();
        let fixture = Fixture::new(server).await;
        let mut session = fixture.session().await;
        for sql in create {
            run(&mut session, sql).await;
        }
        let catalog = session.introspect().await.unwrap();
        for routine in &catalog.schema(&fixture.schema).unwrap().routines {
            let (name, expected) = match routine.name.as_str() {
                "many" => {
                    assert!(routine.arguments.contains(parameters.last().unwrap()), "{}", routine.arguments);
                    continue;
                }
                "half" => ("half", "10"),
                "thirds" => ("thirds", "6"),
                "fifths" => ("fifths", "4"),
                _ => ("add_up", "40"),
            };
            let kind = ObjectKind::Routine { kind: routine.kind, arguments: routine.arguments.clone() };
            let object = DbObject { schema: fixture.schema.clone(), name: name.into(), kind };
            let sql = template::call(engine, Some(&catalog), &object).unwrap();
            let sql = sql.replace(":n", "20").replace(":a", "20").replace(":b", "20").replace(":p1", "20");
            let mut statements: Vec<&str> =
                ripgrip_sql::split(&sql, engine.dialect()).into_iter().map(|found| &sql[found.range]).collect();
            let last = statements.pop().unwrap();
            for statement in statements {
                run(&mut session, statement).await;
            }
            assert_eq!(rows(&mut session, last).await, [[Some(expected.to_owned())]], "{sql}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn postgres_shows_every_part_of_a_definition() {
    let fixture = Fixture::new(Server::Postgres).await;
    let mut session = fixture.session().await;
    for sql in [
        "CREATE TABLE parts (
             id bigint GENERATED ALWAYS AS IDENTITY, \"Name\" text COLLATE \"C\" DEFAULT 'it''s' NOT NULL, price numeric(8, 2),
             gross numeric GENERATED ALWAYS AS (price * 1.1) STORED, made date NOT NULL,
             PRIMARY KEY (id, made), CHECK (price > 0)
         ) PARTITION BY RANGE (made)",
        "CREATE INDEX parts_by_price ON parts (price DESC) WHERE price > 10",
        "COMMENT ON COLUMN parts.price IS 'without \"tax\"'",
        "CREATE FUNCTION half(n int) RETURNS int LANGUAGE sql AS 'SELECT n / 2'",
    ] {
        run(&mut session, sql).await;
    }
    let object = |name: &str, kind| DbObject { schema: fixture.schema.clone(), name: name.into(), kind };
    let table = session.ddl(&object("parts", ObjectKind::Table(TableKind::Table))).await.unwrap();
    let expected = r#"CREATE TABLE SCHEMA.parts (
    id bigint GENERATED ALWAYS AS IDENTITY NOT NULL,
    "Name" text COLLATE pg_catalog."C" DEFAULT 'it''s'::text NOT NULL,
    price numeric(8,2),
    gross numeric GENERATED ALWAYS AS ((price * 1.1)) STORED,
    made date NOT NULL,
    CONSTRAINT parts_pkey PRIMARY KEY (id, made),
    CONSTRAINT parts_price_check CHECK (price > 0::numeric)
)
PARTITION BY RANGE (made);

CREATE INDEX parts_by_price ON SCHEMA.parts USING btree (price DESC) WHERE (price > (10)::numeric);

COMMENT ON COLUMN SCHEMA.parts.price IS 'without "tax"';
"#;
    assert_eq!(table, expected.replace("SCHEMA", &fixture.schema));

    let kind = ObjectKind::Routine { kind: RoutineKind::Function, arguments: "n integer".into() };
    let function = session.ddl(&object("half", kind)).await.unwrap();
    assert!(function.contains("SELECT n / 2"), "{function}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn columns_that_an_index_only_carries_are_not_in_its_key() {
    let fixture = Fixture::new(Server::Postgres).await;
    let mut session = fixture.session().await;
    run(&mut session, "CREATE TABLE goods (id int, name text, cost int, PRIMARY KEY (id) INCLUDE (name))").await;
    run(&mut session, "CREATE INDEX by_cost ON goods (cost) INCLUDE (name)").await;
    let catalog = session.introspect().await.unwrap();
    let (_, goods) = catalog.table(Some(&fixture.schema), "goods").unwrap();
    let key: Vec<_> = goods.columns.iter().filter(|column| column.primary_key).map(|column| &*column.name).collect();
    let indexes: Vec<_> = goods.indexes.iter().map(|index| (&*index.name, index.columns.join(", "))).collect();
    assert_eq!((key, indexes), (vec!["id"], vec![("by_cost", "cost".into()), ("goods_pkey", "id".into())]));
}

#[tokio::test(flavor = "multi_thread")]
async fn sqlite_shows_what_is_left_beside_a_broken_view() {
    let folder = tempfile::tempdir().unwrap();
    let mut source = DataSource::new(Engine::Sqlite);
    source.database = folder.path().join("shop.db").to_string_lossy().into_owned();
    let mut session = connect(&source).await;
    for sql in [
        "CREATE TABLE old (id INTEGER)",
        "CREATE VIEW a_view AS SELECT * FROM old",
        "CREATE TABLE orders (id INTEGER, total REAL)",
        "DROP TABLE old",
    ] {
        run(&mut session, sql).await;
    }
    let catalog = session.introspect().await.unwrap();
    let columns = |name| -> Vec<String> {
        let (_, table) = catalog.table(Some("main"), name).unwrap();
        table.columns.iter().map(|column| column.name.clone()).collect()
    };
    assert_eq!(columns("orders"), ["id", "total"]);
    assert!(columns("a_view").is_empty());
}

#[test]
fn rows_in_a_format_of_the_user_come_back_as_they_were() {
    let column = |name: &str, kind| Column { name: name.into(), type_name: String::new(), kind, origin: None };
    let text = |text: &str| Value::Text(text.to_owned());
    let result = ResultSet {
        columns: vec![column("이름", ValueKind::Text), column("note", ValueKind::Text)],
        rows: vec![
            vec![text("민수"), Value::Null],
            vec![text("it's ^ "), text("")],
            vec![text("two\nlines"), text("\\N")],
        ],
        ..ResultSet::default()
    };
    let style = CsvStyle {
        name: "Old".into(),
        delimiter: '^',
        quote: '\'',
        null: "\\N".into(),
        line_break: LineBreak::CrLf,
        charset: Charset::from("EUC-KR".to_owned()),
        ..CsvStyle::default()
    };
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("people.csv");
    let format = FileFormat::Text(Format::Own(Arc::new(style.clone())));
    export::save(&result, &path, format, Engine::Sqlite, "people").unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert!(bytes.starts_with(b"\xc0\xcc\xb8\xa7^note\r\n\xb9\xce\xbc\xf6^\\N\r\n"), "{bytes:?}");

    let preview = Preview::read(&path, Some(Layout::Csv(style.format()))).unwrap();
    assert_eq!(preview.fields, ["이름", "note"]);
    let rows: Vec<Vec<Option<String>>> =
        result.rows.iter().map(|row| row.iter().map(Value::display).collect()).collect();
    assert_eq!(preview.records, rows);
}

#[test]
fn an_import_leaves_the_consoles_that_are_there() {
    let source = DataSource::new(Engine::Sqlite);
    let store_with = |name: &str, text: &str| {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        store
            .save_console(&Console { source: source.id, name: name.into(), database: None, schema: None }, text)
            .unwrap();
        (folder, store)
    };
    // On macOS and Windows, both names lead to the same file.
    let (folder, old) = store_with("Report", "SELECT 'old'");
    let (_new, new) = store_with("report", "SELECT 'new'");
    let mut sources = vec![source.clone()];
    let (mut settings, mut shown) = (Settings::default(), ShownSchemas::default());
    let portable = Portable::collect(&old, &settings, &sources, &shown).unwrap();
    let file = folder.path().join("backup.tmp");
    portable.write(&file).unwrap();
    assert_eq!(std::fs::read_to_string(file).unwrap(), portable.to_text().unwrap());
    let added = portable.add_to(&new, &mut settings, &mut sources, &mut shown).unwrap();
    let consoles = new.consoles(source.id).unwrap();
    let texts: BTreeSet<_> = consoles.iter().map(|console| new.load_console(console).unwrap()).collect();
    assert_eq!((added.consoles, texts.len()), (1, 2));
}

#[test]
fn a_file_is_not_saved_with_other_letters_than_it_has() {
    let format = TextFormat { charset: Charset::from("Shift_JIS".to_owned()), line_break: LineBreak::Lf };
    assert_eq!(format.encode("東京 \\100").unwrap(), b"\x93\x8c\x8b\x9e \\100");
    let error = format.encode("SELECT '¥100'").unwrap_err();
    assert_eq!(error.message, "Shift_JIS has no letter ¥. Choose another encoding");
}

#[test]
fn writes_rows_as_html_and_xml() {
    let column = |name: &str, kind| Column { name: name.into(), type_name: String::new(), kind, origin: None };
    let result = ResultSet {
        columns: vec![column("id", ValueKind::Number), column("a \"b\"", ValueKind::Text)],
        rows: vec![
            vec![Value::Number("1".into()), Value::Text("x < y\n& z".into())],
            vec![Value::Number("2".into()), Value::Null],
        ],
        ..ResultSet::default()
    };
    let write = |format| export::to_string(&result, format, Engine::Sqlite, "sums").unwrap();
    assert_eq!(
        write(Format::Html),
        "<table>\n<thead>\n<tr><th>id</th><th>a &quot;b&quot;</th></tr>\n</thead>\n<tbody>\n\
         <tr><td class=\"number\">1</td><td>x &lt; y<br>&amp; z</td></tr>\n\
         <tr><td class=\"number\">2</td><td class=\"null\"></td></tr>\n</tbody>\n</table>\n"
    );
    assert_eq!(
        write(Format::Xml),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <resultset xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\n\
         \x20 <row>\n    <field name=\"id\">1</field>\n\
         \x20   <field name=\"a &quot;b&quot;\">x &lt; y&#10;&amp; z</field>\n  </row>\n\
         \x20 <row>\n    <field name=\"id\">2</field>\n\
         \x20   <field name=\"a &quot;b&quot;\" xsi:nil=\"true\"/>\n  </row>\n</resultset>\n"
    );
}

#[test]
fn rows_are_exported_as_the_user_wants_them() {
    let column = |name: &str, kind| Column { name: name.into(), type_name: String::new(), kind, origin: None };
    let result = ResultSet {
        columns: vec![column("id", ValueKind::Number), column("city", ValueKind::Text)],
        rows: vec![
            vec![Value::Number("7".into()), Value::Text("Oslo".into())],
            vec![Value::Number("8".into()), Value::Null],
        ],
        // The second page.
        offset: 500,
        ..ResultSet::default()
    };
    let plain = ExportOptions::default();
    let write = |format, options| {
        let table = Exported { options, ..Exported::from("cities") };
        export::to_string(&result, format, Engine::Sqlite, table).unwrap()
    };
    assert_eq!(write(Format::Csv, ExportOptions { column_names: false, ..plain }), "7,Oslo\n8,\n");
    let numbered = ExportOptions { row_numbers: true, ..plain };
    assert_eq!(write(Format::Csv, numbered), "#,id,city\n501,7,Oslo\n502,8,\n");
    let turned = ExportOptions { transposed: true, ..plain };
    assert_eq!(write(Format::Csv, turned), "id,7,8\ncity,Oslo,\n");
    let both = ExportOptions { transposed: true, ..numbered };
    assert_eq!(write(Format::Csv, both), "#,501,502\nid,7,8\ncity,Oslo,\n");

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("cities.xlsx");
    let table = Exported { options: both, ..Exported::from("cities") };
    let outcome = export::save(&result, &path, FileFormat::Excel, Engine::Sqlite, table).unwrap();
    assert_eq!(outcome, Outcome { count: 2, warning: None });
    let preview = Preview::read(&path, None).unwrap();
    assert_eq!(preview.fields, ["#", "501", "502"]);
}

#[test]
fn guesses_the_format_of_a_file() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("people.csv");
    // As Excel writes it on a Korean computer: "이름;도시" and "민수;서울".
    std::fs::write(&path, b"\xc0\xcc\xb8\xa7;\xb5\xb5\xbd\xc3\r\n\xb9\xce\xbc\xf6;\xbc\xad\xbf\xef\r\n").unwrap();
    let preview = Preview::read(&path, None).unwrap();
    assert_eq!(preview.fields, ["이름", "도시"]);
    assert_eq!(preview.records, [[Some("민수".to_owned()), Some("서울".to_owned())]]);
}

#[test]
fn remembers_statements_that_were_run() {
    let directory = tempfile::tempdir().unwrap();
    let store = ripgrip_db::Store::new(directory.path());
    let (source, dialect) = (Uuid::new_v4(), ripgrip_sql::Dialect::Postgres);
    let secrets = ["alter user a password 'secret'", "create subscription s connection 'host=b password=secret'"];
    for sql in ["select 1", "select\n2", secrets[0], secrets[1], "select 1"] {
        store.add_history(source, &[sql.to_owned()], dialect).unwrap();
    }
    let history = store.history(source).unwrap();
    assert_eq!(history.iter().map(|entry| entry.sql.as_str()).collect::<Vec<_>>(), ["select 1", "select\n2"]);
}

#[test]
fn remembers_data_sources_and_consoles() {
    let directory = tempfile::tempdir().unwrap();
    let store = ripgrip_db::Store::new(directory.path());
    let source = DataSource { name: "shop".into(), ..DataSource::new(Engine::Postgres) };
    store.save_sources(std::slice::from_ref(&source)).unwrap();
    assert_eq!(store.load_sources().unwrap(), std::slice::from_ref(&source));

    // File systems allow 255 bytes.
    let long =
        Console { source: DataSource::new(Engine::Sqlite).id, name: "n".repeat(250), database: None, schema: None };
    store.save_console(&long, "select 2").unwrap();
    assert_eq!(store.load_console(&long).unwrap(), "select 2");

    let console = store.new_console(source.id, Some("audit".into())).unwrap();
    store.save_console(&console, "select 1").unwrap();
    assert_eq!(store.load_console(&console).unwrap(), "select 1");
    let second = store.new_console(source.id, None).unwrap();
    assert_eq!(second.name, "console_1");
    assert_eq!(store.consoles(source.id).unwrap(), [console, second]);
}

/// Runs a statement that has to wait, and returns what the list of locks tells about it: who is in the way, and
/// the table.
async fn waits_for(
    own: &mut Session,
    mut other: Session,
    sql: String,
) -> (tokio::task::JoinHandle<()>, [Option<String>; 2]) {
    let waiting = tokio::spawn({
        let sql = sql.clone();
        async move { _ = run(&mut other, &sql).await }
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let locks = own.status().await.unwrap().lists.remove(1).rows.unwrap();
        if let Some(row) = locks.rows.iter().find(|row| row.iter().any(|value| value.display() == Some(sql.clone()))) {
            return (waiting, [row[1].display(), row[3].display()]);
        }
        assert!(Instant::now() < deadline, "{locks:?}");
    }
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn mysql_lists_who_waits_for_a_prepared_transaction() {
    for server in [Server::Mysql, Server::Mariadb] {
        let fixture = Fixture::new(server).await;
        let (mut own, mut first) = (fixture.shop().await, fixture.session().await);
        let mark = fixture.mark();
        for sql in ["XA START", "DELETE FROM customers", "XA END", "XA PREPARE"] {
            let name = if sql.starts_with("XA") { format!(" '{mark}'") } else { String::new() };
            run(&mut first, &format!("{sql}{name}")).await;
        }
        drop(first);
        let update = "UPDATE customers SET notes = 'b' WHERE id = 1".to_owned();
        let (waiting, [blocked_by, table]) = waits_for(&mut own, fixture.session().await, update).await;
        assert_eq!(blocked_by.as_deref(), Some("prepared transaction"));
        assert_eq!(table, Some(format!("{}.customers", fixture.schema)));
        run(&mut own, &format!("XA ROLLBACK '{mark}'")).await;
        waiting.await.unwrap();
    }
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn mysql_lists_who_waits_for_a_named_lock() {
    for server in [Server::Mysql, Server::Mariadb] {
        let fixture = Fixture::new(server).await;
        let (mut own, mut first) = (fixture.session().await, fixture.session().await);
        let lock = |seconds: u32| format!("SELECT GET_LOCK('{}', {seconds})", fixture.mark());
        run(&mut first, &lock(1)).await;
        let (waiting, [_, name]) = waits_for(&mut own, fixture.session().await, lock(10)).await;
        // MariaDB only knows that it waits.
        assert_eq!(name.as_deref(), (server == Server::Mysql).then_some(fixture.mark()));
        drop(first);
        waiting.await.unwrap();
    }
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn mysql_writes_all_rows_of_a_query_to_a_file() {
    let fixture = Fixture::new(Server::Mariadb).await;
    let mut session = fixture.shop().await;
    let path = format!("/tmp/{}", fixture.schema);
    let page = Window::first(1);
    session.query(&format!("SELECT email FROM customers INTO OUTFILE '{path}'"), page).await.unwrap();
    let written = rows(&mut session, &format!("SELECT CONVERT(LOAD_FILE('{path}') USING utf8mb4)")).await;
    assert_eq!(written, [[Some("ada@example.com\nbob@example.com\n".into())]]);
}

/// An address that leads to another server each time, like the one for all readers of a cluster.
/// Every second connection ends at MariaDB, and the others at MySQL.
async fn address_of_several_servers() -> u16 {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        for server in [53306, 53307].into_iter().cycle() {
            let (mut client, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut server = tokio::net::TcpStream::connect(("127.0.0.1", server)).await.unwrap();
                let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
            });
        }
    });
    port
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn works_behind_an_address_of_several_servers() {
    let mysql = Fixture::new(Server::Mysql).await;
    run(&mut mysql.session().await, "CREATE TABLE numbers (n INT, text CHAR(200))").await;
    let fill = "INSERT INTO numbers WITH RECURSIVE c AS (SELECT 1 n UNION ALL SELECT n + 1 FROM c WHERE n < 1000)
                SELECT a.n, REPEAT('x', 200) FROM c a, c b WHERE b.n <= 100";
    run(&mut mysql.session().await, fill).await;

    let mariadb = DataSource { port: 53307, database: String::new(), ..mysql.source.clone() };
    run(&mut connect(&mariadb).await, &format!("CREATE DATABASE {}", mysql.schema)).await;

    let port = address_of_several_servers().await;
    let mut session = connect(&DataSource { port, ..mysql.source.clone() }).await;
    for sql in ["SELECT * FROM numbers", "SELECT * FROM numbers LIMIT 90000", "SELECT * FROM numbers LIMIT 90000"] {
        let (results, _) = session.query(sql, Window::first(10)).await.unwrap();
        assert_eq!((results[0].rows.len(), results[0].has_more), (10, true));
    }

    let canceller = session.canceller();
    let running = tokio::spawn(async move { session.query("SELECT SLEEP(60) FROM numbers", Window::ALL).await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    canceller.cancel().await.unwrap();
    assert_eq!(running.await.unwrap().unwrap_err().kind, ErrorKind::Cancelled);
}

/// The address of a server that is far away, so each of its answers takes a while.
async fn address_of_a_far_server(port: u16) -> u16 {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let far = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (client, _) = listener.accept().await.unwrap();
            let server = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            let ((mut asks, mut hears), (mut answers, mut takes)) = (client.into_split(), server.into_split());
            tokio::spawn(async move { tokio::io::copy(&mut asks, &mut takes).await });
            tokio::spawn(async move {
                let mut answer = [0; 8192];
                while let Ok(length @ 1..) = answers.read(&mut answer).await {
                    tokio::time::sleep(Duration::from_millis(400)).await;
                    hears.write_all(&answer[..length]).await.unwrap();
                }
            });
        }
    });
    far
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn a_statement_stops_before_its_server_has_begun_to_run_it() {
    let fixture = Fixture::new(Server::Postgres).await;
    let port = address_of_a_far_server(fixture.source.port).await;
    let mut session = connect(&DataSource { port, tls: TlsMode::Disable, ..fixture.source.clone() }).await;
    let canceller = session.canceller();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        canceller.cancel().await.unwrap();
    });
    let started = Instant::now();
    let error = session.query("SELECT pg_sleep(20)", Window::ALL).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Cancelled, "{error}");
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(rows(&mut session, "SELECT 1").await, [[Some("1".into())]]);
}

/// The connection to this one ends while the server commits.
async fn address_that_is_lost_at_the_commit(port: u16) -> u16 {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let lossy = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (client, _) = listener.accept().await.unwrap();
        let server = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let ((mut asks, mut hears), (mut answers, mut takes)) = (client.into_split(), server.into_split());
        let answering = tokio::spawn(async move { tokio::io::copy(&mut answers, &mut hears).await });
        let mut question = [0; 8192];
        while let Ok(length @ 1..) = asks.read(&mut question).await {
            let is_commit = question[..length].windows(6).any(|part| part == b"COMMIT");
            if is_commit {
                answering.abort();
            }
            takes.write_all(&question[..length]).await.unwrap();
            if is_commit {
                return;
            }
        }
    });
    lossy
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn a_submit_without_an_answer_says_that_it_may_be_saved() {
    let fixture = Fixture::new(Server::Postgres).await;
    let mut direct = fixture.session().await;
    run(&mut direct, "CREATE TABLE a (v text)").await;
    let port = address_that_is_lost_at_the_commit(fixture.source.port).await;
    let mut session = connect(&DataSource { port, tls: TlsMode::Disable, ..fixture.source.clone() }).await;
    let insert = format!("INSERT INTO {}.a VALUES ('new')", fixture.schema);
    let error = apply(&mut session, &[insert]).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Connection);
    let hint = "The changes may already be saved. Reload before you try again.";
    assert_eq!(error.message.lines().last(), Some(hint));

    let port = address_that_is_lost_at_the_commit(fixture.source.port).await;
    let mut session = connect(&DataSource { port, tls: TlsMode::Disable, ..fixture.source.clone() }).await;
    session.set_manual(true).await.unwrap();
    run(&mut session, &format!("INSERT INTO {}.a VALUES ('new')", fixture.schema)).await;
    let error = session.commit().await.unwrap_err();
    assert_eq!(error.message.lines().last(), Some(hint));
}

#[tokio::test]
#[ignore = "needs docker compose up"]
async fn a_transaction_goes_on_after_a_long_read_was_stopped() {
    let fixture = Fixture::new(Server::Postgres).await;
    let port = address_of_a_far_server(fixture.source.port).await;
    let mut session = connect(&DataSource { port, tls: TlsMode::Disable, ..fixture.source.clone() }).await;
    session.set_manual(true).await.unwrap();
    run(&mut session, "CREATE TABLE kept (id int)").await;
    let canceller = session.canceller();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(2700)).await;
        canceller.cancel().await.unwrap();
    });
    let error = session.query("SELECT generate_series(1, 50000)", Window::ALL).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Cancelled, "{error}");
    assert_eq!(rows(&mut session, "SELECT count(*) FROM kept").await, [[Some("0".into())]]);
}

/// Another table can have the name of one in the loaded structure. Its rows are not those of that one, so an edit
/// must not reach it, least of all from another session.
#[tokio::test]
#[ignore = "needs docker compose up"]
async fn a_result_of_another_table_with_the_same_name_cannot_be_edited() {
    for server in [Server::Mssql, Server::Cockroach, Server::Mysql, Server::Mariadb] {
        let (home, other) = (Fixture::new(server).await, Fixture::new(server).await);
        let mut session = home.shop().await;
        other.shop().await;
        let sql = match server {
            Server::Cockroach => {
                let schema = format!("{}.{}", other.source.database, home.schema);
                run(&mut session, &format!("CREATE SCHEMA {schema}")).await;
                run(&mut session, &format!("CREATE TABLE {schema}.customers (id INT PRIMARY KEY, notes TEXT)")).await;
                format!("SELECT * FROM {}.customers", home.schema)
            }
            _ => "SELECT * FROM customers".to_owned(),
        };
        let catalog = session.introspect().await.unwrap();
        let is_home = async |session: &mut Session| {
            let (results, _) = session.query(&sql, Window::ALL).await.unwrap();
            edit::query_target(&sql, &results[0], server.engine(), &catalog).is_some()
        };
        let edited = |table: &str| [format!("UPDATE {table} SET notes = 'edited' WHERE id = 1")];
        assert!(is_home(&mut session).await);
        run(&mut session, &format!("USE {}", other.source.database)).await;
        assert!(!is_home(&mut session).await);
        if matches!(server, Server::Mssql | Server::Cockroach) {
            let error = apply(&mut session, &edited(&format!("{}.customers", home.schema))).await.unwrap_err();
            assert_eq!(error.message, "The session is in another database now, so nothing was changed");
        }
        run(&mut session, &format!("USE {}", home.source.database)).await;
        assert!(is_home(&mut session).await);
        if matches!(server, Server::Mysql | Server::Mariadb) {
            run(&mut session, "CREATE TEMPORARY TABLE IF NOT EXISTS `customers` (id INT PRIMARY KEY, notes TEXT)")
                .await;
            assert!(!is_home(&mut session).await);
            // Rows that were read before could still be on the screen.
            let error = apply(&mut session, &edited(&format!("`{}`.`customers`", home.schema))).await.unwrap_err();
            assert_eq!(error.message, "A temporary table hides customers here, so nothing was changed");
        }
    }
}

#[tokio::test]
#[ignore = "needs the servers of compose.yaml"]
async fn a_session_enters_a_schema_and_goes_back() {
    for server in [Server::Postgres, Server::Cockroach, Server::Mysql, Server::Mariadb] {
        let (home, other) = (Fixture::new(server).await, Fixture::new(server).await);
        let mut session = connect(&home.source).await;
        let start = session.current_schema().await.unwrap();
        if server.engine().is_postgres_like() {
            run(&mut session, &format!("CREATE SCHEMA IF NOT EXISTS {}", other.schema)).await;
        }
        session.enter_schema(Some(&other.schema)).await.unwrap();
        assert_eq!(session.current_schema().await.unwrap().as_deref(), Some(&*other.schema), "{server:?}");
        // Another connection can do the same, so nothing is lost with this one.
        assert!(session.is_replaceable(), "{server:?}");
        session.enter_schema(None).await.unwrap();
        assert_eq!(session.current_schema().await.unwrap(), start, "{server:?}");
    }
}

#[tokio::test]
#[ignore = "needs the servers of compose.yaml"]
async fn edits_go_to_the_database_that_the_startup_sql_chooses() {
    for server in [Server::Mssql, Server::Cockroach] {
        let (home, other) = (Fixture::new(server).await, Fixture::new(server).await);
        other.shop().await;
        let startup = format!("USE {}", other.source.database);
        let source = DataSource { database: home.source.database.clone(), startup, ..other.source.clone() };
        let mut session = connect(&source).await;
        let catalog = session.introspect().await.unwrap();
        let sql = format!("SELECT * FROM {}.customers", other.schema);
        let (results, _) = session.query(&sql, Window::ALL).await.unwrap();
        assert!(edit::query_target(&sql, &results[0], server.engine(), &catalog).is_some(), "{server:?}");
        apply(&mut session, &[format!("UPDATE {}.customers SET notes = 'edited' WHERE id = 1", other.schema)])
            .await
            .unwrap();

        // The other databases of the server have the same startup SQL, but the user has chosen each of them.
        let mut session = connect(&source.for_database(&home.source.database)).await;
        let current = if server == Server::Mssql { "SELECT DB_NAME()" } else { "SELECT current_database()" };
        assert_eq!(rows(&mut session, current).await, [[Some(home.source.database.clone())]]);
    }
}

#[tokio::test]
#[ignore = "needs the servers of compose.yaml"]
async fn edits_are_saved_as_typed_under_the_settings_of_the_user() {
    let no_escapes = ("SET sql_mode = 'NO_BACKSLASH_ESCAPES'", "varchar(50)", r"C:\new", r"SELECT '\\'", r"\\");
    let old_strings = ("SET standard_conforming_strings = off", "text", r"C:\new", r"SELECT '\\'", r"\");
    let british = "SELECT CONVERT(varchar(10), CAST('03/02/2024' AS datetime), 120)";
    for (server, (startup, type_name, typed, own, answer)) in [
        (Server::Mysql, no_escapes),
        (Server::Mariadb, no_escapes),
        (Server::Postgres, old_strings),
        (Server::Mssql, ("SET LANGUAGE British", "datetime", "2024-02-03 12:34:56.997", british, "2024-02-03")),
    ] {
        let fixture = Fixture::new(server).await;
        let mut session = fixture.session().await;
        run(&mut session, startup).await;
        run(&mut session, &format!("CREATE TABLE a (v {type_name})")).await;
        let catalog = session.introspect().await.unwrap();
        let columns = &catalog.table(Some(&fixture.schema), "a").unwrap().1.columns;
        let target = EditTarget { engine: server.engine(), schema: fixture.schema.clone(), table: "a".into() };
        let value = Value::Text(typed.into());
        let values = vec![("v".into(), NewValue::Value(value.clone()))];
        let insert = RowChange::Insert { values: values.clone(), sets_identity: false };
        // Without a key, the values find the row.
        let update = RowChange::Update { key: RowKey::new(columns.iter().zip([&value])), set: values };
        apply(&mut session, &[insert.to_sql(&target), update.to_sql(&target)]).await.unwrap();
        assert_eq!(rows(&mut session, "SELECT v FROM a").await, [[Some(typed.to_owned())]], "{server:?}");
        assert_eq!(rows(&mut session, own).await, [[Some(answer.to_owned())]], "{server:?}");
    }
}

#[tokio::test]
#[ignore = "needs the servers of compose.yaml"]
async fn copied_inserts_keep_their_dates_for_a_british_login() {
    let fixture = Fixture::new(Server::Mssql).await;
    let mut session = fixture.session().await;
    run(&mut session, "SET LANGUAGE British").await;
    run(&mut session, "CREATE TABLE a (v datetime, w smalldatetime)").await;
    run(&mut session, "INSERT INTO a VALUES ('2024-02-03T10:00:00', '2024-02-03T10:00:00')").await;
    let shown = session.query("SELECT * FROM a", Window::ALL).await.unwrap().0.remove(0);
    let inserts = export::to_string(&shown, Format::SqlInserts, Engine::SqlServer, "a").unwrap();
    run(&mut session, "DELETE FROM a").await;
    run(&mut session, &inserts).await;
    assert_eq!(session.query("SELECT * FROM a", Window::ALL).await.unwrap().0[0].rows, shown.rows, "{inserts}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the servers of compose.yaml"]
async fn an_error_tells_that_it_has_undone_the_open_transaction() {
    let ending = "\nThe open transaction was undone.";
    let fixture = Fixture::new(Server::Sqlite).await;
    let mut session = fixture.session().await;
    run(&mut session, "CREATE TABLE a (n INT)").await;
    run(
        &mut session,
        "CREATE TRIGGER t BEFORE INSERT ON a WHEN new.n < 0 BEGIN SELECT RAISE(ROLLBACK, 'too small'); END",
    )
    .await;
    session.set_manual(true).await.unwrap();
    run(&mut session, "INSERT INTO a VALUES (1)").await;
    let error = session.query("INSERT INTO a VALUES (-1)", Window::ALL).await.unwrap_err();
    assert_eq!((error.message, session.in_transaction()), (format!("too small{ending}"), false));

    let fixture = Fixture::new(Server::Mysql).await;
    let (mut session, mut other) = (fixture.session().await, fixture.session().await);
    run(&mut session, "CREATE TABLE a (id INT PRIMARY KEY, n INT)").await;
    run(&mut session, "INSERT INTO a VALUES (1, 0), (2, 0), (3, 0)").await;
    let directory = tempfile::tempdir().unwrap();
    let catalog = Arc::new(session.introspect().await.unwrap());
    let keeper = Keeper::new(Store::new(directory.path()), fixture.source.clone(), Some(catalog));
    session.set_manual(true).await.unwrap();
    other.set_manual(true).await.unwrap();
    run(&mut session, "UPDATE a SET n = 1 WHERE id = 1").await;
    // The server stops the one that has changed less.
    run(&mut other, "UPDATE a SET n = 2 WHERE id > 1").await;
    let update = async |session: &mut Session, id| {
        let statements = vec![format!("UPDATE a SET n = 3 WHERE id = {id}")];
        session.submit(&Edits { statements, over: None }, Some(&keeper)).await
    };
    let (stopped, done) = tokio::join!(update(&mut session, 2), update(&mut other, 1));
    let error = stopped.unwrap_err();
    assert!(done.is_ok() && error.message.ends_with(ending), "{error}");
    assert!(!session.in_transaction());

    // The app has a transaction of its own to read the old rows, which is none of the user.
    let fixture = Fixture::new(Server::Mssql).await;
    let mut session = fixture.session().await;
    run(&mut session, "CREATE TABLE a (id INT PRIMARY KEY, n INT)").await;
    run(&mut session, "INSERT INTO a VALUES (1, 0)").await;
    let catalog = Arc::new(session.introspect().await.unwrap());
    let keeper = Keeper::new(Store::new(directory.path()), fixture.source.clone(), Some(catalog));
    let wrong = "UPDATE a SET n = 'x' WHERE id = 1";
    let error = session.query_keeping(wrong, Window::ALL, &keeper).await.unwrap_err();
    assert!(!error.message.contains(ending), "{error}");
}

#[tokio::test]
#[ignore = "needs the servers of compose.yaml"]
async fn a_script_stops_where_a_batch_should_be_repeated() {
    let fixture = Fixture::new(Server::Mssql).await;
    let mut session = fixture.session().await;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("fill.sql");
    std::fs::write(&path, "CREATE TABLE a (n INT)\nGO\nINSERT INTO a VALUES (1)\nGO 3\nDROP TABLE a\n").unwrap();
    let script = Script { paths: vec![path], schema: Some(fixture.schema.clone()), keep_going: false };
    let error = session.run_script(&script, |_| true).await.unwrap_err();
    assert!(error.message.starts_with("Line 4: GO cannot run a batch more than once here"), "{error}");
    assert_eq!(rows(&mut session, "SELECT count(*) FROM a").await, [[Some("1".to_owned())]]);
}
