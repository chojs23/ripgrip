//! What the user wants from the app while it already runs, such as to open a file.
//!
//! Windows and Linux start the app once more for that, and Windows does so for each file. So the
//! first process holds a lock in the settings folder, and the others tell it their wish and end.
//! The same goes for a start without files, as two processes would save their lists of data sources
//! and the texts of their consoles over each other.
//!
//! The way in between is a port that only this computer can reach. Its number and a random word are
//! in a file that nobody else can read, and who does not know the word is not heard. There are no
//! passwords in a wish, and none that lets anybody run something.

use std::{
    env,
    fs::{self, File, TryLockError},
    io::{Read as _, Write as _},
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::UnboundedSender;
use uuid::Uuid;

use crate::{DbError, ErrorKind, ListedSource, Result, SecretStore, SourceChange, Store, store::write_private};

/// Windows does not let anybody read a locked file, so the address has one of its own.
const LOCK: &str = "handover.lock";
const ADDRESS: &str = "handover";
/// After that, the other process is taken for one that does not answer any more.
const PATIENCE: Duration = Duration::from_secs(2);
/// How long the app can take until it has its first window.
const STARTING: Duration = Duration::from_secs(20);
/// Windows takes two seconds to say that nobody listens at a port.
const CONNECTING: Duration = Duration::from_millis(200);
const MAX_MESSAGE: u64 = 1 << 20;
const HEARD: &str = "heard";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Wish {
    Open {
        files: Vec<PathBuf>,
        /// Where to go in them, counted from 1.
        line: Option<usize>,
        /// Whether to answer only when all their tabs are closed.
        waits: bool,
    },
    Compare([PathBuf; 2]),
    Merge(Versions),
    Change(SourceChange),
}

/// Two versions of a file that become one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Versions {
    pub sides: [PathBuf; 2],
    /// What both were made from.
    pub base: Option<PathBuf>,
    /// Where the result goes.
    pub output: PathBuf,
}

impl Wish {
    pub fn open(files: Vec<PathBuf>) -> Self {
        Self::Open { files, line: None, waits: false }
    }

    fn has_answer(&self) -> bool {
        matches!(self, Self::Open { waits: true, .. } | Self::Merge(_) | Self::Change(_))
    }
}

/// A wish that has come to the app.
#[derive(Debug)]
pub struct Asked {
    pub wish: Wish,
    pub caller: Caller,
}

impl Asked {
    /// Nobody waits for it.
    pub fn new(wish: Wish) -> Self {
        Self { wish, caller: Caller(None) }
    }
}

/// The process that has the wish. It can wait until this is dropped.
#[derive(Debug)]
pub struct Caller(Option<TcpStream>);

impl Caller {
    pub fn answer(mut self, text: &str) {
        if let Some(other) = &mut self.0 {
            // It can have been stopped in the meantime.
            let _ = other.write_all(text.as_bytes());
        }
    }
}

/// Holds the lock, or tells that another process has it.
fn lock(store: &Store) -> (Result<File>, bool) {
    let lock = store.private_file(LOCK).and_then(|path| Ok(File::options().write(true).open(path)?));
    let is_taken = lock.as_ref().is_ok_and(|lock| matches!(lock.try_lock(), Err(TryLockError::WouldBlock)));
    (lock, is_taken)
}

/// Whether this process has to start, as no other one with the same settings has answered.
/// `inbox` then gets the wish, and later those of other processes.
pub fn has_to_start(store: &Store, wish: Wish, inbox: UnboundedSender<Asked>) -> bool {
    let (lock, is_taken) = lock(store);
    if is_taken && hand_over(store, &wish).is_some() {
        return false;
    }
    if !matches!(&wish, Wish::Open { files, .. } if files.is_empty()) {
        let _ = inbox.send(Asked::new(wish));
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
            log::warn!("wishes of other processes cannot be heard here: {error}");
        }
    });
    true
}

/// Lets the app do it, and waits for the answer. An app that does not run yet starts in a process of its own, so that
/// this one can end before the user closes it.
pub fn wait_for_app(store: &Store, wish: &Wish) -> Result<String> {
    let (_, is_taken) = lock(store);
    if !is_taken {
        let mut app = Command::new(env::current_exe()?);
        app.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // Ctrl+C in the terminal is only for this process.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut app, 0);
        app.spawn()?;
    }
    let start = Instant::now();
    loop {
        match hand_over(store, wish) {
            Some(answer) => return Ok(answer),
            None if start.elapsed() < STARTING => {}
            None => return Err(DbError::new(ErrorKind::Io, "ripgrip runs, but does not answer")),
        }
    }
}

