//! The window with all data sources.

use super::*;

#[test]
fn several_data_sources_are_changed_in_one_window() {
    let mut app = Driver::open_files(&[("archive", SHOP), ("crm", SHOP), ("shop", SHOP)]);
    app.until_role(Role::TreeItem, "crm");
    app.choose_in_menu(Role::TreeItem, "crm", "Properties…");
    app.until_label("Data Sources");
    app.click_role(Role::MultilineTextInput, "Comment");
    app.type_text("Ask Ada first");
    app.click_role(Role::ListItem, "shop");
    app.click_field("Name");
    app.key("secondary-a");
    app.type_text("store");
    app.click_role(Role::Tab, "Options");
    app.click_role(Role::CheckBox, "Read-only");
    app.screenshot("sources");
    app.click("Apply");

    // The page stays the same, which makes it easy to compare.
    app.click_role(Role::ListItem, "store");
    app.key("up");
    app.key("ctrl-p");
    app.click_role(Role::CheckBox, "Read-only");
    app.click_role(Role::Button, "Duplicate");
    app.until_role(Role::ListItem, "archive [2]");
    app.screenshot("sources copy");
    app.click("OK");
    app.until_role(Role::TreeItem, "archive [2]");

    let sources = Store::new(app.folder.path()).load_sources().unwrap();
    let facts = |source: &DataSource| (source.name.clone(), source.read_only, source.comment.clone());
    let expected =
        [("archive", true, ""), ("crm", false, "Ask Ada first"), ("store", true, ""), ("archive [2]", true, "")];
    let expected = expected.map(|(name, read_only, comment)| (name.to_owned(), read_only, comment.to_owned()));
    assert_eq!(sources.iter().map(facts).collect::<Vec<_>>(), expected);
}

#[test]
fn a_pasted_url_fills_in_a_data_source() {
    let mut app = Driver::start(tempfile::tempdir().unwrap());
    app.click("New Data Source");
    app.click("PostgreSQL");
    app.click_field("URL");
    app.key("secondary-a");
    let url = "jdbc:mysql://neo:se%40cret@db.example.com:3307/shop?sslMode=REQUIRED&connectTimeout=5";
    app.act(|_, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(url.into())));
    app.key("secondary-v");
    app.until_label("Not used: connectTimeout");
    app.screenshot("sources url");
    assert_eq!(app.copy_all(), "mysql://neo@db.example.com:3307/shop");
    app.click("OK");
    app.until_role(Role::TreeItem, "shop@db.example.com");

    let source = Store::new(app.folder.path()).load_sources().unwrap().remove(0);
    assert_eq!((source.engine, source.tls), (Engine::Mysql, ripgrip_db::TlsMode::Require));
    assert_eq!((&*source.user, &*source.host, source.port), ("neo", "db.example.com", 3307));
}

#[test]
fn a_socket_needs_no_port_and_no_way_through_the_network() {
    let mut app = Driver::start(tempfile::tempdir().unwrap());
    app.click("New Data Source");
    app.click("MySQL / MariaDB");
    app.until_label("SSH/TLS");
    app.click_field("Host");
    app.key("secondary-a");
    app.type_text("/tmp/mysql.sock");
    app.click_field("Database");
    app.type_text("shop");
    app.screenshot("sources socket");
    assert!(app.act(|window, _| window.find_all_by_label("SSH/TLS").is_empty()));
    app.click("OK");
    app.until_role(Role::TreeItem, "shop@localhost");
    let source = Store::new(app.folder.path()).load_sources().unwrap().remove(0);
    assert_eq!(source.url(), "mysql://localhost/shop?socket=/tmp/mysql.sock");
}

