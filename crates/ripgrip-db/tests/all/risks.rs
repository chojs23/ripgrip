//! What a change of the structure does to a table and to those who work with it. None of this needs a server.
//!
//! What blocks whom is as measured on PostgreSQL 18, MySQL 8.4 and SQL Server 2022.

use ripgrip_db::{
    Catalog, ColumnInfo, Engine, ForeignKey, Schema, Table, TableKind,
    risks::{Sizes, lines, risks},
};

fn catalog(engine: Engine) -> Catalog {
    let column = |name: &str, type_name: &str, not_null| ColumnInfo {
        name: name.into(),
        type_name: type_name.into(),
        not_null,
        ..ColumnInfo::default()
    };
    let (code, total) = match engine {
        Engine::Postgres => ("character varying(10)", "numeric(8,2)"),
        _ => ("varchar(10)", "decimal(8,2)"),
    };
    let columns = vec![
        column("id", "int", true),
        column("customer", "int", false),
        column("code", code, false),
        column("total", total, false),
        column("state", "enum('new','paid')", false),
    ];
    let table = Table {
        name: "orders".into(),
        kind: TableKind::Table,
        comment: None,
        columns,
        indexes: Vec::new(),
        foreign_keys: Vec::new(),
        checks: Vec::new(),
        virtual_keys: Vec::new(),
        sorted_by: None,
        is_brief: false,
    };
    let schema = Schema { name: "shop".into(), tables: vec![table], ..Schema::default() };
    Catalog { schemas: vec![schema], default_schema: Some("shop".into()), ..Catalog::default() }
}

/// What the user reads about a table of an unknown size.
#[track_caller]
fn assert_said(engine: Engine, cases: &[(&str, &[&str])]) {
    let catalog = catalog(engine);
    for (sql, expected) in cases {
        let found = lines(&risks([*sql], engine, Some(&catalog)), &Sizes::default());
        let found: Vec<_> = found.iter().map(|line| line.message.as_str()).collect();
        assert_eq!(found, *expected, "{engine:?}: {sql}");
    }
}

#[test]
fn knows_what_loses_data() {
    let cases: [(&str, &[&str]); 9] = [
        (
            "DROP TABLE IF EXISTS orders, shop.items",
            &["Drops orders with all its rows.", "Drops shop.items with all its rows."],
        ),
        ("TRUNCATE TABLE orders", &["Removes all rows from orders."]),
        ("ALTER TABLE orders DROP COLUMN total", &["All values of column total of orders are lost."]),
        ("DROP SCHEMA shop", &["Drops everything in schema shop."]),
        ("DROP DATABASE IF EXISTS shop", &["Drops everything in database shop."]),
        ("DROP OWNED BY clerk", &["Drops everything that role clerk owns."]),
        (
            "ALTER TABLE orders RENAME TO old; ALTER TABLE draft RENAME TO orders; DROP TABLE old",
            &["Drops orders with all its rows."],
        ),
        // Nobody else knows a table that this script has made.
        ("CREATE TABLE draft (id INT); DROP TABLE draft", &[]),
        ("DROP VIEW big_orders; DROP INDEX orders_total", &[]),
    ];
    for engine in [Engine::Postgres, Engine::Mysql, Engine::SqlServer, Engine::Sqlite, Engine::Cockroach] {
        assert_said(engine, &cases);
    }
    assert_said(
        Engine::Mysql,
        &[
            ("ALTER TABLE orders DROP total, DROP INDEX i", &["All values of column total of orders are lost."]),
            (
                "ALTER TABLE orders DROP PARTITION p1, p2",
                &["All rows of partition p1 of orders are lost.", "All rows of partition p2 of orders are lost."],
            ),
            ("ALTER TABLE orders TRUNCATE PARTITION ALL", &["Removes all rows from orders."]),
            ("ALTER TABLE orders DISCARD TABLESPACE", &["Removes all rows from orders."]),
            ("DROP TABLES orders", &["Drops orders with all its rows."]),
        ],
    );
    assert_said(
        Engine::SqlServer,
        &[
            (
                "ALTER TABLE orders DROP CONSTRAINT c, COLUMN total, state",
                &["All values of column total of orders are lost.", "All values of column state of orders are lost."],
            ),
            ("DROP TABLE #draft", &[]),
            ("IF OBJECT_ID('orders') IS NOT NULL DROP TABLE orders", &["Drops orders with all its rows."]),
            ("SET NOCOUNT ON\nTRUNCATE TABLE orders", &["Removes all rows from orders."]),
            ("CREATE PROCEDURE clean AS DROP TABLE orders", &[]),
        ],
    );
}

