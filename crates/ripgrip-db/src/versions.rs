//! Earlier versions of consoles and files. Undo ends when a tab is closed, and this is what
//! helps after that.

use std::{
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, OptionalExtension as _, TransactionBehavior, params};

use crate::{DbError, ErrorKind, Result, Store};

/// Typing makes a new version at most this often, in seconds.
const PAUSE: u64 = 60;
/// Losing this many bytes at once is worth a version at any time.
const LOSS: usize = 200;
/// Older ones go away, in seconds.
const AGE: u64 = 30 * 24 * 60 * 60;
/// The most versions of one text, and the most bytes that all of them have.
const MOST: usize = 300;
const BYTES: usize = 20_000_000;

/// What has ended a version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    Edited,
    Replaced,
    /// The user went back to an earlier version.
    Restored,
    /// Another program has written the file.
    Outside,
    Deleted,
}

const ALL: [(Ended, &str); 5] = [
    (Ended::Edited, "edited"),
    (Ended::Replaced, "replaced"),
    (Ended::Restored, "restored"),
    (Ended::Outside, "outside"),
    (Ended::Deleted, "deleted"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub id: i64,
    /// When it ended, in seconds since 1970.
    pub at: u64,
    /// The same as local time.
    pub time: String,
    pub ended: Ended,
}

impl Store {
    /// Keeps a text before `new` takes its place while the user types.
    pub fn keep_before_edit(&self, path: &Path, old: &str, new: &str) -> Result<()> {
        let is_loss = old.len() > new.len() + LOSS;
        self.keep(path, old, Ended::Edited, if is_loss { 0 } else { PAUSE })
    }

    /// Keeps a text that is about to go away as a whole.
    pub fn keep_version(&self, path: &Path, text: &str, ended: Ended) -> Result<()> {
        self.keep(path, text, ended, 0)
    }

    fn keep(&self, path: &Path, text: &str, ended: Ended, pause: u64) -> Result<()> {
        if text.trim().is_empty() {
            return Ok(());
        }
        let (name, now) = (path.to_string_lossy(), now());
        let mut database = self.versions_database()?;
        // Consoles save themselves at the same time as others. Who reads first and then wants to write does not wait.
        let work = database.transaction_with_behavior(TransactionBehavior::Immediate).map_err(problem)?;
        let last = "SELECT at, text = ?2 FROM versions WHERE path = ?1 ORDER BY id DESC LIMIT 1";
        let last = work.query_row(last, params![name, text], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, bool>(1)?)));
        if let Some((at, is_same)) = last.optional().map_err(problem)?
            && (is_same || now < at as u64 + pause)
        {
            return Ok(());
        }
        let ended = ALL.iter().find(|(one, _)| *one == ended).map_or("", |(_, name)| name);
        let add = "INSERT INTO versions (path, at, ended, text) VALUES (?1, ?2, ?3, ?4)";
        work.execute(add, params![name, now as i64, ended, text]).map_err(problem)?;
        work.execute("DELETE FROM versions WHERE at < ?1", [now.saturating_sub(AGE) as i64]).map_err(problem)?;
        // The newest one stays, however long it is.
        let shorten = "DELETE FROM versions WHERE id IN (
            SELECT id FROM (
                SELECT id, row_number() OVER last AS place, sum(length(CAST(text AS BLOB))) OVER last AS bytes
                FROM versions WHERE path = ?1 WINDOW last AS (ORDER BY id DESC)
            ) WHERE place > ?2 OR place > 1 AND bytes > ?3
        )";
        work.execute(shorten, params![name, MOST as i64, BYTES as i64]).map_err(problem)?;
        work.commit().map_err(problem)
    }

    /// The versions of a text. The newest comes first.
    pub fn versions(&self, path: &Path) -> Result<Vec<Version>> {
        let database = self.versions_database()?;
        let query = "SELECT id, at, strftime('%Y-%m-%d %H:%M:%S', at, 'unixepoch', 'localtime'), ended
            FROM versions WHERE path = ?1 ORDER BY id DESC";
        let mut query = database.prepare(query).map_err(problem)?;
        let version = |row: &rusqlite::Row| {
            let ended: String = row.get(3)?;
            let ended = ALL.iter().find(|(_, name)| *name == ended).map_or(Ended::Edited, |(one, _)| *one);
            Ok(Version { id: row.get(0)?, at: row.get::<_, i64>(1)? as u64, time: row.get(2)?, ended })
        };
        let versions = query.query_map([path.to_string_lossy()], version).map_err(problem)?;
        versions.collect::<rusqlite::Result<_>>().map_err(problem)
    }

    pub fn version_text(&self, id: i64) -> Result<String> {
        let database = self.versions_database()?;
        database.query_row("SELECT text FROM versions WHERE id = ?1", [id], |row| row.get(0)).map_err(problem)
    }

    /// A file, or a folder with all that is in it, has another name now.
    pub fn move_versions(&self, moved: impl Fn(&Path) -> Option<PathBuf>) -> Result<()> {
        let mut database = self.versions_database()?;
        let work = database.transaction_with_behavior(TransactionBehavior::Immediate).map_err(problem)?;
        let paths: Vec<String> = {
            let mut query = work.prepare("SELECT DISTINCT path FROM versions").map_err(problem)?;
            let paths = query.query_map([], |row| row.get(0)).map_err(problem)?;
            paths.collect::<rusqlite::Result<_>>().map_err(problem)?
        };
        for path in paths {
            if let Some(to) = moved(Path::new(&path)) {
                let change = "UPDATE versions SET path = ?2 WHERE path = ?1";
                work.execute(change, params![path, to.to_string_lossy()]).map_err(problem)?;
            }
        }
        work.commit().map_err(problem)
    }

    fn versions_database(&self) -> Result<Connection> {
        // Scripts can have values and passwords in them.
        // A power cut may lose the last version, but typing never waits for the disk.
        let start = "PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            CREATE TABLE IF NOT EXISTS versions (
                id INTEGER PRIMARY KEY, path TEXT NOT NULL, at INTEGER NOT NULL, ended TEXT NOT NULL, text TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS versions_path ON versions (path, id);
            CREATE INDEX IF NOT EXISTS versions_at ON versions (at);";
        self.private_database("versions.db", start).map_err(problem)
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

fn problem(error: rusqlite::Error) -> DbError {
    DbError::new(ErrorKind::Io, format!("Earlier versions: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earlier_texts_stay_and_follow_a_new_name() {
        let folder = tempfile::tempdir().unwrap();
        let (store, old, new) =
            (Store::new(folder.path()), Path::new("/reports/old.sql"), Path::new("/reports/new.sql"));
        let long = "SELECT 1;\n".repeat(50);
        store.keep_before_edit(old, &long, &long.repeat(2)).unwrap();
        // This soon after the last one, only a loss counts.
        store.keep_before_edit(old, &long.repeat(2), &long.repeat(3)).unwrap();
        store.keep_before_edit(old, &long.repeat(3), "SELECT 1;").unwrap();
        store.keep_version(old, "SELECT 1;", Ended::Outside).unwrap();
        store.move_versions(|path| (path == old).then(|| new.to_owned())).unwrap();

        assert_eq!(store.versions(old).unwrap(), []);
        let versions = store.versions(new).unwrap();
        let texts = versions.iter().map(|version| store.version_text(version.id).unwrap()).collect::<Vec<_>>();
        assert_eq!(texts, ["SELECT 1;".to_owned(), long.repeat(3), long]);
        assert_eq!(versions[0].ended, Ended::Outside);
    }

    #[test]
    fn a_broken_file_is_put_aside() {
        let folder = tempfile::tempdir().unwrap();
        let (store, path) = (Store::new(folder.path()), Path::new("/reports/sales.sql"));
        std::fs::write(folder.path().join("versions.db"), "not a database".repeat(400)).unwrap();
        store.keep_version(path, "SELECT 1;", Ended::Edited).unwrap();

        assert_eq!(store.versions(path).unwrap().len(), 1);
        assert!(folder.path().join("versions.unreadable.db").exists());
    }
}
