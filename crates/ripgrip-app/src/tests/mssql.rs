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

fn make_database(name: &str) {
    let drop = format!(
        "IF DB_ID('{name}') IS NOT NULL \
         BEGIN ALTER DATABASE {name} SET SINGLE_USER WITH ROLLBACK IMMEDIATE; DROP DATABASE {name} END"
    );
    run("master", &[&drop, &format!("CREATE DATABASE {name}")]);
}

fn open(database: &str) -> Driver {
    let folder = tempfile::tempdir().unwrap();
    Store::new(folder.path()).save_sources(&[server(database)]).unwrap();
    let mut app = Driver::start(folder);
    app.open_tree_item("server");
    app.until_label("OK");
    app.type_text(PASSWORD);
    app.key("enter");
    app
}

#[test]
#[ignore = "needs the servers of compose.yaml"]
fn a_database_of_sql_server_is_read_and_changed() {
    make_database("app_shop");
    run(
        "app_shop",
        &[
            "CREATE TABLE customers (id int IDENTITY PRIMARY KEY, name nvarchar(50) NOT NULL, born date)",
            "INSERT INTO customers VALUES (N'Ada', '1990-05-01'), (N'하나', NULL)",
            "CREATE PROCEDURE rename_all @name nvarchar(50) AS UPDATE customers SET name = @name",
        ],
    );
    let mut app = open("app_shop");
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

#[test]
#[ignore = "needs the servers of compose.yaml"]
fn a_procedure_of_sql_server_gets_another_name() {
    make_database("app_names");
    run("app_names", &["CREATE PROCEDURE rename_all @name nvarchar(50) AS SELECT @name"]);
    let mut app = open("app_names");
    app.open_tree_item("routines");
    app.choose_in_menu(Role::TreeItem, "rename_all", "Rename…");
    app.until_label("Rename Procedure rename_all");
    app.type_text("say_it");
    let is_ready = |e: &ElementSnapshot| e.disabled() != Some(true);
    app.until("the definition", |window| window.find_all_by_label("Rename").into_iter().rfind(is_ready));
    app.screenshot("mssql rename");
    app.key("enter");
    app.until_role(Role::TreeItem, "say_it");
    let text = run("app_names", &["SELECT OBJECT_DEFINITION(OBJECT_ID('say_it'))"]);
    assert_eq!(text, ["CREATE PROCEDURE dbo.say_it @name nvarchar(50) AS SELECT @name"]);
}