#[test]
fn knows_what_keeps_others_waiting() {
    const INDEX: &[&str] = &["Nobody can write to orders while the index is built."];
    const INDEX_ALONE: &[&str] = &["Nobody can read or write orders while the index is built."];
    const CHECK: &[&str] = &["Nobody can write to orders while its rows are checked."];
    const CHECK_ALONE: &[&str] = &["Nobody can read or write orders while its rows are checked."];
    const REWRITE: &[&str] = &["Nobody can write to orders while all its rows are written again."];
    const REWRITE_ALONE: &[&str] = &["Nobody can read or write orders while all its rows are written again."];

    assert_said(
        Engine::Postgres,
        &[
            ("CREATE INDEX i ON orders (customer)", INDEX),
            ("CREATE INDEX CONCURRENTLY i ON orders (customer)", &[]),
            ("ALTER TABLE orders ADD FOREIGN KEY (customer) REFERENCES customers", CHECK),
            ("ALTER TABLE orders ADD FOREIGN KEY (customer) REFERENCES customers NOT VALID", &[]),
            ("ALTER TABLE orders ADD CONSTRAINT c CHECK (id > 0)", CHECK_ALONE),
            ("ALTER TABLE orders ADD PRIMARY KEY (id)", INDEX_ALONE),
            ("ALTER TABLE orders ADD PRIMARY KEY USING INDEX i", &[]),
            ("ALTER TABLE orders ALTER customer SET NOT NULL", CHECK_ALONE),
            ("ALTER TABLE orders ALTER id SET NOT NULL", &[]),
            ("ALTER TABLE orders ALTER COLUMN customer TYPE bigint", REWRITE_ALONE),
            ("ALTER TABLE orders ALTER COLUMN code TYPE varchar(20)", &[]),
            ("ALTER TABLE orders ALTER COLUMN code TYPE text", &[]),
            ("ALTER TABLE orders ALTER COLUMN code TYPE varchar(5)", REWRITE_ALONE),
            ("ALTER TABLE orders ALTER COLUMN total TYPE numeric(12, 2)", &[]),
            ("ALTER TABLE orders ALTER COLUMN total TYPE numeric(12, 3)", REWRITE_ALONE),
            ("ALTER TABLE orders ADD COLUMN paid int NOT NULL DEFAULT 5", &[]),
            ("ALTER TABLE orders ADD COLUMN added timestamptz DEFAULT now()", &[]),
            ("ALTER TABLE orders ADD COLUMN key uuid DEFAULT gen_random_uuid()", REWRITE_ALONE),
            ("ALTER TABLE orders ADD COLUMN number serial", REWRITE_ALONE),
            ("VACUUM orders", &[]),
            ("VACUUM (FULL, ANALYZE) orders", REWRITE_ALONE),
            ("REINDEX TABLE orders", INDEX_ALONE),
        ],
    );
    assert_said(
        Engine::Mysql,
        &[
            ("CREATE INDEX i ON orders (customer)", &[]),
            ("CREATE FULLTEXT INDEX i ON orders (code)", INDEX),
            ("ALTER TABLE orders MODIFY customer bigint", REWRITE),
            ("ALTER TABLE orders MODIFY customer int NOT NULL", &[]),
            ("ALTER TABLE orders MODIFY code varchar(20) CHARACTER SET utf8mb4 DEFAULT 'x'", &[]),
            ("ALTER TABLE orders MODIFY code varchar(300)", REWRITE),
            ("ALTER TABLE orders MODIFY state enum('new', 'paid', 'sent')", &[]),
            ("ALTER TABLE orders CHANGE customer customer_id int", &[]),
            ("ALTER TABLE orders ADD FOREIGN KEY (customer) REFERENCES customers (id)", CHECK),
            ("ALTER TABLE orders ADD CHECK (id > 0)", CHECK),
            ("ALTER TABLE orders ADD COLUMN paid int NOT NULL DEFAULT 5, ADD INDEX (paid)", &[]),
            ("ALTER TABLE orders ADD COLUMN twice int AS (id * 2) STORED", REWRITE),
            ("ALTER TABLE orders DROP PRIMARY KEY", REWRITE),
            ("ALTER TABLE orders DROP PRIMARY KEY, ADD PRIMARY KEY (id, customer)", &[]),
            ("ALTER TABLE orders CONVERT TO CHARACTER SET latin1", REWRITE),
            ("ALTER TABLE orders ENGINE = InnoDB", &[]),
        ],
    );
    assert_said(
        Engine::SqlServer,
        &[
            ("CREATE INDEX i ON orders (customer)", INDEX),
            ("CREATE CLUSTERED INDEX i ON orders (customer)", INDEX_ALONE),
            ("CREATE INDEX i ON orders (customer) WITH (ONLINE = ON)", &[]),
            ("ALTER TABLE orders ADD FOREIGN KEY (customer) REFERENCES customers (id)", CHECK_ALONE),
            ("ALTER TABLE orders WITH NOCHECK ADD FOREIGN KEY (customer) REFERENCES customers (id)", &[]),
            ("ALTER TABLE orders ADD CONSTRAINT k PRIMARY KEY (id)", INDEX_ALONE),
            ("ALTER TABLE orders ALTER COLUMN customer bigint", REWRITE_ALONE),
            ("ALTER TABLE orders ALTER COLUMN customer int NOT NULL", CHECK_ALONE),
            ("ALTER TABLE orders ALTER COLUMN code varchar(20)", &[]),
            ("ALTER TABLE orders ADD paid int NOT NULL DEFAULT 5", &[]),
            ("ALTER TABLE orders ADD number int IDENTITY", REWRITE_ALONE),
            ("ALTER TABLE orders ADD twice AS (id * 2) PERSISTED", REWRITE_ALONE),
        ],
    );
}

