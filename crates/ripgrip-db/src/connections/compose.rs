//! The databases in a file of Docker Compose, with the ports that they have on this computer.
//!
//! Files that this one extends or includes are not read, as Docker finds them by rules of its own.

use std::{collections::HashMap, path::Path};

use serde_json::Value;

use super::{Found, Reason, bytes, no_connections, server, some};
use crate::{Credentials, DataSource, Engine, Result, TlsMode};

type Variables = HashMap<String, String>;

pub fn read(path: &Path, found: &mut Found) -> Result<()> {
    let text = String::from_utf8(bytes(path)?).map_err(|_| no_connections())?;
    let file: Value = serde_saphyr::from_str(&text).map_err(|_| no_connections())?;
    let services = file["services"].as_object().ok_or_else(no_connections)?;
    let folder = path.parent().unwrap_or(Path::new(""));
    let variables = read_variables(&folder.join(".env"), &Variables::new());
    let project = some(text_of(&file["name"], &variables));
    let project = project.or_else(|| Some(folder.file_name()?.to_string_lossy().into_owned())).unwrap_or_default();

    let origin = path.file_name().unwrap_or_default().to_string_lossy();
    for (name, service) in services {
        let Some(engine) = engine(&text_of(&service["image"], &variables)) else { continue };
        let name = if project.is_empty() { name.clone() } else { format!("{project}-{name}") };
        found.add(&name, &origin, source(engine, &Service { service, folder, variables: &variables }));
    }
    Ok(())
}

/// Recognizes the image by its last name, as many have a registry of their own.
fn engine(image: &str) -> Option<Engine> {
    let image = image.split('@').next().unwrap_or_default();
    let name = image.rsplit('/').next().unwrap_or_default().split(':').next().unwrap_or_default();
    Some(match name {
        "postgres" | "postgresql" | "postgis" | "timescaledb" | "timescaledb-ha" | "pgvector" => Engine::Postgres,
        "cockroach" => Engine::Cockroach,
        "mysql" | "mysql-server" | "mariadb" | "percona" | "percona-server" => Engine::Mysql,
        "mongo" | "mongodb" | "mongodb-community-server" => Engine::MongoDb,
        "redis" | "redis-stack" | "redis-stack-server" | "valkey" | "keydb" => Engine::Redis,
        "dynamodb-local" => Engine::DynamoDb,
        "clickhouse" | "clickhouse-server" => Engine::ClickHouse,
        "server" if image.contains("mssql/") => Engine::SqlServer,
        "azure-sql-edge" => Engine::SqlServer,
        "oracle-free" | "oracle-xe" => Engine::Oracle,
        "free" | "express" | "enterprise" if image.contains("oracle.com/database/") => Engine::Oracle,
        _ => return None,
    })
}

struct Service<'a> {
    service: &'a Value,
    folder: &'a Path,
    variables: &'a Variables,
}

