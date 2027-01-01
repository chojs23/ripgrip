//! A data source as one line, such as `mysql://user@host:3306/shop`.
//!
//! These lines come from the page of a hosting company, from the settings of a program or from
//! another database tool. Each of them has its own habits, so reading one is lenient. The form of
//! JDBC is known too, as DataGrip and many servers written in Java use it.

use crate::{
    DataSource, DbError, Engine, MongoLogin, MongoOptions, MssqlLogin, MssqlOptions, ReadsFrom, Result, TlsMode,
};

/// What a URL says that is not part of a data source.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct UrlExtras {
    pub password: Option<String>,
    /// The names of the options that this app does not know, and further hosts.
    pub unused: Vec<String>,
}

impl DataSource {
    /// Has no password, and says nothing about the tunnel and the encryption. Empty for DynamoDB and SQL files,
    /// which have no such address.
    pub fn url(&self) -> String {
        if self.is_written() {
            return String::new();
        }
        let user = encode(&self.user, "");
        let is_socket = self.socket().is_some();
        let in_brackets = |host: &str| if host.contains(':') { format!("[{host}]") } else { host.to_owned() };
        let several = self.has_several_hosts().then(|| self.hosts().ok()).flatten().map(|hosts| {
            let hosts = hosts.iter().map(|(host, port)| format!("{}:{port}", in_brackets(host)));
            hosts.collect::<Vec<_>>().join(",")
        });
        let has_ports = several.is_some();
        let host = match several {
            Some(hosts) => hosts,
            None if is_socket && self.engine == Engine::Mysql => "localhost".into(),
            None if is_socket => encode(&self.host, ""),
            None => in_brackets(&self.host),
        };
        let place = |scheme: &str| {
            let has_port = !has_ports && !self.is_cluster && !(is_socket && self.engine == Engine::Mysql);
            let port = if has_port { format!(":{}", self.port) } else { String::new() };
            let user = if user.is_empty() { String::new() } else { format!("{user}@") };
            let database = if self.database.is_empty() { String::new() } else { "/".to_owned() + &self.database };
            format!("{scheme}://{user}{host}{port}{}", encode(&database, "/"))
        };
        match self.engine {
            Engine::Postgres | Engine::Cockroach => place("postgresql"),
            Engine::Redshift => place("redshift"),
            Engine::Mysql if is_socket => format!("{}?socket={}", place("mysql"), encode(&self.host, "/")),
            Engine::Mysql => place("mysql"),
            Engine::Oracle => place("oracle"),
            Engine::ClickHouse => place(if self.tls.insists() { "clickhouses" } else { "clickhouse" }),
            Engine::Redis => place(if self.tls.insists() { "rediss" } else { "redis" }),
            Engine::MongoDb => {
                let place = place(if self.is_cluster { "mongodb+srv" } else { "mongodb" });
                match self.mongo.for_url() {
                    options if options.is_empty() => place,
                    options if self.database.is_empty() => format!("{place}/?{options}"),
                    options => format!("{place}?{options}"),
                }
            }
            Engine::SqlServer => {
                let option = |name: &str, value: &str| match value {
                    "" => String::new(),
                    value if value.contains([';', '{', '}']) => format!(";{name}={{{}}}", value.replace('}', "}}")),
                    value => format!(";{name}={value}"),
                };
                let (database, user) = (option("databaseName", &self.database), option("user", &self.user));
                let login = self.mssql.login.url_option().map(|(name, value)| option(name, value)).unwrap_or_default();
                format!("sqlserver://{host}:{}{database}{user}{login}", self.port)
            }
            Engine::Sqlite | Engine::DuckDb if self.database.is_empty() => String::new(),
            Engine::Sqlite | Engine::DuckDb => {
                let path = encode(&self.database.replace('\\', "/"), "/:");
                let root = if path.starts_with('/') { "//" } else { "" };
                let scheme = if self.engine == Engine::DuckDb { "duckdb" } else { "sqlite" };
                format!("{scheme}:{root}{path}")
            }
            Engine::DynamoDb => String::new(),
        }
    }