#[test]
fn tells_tables_apart_by_the_case_of_their_letters() {
    let mut catalog = catalog(Engine::Postgres);
    let mut other = catalog.schemas[0].tables[0].clone();
    other.name = "Orders".into();
    other.columns[3].type_name = "integer".into();
    catalog.schemas[0].tables.insert(0, other);
    let count = |table: &str| {
        let sql = format!("ALTER TABLE {table} ALTER COLUMN total TYPE numeric(10,2)");
        lines(&risks([sql.as_str()], Engine::Postgres, Some(&catalog)), &Sizes::default()).len()
    };
    // Only one of the two has numbers that must be written again.
    assert_eq!((count("orders"), count("\"Orders\"")), (0, 1));
}

#[test]
fn knows_what_a_truncate_empties_as_well() {
    let mut catalog = catalog(Engine::Postgres);
    let orders = catalog.schemas[0].tables[0].clone();
    let table = |name: &str, target: &str| {
        let key = ForeignKey {
            name: String::new(),
            columns: Vec::new(),
            target_schema: "shop".into(),
            target_table: target.into(),
            target_columns: Vec::new(),
            ..ForeignKey::default()
        };
        Table { name: name.into(), foreign_keys: vec![key], ..orders.clone() }
    };
    catalog.schemas[0].tables.extend([table("notes", "items"), table("items", "orders"), table("others", "others")]);
    let found = risks(["TRUNCATE orders CASCADE"], Engine::Postgres, Some(&catalog));
    let found: Vec<_> = lines(&found, &Sizes::default()).into_iter().map(|line| line.message).collect();
    assert_eq!(found, ["orders", "items", "notes"].map(|name| format!("Removes all rows from {name}.")));
}
