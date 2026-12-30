//! Writes a schema or some tables into an SQL file.

use std::path::{Path, PathBuf};

use gpui_kit::{
    App, Context, Entity, Window,
    component::{checkbox::Checkbox, v_flex},
    prelude::*,
};
use ripgrip_db::{DataSource, dump::Dump};

use crate::{
    backend::Work,
    language::{counted, tr},
    theme::dp,
    widgets::with_help,
    work_dialog::{Done, Words, WorkDialog, WorkForm},
    workspace::Workspace,
};

pub struct DumpForm {
    source: DataSource,
    dump: Dump,
}

impl DumpForm {
    pub fn open(
        source: DataSource,
        (schema, tables): (String, Vec<String>),
        path: PathBuf,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(Done, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let name = match tables.as_slice() {
            [] => schema.clone(),
            [table] => table.clone(),
            tables => counted(tables.len(), "table"),
        };
        let words = Words {
            title: tr!("Dump {name} to {file}", name, file = file_name(&path)),
            button: tr!("Dump"),
            noun: "row",
            undone: tr!("The file was not written."),
        };
        let dump = Dump { schema, tables, with_structure: true, with_rows: true, path };
        let form = cx.new(|_| Self { source, dump });
        WorkDialog::open(words, dp(440.), (form, None), workspace, on_done, window, cx);
    }
}

impl WorkForm for DumpForm {
    fn work(&self, _: &App) -> Option<(DataSource, Work)> {
        let has_content = self.dump.with_structure || self.dump.with_rows;
        has_content.then(|| (self.source.clone(), Work::Dump(self.dump.clone())))
    }
}

impl Render for DumpForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let check = |id: &'static str, label: &'static str, on: bool, set: fn(&mut Dump, bool)| {
            Checkbox::new(id).label(label).checked(on).on_change(cx.listener(move |form, on: &bool, _, cx| {
                set(&mut form.dump, *on);
                cx.notify();
            }))
        };
        let structure =
            check("structure", tr!("Structure"), self.dump.with_structure, |dump, on| dump.with_structure = on);
        let rows = check("rows", tr!("Rows"), self.dump.with_rows, |dump, on| dump.with_rows = on);
        v_flex()
            .gap(dp(10.))
            .child(with_help(structure, tr!("The file names no schema, so it can be run in another one."), cx))
            .child(rows)
    }
}

pub fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}