    /// Takes over the place, the user and the encryption. The rest stays as it is.
    pub fn read_url(&mut self, url: &str) -> Result<UrlExtras> {
        let url = url.trim();
        // A password at the end can have one of its own.
        let unquoted = ['"', '\''].into_iter().find_map(|quote| url.strip_prefix(quote)?.strip_suffix(quote));
        let url = unquoted.unwrap_or(url);
        let url = strip_start(url, "jdbc:");
        // The driver of Amazon puts itself in front of the real one.
        let url = strip_start(url, "aws-wrapper:");
        let no_url = || DbError::query("Not an address like mysql://user@host:3306/shop");
        let (scheme, rest) = url.split_once(':').ok_or_else(no_url)?;
        let scheme = scheme.to_ascii_lowercase();
        // SQLAlchemy names the driver as well, as in `postgresql+psycopg2`.
        let engine = match scheme.split('+').next().unwrap_or_default() {
            "postgres" | "postgresql" => self.engine_behind(rest),
            "cockroachdb" | "cockroach" => Engine::Cockroach,
            "redshift" => Engine::Redshift,
            "mysql" | "mariadb" => Engine::Mysql,
            "sqlite" | "sqlite3" => Engine::Sqlite,
            "duckdb" => Engine::DuckDb,
            "clickhouse" | "clickhouses" | "ch" => Engine::ClickHouse,
            "oracle" => Engine::Oracle,
            // What its cloud shows is the address of a website.
            "http" | "https" if self.engine == Engine::ClickHouse => Engine::ClickHouse,
            "redis" | "rediss" => Engine::Redis,
            "sqlserver" | "mssql" => Engine::SqlServer,
            "mongodb" => Engine::MongoDb,
            _ => return Err(no_url()),
        };
        // The app finds out by itself whether it is a cluster.
        let rest = if engine == Engine::Redis { strip_start(rest, "cluster:") } else { rest };
        // As in `jdbc:clickhouse:https://host:8443/shop`.
        let is_web = |word: &str| scheme == word || strip_start(rest, &format!("{word}:")).len() < rest.len();
        let (is_open, is_secure) = (is_web("http"), is_web("https") || scheme == "clickhouses");
        let rest = if engine == Engine::ClickHouse { strip_start(strip_start(rest, "http:"), "https:") } else { rest };
        let (of_oracle, is_encrypted) =
            if engine == Engine::Oracle { place_of_oracle(rest) } else { Default::default() };
        let rest = if of_oracle.is_empty() { rest } else { &of_oracle };
        let mut read = Self { engine, ..self.clone() };
        if engine != self.engine {
            read.tls = engine.default_tls();
        }
        read.is_cluster = scheme == "mongodb+srv";
        // Its options are all in the URL, so one that is not there has its default.
        read.mongo = MongoOptions::default();
        // The tenant has no place there, so it stays.
        read.mssql.login = MssqlLogin::default();
        // This also stands for encryption, if no option says something else.
        if read.is_cluster && !self.is_cluster && !read.tls.insists() {
            read.tls = TlsMode::VerifyFull;
        }
        let extras = match engine {
            Engine::Sqlite | Engine::DuckDb => {
                read.database = file(rest);
                (read.host, read.user, read.port) = (String::new(), String::new(), engine.default_port());
                UrlExtras::default()
            }
            _ => read.read_place(rest.strip_prefix("//").ok_or_else(no_url)?)?,
        };
        match scheme.as_str() {
            "rediss" if !read.tls.insists() => read.tls = TlsMode::VerifyFull,
            "redis" if read.tls.insists() => read.tls = TlsMode::Disable,
            _ => {}
        }
        if engine == Engine::ClickHouse {
            read.use_port_for_web(is_open, is_secure);
        }
        match is_encrypted {
            Some(true) if !read.tls.insists() => read.tls = TlsMode::VerifyFull,
            Some(false) => read.tls = TlsMode::Disable,
            _ => {}
        }
        *self = read;
        Ok(extras)
    }

    /// ClickHouse has one port for this app and others that talk HTTP, and another one for its own program. Both have
    /// a second one for encrypted connections.
    fn use_port_for_web(&mut self, is_open: bool, is_secure: bool) {
        const SECURE: u16 = 8443;
        let usual = Engine::ClickHouse.default_port();
        if is_open {
            self.tls = TlsMode::Disable;
        } else if (is_secure || matches!(self.port, SECURE | 9440)) && !self.tls.insists() {
            self.tls = TlsMode::VerifyFull;
        }
        self.port = match self.port {
            9000 | 9440 if self.tls.insists() => SECURE,
            9000 => usual,
            port if port == usual && self.tls.insists() => SECURE,
            port => port,
        };
    }

