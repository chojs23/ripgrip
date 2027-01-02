use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use ripgrip_db::{
    DataSource, Engine, Session, SourceColor, TlsMode, Tunnels,
    connections::{Connection, Found, Reason, find, read_file},
};

/// Encrypted by OpenSSL: `{"postgres-jdbc-1": {"#connection": {"user": "ada", "password": "pa$$ word"},
/// "network/ssh_tunnel": {"user": "tunnel", "password": "gate"}}, "mysql8-2": {"#connection": {"user": "app"}},
/// "profile:office": {"network/ssh_tunnel/profile/office": {"user": "guest", "password": "door"}}}`
const LOGINS: &str = "AAECAwQFBgcICQoLDA0ODz5TPlgh6DpNnKqkJUAkSBO91/YiNdW4ZoDzryPUbk/BH/2CxiRzM89eBj/Xef8bJprhFnXvbheUJFrhYvHhVzJn\
    OhfwmzbZlp98iBj/+iP6nAho5MNERRP8MV5JHe2gqBfJuwv/XQZVFfKOUUCPnh1xOOZv/VHbTxNyIEscocdD/O1fF6xfmkFGq0Hn161Xj5hC\
    dR7tjoK+8MnKADj/7tP7l17QMujR5CTSY1c26R9cNEl1W9g+CGKAg8XqCF8+RFDKZGfSOPhYEztKMQPhsfLpUgt8pzdrReTBQFsKAWhRG/za\
    yv2PYllo//fq6HZy4CJKNa8HmktiQmxIwG0/ksgfx58InTXm22VurRQSg6Vo";

fn write(path: PathBuf, text: impl AsRef<[u8]>) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

fn take(found: &mut Found, name: &str) -> Connection {
    let at = found.connections.iter().position(|connection| connection.source.name == name);
    found.connections.remove(at.unwrap_or_else(|| panic!("{name} is missing")))
}

fn password(connection: &Connection) -> Option<&str> {
    connection.credentials.password.as_deref()
}

/// Where the source leads, as a URL without the password.
fn place(source: &DataSource) -> String {
    format!("{}@{}:{}/{}", source.user, source.host, source.port, source.database)
}

fn reasons(found: &Found) -> Vec<(&str, &Reason)> {
    found.problems.iter().map(|problem| (problem.name.as_str(), &problem.reason)).collect()
}

