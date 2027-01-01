//! Backs up and restores databases with the programs that come with them, such as `pg_dump`.
//!
//! They know everything that a server of theirs can have, which our own [`dump`](crate::dump) does
//! not. But they have to be installed.

use std::{
    collections::{HashSet, VecDeque},
    ffi::OsString,
    fs::File,
    io::{Read, Write as _},
    path::{Path, PathBuf},
    process::Stdio,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use tempfile::NamedTempFile;
use tokio::{
    io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader},
    process::{ChildStderr, ChildStdin, Command},
};

use crate::{
    Credentials, DataSource, DbError, Engine, ErrorKind, Outcome, ProxyLogin, Result, Secret, TlsMode, Tunnels,
    unfinished::Unfinished,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    PgDump,
    PgRestore,
    Psql,
    MysqlDump,
    Mysql,
}

impl Tool {
    /// The one that backs up.
    pub fn dump(engine: Engine) -> Option<Self> {
        match engine {
            Engine::Postgres => Some(Self::PgDump),
            Engine::Mysql => Some(Self::MysqlDump),
            // `pg_dump` asks for things that these do not have.
            Engine::Cockroach
            | Engine::Redshift
            | Engine::SqlServer
            | Engine::Oracle
            | Engine::Sqlite
            | Engine::DuckDb
            | Engine::ClickHouse
            | Engine::Redis
            | Engine::DynamoDb
            | Engine::MongoDb => None,
        }
    }

    /// The one that restores this file.
    pub fn restore(engine: Engine, path: &Path) -> Result<Option<Self>> {
        Ok(match engine {
            Engine::Postgres if is_archive(path)? => Some(Self::PgRestore),
            Engine::Postgres => Some(Self::Psql),
            Engine::Mysql => Some(Self::Mysql),
            Engine::Cockroach
            | Engine::Redshift
            | Engine::SqlServer
            | Engine::Oracle
            | Engine::Sqlite
            | Engine::DuckDb
            | Engine::ClickHouse
            | Engine::Redis
            | Engine::DynamoDb
            | Engine::MongoDb => None,
        })
    }

    pub fn name(self) -> &'static str {
        self.names()[0]
    }

    /// Newer versions of MariaDB only have names of their own.
    fn names(self) -> &'static [&'static str] {
        match self {
            Self::PgDump => &["pg_dump"],
            Self::PgRestore => &["pg_restore"],
            Self::Psql => &["psql"],
            Self::MysqlDump => &["mysqldump", "mariadb-dump"],
            Self::Mysql => &["mysql", "mariadb"],
        }
    }

    fn is_postgres(self) -> bool {
        matches!(self, Self::PgDump | Self::PgRestore | Self::Psql)
    }
}

/// Whether `pg_dump` has written the file in its own format.
fn is_archive(path: &Path) -> Result<bool> {
    let mut start = Vec::new();
    File::open(path)?.take(5).read_to_end(&mut start)?;
    Ok(start == b"PGDMP")
}

// ----------------------------------------------------------------------------
// Where they are
// ----------------------------------------------------------------------------

/// A program on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub path: PathBuf,
    /// Such as `17.2`.
    pub version: String,
    is_mariadb: bool,
}

impl Installed {
    /// Asks a program who it is.
    pub async fn ask(path: &Path) -> Result<Self> {
        let mut command = command(path);
        command.arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let output = tokio::time::timeout(Duration::from_secs(10), command.output()).await;
        let output = output.ok().and_then(|output| output.ok()).map(|output| output.stdout).unwrap_or_default();
        let text = String::from_utf8_lossy(&output);
        let version = version(&text)
            .ok_or_else(|| DbError::new(ErrorKind::Io, format!("{} is not such a program", path.display())))?;
        Ok(Self { path: path.to_owned(), version, is_mariadb: text.contains("MariaDB") })
    }

    fn numbers(&self) -> Vec<u32> {
        self.version.split('.').map_while(|part| part.parse().ok()).collect()
    }
}

/// `mysqldump  Ver 10.19 Distrib 10.11.6-MariaDB` has two, and the first is only that of the tool.
fn version(text: &str) -> Option<String> {
    let mut words = text.split([' ', ',', '\n']).filter(|word| word.starts_with(|c: char| c.is_ascii_digit()));
    let first =
        words.clone().find(|word| word.contains("-MariaDB")).or_else(|| words.find(|word| word.contains('.')))?;
    let end = first.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(first.len());
    Some(first[..end].to_owned())
}

