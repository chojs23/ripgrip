//! The user's own `.sql` files, and the system dialogs that ask for a path.

use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use gpui_kit::{Context, PathPromptOptions, Window};
use ripgrip_db::{Charset, DbError, ErrorKind, Result, TextFormat};

use crate::{
    language::{self, tr},
    widgets::tell,
};

/// Every key press reads the whole text, so a dump of a database does not belong in
/// the editor.
pub const MAX_SIZE: u64 = 10 * 1024 * 1024;

/// A file that is open in a tab.
pub struct SqlFile {
    pub path: PathBuf,
    pub format: TextFormat,
    /// The user knows better than the bytes.
    charset: Option<Charset>,
    /// The time of the last change that the app knows about.
    modified: Option<SystemTime>,
}

impl SqlFile {
    pub fn open(path: PathBuf) -> Result<(Self, String)> {
        let size = fs::metadata(&path).map_err(|error| problem(&path, error))?.len();
        if size > MAX_SIZE {
            return Err(problem(
                &path,
                tr!(
                    "too large for the editor, which takes up to 10 MB. “Run SQL File…” in the menu of a schema runs it"
                ),
            ));
        }
        let mut file = Self::new(path);
        let text = file.read()?;
        Ok((file, text))
    }

    fn new(path: PathBuf) -> Self {
        Self { path, format: TextFormat::default(), charset: None, modified: None }
    }

    pub fn read(&mut self) -> Result<String> {
        let modified = modified(&self.path);
        let bytes = fs::read(&self.path).map_err(|error| problem(&self.path, error))?;
        let read = TextFormat::decode(&bytes, self.charset);
        let (text, format) = read.map_err(|error| problem(&self.path, language::message(&error.message)))?;
        (self.modified, self.format) = (modified, format);
        Ok(text)
    }

    /// Reads the same bytes as other letters.
    pub fn read_as(&mut self, charset: Charset) -> Result<String> {
        let before = self.charset.replace(charset);
        self.read().inspect_err(|_| self.charset = before)
    }

    pub fn create(path: PathBuf, text: &str) -> Result<Self> {
        let mut file = Self::new(path);
        file.write(text)?;
        Ok(file)
    }

    /// Writes into the file that is there, which keeps its rights and links.
    pub fn write(&mut self, text: &str) -> Result<()> {
        let bytes = self.format.encode(text);
        let bytes = bytes.map_err(|error| problem(&self.path, language::message(&error.message)))?;
        fs::write(&self.path, bytes).map_err(|error| problem(&self.path, error))?;
        self.charset = self.charset.map(|_| self.format.charset);
        self.modified = modified(&self.path);
        Ok(())
    }

    /// Another program has written the file. A file that is gone can be written again
    /// without losing anything.
    pub fn changed_on_disk(&self) -> bool {
        modified(&self.path).is_some_and(|now| Some(now) != self.modified)
    }

    pub fn name(&self) -> String {
        self.path.file_name().unwrap_or(self.path.as_os_str()).to_string_lossy().into_owned()
    }
}

pub fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|data| data.modified()).ok()
}

fn problem(path: &Path, error: impl std::fmt::Display) -> DbError {
    DbError::new(ErrorKind::Io, format!("{}: {error}", path.display()))
}

/// For messages. The folder would only make them longer.
pub fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

/// Whether this can be the name of a file. Some would lead to another folder.
pub fn is_file_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\']) && name != ".."
}

/// Asks for an existing file, and continues once there is one.
pub fn choose_file<T: 'static>(
    window: &Window,
    cx: &mut Context<T>,
    then: impl FnOnce(&mut T, PathBuf, &mut Window, &mut Context<T>) + 'static,
) {
    let options = PathPromptOptions { files: true, directories: false, multiple: false, prompt: None };
    let answer = cx.prompt_for_paths(options);
    let answer = async { Some(answer.await.ok()?.map(|paths| paths?.into_iter().next())) };
    go_on(answer, window, cx, then);
}