    /// Others share the scheme of PostgreSQL, and only the place can tell.
    fn engine_behind(&self, place: &str) -> Engine {
        let server = place.trim_start_matches('/').split(['/', '?']).next().unwrap_or_default();
        let (host, port) = host_and_port(server.rsplit_once('@').map_or(server, |(_, server)| server));
        if port == Some("26257") || host.ends_with(".cockroachlabs.cloud") {
            return Engine::Cockroach;
        }
        if port == Some("5439") || [".redshift.", ".redshift-serverless."].iter().any(|part| host.contains(part)) {
            return Engine::Redshift;
        }
        if self.engine.is_postgres_like() { self.engine } else { Engine::Postgres }
    }

    /// Reads `user:password@host:port/database?option=value`, or the options of SQL Server, which
    /// come after a `;`.
    fn read_place(&mut self, place: &str) -> Result<UrlExtras> {
        let mut extras = UrlExtras::default();
        let has_end = |c: char| c == '?' || c == ';' && self.engine == Engine::SqlServer;
        let (place, options, is_own_form) = match place.find(has_end) {
            Some(end) => (&place[..end], &place[end + 1..], place[end..].starts_with(';')),
            None => (place, "", false),
        };
        let (server, database) = place.split_once('/').unwrap_or((place, ""));
        // A password should not have an `@` in here, but many do.
        let (login, hosts) = server.rsplit_once('@').unwrap_or(("", server));
        let (user, password) = login.split_once(':').map_or((login, None), |(user, password)| (user, Some(password)));
        extras.password = password.map(decode);
        let mut hosts = hosts.split(',');
        let (host, port) = host_and_port(hosts.next().unwrap_or_default());
        let others: Vec<&str> = hosts.filter(|host| !host.is_empty()).collect();
        self.port = match port {
            Some(port) => port.parse().map_err(|_| DbError::query(format!("{port} is not a port")))?,
            None => self.engine.default_port(),
        };
        (self.host, self.user, self.database) = (decode(host), decode(user), decode(database));
        match self.engine.has_several_hosts() {
            true if !others.is_empty() => {
                // Those without a port have the usual one, which is not always that of the first.
                let usual = self.engine.default_port();
                let other = |place: &&str| match host_and_port(place) {
                    (_, None) if self.port != usual => format!("{place}:{usual}"),
                    (_, Some(port)) if port == self.port.to_string() => {
                        place[..place.len() - port.len() - 1].to_owned()
                    }
                    _ => (*place).to_owned(),
                };
                let first = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
                self.host = std::iter::once(first).chain(others.iter().map(other)).collect::<Vec<_>>().join(",");
            }
            true => {}
            false => extras.unused.extend(others.into_iter().map(str::to_owned)),
        }

        let options: Vec<(&str, String)> = match is_own_form {
            true => options_of_sql_server(options),
            false => {
                let options = options.split(['&', ';']).filter(|option| !option.is_empty());
                let options = options.map(|option| option.split_once('=').unwrap_or((option, "")));
                options.map(|(name, value)| (name, decode(value))).collect()
            }
        };
        for (name, value) in &options {
            match name.to_ascii_lowercase().as_str() {
                "user" | "username" => self.user.clone_from(value),
                "password" => extras.password = Some(value.clone()),
                "database" | "databasename" | "dbname" => self.database.clone_from(value),
                "service_name" | "sid" if self.engine == Engine::Oracle => self.database.clone_from(value),
                // Nothing in front of the options can hold a path, so many write the folder of a socket here.
                "host" if self.engine.is_postgres_like() => self.host.clone_from(value),
                // The programs of MySQL, Python, MariaDB and Java each have a word of their own.
                "socket" | "unix_socket" | "localsocket" | "junixsocket.file" if self.engine == Engine::Mysql => {
                    self.host.clone_from(value);
                }
                "socketfactory" if value.contains("AFUNIX") => {}
                "socketfactoryarg" if self.engine.is_postgres_like() => self.read_socket(value)?,
                "sslrootcert" | "ssl-ca" | "tlscafile" => self.tls_files.ca.clone_from(value),
                "sslcert" | "ssl-cert" => self.tls_files.certificate.clone_from(value),
                "sslkey" | "ssl-key" => self.tls_files.key.clone_from(value),
                "tlscertificatekeyfile" if self.engine == Engine::MongoDb => {
                    (self.tls_files.certificate, self.tls_files.key) = (value.clone(), value.clone());
                }
                option if self.engine == Engine::MongoDb && self.mongo.read_option(option, value) => {}
                option if self.engine == Engine::SqlServer && self.mssql.read_option(option, value) => {}
                option if says_tls(self.engine, option) => {}
                _ => extras.unused.push((*name).to_owned()),
            }
        }
        self.tls = tls_mode(self.engine, &options).unwrap_or(self.tls);
        // Nothing less will do for such a login, whatever the URL says.
        if self.mssql.login.has_token() {
            self.tls = TlsMode::VerifyFull;
        }
        Ok(extras)
    }

