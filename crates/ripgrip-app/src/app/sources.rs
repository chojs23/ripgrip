//! What the user does with the data sources in the explorer, besides their properties.

use gpui_kit::{App, Context, Window, component::WindowExt as _};
use ripgrip_db::{
    DataSource, DbError, Result,
    connections::Connection,
    portable::Portable,
    source_folders::{self, Line, Moved, folder_name, folder_path, parent},
};
use uuid::Uuid;

use crate::{
    action::{Action, Status},
    app::{MainWindow, commands::ShowSources},
    clips,
    console_session::ConsoleSession,
    language::{counted, tr},
    line_dialog::ask_for_text,
    source_dialog::SourcesDialog,
    widgets::{Question, ask},
};

impl MainWindow {
    /// Shows the settings of all data sources, and starts with the new ones or the selected one. If
    /// they are open already, the new ones are added there.
    pub(super) fn show_sources(
        &mut self,
        new: Vec<DataSource>,
        selected: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(dialog) = self.sources_dialog.upgrade() {
            return dialog.update(cx, |dialog, cx| dialog.add(new, window, cx));
        }
        let selected = selected.and_then(|id| Some(self.workspace.read(cx).source(id)?.root()));
        let dialog = SourcesDialog::open(new, selected, &self.workspace, self.on_confirm(cx), window, cx);
        cx.subscribe_in(&dialog, window, |app, _, action: &Action, window, cx| app.handle(action, window, cx)).detach();
        self.sources_dialog = dialog.downgrade();
    }

    pub(super) fn on_show_sources(&mut self, _: &ShowSources, window: &mut Window, cx: &mut Context<Self>) {
        if !window.has_active_dialog(cx) {
            self.show_sources(Vec::new(), self.current_source(cx), window, cx);
        }
    }

    /// Asks first if something would be lost.
    pub(super) fn disconnect(&mut self, ids: Vec<Uuid>, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.workspace.clone();
        let is_at_work = ids.iter().any(|id| workspace.read(cx).backend.is_at_work(*id));
        let has_transaction = !ConsoleSession::with_transaction(&ids, cx).is_empty();
        let losses = [
            is_at_work.then_some(tr!("Running statements are stopped.")),
            has_transaction.then_some(tr!("An open transaction is rolled back.")),
        ];
        let message = losses.into_iter().flatten().collect::<Vec<_>>().join("\n");
        let disconnect = move |cx: &mut App| {
            workspace.update(cx, |workspace, cx| ids.iter().for_each(|id| workspace.disconnect(*id, cx)));
        };
        if message.is_empty() {
            return disconnect(cx);
        }
        let question = Question { title: tr!("Disconnect?"), message, button: tr!("Disconnect") };
        ask(question, window, cx, move |_, cx| disconnect(cx));
    }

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

    pub(super) fn paste_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default();
        let sources = Portable::from_text(&text).map(Portable::into_sources).unwrap_or_default();
        if sources.is_empty() {
            return self.show(Err(DbError::query(tr!("There is no data source on the clipboard"))), cx);
        }
        self.add_sources(sources, window, cx);
    }

    /// Puts them into the folder that is selected in the explorer.
    pub(super) fn add_sources(&mut self, sources: Vec<DataSource>, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.explorer.read(cx).current_folder(cx);
        match self.workspace.update(cx, |workspace, cx| workspace.paste(sources, &folder, cx)) {
            Ok(ids) => self.show_added(&ids, window, cx),
            Err(error) => self.show(Err(error), cx),
        }
    }

    fn show_added(&mut self, ids: &[Uuid], window: &mut Window, cx: &mut Context<Self>) {
        let sources = counted(ids.len(), "data source");
        self.explorer.update(cx, |explorer, cx| explorer.select_sources(ids, window, cx));
        self.say(Status { text: tr!("{sources} added", sources), is_error: false }, cx);
    }

    /// Their own folders come into the one that is selected in the explorer.
    pub(super) fn import_connections(
        &mut self,
        connections: Vec<Connection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let level = self.explorer.read(cx).current_folder(cx);
        let mut ids = Vec::new();
        // Without the keychain, all but the passwords is there.
        let mut passwords = Ok(());
        let imported = connections.into_iter().try_for_each(|Connection { source, credentials, .. }| {
            let folder = folder_path(&format!("{level}/{}", source.folder));
            self.workspace.update(cx, |workspace, cx| {
                let added = workspace.paste(vec![source], &folder, cx)?;
                ids.extend(&added);
                for source in added.iter().filter_map(|id| workspace.source(*id)) {
                    let saved = workspace.backend.set_passwords(source, &credentials);
                    passwords = std::mem::replace(&mut passwords, Ok(())).and(saved);
                }
                Ok(())
            })
        });
        self.show_added(&ids, window, cx);
        self.show(imported.and(passwords), cx);
    }

    pub(super) fn arrange_sources(&mut self, change: impl FnOnce(&mut Vec<Line>), cx: &mut Context<Self>) {
        let saved: Result<()> = self.workspace.update(cx, |workspace, cx| workspace.arrange(change, cx));
        self.show(saved, cx);
    }

    /// Makes an empty folder. A `/` in the name makes several, one in the other.
    pub(super) fn new_source_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (app, level) = (cx.weak_entity(), self.explorer.read(cx).current_folder(cx));
        ask_for_text(tr!("New Folder"), tr!("Name"), String::new(), window, cx, move |name, window, cx| {
            if !folder_path(name).is_empty() {
                let folder = folder_path(&format!("{level}/{name}"));
                let _ = app.update(cx, |app, cx| {
                    app.arrange_sources(|lines| source_folders::add_folder(lines, &folder), cx);
                    app.explorer.update(cx, |explorer, cx| explorer.select_folder(&folder, window, cx));
                });
            }
        });
    }

    pub(super) fn move_to_new_folder(&mut self, moved: Moved, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.weak_entity();
        ask_for_text(tr!("New Folder"), tr!("Name"), String::new(), window, cx, move |name, _, cx| {
            let folder = folder_path(name);
            if !folder.is_empty() {
                let _ = app.update(cx, |app, cx| {
                    app.arrange_sources(|lines| source_folders::move_to(lines, &moved, &folder, None), cx);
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
                    app.arrange_sources(|lines| source_folders::rename_folder(lines, &folder, &to), cx);
                });
            }
        });
    }
}
