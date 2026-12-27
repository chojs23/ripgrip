//! Sessions of a server that wait for each other.

use ripgrip_db::{Credentials, Session, Tunnels, Window as Rows};

use super::*;

#[test]
#[ignore = "needs docker compose up"]
fn a_session_that_holds_up_others_can_be_disconnected() {
    let connect = async || {
        let (host, user, database) = ("127.0.0.1".into(), "postgres".into(), "ripgrip".into());
        let source = DataSource { host, port: 55432, user, database, ..DataSource::new(Engine::Postgres) };
        let credentials = Credentials { password: Some("ripgrip".into()), ..Credentials::default() };
        Session::connect(&source, &credentials, &Tunnels::default()).await.unwrap()
    };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let table = format!("held_{}", uuid::Uuid::new_v4().simple());
    let mut first = runtime.block_on(connect());
    let open = format!("CREATE TABLE {table} AS SELECT 1 AS id; BEGIN; UPDATE {table} SET id = 2");
    for sql in open.split("; ") {
        runtime.block_on(first.query(sql, Rows::ALL)).unwrap();
    }
    let waiting = [format!("UPDATE {table} SET id = 3"), format!("ALTER TABLE {table} ADD COLUMN name TEXT")];
    let waiting = waiting.map(|sql| {
        let mut other = runtime.block_on(connect());
        runtime.spawn(async move { other.query(&sql, Rows::ALL).await.map(|_| ()) })
    });

    let mut app = Driver::open_postgres();
    app.choose_in_menu(Role::TreeItem, "server", "Show Status");
    app.click_role(Role::Tab, "Locks");
    app.until_role(Role::ColumnHeader, "blocked by");
    // Other tests can wait for each other too.
    app.click_field("Filter loaded rows");
    app.type_text(&table);
    app.until_cell("blocks", 0, "2");
    app.screenshot("locks");
    app.click("Disconnect Session");
    app.until_label("Cancel");
    app.screenshot("locks dialog");
    app.click_role(Role::Button, "Disconnect");
    app.until_label("1 session disconnected");
    for waiting in waiting {
        runtime.block_on(waiting).unwrap().unwrap();
    }
    runtime.block_on(async { connect().await.query(&format!("DROP TABLE {table}"), Rows::ALL).await }).unwrap();
}