    /// Reads the whole path of a socket of PostgreSQL, such as `/tmp/.s.PGSQL.5432`.
    fn read_socket(&mut self, path: &str) -> Result<()> {
        let (folder, port) = path.rsplit_once("/.s.PGSQL.").unwrap_or((path, ""));
        self.host = if folder.is_empty() { "/".into() } else { folder.to_owned() };
        if !port.is_empty() {
            self.port = port.parse().map_err(|_| DbError::query(format!("{port} is not a port")))?;
        }
        Ok(())
    }
}

impl MongoOptions {
    fn for_url(&self) -> String {
        let login_database = match self.login_database.as_str() {
            "" if self.login.mechanism().is_some() => "$external",
            database => database,
        };
        let reads_from = Some(self.reads_from).filter(|reads_from| *reads_from != ReadsFrom::default());
        let options = [
            ("authMechanism", self.login.mechanism().unwrap_or_default()),
            ("authSource", login_database),
            ("replicaSet", &self.replica_set),
            ("readPreference", reads_from.map(ReadsFrom::mode).unwrap_or_default()),
            ("directConnection", if self.is_direct { "true" } else { "" }),
        ];
        let options = options.iter().filter(|(_, value)| !value.is_empty());
        options.map(|(name, value)| format!("{name}={}", encode(value, ""))).collect::<Vec<_>>().join("&")
    }

    /// Returns whether this knows the option, whose name is in lower case.
    fn read_option(&mut self, option: &str, value: &str) -> bool {
        match option {
            // This is no database, and says that the server does not know the password.
            "authsource" if value == "$external" => {}
            "authsource" => self.login_database = value.to_owned(),
            "replicaset" => self.replica_set = value.to_owned(),
            "directconnection" => self.is_direct = value == "true",
            "authmechanism" => match MongoLogin::ALL.into_iter().find(|login| login.mechanism() == Some(value)) {
                Some(login) => self.login = login,
                None => return value.starts_with("SCRAM-") || value == "DEFAULT",
            },
            "readpreference" => match ReadsFrom::ALL.into_iter().find(|mode| mode.mode().eq_ignore_ascii_case(value)) {
                Some(mode) => self.reads_from = mode,
                None => return false,
            },
            _ => return false,
        }
        true
    }
}

impl MssqlOptions {
    /// Returns whether this knows the option, whose name is in lower case.
    fn read_option(&mut self, option: &str, value: &str) -> bool {
        self.login = match (option, value.to_ascii_lowercase().as_str()) {
            // These are what a URL without them says, too.
            ("authentication", "notspecified") | ("integratedsecurity", "false") => self.login,
            ("integratedsecurity", "true") | ("authenticationscheme", "javakerberos") => MssqlLogin::Windows,
            ("authentication", "sqlpassword") => MssqlLogin::Password,
            // The second one is only known to the driver for Go.
            ("authentication", "activedirectorydefault" | "activedirectoryazcli") => MssqlLogin::AzureCli,
            ("authentication", "activedirectoryserviceprincipal") => MssqlLogin::ServicePrincipal,
            ("authentication", "activedirectoryinteractive") => MssqlLogin::Browser,
            _ => return false,
        };
        true
    }
}

