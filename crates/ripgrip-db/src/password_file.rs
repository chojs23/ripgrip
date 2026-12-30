//! The password file of PostgreSQL. Its own programs read it, and most others that connect to it do so too.
//!
//! Each line is `host:port:database:user:password`. The first one that fits counts.

use std::path::{Path, PathBuf};

use crate::{DataSource, DbError, ErrorKind};

/// Where the programs of PostgreSQL look for a socket if nobody tells them. The file has `localhost` for it.
const SOCKET_FOLDERS: [&str; 3] = ["/tmp", "/var/run/postgresql", "/run/postgresql"];

#[derive(Debug, Clone)]
pub struct PasswordFile(PathBuf);

impl PasswordFile {
    pub fn new(path: PathBuf) -> Self {
        Self(path)
    }

    /// The one of this user, whether it is there or not.
    pub fn usual() -> Option<Self> {
        if let Some(path) = std::env::var_os("PGPASSFILE").filter(|path| !path.is_empty()) {
            return Some(Self(path.into()));
        }
        let folders = directories::BaseDirs::new()?;
        Some(Self(match cfg!(windows) {
            true => folders.config_dir().join("postgresql").join("pgpass.conf"),
            false => folders.home_dir().join(".pgpass"),
        }))
    }

    /// What the file has for this data source. Nothing if it may not be used, see [`Self::problem`].
    pub fn password(&self, source: &DataSource) -> Option<String> {
        // Reading something like a pipe could take forever.
        if !source.engine.is_postgres_like() || !self.0.is_file() || self.problem().is_some() {
            return None;
        }
        // Other lines can be in any encoding.
        let text = std::fs::read(&self.0).ok()?;
        find(&String::from_utf8_lossy(&text), source)
    }

    /// Why the file does not count, although it is there.
    pub fn problem(&self) -> Option<String> {
        let file = self.0.display();
        is_open_to_others(&self.0).then(|| {
            format!("The password file {file} is not used, as others can read it. This helps: chmod 600 {file}")
        })
    }

    /// Tells what this file has to do with a refused login.
    pub fn explain(&self, error: DbError, source: &DataSource, password: Option<&str>) -> DbError {
        if error.kind != ErrorKind::Auth || !source.engine.is_postgres_like() {
            return error;
        }
        let is_from_here = || password.is_some() && self.password(source).as_deref() == password;
        let note = match self.problem() {
            Some(problem) => problem,
            None if is_from_here() => format!("The password is from the file {}", self.0.display()),
            None => return error,
        };
        DbError { message: format!("{}\n{note}", error.message), ..error }
    }
}

#[cfg(unix)]
fn is_open_to_others(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    path.metadata().is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o077 != 0)
}

/// The folder that it is in belongs to the user alone there.
#[cfg(not(unix))]
fn is_open_to_others(_: &Path) -> bool {
    false
}

fn find(text: &str, source: &DataSource) -> Option<String> {
    let own_name = || std::env::var(if cfg!(windows) { "USERNAME" } else { "USER" }).unwrap_or_default();
    let user = if source.user.is_empty() { own_name() } else { source.user.clone() };
    let database = if source.database.is_empty() { &user } else { &source.database };
    let host = if SOCKET_FOLDERS.contains(&source.host.as_str()) { "localhost" } else { &source.host };
    let wanted = [host, &source.port.to_string(), database, &user];
    let lines = text.lines().filter(|line| !line.starts_with('#'));
    lines.into_iter().find_map(|line| {
        let rest = wanted.iter().try_fold(line, |line, wanted| after(line, wanted))?;
        Some(field(rest).0)
    })
}

/// What follows the first field of a line, if that field stands for `wanted`.
fn after<'a>(line: &'a str, wanted: &str) -> Option<&'a str> {
    if let Some(rest) = line.strip_prefix("*:") {
        return Some(rest);
    }
    let (found, rest) = field(line);
    rest.filter(|_| found == wanted)
}

/// The first field of a line, and what comes after its colon. A `\` makes the next letter an ordinary one.
fn field(line: &str) -> (String, Option<&str>) {
    let (mut found, mut letters) = (String::new(), line.char_indices());
    while let Some((at, letter)) = letters.next() {
        match letter {
            ':' => return (found, Some(&line[at + 1..])),
            '\\' => found.extend(letters.next().map(|(_, letter)| letter)),
            letter => found.push(letter),
        }
    }
    (found, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Engine;

    #[test]
    fn the_first_line_that_fits_has_the_password() {
        let password = |host: &str, database: &str, user: &str| {
            let (host, database, user) = (host.to_owned(), database.to_owned(), user.to_owned());
            let source = DataSource { host, database, user, ..DataSource::new(Engine::Postgres) };
            let file = "\
                # db.example.com:5432:shop:ada:comment\n\
                db.example.com:5433:*:ada:another port\n\
                db.example.com:5432:shop:ada:with\\:colon\\\\\n\
                db.example.com:*:*:ada:second\n\
                fe80\\:\\:1:*:*:*:brackets\r\n\
                localhost:5432:*:ben:local:ignored\n";
            find(file, &source).unwrap_or_default()
        };
        assert_eq!(password("db.example.com", "shop", "ada"), "with:colon\\");
        assert_eq!(password("db.example.com", "crm", "ada"), "second");
        assert_eq!(password("fe80::1", "", "ada"), "brackets");
        assert_eq!(password("/tmp", "shop", "ben"), "local");
        assert_eq!(password("other.example.com", "shop", "ada"), "");
    }
}