#[test]
fn the_options_of_a_replica_set_are_chosen_or_pasted() {
    let mut app = Driver::start(tempfile::tempdir().unwrap());
    app.click("New Data Source");
    app.click("MongoDB");
    app.click_field("URL");
    app.key("secondary-a");
    app.type_text("mongodb://ada@one:27018,two:27018/shop?replicaSet=rs1&authSource=people");
    app.click("Options");
    app.until_label("Replica set");
    app.click("Read from");
    app.click("A secondary, if one is there");
    app.click("Login");
    app.click("LDAP");
    app.screenshot("sources replica set");
    app.click("OK");
    app.until_role(Role::TreeItem, "shop@one,two");
    let source = Store::new(app.folder.path()).load_sources().unwrap().remove(0);
    let options = "authMechanism=PLAIN&authSource=people&replicaSet=rs1&readPreference=secondaryPreferred";
    assert_eq!(source.url(), format!("mongodb://ada@one:27018,two:27018/shop?{options}"));
    assert_eq!(source.tls, ripgrip_db::TlsMode::VerifyFull);
}

#[test]
fn sql_server_is_reached_with_an_account_of_microsoft_entra_id() {
    let mut app = Driver::start(tempfile::tempdir().unwrap());
    app.click("New Data Source");
    app.click("SQL Server");
    app.click_field("Host");
    app.key("secondary-a");
    app.type_text("shop.database.windows.net");
    app.click("Options");
    app.click("Login");
    app.click("Azure CLI");
    app.screenshot("sources azure cli options");
    app.click("General");
    app.until_label("URL");
    // `az` knows both.
    let is_visible = |window: &gpui_kit::Window, label| window.find_all_by_label(label).iter().any(|e| e.visible());
    assert_eq!(app.act(|window, _| ["User", "Password"].map(|label| is_visible(window, label))), [false, false]);
    app.screenshot("sources azure cli");

    app.click("Options");
    app.click("Login");
    app.click("Service principal");
    app.click_field("Tenant ID");
    app.type_text("example.com");
    app.screenshot("sources service principal options");
    app.click("General");
    app.click_field("Client ID");
    app.type_text("app");
    app.click_role(Role::PasswordInput, "Client secret");
    app.type_text("secret");
    app.screenshot("sources service principal");
    app.click("OK");
    app.until_label("shop.database.windows.net");
    let source = Store::new(app.folder.path()).load_sources().unwrap().remove(0);
    let url = "sqlserver://shop.database.windows.net:1433;user=app;authentication=ActiveDirectoryServicePrincipal";
    assert_eq!((source.url().as_str(), source.mssql.tenant.as_str()), (url, "example.com"));
    assert_eq!(source.tls, ripgrip_db::TlsMode::VerifyFull);
}

#[test]
fn sql_server_is_reached_with_a_login_in_the_browser() {
    let mut app = Driver::start(tempfile::tempdir().unwrap());
    app.click("New Data Source");
    app.click("SQL Server");
    app.click_field("Host");
    app.key("secondary-a");
    app.type_text("shop.database.windows.net");
    app.click("Options");
    app.click("Login");
    app.click("Browser (Entra ID)");
    app.click_field("Tenant ID");
    app.type_text("example.com");
    app.screenshot("sources browser options");
    app.click("General");
    app.click_field("Client ID");
    app.type_text("app");
    app.screenshot("sources browser");
    app.click("OK");
    app.until_label("shop.database.windows.net");
    let source = Store::new(app.folder.path()).load_sources().unwrap().remove(0);
    let url = "sqlserver://shop.database.windows.net:1433;user=app;authentication=ActiveDirectoryInteractive";
    assert_eq!((source.url().as_str(), source.mssql.tenant.as_str()), (url, "example.com"));
    assert!(!source.takes_password());
}

#[test]
fn mongodb_is_reached_with_a_profile_of_aws() {
    let mut app = Driver::start(tempfile::tempdir().unwrap());
    app.click("New Data Source");
    app.click("MongoDB");
    app.click("Options");
    app.click("Login");
    app.click("AWS IAM");
    app.click("General");
    app.click_field("AWS profile");
    app.type_text("shop");
    app.screenshot("sources mongodb aws");
    app.click("OK");
    app.until_role(Role::TreeItem, "localhost");
    let source = Store::new(app.folder.path()).load_sources().unwrap().remove(0);
    assert_eq!((source.mongo.login, source.aws_profile.as_str()), (ripgrip_db::MongoLogin::Aws, "shop"));
}