/// What comes after `oracle:` in the form that others have, and whether it says something about encryption. It can be
/// `thin:ada/secret@//host:1521/service`, `thin:@tcps://host/service`, `thin:@host:1521:sid`, or the long form that the
/// cloud of Oracle shows: `thin:@(description=(address=(host=…)(port=…))(connect_data=(service_name=…)))`.
fn place_of_oracle(text: &str) -> (String, Option<bool>) {
    if text.starts_with("//") {
        return (text.to_owned(), None);
    }
    let text = text.split_once(':').filter(|(driver, _)| !driver.contains('@')).map_or(text, |(_, text)| text);
    // An `@` of the password comes before this one, and the long form has none.
    let (login, place) = text.split_at(text.find("@(").or_else(|| text.rfind('@')).unwrap_or(0));
    let place = place.strip_prefix('@').unwrap_or(place);
    let login = match login.split_once('/') {
        Some((user, password)) => format!("{}:{}@", encode(user, ""), encode(password.trim_matches('"'), "")),
        None if login.is_empty() => String::new(),
        None => format!("{}@", encode(login, "")),
    };
    let encryption = |protocol: &str| match protocol.to_ascii_lowercase().as_str() {
        "tcps" => Some(true),
        "tcp" => Some(false),
        _ => None,
    };
    if place.starts_with('(') {
        let part = |name: &str| {
            let mut parts = place.split('(').filter_map(|part| part.split_once('='));
            let value = parts.find(|(part, _)| part.trim().eq_ignore_ascii_case(name))?.1;
            Some(value.split(')').next()?.trim().to_owned()).filter(|value| !value.is_empty())
        };
        let port = part("port").map(|port| format!(":{port}")).unwrap_or_default();
        let service = part("service_name").or_else(|| part("sid")).unwrap_or_default();
        let place = format!("//{login}{}{port}/{service}", part("host").unwrap_or_default());
        return (place, part("protocol").and_then(|protocol| encryption(&protocol)));
    }
    let (protocol, place) = place.split_once("//").unwrap_or(("", place));
    let (place, options) = place.split_at(place.find('?').unwrap_or(place.len()));
    let place = match place.split_once('/') {
        // A kind of server can follow, as in `service:dedicated`.
        Some((host, service)) => format!("{host}/{}", service.split([':', '/']).next().unwrap_or_default()),
        None => match place.rsplit_once(':') {
            Some((host, sid)) if host.contains(':') && !host.ends_with(':') && !sid.ends_with(']') => {
                format!("{host}/{sid}")
            }
            _ => place.to_owned(),
        },
    };
    (format!("//{login}{place}{options}"), encryption(protocol.trim_end_matches(':')))
}

/// Reads `user=ada;password={a;b}`. Only braces protect a letter there, so a `%` or `&` is nothing
/// special. In braces, `}}` stands for `}`.
fn options_of_sql_server(text: &str) -> Vec<(&str, String)> {
    let mut options = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut is_open = false;
        let mut last = ' ';
        let end = rest.find(|c| {
            is_open = match c {
                '{' if last == '=' => true,
                // The second one of `}}` opens it again.
                '}' if is_open || last == '}' => !is_open,
                _ => is_open,
            };
            last = c;
            c == ';' && !is_open
        });
        let option = &rest[..end.unwrap_or(rest.len())];
        rest = end.map_or("", |end| &rest[end + 1..]);
        let (name, value) = option.split_once('=').unwrap_or((option, ""));
        let in_braces = value.strip_prefix('{').and_then(|value| value.strip_suffix('}'));
        if !name.trim().is_empty() {
            options.push((name.trim(), in_braces.map_or_else(|| value.to_owned(), |value| value.replace("}}", "}"))));
        }
    }
    options
}

/// Whether [`tls_mode`] reads this option. The name is in lower case.
fn says_tls(engine: Engine, option: &str) -> bool {
    match engine {
        engine if engine.is_postgres_like() => matches!(option, "sslmode" | "ssl"),
        Engine::Mysql => matches!(option, "ssl-mode" | "sslmode" | "usessl" | "requiressl" | "verifyservercertificate"),
        Engine::SqlServer => matches!(option, "encrypt" | "trustservercertificate"),
        Engine::ClickHouse => matches!(option, "ssl" | "secure" | "sslmode" | "verify"),
        Engine::MongoDb => {
            matches!(option, "tls" | "ssl" | "tlsinsecure" | "tlsallowinvalidcertificates" | "tlsallowinvalidhostnames")
        }
        _ => false,
    }
}

