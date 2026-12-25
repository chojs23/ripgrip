//! What tells about the app itself, and helps when something goes wrong.

use std::rc::Rc;

use gpui_kit::{Context, Window, component::WindowExt as _};

use crate::{
    action::Action,
    app::{MainWindow, commands::ShowSqlLog},
    statement_list::{OnChoose, StatementList},
};

impl MainWindow {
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
