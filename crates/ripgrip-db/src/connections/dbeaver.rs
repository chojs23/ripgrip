//! Each project of DBeaver has a `data-sources.json`. Users and passwords are in `credentials-config.json` next to it.

use std::path::{Path, PathBuf};

use aes::Aes128;
use cbc::{
    Decryptor,
    cipher::{BlockModeDecrypt as _, KeyIvInit as _, block_padding::Pkcs7},
};
use serde_json::{Map, Value};

use super::{Found, Reason, bytes, folders, no_connections, server, some, ssh};
use crate::{
    Credentials, DataSource, DbError, Engine, Result, SourceColor, TlsMode, source_folders::folder_path,
    source_url::tls_mode,
};

/// DBeaver encrypts the file with this key on every computer. It is in its public source, so it only hides the
/// passwords from a quick look.
const KEY: [u8; 16] = [0xba, 0xbb, 0x4a, 0x9f, 0x77, 0x4a, 0xb8, 0x53, 0xc9, 0x6c, 0x2d, 0x65, 0x3d, 0xfe, 0x54, 0x4a];

const FILE: &str = "data-sources";
const LOGINS: &str = "credentials-config";

/// The files of all projects.
pub fn files(home: &Path) -> Vec<PathBuf> {
    let places = [
        "Library",
        "AppData/Roaming",
        ".local/share",
        ".var/app/io.dbeaver.DBeaverCommunity/data",
        "snap/dbeaver-ce/current/.local/share",
    ];
    let workspaces = places.iter().flat_map(|place| folders(&home.join(place).join("DBeaverData")));
    let projects = workspaces.flat_map(|workspace| folders(&workspace));
    projects.flat_map(|project| files_in(&project.join(".dbeaver"))).collect()
}

/// A project can have several, such as `data-sources-2.json`.
fn files_in(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let is_one = |path: &PathBuf| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        name.starts_with(FILE) && name.ends_with(".json")
    };
    let mut files: Vec<_> = entries.filter(is_one).collect();
    files.sort();
    files
}

pub fn read(path: &Path, found: &mut Found) -> Result<()> {
    let file: Value = serde_json::from_slice(&bytes(path)?).map_err(|_| no_connections())?;
    let connections = file["connections"].as_object().ok_or_else(no_connections)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let logins = path.with_file_name(name.replacen(FILE, LOGINS, 1));
    let logins = match logins.is_file() && *name != *logins.file_name().unwrap_or_default() {
        true => bytes(&logins).and_then(|bytes| decrypt(&bytes)),
        false => Ok(Value::Null),
    };
    // With a master password, DBeaver has a key of its own. The connections are still worth having.
    let logins = logins.unwrap_or_else(|error| {
        found.problem("DBeaver", Reason::Broken(error.message));
        Value::Null
    });
    for (id, connection) in connections {
        let name = text(&connection["name"]);
        let reader = Reader { id, connection, logins: &logins, profiles: &file["network-profiles"] };
        found.add(&name, "DBeaver", reader.source());
        if text(&reader.handler("ssh_tunnel").0["properties"]["jumpServer0.enabled"]) == "true" {
            found.problem(&name, Reason::JumpServer);
        }
    }
    Ok(())
}

fn decrypt(bytes: &[u8]) -> Result<Value> {
    let broken = || DbError::query("The passwords of DBeaver cannot be read");
    let (start, text) = bytes.split_at_checked(16).ok_or_else(broken)?;
    let start: [u8; 16] = start.try_into().map_err(|_| broken())?;
    let text = Decryptor::<Aes128>::new(&KEY.into(), &start.into()).decrypt_padded_vec::<Pkcs7>(text);
    serde_json::from_slice(&text.map_err(|_| broken())?).map_err(|_| broken())
}

struct Reader<'a> {
    id: &'a str,
    connection: &'a Value,
    /// All that the other file has.
    logins: &'a Value,
    profiles: &'a Value,
}