/// `None` if the options say nothing about it.
pub(crate) fn tls_mode(engine: Engine, options: &[(&str, String)]) -> Option<TlsMode> {
    let option = |wanted: &str| {
        let found = options.iter().find(|(name, _)| name.eq_ignore_ascii_case(wanted));
        found.map(|(_, value)| value.to_ascii_lowercase())
    };
    let is_on = |name: &str| option(name).map(|value| matches!(value.as_str(), "" | "true" | "yes" | "1"));
    if (engine.is_postgres_like() || engine == Engine::Mysql)
        && let Some(mode) = option("sslmode").or_else(|| option("ssl-mode"))
    {
        return match mode.replace('_', "-").as_str() {
            "disable" | "disabled" => Some(TlsMode::Disable),
            "allow" | "prefer" | "preferred" => Some(TlsMode::Prefer),
            "require" | "required" => Some(TlsMode::Require),
            "verify-ca" => Some(TlsMode::VerifyCa),
            "verify-full" | "verify-identity" => Some(TlsMode::VerifyFull),
            _ => None,
        };
    }
    let encrypts = |is_on: bool, checks: TlsMode| if is_on { checks } else { TlsMode::Disable };
    match engine {
        engine if engine.is_postgres_like() => Some(encrypts(is_on("ssl")?, TlsMode::VerifyFull)),
        Engine::Mysql => match (is_on("useSSL"), is_on("requireSSL"), is_on("verifyServerCertificate")) {
            (Some(false), ..) => Some(TlsMode::Disable),
            (_, _, Some(true)) => Some(TlsMode::VerifyCa),
            (_, Some(true), _) => Some(TlsMode::Require),
            _ => None,
        },
        Engine::SqlServer => {
            let is_trusted = is_on("trustServerCertificate") == Some(true);
            let is_strict = option("encrypt").is_some_and(|value| value == "strict");
            let encrypt = is_on("encrypt").map(|is_on| is_on || is_strict)?;
            Some(encrypts(encrypt, if is_trusted { TlsMode::Require } else { TlsMode::VerifyFull }))
        }
        Engine::ClickHouse => {
            let is_lax = option("sslmode").as_deref() == Some("none") || is_on("verify") == Some(false);
            let checks = if is_lax { TlsMode::Require } else { TlsMode::VerifyFull };
            Some(encrypts(is_on("secure").or_else(|| is_on("ssl"))?, checks))
        }
        Engine::MongoDb => {
            let is_lax = |name: &str| is_on(name) == Some(true);
            let checks = match is_lax("tlsInsecure") || is_lax("tlsAllowInvalidCertificates") {
                true => TlsMode::Require,
                false if is_lax("tlsAllowInvalidHostnames") => TlsMode::VerifyCa,
                false => TlsMode::VerifyFull,
            };
            Some(encrypts(is_on("tls").or_else(|| is_on("ssl"))?, checks))
        }
        _ => None,
    }
}

/// An address of the sixth version of IP is in brackets, as it has colons of its own.
pub(crate) fn host_and_port(text: &str) -> (&str, Option<&str>) {
    let (host, rest) = match text.strip_prefix('[').and_then(|text| text.split_once(']')) {
        Some(parts) => parts,
        None => text.split_at(text.find(':').unwrap_or(text.len())),
    };
    (host, rest.strip_prefix(':').filter(|port| !port.is_empty()))
}

/// The path in `sqlite:///folder/shop.db`, `sqlite:/folder/shop.db` or `sqlite:C:/shop.db`.
fn file(text: &str) -> String {
    let path = decode(text.split('?').next().unwrap_or_default().strip_prefix("//").unwrap_or(text));
    let has_drive = path.as_bytes().get(2) == Some(&b':') && path.starts_with('/');
    if has_drive { path[1..].to_owned() } else { path }
}