/// Lets the app do it if it runs, as it keeps the list in its memory.
pub fn change_sources(store: &Store, change: SourceChange, secrets: &dyn SecretStore) -> Result<ListedSource> {
    // Until this is done, no app can start and read the old list.
    let (_lock, is_taken) = lock(store);
    if !is_taken {
        return store.change_sources(&change, secrets);
    }
    let answer = hand_over(store, &Wish::Change(change));
    let answer = answer.ok_or_else(|| DbError::new(ErrorKind::Io, "ripgrip runs, but does not answer"))?;
    serde_json::from_str::<Result<ListedSource, String>>(&answer)?.map_err(DbError::query)
}

fn listen(store: &Store, inbox: &UnboundedSender<Asked>) -> Result<()> {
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

fn receive(mut other: TcpStream, word: &str, inbox: &UnboundedSender<Asked>) -> Result<()> {
    other.set_read_timeout(Some(PATIENCE))?;
    let mut said = vec![0; word.len()];
    other.read_exact(&mut said)?;
    if said != word.as_bytes() {
        return Ok(());
    }
    let mut wish = Vec::new();
    (&mut other).take(MAX_MESSAGE).read_to_end(&mut wish)?;
    let wish = serde_json::from_slice(&wish)?;
    // This comes at once, so that the other process knows that somebody is there.
    other.write_all(HEARD.as_bytes())?;
    let _ = inbox.send(Asked { wish, caller: Caller(Some(other)) });
    Ok(())
}

/// The answer, if there is somebody. The other process may have started only a moment ago, and the file may still
/// have an old address.
fn hand_over(store: &Store, wish: &Wish) -> Option<String> {
    let start = Instant::now();
    while start.elapsed() < PATIENCE {
        if let Ok(mut app) = tell(store, wish) {
            let mut answer = String::new();
            if wish.has_answer() {
                // This can take as long as the user needs for a file. macOS refuses the change once the answer is
                // here and the app has closed its end, and then nobody has to wait any more.
                let _ = app.set_read_timeout(None);
                let read = app.read_to_string(&mut answer);
                read.inspect_err(|error| log::warn!("no answer: {error}")).ok();
            }
            return Some(answer);
        }
        thread::sleep(Duration::from_millis(20));
    }
    None
}

fn tell(store: &Store, wish: &Wish) -> Result<TcpStream> {
    let address = fs::read_to_string(store.root.join(ADDRESS))?;
    let address = address.split_once(' ').and_then(|(port, word)| Some((port.parse().ok()?, word)));
    let (port, word) = address.ok_or_else(|| DbError::new(ErrorKind::Io, "Not an address"))?;
    let mut app = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), CONNECTING)?;
    app.set_read_timeout(Some(PATIENCE))?;
    app.write_all(format!("{word}{}", serde_json::to_string(wish)?).as_bytes())?;
    app.shutdown(Shutdown::Write)?;
    let mut heard = [0; HEARD.len()];
    app.read_exact(&mut heard)?;
    match heard == *HEARD.as_bytes() {
        true => Ok(app),
        false => Err(DbError::new(ErrorKind::Io, "Not this app")),
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::mpsc;

    use super::*;
    use crate::MemorySecrets;

    #[test]
    fn the_app_that_runs_gets_the_wishes_of_later_starts() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let start = |files: &[PathBuf]| {
            let (inbox, asked) = mpsc::unbounded_channel();
            (has_to_start(&store, Wish::open(files.to_vec()), inbox), asked)
        };
        let paths = |names: &[&str]| names.iter().map(|name| folder.path().join(name)).collect::<Vec<_>>();
        let first = paths(&["shop.db"]);
        // Without files, its window only comes to the front.
        let later = [paths(&["two words.sql", "매출 100%.sql"]), paths(&["it's \"new\".sql"]), Vec::new()];

        let (starts, mut asked) = start(&first);
        assert!(starts);
        assert_eq!(asked.blocking_recv().unwrap().wish, Wish::open(first));
        for files in &later {
            assert!(!start(files).0);
            assert_eq!(asked.blocking_recv().unwrap().wish, Wish::open(files.clone()));
        }
    }

    #[test]
    fn data_sources_change_with_and_without_the_app() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let change = |change| change_sources(&store, change, &MemorySecrets::default());
        let url = "postgresql://ada@db.example:5432/shop".to_owned();
        let added = change(SourceChange::Add { name: Some("shop".into()), url: url.clone() }).unwrap();
        assert_eq!((added.name.as_str(), &added.url), ("shop", &url));
        assert_eq!(store.load_sources().unwrap()[0].id, added.id);

        let (inbox, mut asked) = mpsc::unbounded_channel();
        assert!(has_to_start(&store, Wish::open(Vec::new()), inbox));
        let removal = SourceChange::Remove { source: "shop".into() };
        thread::scope(|scope| {
            let other = scope.spawn(|| change(removal.clone()));
            let Asked { wish, caller } = asked.blocking_recv().unwrap();
            assert_eq!(wish, Wish::Change(removal.clone()));
            caller.answer(&serde_json::to_string(&Ok::<_, String>(&added)).unwrap());
            assert_eq!(other.join().unwrap().unwrap(), added);
        });
    }
}