#[test]
fn connections_of_dbeaver_come_with_their_passwords_and_folders() {
    let home = tempfile::tempdir().unwrap();
    let project = home.path().join("Library/DBeaverData/workspace6/General/.dbeaver");
    write(project.join("credentials-config.json"), STANDARD.decode(LOGINS).unwrap());
    let file = r#"{
        "folders": {"work": {}, "work/shop": {"parent": "work"}},
        "network-profiles": {"office": {"handlers": {
            "ssh_tunnel": {"enabled": true, "properties": {"host": "office.example.com", "port": 22}}
        }}},
        "connections": {
            "postgres-jdbc-1": {
                "provider": "postgresql", "driver": "postgres-jdbc", "name": "orders", "folder": "work/shop",
                "description": "Ask Ada first", "read-only": true,
                "configuration": {
                    "host": "db.internal", "port": "5433", "database": "shop", "type": "prod",
                    "url": "jdbc:postgresql://db.internal:5433/shop", "configurationType": "MANUAL",
                    "handlers": {
                        "ssh_tunnel": {"type": "TUNNEL", "enabled": true, "properties": {
                            "host": "gate.example.com", "port": 2222, "authType": "PUBLIC_KEY", "keyPath": "/keys/gate",
                            "jumpServer0.enabled": true
                        }},
                        "postgre_ssl": {"type": "CONFIG", "enabled": true, "properties": {
                            "sslMode": "verify-ca", "ssl.ca.cert": "/keys/ca.pem"
                        }}
                    }
                }
            },
            "mysql8-2": {
                "provider": "mysql", "driver": "mysql8", "name": "blog",
                "configuration": {
                    "configurationType": "URL", "url": "jdbc:mysql://localhost:3307/blog?useSSL=false",
                    "config-profile": "office"
                }
            },
            "sqlite-3": {
                "provider": "sqlite", "driver": "sqlite_jdbc", "name": "notes",
                "configuration": {"database": "/data/notes.db", "url": "jdbc:sqlite:/data/notes.db"}
            },
            "oracle-4": {
                "provider": "oracle", "driver": "oracle_thin", "name": "payroll",
                "configuration": {
                    "host": "old", "port": "1522", "database": "XE", "url": "jdbc:oracle:thin:@old:1522:XE", "user": "sys",
                    "password": " tiger ",
                    "provider-properties": {"@dbeaver-sid-service@": "SID", "@dbeaver-internal-logon@": "SYSDBA"}
                }
            },
            "db2-5": {
                "provider": "db2", "driver": "db2", "name": "archive",
                "configuration": {"host": "old", "port": "50000", "url": "jdbc:db2://old:50000/archive"}
            }
        }
    }"#;
    write(project.join("data-sources.json"), file);

    let mut found = find(home.path());
    let orders = take(&mut found, "orders");
    assert_eq!(place(&orders.source), "ada@db.internal:5433/shop");
    assert_eq!((password(&orders), orders.credentials.ssh.as_deref()), (Some("pa$$ word"), Some("gate")));
    let ssh = orders.source.ssh.unwrap();
    assert_eq!((ssh.server.as_str(), ssh.key_file.as_str()), ("tunnel@gate.example.com:2222", "/keys/gate"));
    assert_eq!((orders.source.tls, orders.source.tls_files.ca.as_str()), (TlsMode::VerifyCa, "/keys/ca.pem"));
    assert_eq!((orders.source.folder.as_str(), orders.source.comment.as_str()), ("work/shop", "Ask Ada first"));
    assert_eq!((orders.source.read_only, orders.source.color), (true, Some(SourceColor::Red)));
    assert_eq!(orders.origin, "DBeaver");

    let blog = take(&mut found, "blog");
    assert_eq!((blog.source.engine, place(&blog.source)), (Engine::Mysql, "app@localhost:3307/blog".into()));
    assert_eq!((blog.source.tls, password(&blog)), (TlsMode::Disable, None));
    assert_eq!(blog.source.ssh.unwrap().server, "guest@office.example.com:22");
    assert_eq!(blog.credentials.ssh.as_deref(), Some("door"));
    let notes = take(&mut found, "notes");
    assert_eq!((notes.source.engine, notes.source.database.as_str()), (Engine::Sqlite, "/data/notes.db"));
    let payroll = take(&mut found, "payroll");
    assert_eq!(place(&payroll.source), "sys as sysdba@old:1522/XE");
    assert_eq!((payroll.source.engine, password(&payroll)), (Engine::Oracle, Some(" tiger ")));
    assert!(found.connections.is_empty());
    let unknown = Reason::Unknown("db2".into());
    assert_eq!(reasons(&found), [("orders", &Reason::JumpServer), ("archive", &unknown)]);
}

/// Writes a list as TablePlus does.
fn property_list(path: PathBuf, rows: &str) -> PathBuf {
    let start = r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><array>"#;
    write(path, format!("{start}{rows}</array></plist>"))
}

fn row(texts: &[(&str, &str)], rest: &str) -> String {
    let texts = texts.iter().map(|(key, text)| format!("<key>{key}</key><string>{text}</string>"));
    format!("<dict>{}{rest}</dict>", texts.collect::<String>())
}

#[test]
fn connections_of_tableplus_come_with_their_groups() {
    let home = tempfile::tempdir().unwrap();
    let data = home.path().join("Library/Application Support/com.tinyapp.TablePlus/Data");
    property_list(data.join("ConnectionGroups.plist"), &row(&[("ID", "G1"), ("Name", "Work")], ""));
    let orders = row(
        &[
            ("ID", "1"),
            ("ConnectionName", "orders"),
            ("GroupID", "G1"),
            ("Driver", "MySQL"),
            ("DatabaseHost", "db.internal"),
            ("DatabasePort", "3307"),
            ("DatabaseName", "shop"),
            ("DatabaseUser", "ada"),
            ("Enviroment", "production"),
            ("ServerAddress", "gate.example.com"),
            ("ServerPort", "22"),
            ("ServerUser", "tunnel"),
            ("ServerPrivateKeyName", "Import a private key..."),
        ],
        "<key>isOverSSH</key><true/><key>isUsePrivateKey</key><true/><key>tLSMode</key><integer>3</integer>
        <key>TlsKeyPaths</key><array><string></string><string></string><string>/keys/ca.pem</string></array>",
    );
    let notes = row(&[("ConnectionName", "notes"), ("Driver", "SQLite"), ("DatabasePath", "/data/notes.db")], "");
    let events = row(&[("ConnectionName", "events"), ("Driver", "Cassandra"), ("DatabaseHost", "old")], "");
    property_list(data.join("Connections.plist"), &[orders, notes, events].concat());

    let mut found = find(home.path());
    let orders = take(&mut found, "orders");
    assert_eq!((orders.source.engine, place(&orders.source)), (Engine::Mysql, "ada@db.internal:3307/shop".into()));
    assert_eq!((orders.source.folder.as_str(), orders.source.color), ("Work", Some(SourceColor::Red)));
    assert_eq!((orders.source.tls, orders.source.tls_files.ca.as_str()), (TlsMode::VerifyCa, "/keys/ca.pem"));
    let ssh = orders.source.ssh.unwrap();
    assert_eq!((ssh.server.as_str(), ssh.key_file.as_str()), ("tunnel@gate.example.com:22", ""));
    assert_eq!(take(&mut found, "notes").source.database, "/data/notes.db");
    assert_eq!(reasons(&found), [("events", &Reason::Unknown("Cassandra".into()))]);
}

