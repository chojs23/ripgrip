//! A database of ClickHouse.

use ripgrip_db::{Credentials, Session, Tunnels, Window as Rows};

use super::*;

const PASSWORD: &str = "ripgrip";

fn server(database: &str) -> DataSource {
    let (host, user, database) = ("127.0.0.1".into(), "ripgrip".into(), database.into());
    DataSource { name: "server".into(), host, port: 58123, user, database, ..DataSource::new(Engine::ClickHouse) }
}

/// Runs statements next to the app, and returns the last row.
fn run(statements: &[&str]) -> Vec<String> {
    let work = async {
        let credentials = Credentials { password: Some(PASSWORD.into()), ..Credentials::default() };
        let mut session = Session::connect(&server(""), &credentials, &Tunnels::default()).await.unwrap();
        let mut last = Vec::new();
        for sql in statements {
            let (results, _) = session.query(sql, Rows::ALL).await.unwrap();
            last = results.into_iter().flat_map(|result| result.rows).next_back().unwrap_or_default();
        }
        last.iter().map(|value| value.display().unwrap_or_default()).collect()
    };
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(work)
}

#[test]
#[ignore = "needs the servers of compose.yaml"]
fn a_database_of_clickhouse_is_read_and_changed() {
    run(&[
        "DROP DATABASE IF EXISTS app_shop SYNC",
        "CREATE DATABASE app_shop",
        "CREATE TABLE app_shop.customers (id UInt32, loud String MATERIALIZED upper(name), name String,
         born Nullable(Date32), tags Array(String)) ENGINE = MergeTree ORDER BY id",
        "INSERT INTO app_shop.customers VALUES (1, 'Ada', '1990-05-01', ['vip']), (2, '하나', NULL, [])",
    ]);
    let folder = tempfile::tempdir().unwrap();
    Store::new(folder.path()).save_sources(&[server("app_shop")]).unwrap();
    let mut app = Driver::start(folder);
    app.open_tree_item("server");
    app.enter_password();
    app.open_tree_item("customers");
    app.until_cell("name", 1, "하나");
    app.screenshot("clickhouse table");
    app.click_cell("name", 1, 2);
    app.key("secondary-a");
    app.type_text("Hana's 😀");
    app.key("enter");
    app.click("Submit");
    app.until_label("Changes to customers submitted");
    assert_eq!(run(&["SELECT name FROM app_shop.customers WHERE id = 2"]), ["Hana's 😀"]);

    app.click_role(Role::TreeItem, "customers");
    app.key("secondary-f6");
    app.until_label("Modify Table customers");
    app.click("Add Column");
    app.type_text("points");
    app.click_field("Type 6");
    app.type_text("Int32");
    app.screenshot("clickhouse modify");
    app.key("enter");
    app.until_role(Role::ColumnHeader, "points");

    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("SELECT tag, count() AS people FROM customers ARRAY JOIN tags AS tag GROUP BY tag");
    app.key("secondary-enter");
    app.until_label("1-1 of 1");
    app.screenshot("clickhouse console");
    assert_eq!(app.copy_cell("tag", 0), "vip");

    app.choose_in_menu(Role::TreeItem, "server", "Show Status");
    app.until_role(Role::Tab, "Mutations");
    app.screenshot("clickhouse status");
}