impl Reader<'_> {
    fn source(&self) -> std::result::Result<(DataSource, Credentials), Reason> {
        let configuration = &self.connection["configuration"];
        let (provider, driver) = (text(&self.connection["provider"]), text(&self.connection["driver"]));
        let url = text(&configuration["url"]).replacen("jdbc:jtds:", "jdbc:", 1);
        let (host, database) = (text(&configuration["host"]), text(&configuration["database"]));
        let engine = engine(&provider, &driver);

        let mut source = DataSource::new(engine.unwrap_or(Engine::Postgres));
        let mut credentials = Credentials::default();
        let has_fields = if source.engine.is_file() { !database.is_empty() } else { !host.is_empty() };
        if engine.is_none() || !has_fields || text(&configuration["configurationType"]) == "URL" {
            // Drivers that DBeaver does not know itself only have a URL.
            let extras = source.read_url(&url).map_err(|_| match engine {
                Some(_) => Reason::NoHost,
                None => Reason::Unknown(if provider == "generic" { driver } else { provider }),
            })?;
            credentials.password = extras.password;
        } else if source.engine.is_file() {
            source.database = database;
        } else {
            source = server(source.engine, &host, number(&configuration["port"]))?;
            source.database = database;
        }

        let login = &self.logins[self.id]["#connection"];
        let of_login = |key: &str| some(text(&login[key])).or_else(|| some(text(&configuration[key])));
        source.user = of_login("user").unwrap_or(source.user);
        let passwords = [&login["password"], &configuration["password"]];
        credentials.password = passwords.into_iter().find_map(password).or(credentials.password);
        let role = text(&configuration["provider-properties"]["@dbeaver-internal-logon@"]);
        if source.engine == Engine::Oracle && !role.is_empty() && !role.eq_ignore_ascii_case("normal") {
            source.user += &format!(" as {}", role.to_lowercase());
        }
        self.read_tls(&mut source);

        let (tunnel, login) = self.handler("ssh_tunnel");
        if tunnel["enabled"] == true {
            let way = &tunnel["properties"];
            let of_login = |key: &str| some(text(&tunnel[key])).or_else(|| some(text(&login[key])));
            let key_file = if way["authType"] == "PUBLIC_KEY" { text(&way["keyPath"]) } else { String::new() };
            let user = of_login("user").unwrap_or_default();
            source.ssh = Some(ssh(&user, &text(&way["host"]), number(&way["port"]), &key_file));
            credentials.ssh = [&tunnel["password"], &login["password"]].into_iter().find_map(password);
        }

        source.folder = folder_path(&text(&self.connection["folder"]));
        source.comment = text(&self.connection["description"]);
        source.read_only = self.connection["read-only"] == true;
        source.color = (configuration["type"] == "prod").then_some(SourceColor::Red);
        Ok((source, credentials))
    }

    /// What the connection says about a part of the network, and the login for it. Both can be in a profile, which
    /// several connections share.
    fn handler(&self, name: &str) -> (&Value, &Value) {
        let configuration = &self.connection["configuration"];
        let own = &configuration["handlers"][name];
        let profile = text(&configuration["config-profile"]);
        let shared = &self.profiles[&profile]["handlers"][name];
        if own["enabled"] == true || shared.is_null() {
            return (own, &self.logins[self.id][format!("network/{name}")]);
        }
        (shared, &self.logins[format!("profile:{profile}")][format!("network/{name}/profile/{profile}")])
    }

    fn read_tls(&self, source: &mut DataSource) {
        let options = |value: &Value| -> Vec<(String, String)> {
            let options = value.as_object().into_iter().flat_map(Map::iter);
            options.map(|(name, value)| (name.clone(), text(value))).collect()
        };
        // The driver has options of its own, which the page for SSL goes before.
        let of_driver = options(&self.connection["configuration"]["properties"]);
        let of_driver: Vec<_> = of_driver.iter().map(|(name, value)| (name.as_str(), value.clone())).collect();
        source.tls = tls_mode(source.engine, &of_driver).unwrap_or(source.tls);

        let handler = ["postgre_ssl", "mysql_ssl", "mssql_ssl"].map(|name| self.handler(name).0);
        let Some(handler) = handler.into_iter().find(|handler| handler["enabled"] == true) else { return };
        let properties = &handler["properties"];
        let is_on = |name: &str| text(&properties[name]) == "true";
        let mode = [("sslmode", text(&properties["sslMode"]))];
        source.tls = match source.engine {
            Engine::Mysql if is_on("ssl.verify.server") => TlsMode::VerifyCa,
            Engine::Mysql if is_on("ssl.require") => TlsMode::Require,
            Engine::Mysql => TlsMode::Prefer,
            Engine::SqlServer if is_on("sslTrustServerCertificate") => TlsMode::Require,
            Engine::SqlServer => TlsMode::VerifyFull,
            engine => tls_mode(engine, &mode).unwrap_or(TlsMode::Require),
        };
        let file = |name: &str| text(&properties[name]);
        source.tls_files.ca = file("ssl.ca.cert");
        source.tls_files.certificate = file("ssl.client.cert");
        source.tls_files.key = file("ssl.client.key");
    }
}

/// `None` for a driver that the user has added, and for what the app does not know.
fn engine(provider: &str, driver: &str) -> Option<Engine> {
    let has = |part: &str| provider.contains(part) || driver.contains(part);
    Some(match provider {
        _ if has("cockroach") => Engine::Cockroach,
        _ if has("redshift") => Engine::Redshift,
        _ if has("duckdb") => Engine::DuckDb,
        _ if has("clickhouse") => Engine::ClickHouse,
        "oracle" => Engine::Oracle,
        "postgresql" => Engine::Postgres,
        "mysql" | "mariadb" => Engine::Mysql,
        "sqlite" if !has("libsql") => Engine::Sqlite,
        "sqlserver" | "mssql" if !has("sybase") && !has("sypase") && !has("sap_") => Engine::SqlServer,
        "mongo" | "mongodb" => Engine::MongoDb,
        "redis" => Engine::Redis,
        _ => return None,
    })
}

/// DBeaver writes most numbers and some switches as texts.
fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.trim().to_owned(),
        Value::Number(number) => number.to_string(),
        Value::Bool(is_on) => is_on.to_string(),
        _ => String::new(),
    }
}

/// Spaces at its ends belong to it.
fn password(value: &Value) -> Option<String> {
    value.as_str().filter(|text| !text.is_empty()).map(str::to_owned)
}

fn number(value: &Value) -> Option<u16> {
    text(value).parse().ok()
}