fn source(engine: Engine, service: &Service) -> std::result::Result<(DataSource, Credentials), Reason> {
    let usual = if engine == Engine::DynamoDb { 8000 } else { engine.default_port() };
    let inner = service.option("--port").and_then(|port| port.parse().ok()).unwrap_or(usual);
    let (host, port) = service.address(inner).ok_or(Reason::NoPort)?;
    let settings = service.environment();
    let setting = |names: &[&str]| names.iter().find_map(|name| some(settings.get(*name)?.as_str()));
    let mut source = server(engine, &host, Some(port))?;
    let mut password = None;
    match engine {
        Engine::Postgres | Engine::Redshift => {
            source.user = setting(&["POSTGRES_USER", "POSTGRESQL_USERNAME"]).unwrap_or("postgres".into());
            password = setting(&["POSTGRES_PASSWORD", "POSTGRESQL_PASSWORD"]);
            // The image makes a database with the name of the user.
            let database = setting(&["POSTGRES_DB", "POSTGRESQL_DATABASE"]);
            source.database = database.unwrap_or_else(|| source.user.clone());
        }
        Engine::Cockroach => {
            source.user = setting(&["COCKROACH_USER"]).unwrap_or("root".into());
            password = setting(&["COCKROACH_PASSWORD"]);
            source.database = setting(&["COCKROACH_DATABASE"]).unwrap_or("defaultdb".into());
            if service.command().iter().any(|word| word == "--insecure") {
                source.tls = TlsMode::Disable;
            }
        }
        Engine::Mysql => {
            source.user = setting(&["MYSQL_USER", "MARIADB_USER"]).unwrap_or("root".into());
            password = match source.user.as_str() {
                "root" => setting(&["MYSQL_ROOT_PASSWORD", "MARIADB_ROOT_PASSWORD"]),
                _ => setting(&["MYSQL_PASSWORD", "MARIADB_PASSWORD"]),
            };
            source.database = setting(&["MYSQL_DATABASE", "MARIADB_DATABASE"]).unwrap_or_default();
        }
        Engine::MongoDb => {
            source.user = setting(&["MONGO_INITDB_ROOT_USERNAME", "MONGODB_INITDB_ROOT_USERNAME"]).unwrap_or_default();
            password = setting(&["MONGO_INITDB_ROOT_PASSWORD", "MONGODB_INITDB_ROOT_PASSWORD"]);
            source.database = setting(&["MONGO_INITDB_DATABASE"]).unwrap_or_default();
        }
        Engine::SqlServer => {
            source.user = "sa".into();
            password = setting(&["MSSQL_SA_PASSWORD", "SA_PASSWORD"]);
        }
        Engine::Oracle => {
            // The images of Oracle itself only know the user `system`.
            source.user = setting(&["APP_USER"]).unwrap_or("system".into());
            password = match source.user.as_str() {
                "system" => setting(&["ORACLE_PASSWORD", "ORACLE_PWD"]),
                _ => setting(&["APP_USER_PASSWORD"]),
            };
            let usual = if service.text("image").contains("-free") || service.text("image").contains("/free") {
                "FREEPDB1"
            } else if service.text("image").contains("enterprise") {
                "ORCLPDB1"
            } else {
                "XEPDB1"
            };
            source.database = setting(&["ORACLE_DATABASE", "ORACLE_PDB"]).unwrap_or(usual.into());
        }
        Engine::Redis => {
            let given = service.option("--requirepass").and_then(some);
            password = given.or_else(|| setting(&["REDIS_PASSWORD", "VALKEY_PASSWORD"]));
        }
        Engine::DynamoDb => {
            source.host = format!("http://{host}:{port}");
            source.port = engine.default_port();
            // It takes any key, but not none.
            (source.user, password) = ("local".into(), Some("local".into()));
            source.database = "us-east-1".into();
        }
        Engine::ClickHouse => {
            source.user = setting(&["CLICKHOUSE_USER", "CLICKHOUSE_ADMIN_USER"]).unwrap_or("default".into());
            password = setting(&["CLICKHOUSE_PASSWORD", "CLICKHOUSE_ADMIN_PASSWORD"]);
            source.database = setting(&["CLICKHOUSE_DB"]).unwrap_or_default();
        }
        Engine::Sqlite | Engine::DuckDb => {}
    }
    Ok((source, Credentials { password, ssh: None }))
}

impl Service<'_> {
    /// Where the port of the container is on this computer.
    fn address(&self, inner: u16) -> Option<(String, u16)> {
        if self.text("network_mode") == "host" {
            return Some(("localhost".into(), inner));
        }
        let ports = self.service["ports"].as_array()?;
        ports.iter().find_map(|port| {
            let (ip, outer, target) = match port {
                Value::Object(port) => {
                    let part = |name: &str| text_of(&port.get(name).cloned().unwrap_or_default(), self.variables);
                    (part("host_ip"), part("published"), part("target"))
                }
                port => {
                    let port = text_of(port, self.variables);
                    // From the right, as the address can have colons.
                    let mut parts = port.split('/').next().unwrap_or_default().rsplitn(3, ':').map(str::to_owned);
                    let (target, outer) = (parts.next()?, parts.next()?);
                    (parts.next().unwrap_or_default(), outer, target)
                }
            };
            let ((first, last), (start, end)) = (port_range(&outer)?, port_range(&target)?);
            // `5432-5433:5432-5433` are as many ports on both sides.
            let fits = (start..=end).contains(&inner) && last.checked_sub(first) == Some(end - start);
            let outer = fits.then(|| first + (inner - start))?;
            let host = match ip.trim_matches(['[', ']']) {
                "" | "0.0.0.0" | "::" | "127.0.0.1" | "::1" => "localhost",
                ip => ip,
            };
            Some((host.to_owned(), outer))
        })
    }

    fn environment(&self) -> Variables {
        let mut settings = Variables::new();
        let files = match &self.service["env_file"] {
            Value::Array(files) => files.iter().collect(),
            file => vec![file],
        };
        for file in files {
            let path = some(text_of(&file["path"], self.variables)).or_else(|| some(text_of(file, self.variables)));
            if let Some(path) = path {
                settings.extend(read_variables(&self.folder.join(path), self.variables));
            }
        }
        // A name alone takes the value from outside.
        let outer = |name: &str| self.variables.get(name).cloned().unwrap_or_default();
        match &self.service["environment"] {
            Value::Object(own) => settings.extend(own.iter().map(|(name, value)| {
                let value = if value.is_null() { outer(name) } else { text_of(value, self.variables) };
                (name.clone(), value)
            })),
            Value::Array(own) => settings.extend(own.iter().map(|line| {
                let line = text_of(line, self.variables);
                let (name, value) = line.split_once('=').map_or((&*line, None), |(name, value)| (name, Some(value)));
                (name.to_owned(), value.map_or_else(|| outer(name), str::to_owned))
            })),
            _ => {}
        }
        settings
    }

    fn command(&self) -> Vec<String> {
        match &self.service["command"] {
            Value::Array(words) => words.iter().map(|word| text_of(word, self.variables)).collect(),
            line => words(&text_of(line, self.variables)),
        }
    }

    /// From `--name value` or `--name=value` in the command.
    fn option(&self, name: &str) -> Option<String> {
        let mut words = self.command().into_iter();
        let word = words.find(|word| word.split('=').next() == Some(name))?;
        word.split_once('=').map(|(_, value)| value.to_owned()).or_else(|| words.next())
    }

    fn text(&self, name: &str) -> String {
        text_of(&self.service[name], self.variables)
    }
}

