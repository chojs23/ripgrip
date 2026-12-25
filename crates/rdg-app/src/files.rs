//! The user's own `.sql` files, and the system dialogs that ask for a path.

use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use crate::language::tr;
use gpui_kit::{Context, PathPromptOptions, Window};
use rdg_db::{DbError, ErrorKind, Result};

use crate::widgets::tell;

/// Every key press reads the whole text, so a dump of a database does not belong in
/// the editor.
const MAX_SIZE: u64 = 10 * 1024 * 1024;

/// A file that is open in a tab.
pub struct SqlFile {
    pub path: PathBuf,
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
        let mut file = Self { path, modified: None };
        let text = file.read()?;
        Ok((file, text))
    }

    pub fn read(&mut self) -> Result<String> {
        self.modified = modified(&self.path);
        fs::read_to_string(&self.path).map_err(|error| problem(&self.path, error))
    }

    pub fn create(path: PathBuf, text: &str) -> Result<Self> {
        let mut file = Self { path, modified: None };
        file.write(text)?;
        Ok(file)
    }

    /// Writes into the file that is there, which keeps its rights and links.
    pub fn write(&mut self, text: &str) -> Result<()> {
        fs::write(&self.path, text).map_err(|error| problem(&self.path, error))?;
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

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|data| data.modified()).ok()
}

fn problem(path: &Path, error: impl std::fmt::Display) -> DbError {
    DbError::new(ErrorKind::Io, format!("{}: {error}", path.display()))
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
fn go_on<T: 'static>(
    answer: impl Future<Output = Option<gpui_kit::Result<Option<PathBuf>>>> + 'static,
    window: &Window,
    cx: &mut Context<T>,
    then: impl FnOnce(&mut T, PathBuf, &mut Window, &mut Context<T>) + 'static,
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