#[test]
fn sql_server_is_reached_with_the_account_of_windows() {
    let mut app = Driver::start(tempfile::tempdir().unwrap());
    app.click("New Data Source");
    app.click("SQL Server");
    app.click_field("URL");
    app.key("secondary-a");
    let url = "jdbc:sqlserver://db.example.com;databaseName=shop;integratedSecurity=true";
    app.act(|_, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(url.into())));
    app.key("secondary-v");
    app.until_label("Host");
    // Windows knows both.
    let is_visible = |window: &gpui_kit::Window, label| window.find_all_by_label(label).iter().any(|e| e.visible());
    assert_eq!(app.act(|window, _| ["User", "Password"].map(|label| is_visible(window, label))), [false, false]);
    app.screenshot("sources windows account");
    app.click("Options");
    app.until_label("Login");
    app.screenshot("sources windows account options");
    app.click("OK");
    app.until_role(Role::TreeItem, "shop@db.example.com");
    let source = Store::new(app.folder.path()).load_sources().unwrap().remove(0);
    assert_eq!(source.url(), "sqlserver://db.example.com:1433;databaseName=shop;integratedSecurity=true");
}

#[test]
fn the_url_of_a_cluster_stays_the_name_of_all_its_servers() {
    let mut app = Driver::start(tempfile::tempdir().unwrap());
    app.click("New Data Source");
    app.click("MongoDB");
    app.click_field("URL");
    app.key("secondary-a");
    let url = "mongodb+srv://neo:secret@cluster0.abcde.example.com/shop?retryWrites=true";
    app.act(|_, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(url.into())));
    app.key("secondary-v");
    app.until_label("Not used: retryWrites");
    app.screenshot("sources cluster");
    app.click("OK");
    app.until_role(Role::TreeItem, "shop@cluster0.abcde.example.com");

    let source = Store::new(app.folder.path()).load_sources().unwrap().remove(0);
    assert_eq!((source.is_cluster, source.tls), (true, ripgrip_db::TlsMode::VerifyFull));
    assert_eq!(source.url(), "mongodb+srv://neo@cluster0.abcde.example.com/shop");
}

#[test]
fn consoles_start_with_the_transactions_of_their_data_source() {
    let mut app = Driver::open();
    app.choose_in_menu(Role::TreeItem, "shop", "New Query Console");
    app.until_label("Tx: Auto");
    app.choose_in_menu(Role::TreeItem, "shop", "Properties…");
    app.click_role(Role::Tab, "Options");
    app.click("Transactions");
    app.click_role(Role::MenuItem, "Tx: Manual");
    app.screenshot("sources options");
    app.click("OK");
    // Also those that are open.
    app.until_label("Tx: Manual");
    app.choose_in_menu(Role::TreeItem, "shop", "New Query Console");
    app.until_role(Role::Tab, "console_1");
    app.type_text("DELETE FROM orders WHERE id = 1");
    app.key("secondary-enter");
    app.until_ready("Commit");

    // What is not committed yet stays the decision of the user.
    app.choose_in_menu(Role::TreeItem, "shop", "Properties…");
    app.click_role(Role::Tab, "Options");
    app.click("Transactions");
    app.click_role(Role::MenuItem, "Tx: Auto");
    app.click("OK");
    app.click_role(Role::Tab, "console");
    app.until_label("Tx: Auto");
    app.click_role(Role::Tab, "console_1");
    app.until_label("Tx: Manual");
}

/// Starts the app again after a change of its only data source.
fn restart_with(app: Driver, change: impl FnOnce(&mut DataSource)) -> Driver {
    let store = Store::new(app.folder.path());
    let mut sources = store.load_sources().unwrap();
    change(&mut sources[0]);
    store.save_sources(&sources).unwrap();
    Driver::start(app.folder)
}

/// Waits for a line in the output.
#[track_caller]
fn until_told(app: &mut Driver, text: &str) {
    app.click_role(Role::Tab, "Output");
    app.until(text, |window| {
        let lines = window.find_all_by_role(Role::Label);
        lines.into_iter().any(|line| line.label().is_some_and(|label| label.contains(text))).then_some(())
    });
}