/// All installed ones, the newest first: `pg_dump` refuses servers that are newer than itself.
pub async fn find(tool: Tool, chosen: Option<PathBuf>) -> Vec<Installed> {
    let suffix = std::env::consts::EXE_SUFFIX;
    let in_folder = |folder: PathBuf| {
        tool.names().iter().map(move |name| folder.join(format!("{name}{suffix}"))).collect::<Vec<_>>()
    };
    let mut paths: Vec<PathBuf> = folders().into_iter().flat_map(in_folder).filter(|path| path.is_file()).collect();
    paths.extend(chosen);
    // Many folders have links to the same program.
    let mut seen = HashSet::new();
    paths.retain(|path| seen.insert(path.canonicalize().unwrap_or_else(|_| path.clone())));
    let found = futures_util::future::join_all(paths.iter().map(|path| Installed::ask(path))).await;
    let mut found: Vec<Installed> = found.into_iter().flatten().collect();
    found.sort_by_key(|program| std::cmp::Reverse(program.numbers()));
    found
}

/// Any other program, by the name of its file.
pub(crate) fn program(name: &str) -> Option<PathBuf> {
    folders().into_iter().map(|folder| folder.join(name)).find(|path| path.is_file())
}

/// An app that was not started from a terminal has a short `PATH`, without the folders that
/// installers and package managers use.
fn folders() -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> =
        std::env::var_os("PATH").iter().flat_map(std::env::split_paths).filter(|path| path.is_absolute()).collect();
    let fixed: &[&str] = if cfg!(windows) {
        &[]
    } else {
        &[
            "/usr/bin",
            "/usr/local/bin",
            "/opt/homebrew/bin",
            "/opt/local/bin",
            "/usr/local/mysql/bin",
            "/Applications/Postgres.app/Contents/Versions/latest/bin",
        ]
    };
    folders.extend(fixed.iter().map(PathBuf::from));
    // Each version has a folder of its own there.
    let mut with_versions: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        for variable in ["ProgramFiles", "ProgramFiles(x86)"] {
            let Some(programs) = std::env::var_os(variable).map(PathBuf::from) else { continue };
            folders.push(programs.join(r"Microsoft SDKs\Azure\CLI2\wbin"));
            with_versions.extend([programs.join("PostgreSQL"), programs.join("MySQL"), programs]);
        }
    } else {
        with_versions.extend(["/opt/homebrew/opt", "/usr/local/opt", "/usr/lib/postgresql"].map(PathBuf::from));
    }
    let is_ours = |name: &str| {
        let name = name.to_lowercase();
        name.starts_with(|c: char| c.is_ascii_digit())
            || ["postgresql", "libpq", "mysql", "mariadb"].iter().any(|start| name.starts_with(start))
    };
    for folder in with_versions {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let ours = entries.filter(|entry| is_ours(&entry.file_name().to_string_lossy()));
        folders.extend(ours.map(|entry| entry.path().join("bin")));
    }
    folders
}

pub(crate) fn command(path: &Path) -> Command {
    let mut command = Command::new(path);
    command.kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(crate::tunnel::NO_WINDOW);
    command
}

// ----------------------------------------------------------------------------
// What they do
// ----------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Content {
    Everything,
    Structure,
    Rows,
}

impl Content {
    pub const ALL: [Self; 3] = [Self::Everything, Self::Structure, Self::Rows];
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    Backup {
        /// `None` for all of a PostgreSQL database.
        schema: Option<String>,
        table: Option<String>,
        content: Content,
        /// In the format of `pg_restore`, which is smaller than SQL.
        is_archive: bool,
        /// Each row by itself and with the names of its columns. Other databases can read that too.
        with_inserts: bool,
        /// The routines and events of a MySQL schema.
        with_routines: bool,
    },
    Restore {
        /// The schema of MySQL.
        schema: Option<String>,
        /// Either all of it, or nothing. Only PostgreSQL can do that.
        is_together: bool,
    },
}

/// One run of a program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolRun {
    pub tool: Tool,
    pub program: Installed,
    pub job: Job,
    /// What is there already goes away first.
    pub replaces: bool,
    /// Who owns what and who may do what, in PostgreSQL.
    pub with_owners: bool,
    /// Further arguments, as in a terminal.
    pub more: String,
    /// The file to write or to read.
    pub path: PathBuf,
}

