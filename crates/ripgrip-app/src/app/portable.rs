//! Takes the settings to another computer, and takes them in there.

use std::{cell::Cell, collections::BTreeSet, path::Path, rc::Rc};

use gpui_kit::{App, Context, Window, component::WindowExt as _};
use ripgrip_db::portable::{Part, Portable};

use crate::{
    action::Status,
    app::{
        MainWindow,
        commands::{ExportSettings, ImportSettings},
    },
    dump_dialog::file_name,
    files::{choose_file, choose_new_file},
    language::{counted, tr},
    portable_dialog::PortableDialog,
    settings::settings,
};

impl MainWindow {
    pub(super) fn on_export_settings(&mut self, _: &ExportSettings, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        for error in self.save_consoles(cx) {
            self.show(Err(error), cx);
        }
        let portable = match self.workspace.read(cx).portable(settings(cx)) {
            Ok(portable) => portable,
            Err(error) => return self.show(Err(error), cx),
        };
        let app = cx.entity();
        let on_ok = move |parts: &BTreeSet<Part>, window: &mut Window, cx: &mut App| {
            let parts = parts.clone();
            app.update(cx, |_, cx| {
                choose_new_file("ripgrip-settings.json", window, cx, move |app, path, _, cx| {
                    app.export_settings(&parts, &path, cx);
                });
            });
        };
        let note = tr!("Passwords are not in the file. The app asks for them on the other computer.");
        PortableDialog::open(tr!("Export Settings"), tr!("Export"), note, &portable, on_ok, window, cx);
    }

    pub(crate) fn export_settings(&mut self, parts: &BTreeSet<Part>, path: &Path, cx: &mut Context<Self>) {
        let written = self.workspace.read(cx).portable(settings(cx)).and_then(|mut portable| {
            portable.keep(parts);
            portable.write(path)
        });
        if written.is_ok() {
            let text = tr!("Exported to {file}", file = file_name(path));
            self.say(Status { text, is_error: false }, cx);
        }
        self.show(written, cx);
    }

    pub(super) fn on_import_settings(&mut self, _: &ImportSettings, window: &mut Window, cx: &mut Context<Self>) {
        if !window.has_active_dialog(cx) {
            choose_file(window, cx, |app, path, window, cx| app.ask_to_import(&path, window, cx));
        }
    }

    pub(crate) fn ask_to_import(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let portable = match Portable::read(path) {
            Ok(portable) => portable,
            Err(error) => return self.show(Err(error), cx),
        };
        let note = tr!("Your settings are replaced. Data sources and consoles that are here already stay as they are.");
        let title = tr!("Import from {file}", file = file_name(path));
        let app = cx.entity();
        // The dialog only shows it, and the import uses it up.
        let taken = Rc::new(Cell::new(None));
        let on_ok = {
            let taken = taken.clone();
            move |parts: &BTreeSet<Part>, _: &mut Window, cx: &mut App| {
                let portable: Option<Portable> = taken.take();
                if let Some(mut portable) = portable {
                    portable.keep(parts);
                    app.update(cx, |app, cx| app.import_settings(portable, cx));
                }
            }
        };
        PortableDialog::open(title, tr!("Import"), note, &portable, on_ok, window, cx);
        taken.set(Some(portable));
    }

    fn import_settings(&mut self, portable: Portable, cx: &mut Context<Self>) {
        let mut changed = settings(cx).clone();
        let imported = self.workspace.update(cx, |workspace, cx| workspace.import(portable, &mut changed, cx));
        self.change_settings(|settings| *settings = changed, cx);
        let added = match imported {
            Ok(added) => added,
            Err(error) => return self.show(Err(error), cx),
        };
        let parts = [
            added.settings.then(|| tr!("settings").to_owned()),
            (added.sources > 0).then(|| counted(added.sources, "data source")),
            (added.consoles > 0).then(|| counted(added.consoles, "console")),
            (added.templates > 0).then(|| counted(added.templates, "template")),
        ];
        let parts: Vec<_> = parts.into_iter().flatten().collect();
        let text = match parts.is_empty() {
            true => tr!("Everything in the file is here already").to_owned(),
            false => tr!("Imported: {parts}", parts = parts.join(", ")),
        };
        self.say(Status { text, is_error: false }, cx);
    }
}