#[test]
fn a_query_ends_at_the_time_limit_of_its_data_source() {
    let mut app = restart_with(Driver::open(), |source| source.times.query = Some(1));
    app.choose_in_menu(Role::TreeItem, "shop", "New Query Console");
    app.until_role(Role::Tab, "console");
    app.type_text("WITH RECURSIVE n (x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n) SELECT count(*) FROM n");
    app.key("secondary-enter");
    until_told(&mut app, "Stopped after 1 s, the time limit of this data source");
    app.screenshot("time limit");

    app.choose_in_menu(Role::TreeItem, "shop", "Properties…");
    app.click_role(Role::Tab, "Options");
    app.click("Time limit");
    app.click_role(Role::MenuItem, "5 min");
    app.click("OK");
    let sources = Store::new(app.folder.path()).load_sources().unwrap();
    assert_eq!(sources[0].times.query, Some(300));
}

#[test]
#[ignore = "needs docker compose up"]
fn a_login_without_an_answer_can_be_stopped() {
    // The system accepts the connection, and nobody says anything.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut app = restart_with(Driver::open_postgres(), |source| {
        (source.host, source.port) = ("127.0.0.1".into(), silent.local_addr().unwrap().port());
    });
    app.choose_in_menu(Role::TreeItem, "server", "New Query Console");
    app.until_role(Role::Tab, "console");
    app.type_text("SELECT 1");
    app.key("secondary-enter");
    app.until("the login", |_| silent.accept().ok());
    app.click_role(Role::Button, "Cancel Running Statement");
    until_told(&mut app, "Cancelled");
}

#[test]
#[ignore = "needs docker compose up"]
fn a_corrected_port_counts_before_the_old_one_has_answered() {
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let folder = tempfile::tempdir().unwrap();
    let mut source = DataSource::new(Engine::Postgres);
    (source.name, source.host, source.port) =
        ("server".into(), "127.0.0.1".into(), silent.local_addr().unwrap().port());
    (source.user, source.database) = ("postgres".into(), "ripgrip".into());
    Store::new(folder.path()).save_sources(std::slice::from_ref(&source)).unwrap();
    let secrets = MemorySecrets::default();
    secrets.set(source.id, Secret::Password, "ripgrip").unwrap();
    let mut app = Driver::start_with(folder, secrets);
    app.open_tree_item("server");
    let _unanswered = app.until("the login", |_| silent.accept().ok());
    app.choose_in_menu(Role::TreeItem, "server", "Properties…");
    app.click_field("Port");
    app.key("secondary-a");
    app.type_text("55432");
    app.click("OK");
    app.until_role(Role::TreeItem, "ripgrip");
}

#[test]
#[ignore = "needs docker compose up"]
fn an_unused_connection_is_closed_if_nothing_is_lost_with_it() {
    let mut app = restart_with(Driver::open_postgres(), |source| source.times.idle = Some(1));
    app.open_server();
    app.choose_in_menu(Role::TreeItem, "server", "New Query Console");
    app.until_role(Role::Tab, "console");
    app.type_text("SELECT 1");
    app.key("secondary-enter");
    app.until_role(Role::Tab, "result");
    until_told(&mut app, "disconnected after 1 s without use");

    app.click_role(Role::Tab, "console");
    app.key("secondary-a");
    app.type_text("CREATE TEMP TABLE found AS SELECT 'kept' AS state");
    app.key("secondary-enter");
    until_told(&mut app, "completed in ");
    std::thread::sleep(Duration::from_secs(2));
    app.click_role(Role::Tab, "console");
    app.key("secondary-a");
    app.type_text("SELECT * FROM found");
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "state");
    app.screenshot("idle");
}