impl ToolRun {
    /// All that says what to do. How to connect is left out.
    pub fn arguments(&self) -> Vec<String> {
        let mut arguments: Vec<String> = Vec::new();
        let mut add = |argument: &str| arguments.push(argument.to_owned());
        let mut names = Vec::new();
        match &self.job {
            Job::Backup { schema, table, content, is_archive, with_inserts, with_routines } => {
                let is_postgres = self.tool.is_postgres();
                match (is_postgres, content) {
                    (_, Content::Everything) => {}
                    (true, Content::Structure) => add("--schema-only"),
                    (true, Content::Rows) => add("--data-only"),
                    (false, Content::Structure) => add("--no-data"),
                    (false, Content::Rows) => ["--no-create-info", "--skip-triggers"].into_iter().for_each(&mut add),
                }
                if is_postgres {
                    add(if *is_archive { "--format=custom" } else { "--format=plain" });
                    // Without the quotes, letters such as `*` stand for others.
                    let quoted = |name: &str| format!("\"{}\"", name.replace('"', "\"\""));
                    match (schema, table) {
                        (Some(schema), Some(table)) => add(&format!("--table={}.{}", quoted(schema), quoted(table))),
                        (Some(schema), None) => add(&format!("--schema={}", quoted(schema))),
                        (None, _) => {}
                    }
                    if *with_inserts {
                        add("--column-inserts");
                    }
                } else {
                    // Everything as it was at one moment, without keeping others from writing.
                    ["--single-transaction", "--hex-blob", "--no-tablespaces"].into_iter().for_each(&mut add);
                    if !self.program.is_mariadb {
                        // Both ask for rights that few users have, and are about the server.
                        add("--set-gtid-purged=OFF");
                        if self.program.numbers() >= vec![8] {
                            add("--column-statistics=0");
                        }
                    }
                    if *with_inserts {
                        ["--complete-insert", "--skip-extended-insert"].into_iter().for_each(&mut add);
                    }
                    if *with_routines && table.is_none() && *content != Content::Rows {
                        ["--routines", "--events"].into_iter().for_each(&mut add);
                    }
                    if !self.replaces {
                        add("--skip-add-drop-table");
                    }
                    names.extend(schema.iter().chain(table).cloned());
                }
            }
            Job::Restore { schema, is_together } => match self.tool {
                Tool::Psql => {
                    ["--no-psqlrc", "--quiet", "--set=ON_ERROR_STOP=1", "--file=-"].into_iter().for_each(&mut add);
                    if *is_together {
                        add("--single-transaction");
                    }
                }
                Tool::PgRestore => add(if *is_together { "--single-transaction" } else { "--exit-on-error" }),
                _ => names.extend(schema.clone()),
            },
        }
        let can_clean = match self.job {
            Job::Backup { content, is_archive, .. } => {
                self.tool == Tool::PgDump && !is_archive && content != Content::Rows
            }
            Job::Restore { .. } => self.tool == Tool::PgRestore,
        };
        if self.replaces && can_clean {
            ["--clean", "--if-exists"].into_iter().for_each(&mut add);
        }
        if !self.with_owners && matches!(self.tool, Tool::PgDump | Tool::PgRestore) {
            ["--no-owner", "--no-privileges"].into_iter().for_each(&mut add);
        }
        words(&self.more).iter().for_each(|word| add(word));
        arguments.extend(names);
        arguments
    }

    /// What somebody would type in a terminal.
    pub fn text(&self) -> String {
        let quoted = |word: String| match word.contains(|c: char| c.is_whitespace() || "\"'*$\\".contains(c)) {
            true => format!("'{}'", word.replace('\'', "'\\''")),
            false => word,
        };
        let name = self.program.path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let words = std::iter::once(name).chain(self.arguments().into_iter().map(quoted));
        words.collect::<Vec<_>>().join(" ")
    }

