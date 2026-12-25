//! What tells about the app itself, and helps when something goes wrong.

use std::rc::Rc;

use gpui_kit::{App, Context, Window, component::WindowExt as _};

use crate::{
    about,
    action::Action,
    app::{
        MainWindow,
        commands::{ShowAbout, ShowShortcuts, ShowSqlLog},
    },
    settings_dialog::SettingsDialog,
    shortcuts_dialog::ShortcutsDialog,
    statement_list::{OnChoose, StatementList},
};

impl MainWindow {
    pub(super) fn on_about(&mut self, _: &ShowAbout, window: &mut Window, cx: &mut Context<Self>) {
        if !window.has_active_dialog(cx) {
            let folder = self.workspace.read(cx).store.root().to_owned();
            about::open(&folder, window, cx);
        }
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
        let copy: OnChoose = Rc::new(move |sql, window, cx| {
            app.update(cx, |app, cx| app.handle(&Action::Copy(sql.to_owned()), window, cx));
        });
        let log = self.workspace.read(cx).backend.log();
        StatementList::open_log(log, &self.workspace, copy, window, cx);
    }
}
