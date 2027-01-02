//! SQL files that stand for a database: going to their statements, and writing them.

use std::path::{Path, PathBuf};

use gpui_kit::{Context, Window};
use ripgrip_db::{DataSource, DbError, DbObject, Ended, SavedTab, Store, TabContent, ddl_files::FileChange};
use uuid::Uuid;

use crate::{
    action::{Action, Status},
    app::MainWindow,
    editor::SqlEditor,
    files::file_name,
    language::{counted, tr},
    tasks::{LongTask, Origin},
    widgets::Question,
};

/// More of them would make the question higher than the window.
const NAMED_FILES: usize = 15;

impl MainWindow {
    /// Goes to the statement that creates the object. The focus stays where it is for a `focus` of `false`.
    pub(super) fn show_in_file(
        &mut self,
        id: Uuid,
        object: &DbObject,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = self.workspace.read(cx);
        let Some(source) = workspace.source(id).cloned() else { return };
        let (job, name) = (workspace.backend.spots(&source, object), object.name.clone());
        cx.spawn_in(window, async move |app, cx| {
            let Ok(result) = job.await else { return };
            let _ = app.update_in(cx, |app, window, cx| match result.map(|spots| spots.into_iter().next()) {
                Ok(Some(spot)) => {
                    let file = SavedTab::new(&source, TabContent::File(spot.file));
                    let start = spot.range.start;
                    let go = move |editor: &mut SqlEditor, cx: &mut Context<SqlEditor>| editor.jump(start, cx);
                    app.open_at(&SavedTab { preview: !focus, ..file }, go, window, cx);
                }
                Ok(None) => app.show(Err(DbError::query(tr!("The files do not create {name}", name))), cx),
                Err(error) => app.show(Err(error), cx),
            });
        })
        .detach();
    }

    /// Asks before it changes a file that is there.
    pub(super) fn write_files(
        &mut self,
        source: Uuid,
        changes: Vec<FileChange>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if changes.is_empty() {
            return self.say(Status { text: tr!("The files stay as they are").into(), is_error: false }, cx);
        }
        let folders = self.workspace.read(cx).source(source).map(|source| source.files.clone()).unwrap_or_default();
        self.confirm(about_files(&changes, &folders), window, cx, move |app, window, cx| {
            let written = write_all(&changes, &app.workspace.read(cx).store);
            app.follow_files(window, cx);
            app.migrated(source, "", window, cx);
            match written {
                Ok(()) => app.say(files_written(changes.len()), cx),
                Err(error) => app.show(Err(error), cx),
            }
        });
    }

    /// Writes a schema into a folder. A data source that stands for this folder stays the same one.
    pub fn dump_to_files(
        &mut self,
        id: Uuid,
        schema: String,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = self.workspace.read(cx);
        let Some(source) = workspace.source(id).cloned() else { return };
        let is_there = |other: &&DataSource| other.engine == source.engine && other.files == [folder.clone()];
        let known = workspace.sources().iter().find(is_there).cloned();
        let files = known.clone().unwrap_or_else(|| {
            let database = if source.engine.is_file() { String::new() } else { schema.clone() };
            let mut files = DataSource { files: vec![folder], database, ..DataSource::of_files(source.engine) };
            files.name = files.suggested_name();
            files
        });
        let job = workspace.backend.files_of(&source, &schema, &files);
        let title = tr!("Dumping {name}", name = schema);
        // It is over before anybody could stop it, or waits for a server that is stopped with the app.
        let task = LongTask::start(title, Origin::App, |_| {}, cx);
        cx.spawn_in(window, async move |app, cx| {
            let Ok(result) = job.await else { return };
            let _ = app.update_in(cx, |app, window, cx| {
                LongTask::end(&task, result.as_ref().err().map(|error| error.message.as_str()), cx);
                match result {
                    Ok(changes) => app.dumped_to_files(id, files, known.is_some(), changes, window, cx),
                    Err(error) => {
                        if let Some(question) = Action::question(id, &error) {
                            app.handle(&question, window, cx);
                        }
                        app.show(Err(error), cx);
                    }
                }
            });
        })
        .detach();
    }

    fn dumped_to_files(
        &mut self,
        id: Uuid,
        files: DataSource,
        is_known: bool,
        changes: Vec<FileChange>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if is_known {
            let has_old_ones = changes.is_empty() || changes.iter().any(|change| change.before.is_some());
            if has_old_ones {
                return self.write_files(files.id, changes, window, cx);
            }
        } else if changes.iter().any(|change| change.before.is_some()) {
            let question = about_files(&changes, &files.files);
            self.confirm(question, window, cx, move |app, window, cx| {
                app.write_dump(id, files.clone(), is_known, &changes, window, cx);
                app.follow_files(window, cx);
            });
            return;
        }
        self.write_dump(id, files, is_known, &changes, window, cx);
    }

    fn write_dump(
        &mut self,
        id: Uuid,
        files: DataSource,
        is_known: bool,
        changes: &[FileChange],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = write_all(changes, &self.workspace.read(cx).store) {
            return self.show(Err(error), cx);
        }
        let new = files.id;
        if !is_known {
            let folder = self.workspace.read(cx).source(id).map(|source| source.folder.clone()).unwrap_or_default();
            let added = self.workspace.update(cx, |workspace, cx| workspace.paste(vec![files], &folder, cx));
            self.show(added.map(|_| ()), cx);
        }
        self.explorer.update(cx, |explorer, cx| explorer.select_source(new, window, cx));
        self.workspace.update(cx, |workspace, cx| workspace.refresh(new, cx));
        self.say(files_written(changes.len()), cx);
    }
}

fn about_files(changes: &[FileChange], folders: &[PathBuf]) -> Question {
    let line = |change: &FileChange| {
        let sign = match (&change.before, &change.after) {
            (None, _) => "+",
            (_, None) => "−",
            _ => "~",
        };
        format!("{sign} {}", short_path(&change.path, folders))
    };
    let mut lines: Vec<String> = changes.iter().take(NAMED_FILES).map(line).collect();
    if changes.len() > NAMED_FILES {
        lines.push(tr!("and {count} more", count = changes.len() - NAMED_FILES));
    }
    Question { title: tr!("Update Files?"), message: lines.join("\n"), button: tr!("Update") }
}

fn files_written(count: usize) -> Status {
    Status { text: tr!("{files} updated", files = counted(count, "file")), is_error: false }
}

/// Stops at the first one that cannot be written. The earlier texts are among the versions of the files.
fn write_all(changes: &[FileChange], store: &Store) -> ripgrip_db::Result<()> {
    changes.iter().try_for_each(|change| {
        change.write()?;
        let ended = if change.after.is_some() { Ended::Replaced } else { Ended::Deleted };
        store.keep_version(&change.path, change.before.as_deref().unwrap_or_default(), ended)
    })
}

/// Without the folder that all of them are in.
fn short_path(path: &Path, folders: &[PathBuf]) -> String {
    let inside = folders.iter().find_map(|folder| path.strip_prefix(folder).ok());
    let inside = inside.filter(|inside| !inside.as_os_str().is_empty());
    inside.map_or_else(|| file_name(path), |inside| inside.display().to_string())
}
