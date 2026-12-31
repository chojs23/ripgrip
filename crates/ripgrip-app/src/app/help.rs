//! What tells about the app itself, and helps when something goes wrong.

use std::{path::Path, rc::Rc};

use gpui_kit::{App, Context, Window, component::WindowExt as _};

use crate::{
    about,
    action::{Action, Status},
    app::{
        MainWindow,
        commands::{CheckForUpdates, OpenManual, SaveReport, ShowAbout, ShowLog, ShowShortcuts, ShowSqlLog},
    },
    diagnostics,
    files::choose_new_file,
    language::tr,
    settings::settings,
    settings_dialog::SettingsDialog,
    shortcuts_dialog::ShortcutsDialog,
    statement_list::{OnChoose, StatementList},
    updates::Updates,
};

impl MainWindow {
    pub(super) fn on_manual(&mut self, _: &OpenManual, _: &mut Window, cx: &mut Context<Self>) {
        cx.open_url(&about::manual());
    }

    pub(super) fn on_about(&mut self, _: &ShowAbout, window: &mut Window, cx: &mut Context<Self>) {
        if !window.has_active_dialog(cx) {
            let folder = self.workspace.read(cx).store.root().to_owned();
            about::open(&folder, window, cx);
        }
    }

    pub(super) fn on_updates(&mut self, _: &CheckForUpdates, window: &mut Window, cx: &mut Context<Self>) {
        Updates::check(true, cx);
        self.show_settings(Some("update"), window, cx);
    }

    pub(super) fn on_log(&mut self, _: &ShowLog, _: &mut Window, cx: &mut Context<Self>) {
        cx.reveal_path(&self.workspace.read(cx).store.log_path());
    }

    pub(super) fn on_report(&mut self, _: &SaveReport, window: &mut Window, cx: &mut Context<Self>) {
        choose_new_file("ripgrip-report.txt", window, cx, |app, path, window, cx| {
            app.save_report(&path, window, cx);
            cx.reveal_path(&path);
        });
    }

    pub(crate) fn save_report(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.workspace.read(cx);
        let written = workspace.store.read_log().and_then(|log| {
            let report = diagnostics::report(workspace.sources(), settings(cx), &log, window);
            Ok(std::fs::write(path, report)?)
        });
        if written.is_ok() {
            let text = tr!("Report saved. It contains the names of your data sources and servers.");
            self.say(Status { text: text.into(), is_error: false }, cx);
        }
        self.show(written, cx);
    }

    pub(super) fn on_shortcuts(&mut self, _: &ShowShortcuts, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let app = cx.entity();
        let change = move |window: &mut Window, cx: &mut App| {
            app.update(cx, |app, cx| app.show_settings(Some(SettingsDialog::SHORTCUTS), window, cx));
        };
        ShortcutsDialog::open(change, window, cx);
    }

    pub(super) fn on_sql_log(&mut self, _: &ShowSqlLog, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let app = cx.entity();
        let copy: OnChoose = Rc::new(move |_, sql, window, cx| {
            app.update(cx, |app, cx| app.handle(&Action::Copy(sql.to_owned()), window, cx));
        });
        let log = self.workspace.read(cx).backend.log();
        StatementList::open_log(log, &self.workspace, copy, window, cx);
    }
}
