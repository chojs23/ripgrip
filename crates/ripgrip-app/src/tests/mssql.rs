//! A database of SQL Server.

use ripgrip_db::{Credentials, Session, Tunnels, Window as Rows};

use super::*;

const PASSWORD: &str = "Ripgrip-12345";

fn server(database: &str) -> DataSource {
    let (host, user, database) = ("127.0.0.1".into(), "sa".into(), database.into());
    DataSource { name: "server".into(), host, port: 51433, user, database, ..DataSource::new(Engine::SqlServer) }
}

/// Runs statements next to the app, and returns the last row.
fn run(database: &str, statements: &[&str]) -> Vec<String> {
    let work = async {
        let credentials = Credentials { password: Some(PASSWORD.into()), ..Credentials::default() };
        let mut session = Session::connect(&server(database), &credentials, &Tunnels::default()).await.unwrap();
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
fn a_database_of_sql_server_is_read_and_changed() {
    let drop = "IF DB_ID('app_shop') IS NOT NULL \
                BEGIN ALTER DATABASE app_shop SET SINGLE_USER WITH ROLLBACK IMMEDIATE; DROP DATABASE app_shop END";
    run("master", &[drop, "CREATE DATABASE app_shop"]);
    run(
        "app_shop",
        &[
            "CREATE TABLE customers (id int IDENTITY PRIMARY KEY, name nvarchar(50) NOT NULL, born date)",
            "INSERT INTO customers VALUES (N'Ada', '1990-05-01'), (N'하나', NULL)",
            "CREATE PROCEDURE rename_all @name nvarchar(50) AS UPDATE customers SET name = @name",
        ],
    );
    let folder = tempfile::tempdir().unwrap();
    Store::new(folder.path()).save_sources(&[server("app_shop")]).unwrap();
    let mut app = Driver::start(folder);
    app.open_tree_item("server");
    app.until_label("OK");
    app.type_text(PASSWORD);
    app.key("enter");

    app.open_tree_item("customers");
    app.until_cell("name", 1, "하나");
    app.click_cell("name", 1, 2);
    app.key("secondary-a");
    app.type_text("Hana 😀");
    app.key("enter");
    app.screenshot("mssql edit");
    app.click("Submit");
    app.until_label("Changes to customers submitted");
    assert_eq!(run("app_shop", &["SELECT name FROM customers WHERE id = 2"]), ["Hana 😀"]);

    app.click_role(Role::TreeItem, "customers");
    app.key("secondary-f6");
    app.until_label("Modify Table customers");
    app.click("Add Column");
    app.type_text("points");
    app.click_field("Type 4");
    app.type_text("int");
    app.screenshot("mssql modify");
    app.key("enter");
    app.until_role(Role::ColumnHeader, "points");

    app.key("secondary-shift-l");
    app.until_label("SQL");
    app.type_text("CREATE VIEW known AS SELECT name FROM customers WHERE born IS NOT NULL\nGO\nSELECT * FROM known");
    app.key("secondary-a");
    app.key("secondary-enter");
    app.until_label("1-1 of 1");
    app.screenshot("mssql console");
    assert_eq!(app.copy_cell("name", 0), "Ada");
}
