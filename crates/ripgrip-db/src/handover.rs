//! Files that the user opens with the app while it already runs.
//!
//! Windows and Linux start the app once more for that, and Windows does so for each file. So the
//! first process holds a lock in the settings folder, and the others give it their files and end.
//! The same goes for a start without files, as two processes would save their lists of data sources
//! and the texts of their consoles over each other.
//!
//! The way in between is a port that only this computer can reach. Its number and a random word are
//! in a file that nobody else can read, and who does not know the word is not heard. All that can
//! be said there is which files to open.

use std::{
    fs::{self, File, TryLockError},
    io::{Read as _, Write as _},
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use tokio::sync::mpsc::UnboundedSender;
use uuid::Uuid;

use crate::{DbError, ErrorKind, Result, Store, store::write_private};

/// Windows does not let anybody read a locked file, so the address has one of its own.
const LOCK: &str = "handover.lock";
const ADDRESS: &str = "handover";
/// After that, the other process is taken for one that does not answer any more.
const PATIENCE: Duration = Duration::from_secs(2);
/// Windows takes two seconds to say that nobody listens at a port.
const CONNECTING: Duration = Duration::from_millis(200);
const MAX_MESSAGE: u64 = 1 << 20;
const DONE: &str = "done";

/// Whether this process has to start, as no other one with the same settings has answered.
/// `inbox` then gets them, and later those of other processes.
pub fn takes_files(store: &Store, files: Vec<PathBuf>, inbox: UnboundedSender<Vec<PathBuf>>) -> bool {
    let lock = store.private_file(LOCK).and_then(|path| Ok(File::options().write(true).open(path)?));
    let is_taken = lock.as_ref().is_ok_and(|lock| matches!(lock.try_lock(), Err(TryLockError::WouldBlock)));
    if is_taken && hand_over(store, &files) {
        return false;
    }
    if !files.is_empty() {
        let _ = inbox.send(files);
    }
    let store = store.clone();
    thread::spawn(move || {
        let listened = lock.and_then(|lock| {
            // The first one did not answer. This one takes over when it ends.
            if is_taken {
                lock.lock()?;
            }
            listen(&store, &inbox)
        });
        if let Err(error) = listened {
            log::warn!("files of other processes cannot be opened here: {error}");
        }
    });
    true
}

fn listen(store: &Store, inbox: &UnboundedSender<Vec<PathBuf>>) -> Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let word = Uuid::new_v4().to_string();
    write_private(&store.root.join(ADDRESS), &format!("{} {word}", listener.local_addr()?.port()))?;
    for other in listener.incoming() {
        match other {
            Ok(other) => drop(receive(other, &word, inbox)),
            // There may be too many open files for a moment.
            Err(_) => thread::sleep(PATIENCE),
        }
    }
    Ok(())
}

fn receive(mut other: TcpStream, word: &str, inbox: &UnboundedSender<Vec<PathBuf>>) -> Result<()> {
    other.set_read_timeout(Some(PATIENCE))?;
    let mut said = vec![0; word.len()];
    other.read_exact(&mut said)?;
    if said != word.as_bytes() {
        return Ok(());
    }
    let mut files = Vec::new();
    (&mut other).take(MAX_MESSAGE).read_to_end(&mut files)?;
    if inbox.send(serde_json::from_slice(&files)?).is_ok() {
        other.write_all(DONE.as_bytes())?;
    }
    Ok(())
}

/// The other process may have started only a moment ago, and the file may still have an old address.
fn hand_over(store: &Store, files: &[PathBuf]) -> bool {
    let start = Instant::now();
    while start.elapsed() < PATIENCE {
        if give(store, files).is_ok_and(|answer| answer == DONE) {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    false
}

fn give(store: &Store, files: &[PathBuf]) -> Result<String> {
    let address = fs::read_to_string(store.root.join(ADDRESS))?;
    let address = address.split_once(' ').and_then(|(port, word)| Some((port.parse().ok()?, word)));
    let (port, word) = address.ok_or_else(|| DbError::new(ErrorKind::Io, "Not an address"))?;
    let mut app = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), CONNECTING)?;
    app.set_read_timeout(Some(PATIENCE))?;
    app.write_all(format!("{word}{}", serde_json::to_string(files)?).as_bytes())?;
    app.shutdown(Shutdown::Write)?;
    let mut answer = String::new();
    app.take(MAX_MESSAGE).read_to_string(&mut answer)?;
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use tokio::sync::mpsc;

    use super::*;

    #[test]
    fn the_app_that_runs_gets_the_files_of_later_starts() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let start = |files: &[PathBuf]| {
            let (inbox, opened) = mpsc::unbounded_channel();
            (takes_files(&store, files.to_vec(), inbox), opened)
        };
        let paths = |names: &[&str]| names.iter().map(|name| folder.path().join(name)).collect::<Vec<_>>();
        let first = paths(&["shop.db"]);
        // Without files, its window only comes to the front.
        let later = [paths(&["two words.sql", "매출 100%.sql"]), paths(&["it's \"new\".sql"]), Vec::new()];

        let (starts, mut opened) = start(&first);
        assert!(starts);
        assert_eq!(opened.blocking_recv().unwrap(), first);
        for files in &later {
            assert!(!start(files).0);
            assert_eq!(opened.blocking_recv().unwrap(), *files);
        }
    }
}