    /// `progress` gets the number of kilobytes so far, and stops the program by returning `false`.
    pub async fn run(
        &self,
        source: &DataSource,
        credentials: &Credentials,
        proxy: Option<&ProxyLogin>,
        tunnels: &Tunnels,
        mut progress: impl FnMut(usize) -> bool + Send,
    ) -> Result<Outcome> {
        let source = source.to_connect()?;
        let source = &*source;
        let tunnel = tunnels.way_to(source, credentials, proxy).await?;
        let port = tunnel.as_ref().map(|tunnel| tunnel.port);
        let password = credentials.get(Secret::Password).unwrap_or_default();
        let mut command = command(&self.program.path);
        // It holds the password, and goes away when the program is done.
        let options = match self.tool.is_postgres() {
            true => {
                command.envs(postgres_environment(source, password, port)).env_remove("PGSERVICE");
                command.arg("--no-password");
                if self.tool == Tool::PgRestore {
                    command.arg(format!("--dbname={}", postgres_database(source)));
                }
                None
            }
            false => {
                let options = self.mysql_options(source, password, port)?;
                // This has to be the first argument, and keeps the files of the user out of it.
                let mut argument = OsString::from("--defaults-file=");
                argument.push(options.path());
                command.arg(argument).env("MYSQL_TEST_LOGIN_FILE", options.path().with_extension("none"));
                Some(options)
            }
        };

        let restores = matches!(self.job, Job::Restore { .. });
        let file = (!restores).then(|| Unfinished::new(&self.path)).transpose()?;
        if let Some(file) = &file {
            // Windows would change the ends of the lines that a program prints.
            let mut argument = OsString::from(if self.tool.is_postgres() { "--file=" } else { "--result-file=" });
            argument.push(file.part());
            command.arg(argument);
        }
        command.args(self.arguments());
        command.stdin(if restores { Stdio::piped() } else { Stdio::null() });
        command.stdout(Stdio::null()).stderr(Stdio::piped());
        let mut process = command.spawn().map_err(|error| {
            DbError::new(ErrorKind::Io, format!("{} did not start: {error}", self.program.path.display()))
        })?;

        let messages = tokio::spawn(last_lines(process.stderr.take().expect("is piped")));
        let sent = AtomicU64::new(0);
        let mut feeding = std::pin::pin!(feed(&self.path, process.stdin.take(), &sent));
        let mut is_fed = false;
        let size = || match &file {
            Some(file) => file.part().metadata().map_or(0, |file| file.len()),
            None => sent.load(Ordering::Relaxed),
        };
        let kilobytes = |size: u64| usize::try_from(size.div_ceil(1024)).unwrap_or(usize::MAX);
        let status = loop {
            tokio::select! {
                status = process.wait() => break status?,
                fed = &mut feeding, if !is_fed => {
                    is_fed = true;
                    // The program would take what it has for all of it.
                    if let Err(error) = fed {
                        let _ = process.kill().await;
                        return Err(error);
                    }
                }
                () = tokio::time::sleep(PAUSE) => {
                    if !progress(kilobytes(size())) {
                        let _ = process.kill().await;
                        return Err(DbError::new(ErrorKind::Cancelled, "Stopped."));
                    }
                }
            }
        };
        drop(options);
        let messages = messages.await.unwrap_or_default();
        if !status.success() {
            let message = if messages.is_empty() { format!("The program ended with {status}") } else { messages };
            return Err(DbError::query(message));
        }
        let count = kilobytes(size());
        if let Some(file) = file {
            file.keep()?;
        }
        Ok(Outcome { count, warning: (!messages.is_empty()).then_some(messages) })
    }