#[test]
#[ignore = "needs docker compose up"]
fn a_data_source_can_be_disconnected() {
    let mut app = restart_with(Driver::open_postgres(), |source| source.manual_commit = true);
    app.open_server();
    app.choose_in_menu(Role::TreeItem, "server", "New Query Console");
    app.until_role(Role::Tab, "console");
    app.type_text("SELECT 'here' AS state");
    app.key("secondary-enter");
    app.until_ready("Commit");
    app.screenshot("connected");
    app.choose_in_menu(Role::TreeItem, "server", "Disconnect");
    app.until_label("An open transaction is rolled back.");
    app.click("Disconnect");
    until_told(&mut app, "disconnected");
    app.click_role(Role::Tab, "console");
    app.key("secondary-enter");
    app.until_ready("Commit");
}

#[test]
#[ignore = "needs docker compose up"]
fn a_connection_is_kept_alive() {
    let mut app = restart_with(Driver::open_postgres(), |source| {
        source.startup = "SET idle_session_timeout = '2s'".into();
        source.times.keep_alive = Some(1);
    });
    app.open_server();
    app.choose_in_menu(Role::TreeItem, "server", "New Query Console");
    app.until_role(Role::Tab, "console");
    app.type_text("CREATE TEMP TABLE found AS SELECT 'kept' AS state");
    app.key("secondary-enter");
    until_told(&mut app, "completed in ");
    // Without a sign of life, the server ends the session.
    std::thread::sleep(Duration::from_secs(4));
    app.click_role(Role::Tab, "console");
    app.key("secondary-a");
    app.type_text("SELECT * FROM found");
    app.key("secondary-enter");
    app.until_role(Role::ColumnHeader, "state");
}

#[test]
#[ignore = "needs docker compose up"]
fn the_user_hears_about_a_lost_transaction_before_anything_else_runs() {
    let mut app = restart_with(Driver::open_postgres(), |source| {
        source.startup = "SET idle_in_transaction_session_timeout = '300ms'".into();
        source.manual_commit = true;
        source.times.keep_alive = Some(1);
    });
    app.open_server();
    app.choose_in_menu(Role::TreeItem, "server", "New Query Console");
    app.until_role(Role::Tab, "console");
    app.type_text("CREATE TABLE never_there (id int)");
    app.key("secondary-enter");
    until_told(&mut app, "The open transaction, temporary tables and settings of this session are gone.");
    app.click_role(Role::Tab, "console");
    app.key("secondary-enter");
    until_told(&mut app, "Nothing was run, as the connection was lost.");
}

#[test]
#[ignore = "needs docker compose up"]
fn the_user_hears_that_a_console_of_redis_is_in_its_first_database_again() {
    let mut app = Driver::open_redis(29, &[]);
    app.key("secondary-shift-l");
    app.until_role(Role::Tab, "console");
    app.type_text("CLIENT SETNAME lost\nSELECT 28");
    app.key("secondary-a");
    app.key("secondary-enter");
    until_told(&mut app, "SELECT 28");
    let clients = redis(29, "CLIENT LIST").into_iter().filter(|client| client.contains(" name=lost "));
    let ids = clients.filter_map(|client| Some(client.split_once("id=")?.1.split_once(' ')?.0.to_owned()));
    ids.for_each(|id| _ = redis(29, &format!("CLIENT KILL ID {id}")));
    app.click_role(Role::Tab, "console");
    app.key("secondary-a");
    app.type_text("DBSIZE");
    app.key("secondary-enter");
    until_told(&mut app, "Commands run in the database of the data source again.");
}

#[test]
#[ignore = "needs docker compose up"]
fn a_console_goes_on_after_a_commit_on_a_lost_connection() {
    let mut app = restart_with(Driver::open_postgres(), |source| {
        source.startup = "SET idle_in_transaction_session_timeout = '300ms'".into();
        source.manual_commit = true;
    });
    app.open_server();
    app.choose_in_menu(Role::TreeItem, "server", "New Query Console");
    app.until_role(Role::Tab, "console");
    app.type_text("SELECT 'again' AS state");
    app.key("secondary-enter");
    app.until_ready("Commit");
    std::thread::sleep(Duration::from_secs(1));
    app.click("Commit");
    app.until("the end of the transaction", |window| {
        window.find_all_by_label("Commit").iter().all(|button| button.disabled() == Some(true)).then_some(())
    });
    app.click_role(Role::Tab, "console");
    app.key("secondary-enter");
    app.until_ready("Commit");
}