fn strip_start<'a>(text: &'a str, start: &str) -> &'a str {
    match text.get(..start.len()) {
        Some(found) if found.eq_ignore_ascii_case(start) => &text[start.len()..],
        _ => text,
    }
}

/// Other letters than those of ASCII stay readable. Reading them again works either way.
fn encode(text: &str, allowed: &str) -> String {
    text.chars()
        .map(|c| match c.is_ascii_alphanumeric() || !c.is_ascii() || "-._~".contains(c) || allowed.contains(c) {
            true => c.to_string(),
            false => format!("%{:02X}", u32::from(c)),
        })
        .collect()
}

/// A `%` that stands for nothing is one that somebody forgot to write as `%25`.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let digits = bytes.get(at + 1..at + 3).filter(|digits| bytes[at] == b'%' && digits.is_ascii());
        let code = digits.and_then(|digits| u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok());
        decoded.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_fills_a_data_source() {
        let read = |url: &str| {
            let mut source = DataSource::new(Engine::Sqlite);
            let extras = source.read_url(url).unwrap();
            let password = extras.password.unwrap_or_default();
            let place = format!("{:?} {} {password} {}:{} {}", source.engine, source.user, source.host, source.port, {
                &source.database
            });
            (place, source.tls, extras.unused.join(" "))
        };
        let same = |url: &str, place: &str, tls: TlsMode, unused: &str| {
            assert_eq!(read(url), (place.to_owned(), tls, unused.to_owned()), "{url}");
        };
        same(
            "postgres://neo:p%40ss@db.example.com/shop?sslmode=verify-full&application_name=web",
            "Postgres neo p@ss db.example.com:5432 shop",
            TlsMode::VerifyFull,
            "application_name",
        );
        same("postgresql+psycopg2://[::1]:5433/shop", "Postgres   ::1:5433 shop", TlsMode::Prefer, "");
        same(
            "jdbc:redshift://shop.abc.eu-west-1.redshift.amazonaws.com:5440/dev?ssl=true",
            "Redshift   shop.abc.eu-west-1.redshift.amazonaws.com:5440 dev",
            TlsMode::VerifyFull,
            "",
        );
        same("jdbc:mysql://db:3307/shop?user=neo&password=a%26b", "Mysql neo a&b db:3307 shop", TlsMode::Prefer, "");
        same("jdbc:aws-wrapper:mysql://db/shop?useSSL=false", "Mysql   db:3306 shop", TlsMode::Disable, "");
        same("mariadb://neo:a@b@db", "Mysql neo a@b db:3306 ", TlsMode::Prefer, "");
        same("rediss://:secret@cache:6380/2", "Redis  secret cache:6380 2", TlsMode::VerifyFull, "");
        same("jdbc:redis:cluster://one:7001,two:7002/0", "Redis   one,two:7002:7001 0", TlsMode::Disable, "");
        same(
            "jdbc:sqlserver://db:1444;databaseName=shop;user=sa;password=x;encrypt=true;trustServerCertificate=true",
            "SqlServer sa x db:1444 shop",
            TlsMode::Require,
            "",
        );
        same(
            "jdbc:sqlserver://db;user=app;password=x;authentication=ActiveDirectoryServicePrincipal",
            "SqlServer app x db:1433 ",
            TlsMode::VerifyFull,
            "",
        );
        same(
            "mongodb://neo:x@one:27018,two:27018/shop?authSource=admin&replicaSet=rs&tls=true",
            "MongoDb neo x one,two:27018 shop",
            TlsMode::VerifyFull,
            "",
        );
        same(
            "mongodb+srv://neo:x@cluster0.abcde.mongodb.net/shop?retryWrites=true",
            "MongoDb neo x cluster0.abcde.mongodb.net:27017 shop",
            TlsMode::VerifyFull,
            "retryWrites",
        );
        same(
            "postgresql:///shop?host=/var/run/postgresql",
            "Postgres   /var/run/postgresql:5432 shop",
            TlsMode::Prefer,
            "",
        );
        same(
            "jdbc:postgresql://localhost/shop?socketFactory=org.newsclub.net.unix.AFUNIXSocketFactory$FactoryArg\
             &socketFactoryArg=/tmp/.s.PGSQL.5433",
            "Postgres   /tmp:5433 shop",
            TlsMode::Prefer,
            "",
        );
        same(
            "jdbc:mariadb://localhost/shop?localSocket=/tmp/m.sock",
            "Mysql   /tmp/m.sock:3306 shop",
            TlsMode::Prefer,
            "",
        );
        // The port of its own program is not the one for this app.
        same("clickhouse://neo:x@db:9000/shop", "ClickHouse neo x db:8123 shop", TlsMode::Disable, "");
        same("clickhouses://db/shop", "ClickHouse   db:8443 shop", TlsMode::VerifyFull, "");
        same(
            "clickhouse://db:9440/shop?secure=1&compress=1",
            "ClickHouse   db:8443 shop",
            TlsMode::VerifyFull,
            "compress",
        );
        same("jdbc:ch:https://db:8443/shop?sslmode=none", "ClickHouse   db:8443 shop", TlsMode::VerifyFull, "");
        same("jdbc:clickhouse:http://db:8123", "ClickHouse   db:8123 ", TlsMode::Disable, "");
        same("oracle+oracledb://neo:x@db/?service_name=shop", "Oracle neo x db:1521 shop", TlsMode::Disable, "");
        same("jdbc:oracle:thin:@//db:1522/shop", "Oracle   db:1522 shop", TlsMode::Disable, "");
        same("jdbc:oracle:thin:neo/p@ss@db:1521:ORCL", "Oracle neo p@ss db:1521 ORCL", TlsMode::Disable, "");
        same("jdbc:oracle:thin:@tcps://db:2484/shop", "Oracle   db:2484 shop", TlsMode::VerifyFull, "");
        same(
            "jdbc:oracle:thin:@(description=(retry_count=20)(address=(protocol=tcps)(port=1522)(host=eu.example.com))\
             (connect_data=(service_name=shop_high.example.com))(security=(ssl_server_dn_match=yes)))",
            "Oracle   eu.example.com:1522 shop_high.example.com",
            TlsMode::VerifyFull,
            "",
        );
        same("jdbc:sqlite:/data/my%20shop.db", "Sqlite   :0 /data/my shop.db", TlsMode::Prefer, "");
        same("sqlite:///C:/data/shop.db", "Sqlite   :0 C:/data/shop.db", TlsMode::Prefer, "");
    }

    #[test]
    fn the_url_of_a_data_source_leads_back_to_it() {
        for url in [
            "postgresql://neo%40work@db.example.com:5432/my%20shop",
            "postgresql://neo@db.example.com:26257/shop",
            "redshift://neo@db.example.com:5439/dev",
            "mysql://[::1]:3307",
            "postgresql://neo@%2Fvar%2Frun%2Fpostgresql:5433/shop",
            "mysql://neo@localhost/shop?socket=/tmp/mysql.sock",
            "redis://cache:6379/2",
            "mongodb://db:27017/가게",
            "mongodb+srv://neo@cluster0.abcde.mongodb.net/shop",
            "mongodb://neo@one:27018,[::1]:27018,two:27017/shop?authSource=people&replicaSet=rs",
            "mongodb://db:27017/?authMechanism=MONGODB-X509&authSource=%24external&readPreference=nearest",
            "mongodb://neo@db:27017/shop?authMechanism=PLAIN&authSource=%24external&directConnection=true",
            "mongodb://db:27017/shop?authMechanism=MONGODB-OIDC&authSource=%24external",
            "sqlserver://db:1433;databaseName=shop;user=sa",
            "sqlserver://db:1433;databaseName=R&D 100%;user={a;b}}c}",
            "sqlserver://db:1433;databaseName=shop;authentication=ActiveDirectoryDefault",
            "sqlserver://db:1433;databaseName=shop;user=app;authentication=ActiveDirectoryServicePrincipal",
            "sqlserver://db:1433;databaseName=shop;user=app;authentication=ActiveDirectoryInteractive",
            "sqlserver://db:1433;databaseName=shop;integratedSecurity=true",
            "clickhouse://neo@db:8123/shop",
            "clickhouses://neo@db:8443/shop",
            "oracle://neo@db:1521/FREEPDB1",
            "sqlite:///data/shop.db",
        ] {
            let mut source = DataSource::new(Engine::Postgres);
            source.read_url(url).unwrap();
            assert_eq!(source.url(), url);
        }
    }
}