/// Splits at the spaces that are not in quotes.
fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    // An empty one counts if it has quotes.
    let mut word: Option<String> = None;
    let mut quote = None;
    for letter in line.chars() {
        match quote {
            Some(open) if open == letter => quote = None,
            None if matches!(letter, '"' | '\'') => {
                quote = Some(letter);
                word.get_or_insert_default();
            }
            None if letter.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(letter),
        }
    }
    words.extend(word);
    words
}

/// The first and the last port of `5432-5440`, which are the same for `5432`.
fn port_range(text: &str) -> Option<(u16, u16)> {
    let (first, last) = text.split_once('-').unwrap_or((text, text));
    Some((first.parse().ok()?, last.parse().ok()?))
}

fn text_of(value: &Value, variables: &Variables) -> String {
    match value {
        Value::String(text) => filled(text, variables),
        Value::Number(number) => number.to_string(),
        Value::Bool(is_on) => is_on.to_string(),
        _ => String::new(),
    }
}

/// Puts in the variables, such as `$USER`, `${USER}` or `${USER:-postgres}`. `$$` stands for `$`.
fn filled(text: &str, variables: &Variables) -> String {
    let mut whole = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('$') {
        whole += before;
        let is_part = |letter: char| letter.is_ascii_alphanumeric() || letter == '_';
        rest = if let Some(after) = after.strip_prefix('$') {
            whole.push('$');
            after
        } else if let Some((inside, after)) = after.strip_prefix('{').and_then(split_at_brace) {
            whole += &variable(inside, variables);
            after
        } else {
            let (name, after) = after.split_at(after.find(|letter| !is_part(letter)).unwrap_or(after.len()));
            if name.is_empty() {
                whole.push('$');
            }
            whole += variables.get(name).map_or("", String::as_str);
            after
        };
    }
    whole + rest
}

/// At the `}` that belongs to the `{` before the text.
fn split_at_brace(text: &str) -> Option<(&str, &str)> {
    let mut depth = 1;
    let end = text.find(|letter| {
        depth += match letter {
            '{' => 1,
            '}' => -1,
            _ => 0,
        };
        depth == 0
    })?;
    Some((&text[..end], &text[end + 1..]))
}

/// Of `NAME:-other`, and the same with `-`, `+` or `?`. With the colon, an empty value counts as none.
fn variable(inside: &str, variables: &Variables) -> String {
    let (name, rule) = inside.split_at(inside.find([':', '-', '+', '?']).unwrap_or(inside.len()));
    let (rule, takes_empty) = rule.strip_prefix(':').map_or((rule, true), |rule| (rule, false));
    let value = variables.get(name).filter(|value| takes_empty || !value.is_empty());
    match (rule.split_at_checked(1), value) {
        (Some(("-", other)), None) | (Some(("+", other)), Some(_)) => filled(other, variables),
        (Some(("+", _)), None) => String::new(),
        (_, value) => value.cloned().unwrap_or_default(),
    }
}

/// Reads lines such as `NAME=value`, which can use the lines before them and `outer`. A file that is not there has
/// none.
fn read_variables(path: &Path, outer: &Variables) -> Variables {
    let text = bytes(path).ok().and_then(|bytes| String::from_utf8(bytes).ok()).unwrap_or_default();
    let (mut own, mut known) = (Variables::new(), outer.clone());
    for line in text.lines() {
        let line = line.trim();
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((name, value)) = line.split_once('=').filter(|_| !line.starts_with('#')) else { continue };
        let value = value.trim();
        let quoted = |quote: char| value.strip_prefix(quote)?.split(quote).next();
        let value = match (quoted('\''), quoted('"')) {
            (Some(value), _) => value.to_owned(),
            (_, Some(value)) => filled(value, &known),
            _ => filled(value.split(" #").next().unwrap_or_default().trim_end(), &known),
        };
        known.insert(name.trim().to_owned(), value.clone());
        own.insert(name.trim().to_owned(), value);
    }
    own
}
