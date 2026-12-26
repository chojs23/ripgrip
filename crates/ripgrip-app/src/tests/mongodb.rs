//! A database of MongoDB.

use ripgrip_db::{Credentials, Session, Tunnels, Window as Rows};

use super::*;

fn server() -> DataSource {
    let (host, user, database) = ("127.0.0.1".into(), "root".into(), "app_shop".into());
    DataSource { name: "docs".into(), host, port: 57017, user, database, ..DataSource::new(Engine::MongoDb) }
}

/// Runs statements next to the app, and returns the last row.
fn run(statements: &[&str]) -> Vec<String> {
    let work = async {
        let credentials = Credentials { password: Some("ripgrip".into()), ..Credentials::default() };
        let mut session = Session::connect(&server(), &credentials, &Tunnels::default()).await.unwrap();
        let mut last = Vec::new();
        for text in statements {
            let (results, _) = session.query(text, Rows::ALL).await.unwrap();
            last = results.into_iter().flat_map(|result| result.rows).next_back().unwrap_or_default();
        }
        last.iter().map(|value| value.display().unwrap_or_default()).collect()
    };
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(work)
}

#[test]
#[ignore = "needs the servers of compose.yaml"]
fn documents_of_mongodb_are_read_and_changed() {
    run(&[
        "db.dropDatabase()",
        r#"db.orders.insertMany([
            {_id: ObjectId("65a1b2c3d4e5f60718293a4b"), customer: "Ada", total: NumberDecimal("12.50"),
             placed: ISODate("2026-01-02T03:04:05Z"), items: [{sku: "tea", n: 2}]},
            {_id: ObjectId("65a1b2c3d4e5f60718293a4c"), customer: "하나", total: NumberDecimal("7"), express: true},
            {_id: ObjectId("65a1b2c3d4e5f60718293a4d"), customer: "Ben", total: NumberDecimal("99")}])"#,
        "db.orders.createIndex({customer: 1})",
    ]);
    let folder = tempfile::tempdir().unwrap();
    Store::new(folder.path()).save_sources(&[server()]).unwrap();
    let mut app = Driver::start(folder);
    app.open_tree_item("docs");
    app.enter_password();
    app.open_tree_item("orders");
    app.until_label("1-3 of 3");
    app.screenshot("mongodb");

    app.click_role(Role::ColumnHeader, "total");
    app.until_cell("customer", 0, "하나");
    app.choose_below_cell("customer", 0, "Filter by", r#"{customer: {$ne: "하나"}}"#);
    app.until_cell("customer", 0, "Ada");
    app.screenshot("mongodb filter");

    app.click_cell("total", 0, 2);
    app.key("secondary-a");
    app.type_text("13.75");
    app.click("New Field…");
    app.until_label("Only documents with a value in this column get the field.");
    app.type_text("due");
    app.click_role(Role::Button, "Type");
    app.click_role(Role::MenuItem, "date");
    app.screenshot("mongodb new field");
    app.click("Add");
    app.click_cell("due", 0, 2);
    app.type_text("2026-02-01");
    app.key("enter");
    app.choose_in_cell("items", 0, "Remove Field");
    app.screenshot("mongodb edit");
    app.click("Submit");
    app.until_label("Changes to orders submitted");
    let types = r#"db.orders.aggregate([{$match: {customer: "Ada"}},
        {$project: {_id: 0, total: {$toString: "$total"}, a: {$type: "$total"}, due: {$type: "$due"},
                    items: {$type: "$items"}}}])"#;
    assert_eq!(run(&[types]), ["13.75", "decimal", "date", "missing"]);

    app.choose_in_menu(Role::TreeItem, "app_shop", "New Query Console");
    app.until_label("SQL");
    app.type_text("db.getSiblingDB(\"app_shop\").ord");
    app.until_label("orders");
    app.screenshot("mongodb completion");
    app.key("enter");
    app.type_text(".find({express: true}, {customer: 1}");
    app.key("secondary-enter");
    app.until_label("1-1 of 1");
    app.screenshot("mongodb console");
    assert_eq!(app.copy_cell("customer", 0), "하나");

    app.choose_in_menu(Role::TreeItem, "docs", "Show Status");
    app.until_role(Role::ColumnHeader, "collection");
    app.screenshot("mongodb status");
    app.choose_in_menu(Role::TreeItem, "orders", "Drop…");
    app.until_label("Cancel");
    app.screenshot("mongodb drop");
    app.click("Drop");
    app.until_label("orders dropped");
}