#[test]
fn a_data_source_needs_a_port_that_exists() {
    let source = DataSource { name: "server".into(), port: 3307, ..DataSource::new(Engine::Mysql) };
    let folder = tempfile::tempdir().unwrap();
    Store::new(folder.path()).save_sources(&[source]).unwrap();
    let mut app = Driver::start(folder);
    app.choose_in_menu(Role::TreeItem, "server", "Properties…");
    app.click_field("Port");
    app.key("secondary-a");
    app.type_text("330700");
    app.until_label("330700 is not a port");
    app.screenshot("sources port");
    assert_eq!(app.until_role(Role::Button, "OK").disabled(), Some(true));
    app.key("backspace");
    app.click("OK");
    assert_eq!(Store::new(app.folder.path()).load_sources().unwrap()[0].port, 33070);
}

/// Passwords that a test can look at.
#[derive(Clone, Default)]
struct SharedSecrets(Arc<MemorySecrets>);

impl SecretStore for SharedSecrets {
    fn get(&self, source: Uuid, secret: Secret) -> ripgrip_db::Result<Option<String>> {
        self.0.get(source, secret)
    }

    fn set(&self, source: Uuid, secret: Secret, password: &str) -> ripgrip_db::Result<()> {
        self.0.set(source, secret, password)
    }

    fn remove(&self, source: Uuid, secret: Secret) -> ripgrip_db::Result<()> {
        self.0.remove(source, secret)
    }
}

#[test]
fn a_server_that_becomes_a_file_has_no_tunnel_and_no_passwords() {
    let folder = Driver::folder_with(&[("shop", SHOP)]);
    let store = Store::new(folder.path());
    let file = store.load_sources().unwrap().remove(0).database;
    let ssh = Some(ripgrip_db::Ssh { server: "bastion".into(), ..ripgrip_db::Ssh::default() });
    let server = DataSource { name: "server".into(), ssh, ..DataSource::new(Engine::Postgres) };
    store.save_sources(std::slice::from_ref(&server)).unwrap();
    let secrets = SharedSecrets::default();
    for secret in Secret::ALL {
        secrets.set(server.id, secret, "secret").unwrap();
    }
    let mut app = Driver::start_with(folder, secrets.clone());
    app.choose_in_menu(Role::TreeItem, "server", "Properties…");
    app.click("Database type");
    app.click_role(Role::MenuItem, "SQLite");
    app.click_field("File");
    app.type_text(&file);
    app.click("Test Connection");
    app.until_label("Connection works");
    app.click("OK");
    app.open_tree_item("server");
    app.until_role(Role::TreeItem, "orders");
    assert!(Secret::ALL.into_iter().all(|secret| secrets.get(server.id, secret).unwrap().is_none()));
}

#[test]
#[ignore = "needs docker compose up"]
fn a_connection_is_tested_before_its_password_leaves_the_keychain() {
    let folder = tempfile::tempdir().unwrap();
    let mut source = DataSource::new(Engine::Postgres);
    (source.name, source.host, source.port) = ("server".into(), "127.0.0.1".into(), 55432);
    (source.user, source.database) = ("postgres".into(), "ripgrip".into());
    Store::new(folder.path()).save_sources(std::slice::from_ref(&source)).unwrap();
    let secrets = SharedSecrets::default();
    secrets.set(source.id, Secret::Password, "ripgrip").unwrap();
    let mut app = Driver::start_with(folder, secrets.clone());
    app.choose_in_menu(Role::TreeItem, "server", "Properties…");
    app.click_role(Role::CheckBox, "Save passwords in the system keychain");
    app.click("Test Connection");
    app.until_label("Connection works");
    app.click("OK");
    assert_eq!(secrets.get(source.id, Secret::Password).unwrap(), None);
}