    /// The options for connecting, in a file that only this user can read. In the arguments, every
    /// user of this computer could see the password.
    fn mysql_options(&self, source: &DataSource, password: &str, tunnel: Option<u16>) -> Result<NamedTempFile> {
        let host = if tunnel.is_some() { "127.0.0.1" } else { &source.host };
        let port = tunnel.unwrap_or(source.port).to_string();
        let mut options: Vec<(&str, &str)> = match source.socket() {
            Some(_) => vec![("protocol", "SOCKET"), ("socket", host)],
            None => vec![("protocol", "TCP"), ("host", host), ("port", &port)],
        };
        options.extend([("user", &*source.user), ("password", password), ("default-character-set", "utf8mb4")]);
        let (is_mariadb, tls) = (self.program.is_mariadb, source.tls);
        // Both compare the name in the certificate with that of the host, which is this computer then.
        if tunnel.is_some() && (tls == TlsMode::VerifyFull || is_mariadb && tls.verifies()) {
            let name = self.tool.name();
            let message = format!("{name} cannot check the host name of the server through a tunnel");
            return Err(DbError::new(ErrorKind::Connection, message));
        }
        match tls {
            TlsMode::Disable if is_mariadb => options.push(("ssl", "0")),
            TlsMode::Prefer | TlsMode::Require if is_mariadb => {
                options.extend([("ssl", "1"), ("ssl-verify-server-cert", "0")]);
            }
            _ if is_mariadb => options.extend([("ssl", "1"), ("ssl-verify-server-cert", "1")]),
            _ => options.push((
                "ssl-mode",
                match tls {
                    TlsMode::Disable => "DISABLED",
                    TlsMode::Prefer => "PREFERRED",
                    TlsMode::Require => "REQUIRED",
                    TlsMode::VerifyCa => "VERIFY_CA",
                    TlsMode::VerifyFull => "VERIFY_IDENTITY",
                },
            )),
        }
        if !tls.insists() && !is_mariadb {
            // Without encryption, the password is encrypted with this key. Our own driver asks for
            // it too. `loose` is for old programs, which do not know the option.
            options.push(("loose-get-server-public-key", "1"));
        }
        if tls.insists() {
            let files = &source.tls_files;
            let files = [("ssl-ca", &files.ca), ("ssl-cert", &files.certificate), ("ssl-key", &files.key)];
            options.extend(files.into_iter().filter(|(_, path)| !path.is_empty()).map(|(name, path)| (name, &**path)));
        }
        let mut file = NamedTempFile::new()?;
        writeln!(file, "[client]")?;
        for (name, value) in options {
            writeln!(file, "{name}=\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))?;
        }
        Ok(file)
    }
}

/// How often the size of a file is looked at.
const PAUSE: Duration = Duration::from_millis(200);

/// How many lines of what a program says are kept. The last ones have the reason of a failure.
const MAX_MESSAGES: usize = 12;

async fn last_lines(from: ChildStderr) -> String {
    let (mut lines, mut last) = (BufReader::new(from).lines(), VecDeque::new());
    while let Ok(Some(line)) = lines.next_line().await {
        if last.len() == MAX_MESSAGES {
            last.pop_front();
        }
        last.push_back(line);
    }
    Vec::from(last).join("\n").trim().to_owned()
}

/// Gives a program the file to read. This way, we know how far it is.
async fn feed(path: &Path, input: Option<ChildStdin>, sent: &AtomicU64) -> Result<()> {
    let Some(mut input) = input else { return Ok(()) };
    let mut file = File::open(path)?;
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let length = file.read(&mut buffer)?;
        // A program that has failed reads no more. What it says matters more than the closed pipe.
        if length == 0 || input.write_all(&buffer[..length]).await.is_err() {
            return Ok(());
        }
        sent.fetch_add(length as u64, Ordering::Relaxed);
    }
}

/// Without a name, a database has that of the user.
fn postgres_database(source: &DataSource) -> &str {
    if source.database.is_empty() { &source.user } else { &source.database }
}

fn postgres_environment(source: &DataSource, password: &str, tunnel: Option<u16>) -> Vec<(&'static str, String)> {
    let mode = match source.tls {
        TlsMode::Disable => "disable",
        TlsMode::Prefer => "prefer",
        TlsMode::Require => "require",
        TlsMode::VerifyCa => "verify-ca",
        TlsMode::VerifyFull => "verify-full",
    };
    let mut variables = vec![
        ("PGHOST", source.host.clone()),
        ("PGPORT", tunnel.unwrap_or(source.port).to_string()),
        ("PGUSER", source.user.clone()),
        ("PGDATABASE", postgres_database(source).to_owned()),
        ("PGPASSWORD", password.to_owned()),
        ("PGSSLMODE", mode.to_owned()),
        ("PGAPPNAME", "ripgrip".to_owned()),
        ("PGCLIENTENCODING", "UTF8".to_owned()),
    ];
    if tunnel.is_some() {
        // The certificate is still compared with the name of the server.
        variables.push(("PGHOSTADDR", "127.0.0.1".to_owned()));
    }
    if source.tls.insists() {
        let files = &source.tls_files;
        // Without a file, we trust whom the system trusts.
        let ca = if files.ca.is_empty() && source.tls == TlsMode::VerifyFull { "system" } else { &files.ca };
        let files = [("PGSSLROOTCERT", ca), ("PGSSLCERT", &files.certificate), ("PGSSLKEY", &files.key)];
        let files = files.into_iter().filter(|(_, path)| !path.is_empty());
        variables.extend(files.map(|(name, path)| (name, path.to_owned())));
    }
    variables
}

/// Splits arguments as a terminal does, with quotes around those that have spaces.
fn words(text: &str) -> Vec<String> {
    let (mut words, mut word, mut quote) = (Vec::new(), None::<String>, None);
    for letter in text.chars() {
        match quote {
            Some(end) if letter == end => quote = None,
            None if letter == '"' || letter == '\'' => {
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
