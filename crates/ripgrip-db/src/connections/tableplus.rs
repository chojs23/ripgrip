//! TablePlus has all connections in one list of properties, and the names of their groups in another one.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use plist::{Dictionary, Value};

use super::{Found, Reason, bytes, no_connections, server, some, ssh, tls_at};
use crate::{Credentials, DataSource, Engine, Result, SourceColor, TlsMode};

const GROUPS: &str = "ConnectionGroups.plist";

/// The modes in the order of its menu, which the file only has the number of.
const POSTGRES_TLS: &[TlsMode] = &[
    TlsMode::Prefer,
    TlsMode::Disable,
    TlsMode::Require,
    // This one is `allow`, which tries without encryption first. Nobody misses that order.
    TlsMode::Prefer,
    TlsMode::VerifyCa,
    TlsMode::VerifyFull,
];
const MYSQL_TLS: &[TlsMode] =
    &[TlsMode::Prefer, TlsMode::Disable, TlsMode::Require, TlsMode::VerifyCa, TlsMode::VerifyFull];
const MARIADB_TLS: &[TlsMode] = &[TlsMode::Prefer, TlsMode::Require, TlsMode::VerifyFull];
const MONGO_TLS: &[TlsMode] = &[TlsMode::Disable, TlsMode::VerifyFull, TlsMode::Require];
const REDIS_TLS: &[TlsMode] = &[TlsMode::Disable, TlsMode::Require, TlsMode::VerifyCa];
const OTHER_TLS: &[TlsMode] = &[TlsMode::Prefer];

/// Those of the usual app, and of the one from Setapp.
pub fn files(home: &Path) -> Vec<PathBuf> {
    let file = |app| home.join("Library/Application Support").join(app).join("Data/Connections.plist");
    let files = ["com.tinyapp.TablePlus", "com.tinyapp.TablePlus-setapp"].map(file);
    files.into_iter().filter(|path| path.is_file()).collect()
}

pub fn read(path: &Path, found: &mut Found) -> Result<()> {
    let rows = rows(path)?.ok_or_else(no_connections)?;
    // Without the other file, the connections only have no folder.
    let groups = rows_or_none(&path.with_file_name(GROUPS));
    let groups: HashMap<_, _> = groups.iter().map(|group| (text(group, "ID"), text(group, "Name"))).collect();
    for row in &rows {
        let name = text(row, "ConnectionName");
        let source = source(row).map(|(source, credentials)| {
            // A slash in a name would make two folders out of it.
            let folder = groups.get(&text(row, "GroupID")).map(|name| name.replace('/', " ").trim().to_owned());
            (DataSource { folder: folder.unwrap_or_default(), ..source }, credentials)
        });
        found.add(&name, "TablePlus", source);
    }
    Ok(())
}

/// `None` if this is a list of something else.
fn rows(path: &Path) -> Result<Option<Vec<Dictionary>>> {
    let file = Value::from_reader(std::io::Cursor::new(bytes(path)?)).map_err(|_| no_connections())?;
    let rows = file.into_array().map(|rows| rows.into_iter().filter_map(Value::into_dictionary).collect::<Vec<_>>());
    Ok(rows.filter(|rows| rows.iter().all(|row| row.contains_key("Driver"))))
}

fn rows_or_none(path: &Path) -> Vec<Dictionary> {
    let file = Value::from_file(path).ok().and_then(Value::into_array).unwrap_or_default();
    file.into_iter().filter_map(Value::into_dictionary).collect()
}

fn source(row: &Dictionary) -> std::result::Result<(DataSource, Credentials), Reason> {
    let driver = text(row, "Driver");
    let (engine, modes) = match driver.to_ascii_lowercase().replace(' ', "").as_str() {
        "postgresql" => (Engine::Postgres, POSTGRES_TLS),
        "cockroach" => (Engine::Cockroach, POSTGRES_TLS),
        "redshift" => (Engine::Redshift, POSTGRES_TLS),
        "mysql" => (Engine::Mysql, MYSQL_TLS),
        "mariadb" => (Engine::Mysql, MARIADB_TLS),
        "sqlite" => (Engine::Sqlite, OTHER_TLS),
        "duckdb" => (Engine::DuckDb, OTHER_TLS),
        "clickhouse" => (Engine::ClickHouse, OTHER_TLS),
        "oracle" => (Engine::Oracle, OTHER_TLS),
        "mongo" | "mongodb" => (Engine::MongoDb, MONGO_TLS),
        "redis" => (Engine::Redis, REDIS_TLS),
        name if name.contains("sqlserver") => (Engine::SqlServer, OTHER_TLS),
        _ => return Err(Reason::Unknown(driver)),
    };
    let host = text(row, "DatabaseHost");
    let mut credentials = Credentials::default();
    let mut source = if engine.is_file() {
        let path = some(text(row, "DatabasePath")).or_else(|| some(host)).ok_or(Reason::NoHost)?;
        DataSource { database: path, ..DataSource::new(engine) }
    } else if host.contains("://") {
        // The field also takes a whole URL, which then goes before the others.
        let mut source = DataSource::new(engine);
        credentials.password = source.read_url(&host).map_err(|error| Reason::Broken(error.message))?.password;
        source
    } else {
        let source = server(engine, &host, text(row, "DatabasePort").parse().ok())?;
        let tls = tls_at(modes, text(row, "tLSMode").parse().unwrap_or(0));
        DataSource { database: text(row, "DatabaseName"), tls, ..source }
    };
    if source.user.is_empty() && !engine.is_file() {
        source.user = text(row, "DatabaseUser");
    }

    let keys = row.get("TlsKeyPaths").and_then(Value::as_array);
    let key = |index: usize| keys.and_then(|keys| keys.get(index)?.as_string()).unwrap_or_default().to_owned();
    (source.tls_files.key, source.tls_files.certificate, source.tls_files.ca) = match engine {
        // MongoDB has the key and the certificate in one file.
        Engine::MongoDb => (key(0), key(0), key(1)),
        _ => (key(0), key(1), key(2)),
    };

    if is_on(row, "isOverSSH") {
        // Without a file, this has a text that asks for one.
        let key_file = Some(text(row, "ServerPrivateKeyName")).filter(|name| name.contains(['/', '\\']));
        let key_file = key_file.filter(|_| is_on(row, "isUsePrivateKey")).unwrap_or_default();
        let port = text(row, "ServerPort").parse().ok();
        source.ssh = Some(ssh(&text(row, "ServerUser"), &text(row, "ServerAddress"), port, &key_file));
    }
    // Its name of this field is misspelled.
    source.color = (text(row, "Enviroment") == "production").then_some(SourceColor::Red);
    Ok((source, credentials))
}

/// Numbers are texts in some versions.
fn text(row: &Dictionary, key: &str) -> String {
    match row.get(key) {
        Some(Value::String(text)) => text.trim().to_owned(),
        Some(Value::Integer(number)) => number.to_string(),
        _ => String::new(),
    }
}

fn is_on(row: &Dictionary, key: &str) -> bool {
    row.get(key).and_then(Value::as_boolean) == Some(true) || text(row, key) == "1"
}