#[test]
#[ignore = "needs docker compose up"]
fn a_typed_password_works_while_the_keychain_is_locked() {
    let folder = tempfile::tempdir().unwrap();
    let mut source = DataSource::new(Engine::Postgres);
    (source.name, source.host, source.port) = ("server".into(), "127.0.0.1".into(), 55432);
    (source.user, source.database) = ("postgres".into(), "ripgrip".into());
    Store::new(folder.path()).save_sources(&[source]).unwrap();
    let mut app = Driver::start_with(folder, LockedKeychain);
    app.choose_in_menu(Role::TreeItem, "server", "Properties…");
    app.click_role(Role::PasswordInput, "Password");
    app.type_text("ripgrip");
    app.click_role(Role::CheckBox, "Save passwords in the system keychain");
    app.click("OK");
    app.open_tree_item("server");
    app.until_role(Role::TreeItem, "ripgrip");
}

/// The folder of an app with a server of PostgreSQL, and with a password file.
fn folder_with_password_file(source: DataSource, line: &str) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    Store::new(folder.path()).save_sources(&[source]).unwrap();
    let file = folder.path().join("pgpass");
    std::fs::write(&file, line).unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    folder
}

/// The proxy of `compose.yaml` knows the server as `postgres`, and that is the name in the file.
#[test]
#[ignore = "needs docker compose up"]
fn a_password_file_has_the_password_of_a_server_behind_a_proxy() {
    let mut source = DataSource::new(Engine::Postgres);
    (source.name, source.host) = ("server".into(), "postgres".into());
    (source.user, source.database) = ("postgres".into(), "ripgrip".into());
    let folder = folder_with_password_file(source.clone(), "postgres:5432:*:postgres:ripgrip\n");
    let (host, user) = ("127.0.0.1".into(), "ada".into());
    let proxy = ripgrip_db::Proxy { host, port: 51080, user, ..ripgrip_db::Proxy::default() };
    let settings = ripgrip_db::Settings { proxy: Some(proxy), ..ripgrip_db::Settings::default() };
    Store::new(folder.path()).save_settings(&settings).unwrap();
    let secrets = SharedSecrets::default();
    secrets.set(ripgrip_db::ProxyLogin::ID, Secret::Password, "ripgrip-proxy").unwrap();
    let mut app = Driver::start_with(folder, secrets.clone());
    app.open_tree_item("server");
    app.until_role(Role::TreeItem, "ripgrip");
    assert_eq!(secrets.get(source.id, Secret::Password).unwrap(), None);
}

#[cfg(unix)]
#[test]
#[ignore = "needs docker compose up"]
fn a_password_file_that_others_can_read_is_not_used() {
    let mut source = DataSource::new(Engine::Postgres);
    (source.name, source.host, source.port) = ("server".into(), "127.0.0.1".into(), 55432);
    source.user = "postgres".into();
    let folder = folder_with_password_file(source, "*:*:*:*:ripgrip\n");
    let file = folder.path().join("pgpass");
    std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
    let mut app = Driver::start(folder);
    app.open_tree_item("server");
    let file = file.display();
    app.until_label(&format!(
        "The password file {file} is not used, as others can read it. This helps: chmod 600 {file}"
    ));
    app.screenshot("password file");
}

#[test]
fn the_ports_of_a_tunnel_are_automatic_or_chosen() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path());
    let ssh = Some(ripgrip_db::Ssh { server: "me@bastion".into(), ..ripgrip_db::Ssh::default() });
    store.save_sources(&[DataSource { name: "server".into(), ssh, ..DataSource::new(Engine::Postgres) }]).unwrap();
    let mut app = Driver::start_with(folder, SharedSecrets::default());
    app.choose_in_menu(Role::TreeItem, "server", "Properties…");
    app.click("SSH/TLS");
    app.screenshot("automatic ports");
    app.click_field("SSH port");
    app.type_text("2222");
    app.click_field("Local port");
    app.type_text("15432");
    app.click("OK");
    let ssh = store.load_sources().unwrap().remove(0).ssh.unwrap();
    assert_eq!((&*ssh.server, ssh.local_port), ("me@bastion:2222", Some(15432)));
}

