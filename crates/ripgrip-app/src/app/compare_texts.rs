//! Compares the text of the tab in front with others.

use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui_kit::{App, Context, SharedString, Window};
use ripgrip_db::{Ended, TabContent, Version};

use crate::{
    action::Status,
    app::{
        MainWindow,
        commands::{CompareClipboard, CompareWith, ShowVersions},
        tab::Tab,
    },
    diff_dialog::{DiffDialog, Other, OtherText, Own},
    files::{SqlFile, choose_file},
    language::tr,
    pick_dialog::{PickRow, pick},
};

impl MainWindow {
    /// The text in front, and the part of it that is selected.
    fn own_text(&self, cx: &App) -> Option<Own> {
        let tab = self.tabs.active()?;
        let [name, ..] = tab.names(cx);
        Some(Own { name: name.into(), editor: tab.editor(cx)?, part: None })
    }

    pub(super) fn note(&mut self, text: String, cx: &mut Context<Self>) {
        self.say(Status { text, is_error: false }, cx);
    }

    fn compare(&self, other: Other, own: Own, window: &mut Window, cx: &mut Context<Self>) {
        let title = SharedString::from(tr!("Compare {one} with {other}", one = own.name, other = other.name));
        let store = self.workspace.read(cx).store.clone();
        DiffDialog::open(title, other, own, store, window, cx);
    }

    pub(super) fn on_compare_clipboard(&mut self, _: &CompareClipboard, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut own) = self.own_text(cx) else { return };
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return self.note(tr!("There is no text on the clipboard").into(), cx);
        };
        own.part = Some(own.editor.read(cx).selected_range(cx)).filter(|part| part.start < part.end);
        // The clipboard of Windows has the line breaks of Windows.
        let text = OtherText::Here(text.replace("\r\n", "\n"));
        self.compare(Other { name: tr!("Clipboard").into(), note: "".into(), text }, own, window, cx);
    }

    /// Lets the user pick a tab, a console or a file.
    pub(super) fn on_compare_with(&mut self, _: &CompareWith, window: &mut Window, cx: &mut Context<Self>) {
        let Some(own) = self.own_text(cx) else { return };
        let mut others: Vec<Other> = Vec::new();
        for tab in self.tabs.iter() {
            if let Some(editor) = tab.editor(cx).filter(|editor| *editor != own.editor) {
                let ([name, _, long, _], text) = (tab.names(cx), editor.read(cx).text(cx));
                others.push(Other { name: name.into(), note: long.into(), text: OtherText::Here(text) });
            }
        }
        let open = self.open_texts(cx);
        let workspace = self.workspace.read(cx);
        for source in workspace.sources() {
            for console in workspace.state(source.id).into_iter().flat_map(|state| &state.consoles) {
                let path = workspace.store.console_path(console);
                if !open.contains_key(&path)
                    && let Ok(text) = workspace.store.load_console(console)
                {
                    let (name, note) = (console.name.clone().into(), source.title().into());
                    others.push(Other { name, note, text: OtherText::Here(text) });
                }
            }
        }
        let file = PickRow { title: tr!("Choose a File…").into(), note: "".into() };
        let rows = others.iter().map(|other| PickRow { title: other.name.clone(), note: other.note.clone() });
        let rows = std::iter::once(file).chain(rows).collect();
        let app = cx.weak_entity();
        pick(tr!("Compare With"), tr!("Name of a tab or console"), rows, 0, window, cx, move |index, window, cx| {
            let _ = app.update(cx, |app, cx| {
                let Some(index) = index.checked_sub(1) else { return app.compare_with_file(window, cx) };
                let (Some(own), Some(Other { name, note, text: OtherText::Here(text) })) =
                    (app.own_text(cx), others.get(index))
                else {
                    return;
                };
                let text = OtherText::Here(text.clone());
                app.compare(Other { name: name.clone(), note: note.clone(), text }, own, window, cx);
            });
        });
    }

    fn compare_with_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        choose_file(window, cx, |app, path, window, cx| {
            if let Some(own) = app.own_text(cx) {
                app.compare_file(path, own, window, cx);
            }
        });
    }

    /// The right one gets a tab, so that it can take over parts of the other.
    pub(super) fn compare_files(&mut self, left: PathBuf, right: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_file(right.clone(), window, cx);
        let is_open = self.tabs.active().is_some_and(|tab| self.path_of(tab, cx).as_ref() == Some(&right));
        let Some(own) = self.own_text(cx).filter(|_| is_open) else { return };
        self.compare_file(left, own, window, cx);
    }

    fn compare_file(&mut self, path: PathBuf, own: Own, window: &mut Window, cx: &mut Context<Self>) {
        match SqlFile::open(path) {
            Ok((file, text)) => {
                let other = Other { name: file.name().into(), note: "".into(), text: OtherText::Here(text) };
                self.compare(other, own, window, cx);
            }
            Err(error) => self.show(Err(error), cx),
        }
    }

    pub(super) fn on_show_versions(&mut self, _: &ShowVersions, window: &mut Window, cx: &mut Context<Self>) {
        let Some((own, tab)) = self.own_text(cx).zip(self.tabs.active().cloned()) else { return };
        let (Some(path), Some(view)) = (self.path_of(&tab, cx), tab.console(cx)) else { return };
        let store = self.workspace.read(cx).store.clone();
        let versions = match store.versions(&path) {
            Ok(versions) => versions,
            Err(error) => return self.show(Err(error), cx),
        };
        if versions.is_empty() {
            return self.note(tr!("{name} has no earlier versions yet", name = own.name), cx);
        }
        let version = |Version { id, time, ended, .. }: Version| {
            let note = match ended {
                Ended::Edited => tr!("Edited"),
                Ended::Replaced => tr!("Replaced"),
                Ended::Restored => tr!("Restored"),
                Ended::Outside => tr!("Changed outside"),
                Ended::Deleted => tr!("Deleted"),
            };
            Other { name: time.into(), note: note.into(), text: OtherText::Version(id) }
        };
        let versions = versions.into_iter().map(version).collect();
        let title = SharedString::from(tr!("Earlier Versions of {name}", name = own.name));
        let before = Rc::new(move |cx: &mut App| {
            view.update(cx, |tab, cx| tab.keep_version(Ended::Restored, cx));
        });
        DiffDialog::open_versions(title, versions, own, store, before, window, cx);
    }

    /// Opens a file from the panel, and does something with its tab.
    pub(super) fn with_file(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>),
    ) {
        self.open_file(path.to_owned(), window, cx);
        let is_open =
            |tab: &Tab| matches!(tab.saved(cx), Some(tab) if tab.content == TabContent::File(path.to_owned()));
        if self.tabs.active().is_some_and(is_open) {
            then(self, window, cx);
        }
    }
}
