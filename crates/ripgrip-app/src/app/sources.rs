//! What the user does with the data sources in the explorer, besides their properties.

use gpui_kit::{Context, Window};
use ripgrip_db::{
    DataSource, DbError, Result,
    portable::Portable,
    source_folders::{self, Moved, folder_name, folder_path, parent},
};
use uuid::Uuid;

use crate::{
    action::Status,
    app::MainWindow,
    clips,
    language::{counted, tr},
    line_dialog::ask_for_text,
};

impl MainWindow {
    pub(super) fn copy_sources(&mut self, ids: &[Uuid], cx: &mut Context<Self>) {
        let sources = self.workspace.read(cx).sources().iter().filter(|source| ids.contains(&source.id));
        match Portable::of_sources(sources.cloned().collect()).to_text() {
            Ok(text) => {
                clips::copy(text, cx);
                let sources = counted(ids.len(), "data source");
                self.say(Status { text: tr!("{sources} copied, without passwords", sources), is_error: false }, cx);
            }
            Err(error) => self.show(Err(error), cx),
        }
    }

    pub(super) fn paste_sources(&mut self, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default();
        let sources = Portable::from_text(&text).map(Portable::into_sources).unwrap_or_default();
        if sources.is_empty() {
            return self.show(Err(DbError::query(tr!("There is no data source on the clipboard"))), cx);
        }
        self.add_sources(sources, cx);
    }

    /// Puts them into the folder that is selected in the explorer.
    pub(super) fn add_sources(&mut self, sources: Vec<DataSource>, cx: &mut Context<Self>) {
        let folder = self.explorer.read(cx).current_folder(cx);
        match self.workspace.update(cx, |workspace, cx| workspace.paste(sources, &folder, cx)) {
            Ok(ids) => {
                let sources = counted(ids.len(), "data source");
                self.explorer.update(cx, |explorer, cx| explorer.select_sources(&ids, cx));
                self.say(Status { text: tr!("{sources} added", sources), is_error: false }, cx);
            }
            Err(error) => self.show(Err(error), cx),
        }
    }

    pub(super) fn arrange_sources(&mut self, change: impl FnOnce(&mut Vec<DataSource>), cx: &mut Context<Self>) {
        let saved: Result<()> = self.workspace.update(cx, |workspace, cx| workspace.arrange(change, cx));
        self.show(saved, cx);
    }

    pub(super) fn new_source_folder(&mut self, moved: Moved, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.weak_entity();
        ask_for_text(tr!("New Folder"), tr!("Name"), String::new(), window, cx, move |name, _, cx| {
            let folder = folder_path(name);
            if !folder.is_empty() {
                let _ = app.update(cx, |app, cx| {
                    app.arrange_sources(|sources| source_folders::move_to(sources, &moved, &folder, None), cx);
                });
            }
        });
    }

    pub(super) fn rename_source_folder(&mut self, folder: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (app, folder, now) = (cx.weak_entity(), folder.to_owned(), folder_name(folder).to_owned());
        ask_for_text(tr!("Rename Folder"), tr!("Name"), now, window, cx, move |name, _, cx| {
            if !folder_path(name).is_empty() {
                let to = folder_path(&format!("{}/{name}", parent(&folder)));
                let _ = app.update(cx, |app, cx| {
                    app.arrange_sources(|sources| source_folders::rename_folder(sources, &folder, &to), cx);
                });
            }
        });
    }
}
