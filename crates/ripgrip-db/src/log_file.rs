//! What went wrong, in a file that is still there after a crash.
//!
//! What a server says about a statement does not belong here, as it can have values of the data.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write as _},
    path::PathBuf,
    sync::{Mutex, PoisonError},
    time::SystemTime,
};

use log::{LevelFilter, Log, Metadata, Record};

use crate::{Result, Store, local_time, store::read_optional};

/// Bytes, after which a new file starts. The one before it stays.
const FULL: u64 = 1 << 20;

pub struct LogFile {
    path: PathBuf,
    /// With its size. `None` while it cannot be opened.
    file: Mutex<Option<(File, u64)>>,
}

impl Store {
    pub fn log_path(&self) -> PathBuf {
        self.root().join("log").join("ripgrip.log")
    }

    /// The text of both files, the older one first.
    pub fn read_log(&self) -> Result<String> {
        let path = self.log_path();
        let old = read_optional(&path.with_extension("old.log"))?.unwrap_or_default();
        Ok(old + &read_optional(&path)?.unwrap_or_default())
    }
}

impl LogFile {
    pub fn new(store: &Store) -> Self {
        Self { path: store.log_path(), file: Mutex::default() }
    }

    /// Lets everything that is logged end up in this file. Only the first one counts.
    pub fn install(self) {
        if log::set_boxed_logger(Box::new(self)).is_ok() {
            log::set_max_level(LevelFilter::Info);
        }
    }

    fn open(&self) -> io::Result<(File, u64)> {
        fs::create_dir_all(self.path.parent().unwrap_or(&self.path))?;
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        // It names servers.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(&self.path)?;
        let size = file.metadata()?.len();
        Ok((file, size))
    }

    pub fn write(&self, line: &str) -> io::Result<()> {
        let mut open = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        if open.as_ref().is_some_and(|(_, size)| *size >= FULL) {
            // Windows only renames what nobody has open.
            *open = None;
            fs::rename(&self.path, self.path.with_extension("old.log"))?;
        }
        let (file, size) = match &mut *open {
            Some(open) => open,
            none => none.insert(self.open()?),
        };
        let line = format!("{} {line}\n", local_time(SystemTime::now()));
        file.write_all(line.as_bytes())?;
        *size += line.len() as u64;
        Ok(())
    }
}

impl Log for LogFile {
    /// Libraries have a lot to say. Only their problems are of interest.
    fn enabled(&self, about: &Metadata) -> bool {
        about.level() <= LevelFilter::Warn || about.target().starts_with("ripgrip_")
    }

    fn log(&self, record: &Record) {
        if self.enabled(record.metadata()) {
            // There is no place left to tell about a failure.
            let _ = self.write(&format!("{:<5} {}: {}", record.level(), record.target(), record.args()));
        }
    }

    fn flush(&self) {}
}