#[test]
fn the_password_of_an_ssh_server_goes_with_it() {
    let folder = tempfile::tempdir().unwrap();
    let ssh = Some(ripgrip_db::Ssh { server: "bastion".into(), key_file: "/keys/bastion".into(), local_port: None });
    let source = DataSource { name: "server".into(), ssh, ..DataSource::new(Engine::Postgres) };
    Store::new(folder.path()).save_sources(std::slice::from_ref(&source)).unwrap();
    let secrets = SharedSecrets::default();
    for secret in Secret::ALL {
        secrets.set(source.id, secret, "secret").unwrap();
    }
    let mut app = Driver::start_with(folder, secrets.clone());
    app.choose_in_menu(Role::TreeItem, "server", "Properties…");
    app.click("SSH/TLS");
    app.click_field("SSH server");
    app.key("secondary-a");
    app.key("backspace");
    app.click("OK");
    let left = Secret::ALL.map(|secret| secrets.get(source.id, secret).unwrap().is_some());
    assert_eq!(left, [true, false]);
}

#[test]
#[ignore = "needs docker compose up"]
fn a_copy_of_a_data_source_has_its_password() {
    let secrets = SharedSecrets::default();
    let mut app = Driver::open_postgres_with(secrets.clone());
    app.choose_in_menu(Role::TreeItem, "server", "Duplicate");
    app.click("SSH/TLS");
    app.click("General");
    app.screenshot("sources copy with password");
    app.click("OK");
    app.until_role(Role::TreeItem, "server [2]");
    let sources = Store::new(app.folder.path()).load_sources().unwrap();
    let copy = sources.iter().find(|source| source.name == "server [2]").unwrap().id;
    app.until("the password of the copy", |_| secrets.get(copy, Secret::Password).unwrap());
}

/// The folder of an app that finds connections of DBeaver.
fn folder_with_connections() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let project = folder.path().join("home/Library/DBeaverData/workspace6/General/.dbeaver");
    std::fs::create_dir_all(&project).unwrap();
    let server = |name: &str, folder: &str, host: &str| {
        serde_json::json!({
            "provider": "postgresql", "driver": "postgres-jdbc", "name": name, "folder": folder,
            "configuration": {
                "host": host, "port": "5432", "database": "shop", "user": "ada", "password": "secret", "type": "prod"
            }
        })
    };
    let file = serde_json::json!({"connections": {
        "1": server("orders", "work/shop", "db.internal"),
        "2": server("billing", "", "billing.internal"),
        "3": {"provider": "db2", "driver": "db2", "name": "payroll", "configuration": {}},
    }});
    std::fs::write(project.join("data-sources.json"), file.to_string()).unwrap();
    folder
}

#[test]
fn connections_of_other_tools_become_data_sources() {
    let folder = folder_with_connections();
    let secrets = SharedSecrets::default();
    let mut app = Driver::start_with(folder, secrets.clone());
    app.click("New Data Source");
    app.click("Import Connections…");
    app.until_label("2 connections found");
    app.until_label("payroll: db2 is not supported");
    app.click_role(Role::CheckBox, "orders");
    app.screenshot("connections");
    app.click("Import");
    app.until_label("1 data source added");
    app.screenshot("connections imported");
    let sources = Store::new(app.folder.path()).load_sources().unwrap();
    let orders = sources.iter().find(|source| source.name == "orders").unwrap();
    assert_eq!((orders.host.as_str(), orders.folder.as_str()), ("db.internal", "work/shop"));
    assert_eq!(secrets.get(orders.id, Secret::Password).unwrap().as_deref(), Some("secret"));

    app.click_role(Role::Button, "New Data Source or Folder");
    app.click_role(Role::MenuItem, "Import Connections…");
    app.until_label("Already here");
}

#[test]
fn all_connections_are_imported_although_the_keychain_is_locked() {
    let mut app = Driver::start_with(folder_with_connections(), LockedKeychain);
    app.click("New Data Source");
    app.click("Import Connections…");
    app.click_role(Role::CheckBox, "orders");
    app.click_role(Role::CheckBox, "billing");
    app.click("Import");
    app.until_label("locked");
    let sources = Store::new(app.folder.path()).load_sources().unwrap();
    assert_eq!(sources.len(), 2);
}
