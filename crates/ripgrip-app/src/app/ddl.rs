//! Brings the SQL of several objects to where the user wants it.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{Context, Task, Window};
use ripgrip_db::{DbObject, Result};
use uuid::Uuid;

use crate::{
    action::{Action, DdlPlace},
    app::MainWindow,
    clips,
    language::{counted, tr},
    tasks::{LongTask, Origin},
};

impl MainWindow {
    pub(super) fn take_ddl(
        &mut self,
        id: Uuid,
        objects: Vec<DbObject>,
        to: DdlPlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self.workspace.read(cx).source(id).cloned() else { return };
        let name = match &objects[..] {
            [object] => object.name.clone(),
            _ => counted(objects.len(), "object"),
        };
        let job = self.workspace.read(cx).backend.ddl_of_all(&source, objects);
        // Dropping this stops waiting.
        let waiting: Rc<Cell<Option<Task<()>>>> = Rc::default();
        let stopped = waiting.clone();
        let title = tr!("DDL of {objects}", objects = name);
        let task = LongTask::start(title, Origin::App, move |_| drop(stopped.take()), cx);
        waiting.set(Some(cx.spawn_in(window, async move |app, cx| {
            let Ok(result) = job.await else { return };
            let _ = app.update_in(cx, |app, window, cx| {
                LongTask::end(&task, result.as_ref().err().map(|error| error.message.as_str()), cx);
                app.put_ddl(id, &name, result, to, window, cx);
            });
        })));
    }

    fn put_ddl(
        &mut self,
        source: Uuid,
        name: &str,
        ddl: Result<String>,
        to: DdlPlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ddl {
            Ok(sql) if to == DdlPlace::Console => self.handle(&Action::NewQuery { source, sql }, window, cx),
            Ok(sql) => {
                clips::copy(sql, cx);
                self.handle(&Action::info(tr!("DDL of {objects} copied", objects = name)), window, cx);
            }
            Err(error) => {
                if let Some(secret) = error.missing_secret() {
                    self.handle(&Action::AskPassword(source, secret), window, cx);
                }
                self.show(Err(error), cx);
            }
        }
    }
}
