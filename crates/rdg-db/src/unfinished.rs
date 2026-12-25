use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// A file that has another name until it is complete. If that never happens it goes away
/// again, and an older file with the right name stays as it was.
///
/// Close the file before this ends, as Windows neither renames nor deletes an open one.
pub(crate) struct Unfinished {
    part: PathBuf,
    path: PathBuf,
}

impl Unfinished {
    pub fn new(path: &Path) -> Self {
        let mut name = path.as_os_str().to_owned();
        name.push(".part");
        Self { part: name.into(), path: path.to_owned() }
    }

    /// Where to write it.
    pub fn part(&self) -> &Path {
        &self.part
    }

    pub fn keep(self) -> io::Result<()> {
        fs::rename(&self.part, &self.path)
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.part);
    }
}
