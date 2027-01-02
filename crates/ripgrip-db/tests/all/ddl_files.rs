//! SQL files as a data source. `engines.rs` compares them with what the servers make of the same files.

use std::path::Path;

use ripgrip_db::{
    Credentials, DataSource, DbObject, Engine, ForeignKey, ObjectKind, Session, TableKind, Tunnels,
    compare::Comparison,
    ddl_files::{changes, read},
    structure::Kind,
};

fn folder(files: &[(&str, &str)]) -> (tempfile::TempDir, DataSource) {
    let folder = tempfile::tempdir().unwrap();
    for (name, text) in files {
        std::fs::write(folder.path().join(name), text).unwrap();
    }
    let source = DataSource { files: vec![folder.path().to_owned()], ..DataSource::new(Engine::Postgres) };
    (folder, source)
}

async fn session(source: &DataSource) -> Session {
    Session::connect(source, &Credentials::default(), &Tunnels::default()).await.unwrap()
}

fn text(folder: &Path, name: &str) -> String {
    std::fs::read_to_string(folder.join(name)).unwrap()
}

#[tokio::test]
async fn migrations_build_on_each_other() {
    let (_folder, source) = folder(&[
        ("V1__start.sql", "create table people (id int primary key, mail text, age int);\ncreate table old (id int);"),
        ("V2__names.sql", "alter table people rename mail to email;\nalter table people rename to customers;"),
        ("V10__more.sql", "alter table customers drop age, add level int default 1;\ndrop table old;"),
    ]);
    let model = read(&source).await.unwrap();
    let schema = &model.catalog.schemas[0];
    let tables: Vec<_> = schema.tables.iter().map(|table| &*table.name).collect();
    let columns: Vec<_> = schema.tables[0].columns.iter().map(|info| &*info.name).collect();
    assert_eq!((&*schema.name, tables, columns), ("public", vec!["customers"], vec!["id", "email", "level"]));
    let spots = model.spots("public", Kind::Table, "customers", "");
    let names: Vec<_> = spots.iter().map(|spot| spot.file.file_name().unwrap().to_str().unwrap()).collect();
    assert_eq!(names, ["V1__start.sql", "V2__names.sql", "V2__names.sql", "V10__more.sql"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn migrations_with_a_way_back_only_go_forward() {
    let goose = "-- +goose Up\nCREATE TABLE users (id int);\n\n-- +goose Down\nDROP TABLE users;\n";
    let dbmate = "-- migrate:up\nALTER TABLE users ADD name text;\n-- migrate:down\nALTER TABLE users DROP name;\n";
    for engine in [Engine::Postgres, Engine::Sqlite] {
        let (_folder, source) = folder(&[("001_users.sql", goose), ("002_names.sql", dbmate)]);
        let model = read(&DataSource { engine, ..source }).await.unwrap();
        let (_, users) = model.catalog.table(None, "users").unwrap();
        let columns: Vec<_> = users.columns.iter().map(|info| &*info.name).collect();
        assert_eq!((columns, &model.problems), (vec!["id", "name"], &Vec::new()));
    }
}

#[tokio::test]
async fn foreign_keys_follow_the_columns_of_their_tables() {
    let (_folder, source) = folder(&[(
        "shop.sql",
        "create table customers (id int primary key, code int, region_code int);
         create table regions (code int primary key);
         create table orders (id int primary key, customer_id int);
         alter table orders add constraint orders_of foreign key (customer_id) references customers (id);
         alter table customers add constraint region foreign key (region_code) references regions (code);
         alter table orders rename column id to number;
         alter table customers rename column id to customer_id;
         alter table customers drop column code;",
    )]);
    let model = read(&source).await.unwrap();
    let keys = |table: &str| {
        let (_, table) = model.catalog.table(None, table).unwrap();
        let key = |key: &ForeignKey| format!("{:?} {} {:?}", key.columns, key.target_table, key.target_columns);
        table.foreign_keys.iter().map(key).collect::<Vec<_>>().join("\n")
    };
    assert_eq!(keys("orders"), r#"["customer_id"] customers ["customer_id"]"#);
    assert_eq!(keys("customers"), r#"["region_code"] regions ["code"]"#);
}

#[tokio::test]
async fn reads_what_pg_dump_writes() {
    let dump = "\\restrict abc
SET statement_timeout = 0;
SELECT pg_catalog.set_config('search_path', '', false);
CREATE SCHEMA shop;
CREATE TABLE shop.orders (id integer NOT NULL, note text);
ALTER TABLE shop.orders OWNER TO postgres;
CREATE SEQUENCE shop.orders_id_seq AS integer START WITH 1 INCREMENT BY 1 NO MINVALUE NO MAXVALUE CACHE 1;
ALTER SEQUENCE shop.orders_id_seq OWNED BY shop.orders.id;
ALTER TABLE ONLY shop.orders ALTER COLUMN id SET DEFAULT nextval('shop.orders_id_seq'::regclass);
COPY shop.orders (id, note) FROM stdin;
1\tit's; 'fine
\\.
ALTER TABLE ONLY shop.orders ADD CONSTRAINT orders_pkey PRIMARY KEY (id);
CREATE VIEW shop.notes AS SELECT orders.id, orders.note AS text FROM shop.orders;
\\unrestrict abc
";
    let (_folder, source) = folder(&[("dump.sql", dump)]);
    let mut session = session(&source).await;
    let catalog = session.introspect().await.unwrap();
    let (_, orders) = catalog.table(Some("shop"), "orders").unwrap();
    assert!(orders.columns[0].primary_key && orders.columns[0].default.as_ref().unwrap().contains("orders_id_seq"));
    let (_, view) = catalog.table(Some("shop"), "notes").unwrap();
    let columns: Vec<_> = view.columns.iter().map(|info| (&*info.name, &*info.type_name)).collect();
    assert_eq!(columns, [("id", "integer"), ("text", "text")]);
    let object = DbObject { schema: "shop".into(), name: "notes".into(), kind: ObjectKind::Table(TableKind::View) };
    assert!(session.ddl(&object).await.unwrap().starts_with("CREATE VIEW shop.notes AS SELECT orders.id"));
}

#[tokio::test]
async fn a_change_only_touches_its_statements() {
    let shop = "-- The shop.
create table a (id serial primary key); -- first

create table b (id int);
create index b_id on b (id);

create table c (id int);
";
    let (own, source) = folder(&[("shop.sql", shop)]);
    let wanted = "create table a (id serial primary key);
create table c (id bigint);
create table d (id bigserial primary key, a_id int references a);
create type mood as enum ('ok');";
    let (_other, model) = folder(&[("wanted.sql", wanted)]);
    let structure = async |source: &DataSource| session(source).await.structure("public").await.unwrap();
    let comparison = Comparison::new(structure(&model).await, structure(&source).await);
    for change in changes(&source, &read(&source).await.unwrap(), &comparison, |_| true).unwrap() {
        change.write().unwrap();
    }
    let changed = "-- The shop.
create table a (id serial primary key); -- first

CREATE TABLE c (
    id bigint
);
";
    assert_eq!(text(own.path(), "shop.sql"), changed);
    assert_eq!(text(own.path(), "public/types/mood.sql"), "CREATE TYPE mood as enum ('ok');\n");
    let table = text(own.path(), "public/tables/d.sql");
    assert!(table.contains("    id bigserial,\n") && table.contains("REFERENCES a"), "{table}");
    assert_eq!(Comparison::new(structure(&model).await, structure(&source).await).differences, []);
}

#[tokio::test]
async fn reads_the_columns_of_clickhouse() {
    let (_folder, source) = folder(&[(
        "events.sql",
        "CREATE DATABASE shop;
        CREATE TABLE shop.events (
            at DateTime64(3) CODEC(Delta, ZSTD), who Nullable(UInt32), secret String EPHEMERAL,
            city LowCardinality(String) DEFAULT 'Seoul' COMMENT 'where', loud String MATERIALIZED upper(city),
            INDEX by_who who TYPE minmax GRANULARITY 4
        ) ENGINE = ReplacingMergeTree(at) PARTITION BY toYYYYMM(at) ORDER BY at TTL toDateTime(at) + INTERVAL 1 MONTH;
        ALTER TABLE shop.events ADD COLUMN IF NOT EXISTS points Int8 NULL AFTER who;",
    )]);
    let source = DataSource { engine: Engine::ClickHouse, ..source };
    let model = read(&source).await.unwrap();
    let table = model.catalog.table(Some("shop"), "events").unwrap().1;
    let columns: Vec<_> = table
        .columns
        .iter()
        .map(|info| (&*info.name, &*info.type_name, info.not_null, info.default.as_deref(), info.generated))
        .collect();
    assert_eq!(
        columns,
        [
            ("at", "DateTime64(3)", true, None, false),
            ("who", "Nullable(UInt32)", false, None, false),
            ("points", "Nullable(Int8)", false, None, false),
            ("city", "LowCardinality(String)", true, Some("'Seoul'"), false),
            ("loud", "String", true, None, true),
        ]
    );
    assert_eq!(table.columns[3].comment.as_deref(), Some("where"));
}

#[tokio::test]
async fn reads_what_oracle_exports() {
    let export = r#"
  CREATE TABLE "SHOP"."ORDERS"
   (	"ID" NUMBER(10,0) GENERATED BY DEFAULT AS IDENTITY MINVALUE 1 INCREMENT BY 1 NOCYCLE  NOT NULL ENABLE,
	"STATE" VARCHAR2(12 BYTE) DEFAULT ON NULL 'new' NOT NULL ENABLE,
	"PLACED" TIMESTAMP (3) WITH TIME ZONE,
	"SECRET" NUMBER INVISIBLE,
	 CONSTRAINT "ORDERS_PK" PRIMARY KEY ("ID")
  USING INDEX PCTFREE 10 STORAGE(INITIAL 65536) TABLESPACE "USERS"  ENABLE
   ) SEGMENT CREATION IMMEDIATE PCTFREE 10 NOCOMPRESS LOGGING TABLESPACE "USERS" ;
  CREATE UNIQUE INDEX "SHOP"."ORDERS_PK" ON "SHOP"."ORDERS" ("ID") TABLESPACE "USERS" ;
  CREATE OR REPLACE FORCE EDITIONABLE VIEW "SHOP"."NEW_ORDERS" ("ID") AS
  select id from orders where state = 'new';
  CREATE OR REPLACE EDITIONABLE PROCEDURE "SHOP"."TIDY" is begin delete orders; end;
/
alter session set current_schema = shop;
alter table orders modify (state varchar2(20), placed not null);
alter table orders drop ("#;
    let (_folder, source) = folder(&[("export.sql", export)]);
    let source = DataSource { engine: Engine::Oracle, database: "SHOP".into(), ..source };
    let structure = session(&source).await.structure("SHOP").await.unwrap();
    let sql: Vec<&str> = structure.objects.iter().map(|object| object.sql.as_str()).collect();
    assert_eq!(
        sql,
        [
            "CREATE TABLE ORDERS (
    \"ID\" NUMBER(10,0) GENERATED BY DEFAULT AS IDENTITY MINVALUE 1 INCREMENT BY 1 NOCYCLE NOT NULL ENABLE,
    STATE VARCHAR2(20) DEFAULT ON NULL 'new' NOT NULL,
    PLACED TIMESTAMP(3) WITH TIME ZONE NOT NULL,
    CONSTRAINT ORDERS_PK PRIMARY KEY (\"ID\")
)",
            "CREATE OR REPLACE PROCEDURE TIDY is begin delete orders; end;",
            "CREATE VIEW NEW_ORDERS (\"ID\") AS
  select id from orders where state = 'new'",
        ]
    );
}