/// Asks for one or more files, and continues with them in the order of their names.
pub fn choose_files<T: 'static>(
    window: &Window,
    cx: &mut Context<T>,
    then: impl FnOnce(&mut T, Vec<PathBuf>, &mut Window, &mut Context<T>) + 'static,
) {
    let options = PathPromptOptions { files: true, directories: false, multiple: true, prompt: None };
    let answer = cx.prompt_for_paths(options);
    let answer = async {
        Some(answer.await.ok()?.map(|paths| {
            let mut paths = paths.filter(|paths| !paths.is_empty())?;
            paths.sort_by_cached_key(|path| natural_key(&file_name(path)));
            Some(paths)
        }))
    };
    go_on(answer, window, cx, then);
}

/// Sorts `V2.sql` before `V10.sql`.
fn natural_key(name: &str) -> Vec<(String, usize, String)> {
    let mut key = Vec::new();
    let mut rest = name;
    while !rest.is_empty() {
        let text = rest.find(|letter: char| letter.is_ascii_digit()).unwrap_or(rest.len());
        let (word, after) = rest.split_at(text);
        let (number, after) = after.split_at(after.find(|c: char| !c.is_ascii_digit()).unwrap_or(after.len()));
        // Of two numbers without zeros at the start, the longer one is larger.
        let number = number.trim_start_matches('0');
        key.push((word.to_lowercase(), number.len(), number.to_owned()));
        rest = after;
    }
    key
}

/// Asks for a folder, and continues once there is one.
pub fn choose_folder<T: 'static>(
    window: &Window,
    cx: &mut Context<T>,
    then: impl FnOnce(&mut T, PathBuf, &mut Window, &mut Context<T>) + 'static,
) {
    let options = PathPromptOptions { files: false, directories: true, multiple: false, prompt: None };
    let answer = cx.prompt_for_paths(options);
    let answer = async { Some(answer.await.ok()?.map(|paths| paths?.into_iter().next())) };
    go_on(answer, window, cx, then);
}

/// Asks where to save a file, and continues once there is an answer.
pub fn choose_new_file<T: 'static>(
    name: &str,
    window: &Window,
    cx: &mut Context<T>,
    then: impl FnOnce(&mut T, PathBuf, &mut Window, &mut Context<T>) + 'static,
) {
    // Names of tables can have letters that those of files cannot, above all on Windows.
    let is_allowed = |letter: char| !letter.is_control() && !r#"/\:*?"<>|"#.contains(letter);
    let name: String = name.chars().map(|letter| if is_allowed(letter) { letter } else { '-' }).collect();
    let answer = cx.prompt_for_new_path(&std::env::home_dir().unwrap_or_default(), Some(&name));
    go_on(async { answer.await.ok() }, window, cx, then);
}

/// Waits for the system dialog. Without a path, the user has closed it.
fn go_on<T: 'static, P: 'static>(
    answer: impl Future<Output = Option<gpui_kit::Result<Option<P>>>> + 'static,
    window: &Window,
    cx: &mut Context<T>,
    then: impl FnOnce(&mut T, P, &mut Window, &mut Context<T>) + 'static,
) {
    cx.spawn_in(window, async move |view, cx| {
        let Some(answer) = answer.await else { return };
        let _ = view.update_in(cx, |view, window, cx| match answer {
            Ok(Some(path)) => then(view, path, window, cx),
            Ok(None) => {}
            Err(error) => {
                // On Linux the dialog belongs to the desktop, and small ones do not have it.
                let hint = cfg!(target_os = "linux").then(|| {
                    tr!("Install `xdg-desktop-portal` and the part for your desktop, such as `xdg-desktop-portal-gtk`.")
                });
                let error = error.to_string();
                let message = hint.into_iter().chain([error.as_str()]).collect::<Vec<_>>().join("\n\n");
                tell(tr!("The File Dialog Cannot Be Opened"), message, window, cx);
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_with_numbers_are_in_the_order_of_the_numbers() {
        let mut names = ["V10__c.sql", "V2__b.sql", "V1__a.sql", "V002_1.sql"];
        names.sort_by_cached_key(|name| natural_key(name));
        assert_eq!(names, ["V1__a.sql", "V002_1.sql", "V2__b.sql", "V10__c.sql"]);
    }
}
