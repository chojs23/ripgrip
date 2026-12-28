use std::{
    fs::{self, File},
    io::{self, ErrorKind},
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
    /// Makes the file. Another one that is written to the same path gets another name, so that their rows do not mix.
    pub fn new(path: &Path) -> io::Result<Self> {
        let mut number = 1;
        loop {
            let mut part = path.as_os_str().to_owned();
            part.push(if number == 1 { ".part".to_owned() } else { format!(".part{number}") });
            match File::create_new(&part) {
                Ok(_) => return Ok(Self { part: part.into(), path: path.to_owned() }),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => number += 1,
                Err(error) => return Err(error),
            }
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_files_with_one_name_are_written_apart() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("orders.csv");
        let (first, second) = (Unfinished::new(&path).unwrap(), Unfinished::new(&path).unwrap());
        fs::write(first.part(), "first").unwrap();
        fs::write(second.part(), "second").unwrap();
        first.keep().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "first");
        second.keep().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "second");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }
}