#[test]
fn databases_of_a_compose_file_are_at_their_published_ports() {
    let folder = tempfile::tempdir().unwrap();
    let project = folder.path().join("store");
    write(project.join(".env"), "# Of this project\nDB_PASSWORD='s3cret # 1'\nDB_PORT=6000\nEMPTY=\n");
    write(project.join("cache.env"), "export REDIS_PASSWORD=${DB_PORT}x\n");
    let file = r#"
x-login: &login
  POSTGRES_USER: ada
  POSTGRES_PASSWORD: ${DB_PASSWORD:?missing}
services:
  db:
    image: registry.example.com:5000/postgis/postgis:17-3.5
    environment:
      <<: *login
      POSTGRES_DB: ${DB_NAME:-${EMPTY:-shop}}
    ports: ["127.0.0.1:${DB_PORT}:5432"]
  blog:
    image: mariadb:11
    environment: [MARIADB_ROOT_PASSWORD=a$$b=c, MARIADB_DATABASE=blog]
    ports:
      - 8080:8080
      - target: 3306
        published: 3310
  cache:
    image: redis:8
    command: redis-server --requirepass "open sesame"
    ports:
      - 6379:6379
  queue:
    image: valkey/valkey
    env_file: cache.env
    ports: [6380:6379/tcp]
  open:
    image: redis
    command: redis-server --requirepass "" --appendonly yes
    ports: [7000-7002:6378-6380]
  events:
    image: mongo
    ports: ["27017"]
  web:
    build: .
    ports: [80:80]
"#;
    let mut found = read_file(&write(project.join("compose.yaml"), file)).unwrap();
    let db = take(&mut found, "store-db");
    assert_eq!((db.source.engine, place(&db.source)), (Engine::Postgres, "ada@localhost:6000/shop".into()));
    assert_eq!((password(&db), db.origin.as_str()), (Some("s3cret # 1"), "compose.yaml"));
    let blog = take(&mut found, "store-blog");
    assert_eq!((place(&blog.source).as_str(), password(&blog)), ("root@localhost:3310/blog", Some("a$b=c")));
    let cache = take(&mut found, "store-cache");
    assert_eq!((place(&cache.source).as_str(), password(&cache)), ("@localhost:6379/", Some("open sesame")));
    let queue = take(&mut found, "store-queue");
    assert_eq!((place(&queue.source).as_str(), password(&queue)), ("@localhost:6380/", Some("6000x")));
    let open = take(&mut found, "store-open");
    assert_eq!((place(&open.source).as_str(), password(&open)), ("@localhost:7001/", None));
    assert!(found.connections.is_empty());
    assert_eq!(reasons(&found), [("store-events", &Reason::NoPort)]);
}

/// The file is that of this repository.
#[tokio::test]
#[ignore = "needs docker compose up"]
async fn the_databases_of_a_compose_file_take_the_logins_from_it() {
    let found = read_file(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compose.yaml")).unwrap();
    let engines: HashSet<_> = found.connections.iter().map(|connection| connection.source.engine.label()).collect();
    assert_eq!(engines.len(), 9, "{engines:?}");
    // The password of its Redis is in the middle of a script.
    let others = found.connections.iter().filter(|connection| connection.source.engine != Engine::Redis);
    for Connection { source, credentials, .. } in others {
        if let Err(error) = Session::connect(source, credentials, &Tunnels::default()).await {
            panic!("{}: {error}", source.name);
        }
    }
}
