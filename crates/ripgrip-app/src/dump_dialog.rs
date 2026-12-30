//! Writes a schema or a table into an SQL file, and runs such files.

use std::path::{Path, PathBuf};

use gpui_kit::{
    App, Context, Entity, Window,
    component::{checkbox::Checkbox, v_flex},
    div,
    prelude::*,
};
use ripgrip_db::{DataSource, Result, dump::Dump, script::Script};

use crate::{
    backend::Work,
    editor::SqlEditor,
    language::{counted, tr},
    theme::{dp, palette},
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

pub struct ScriptForm {
    source: DataSource,
    script: Script,
    /// The start of the file.
    preview: Entity<SqlEditor>,
}

impl ScriptForm {
    /// Without a schema, the connection decides where names without one belong.
    pub fn open(
        source: DataSource,
        schema: Option<String>,
        path: PathBuf,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(Done, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<()> {
        let place = match &schema {
            Some(schema) => tr!("{schema} of {source}", schema, source = source.title()),
            None => source.title(),
        };
        let words = Words {
            title: tr!("Run {file} in {place}", file = file_name(&path), place),
            button: tr!("Run"),
            noun: "line",
            undone: "",
        };
        let script = Script { path, schema, keep_going: false };
        let start = script.start()?;
        let preview = cx.new(|cx| {
            let mut preview = SqlEditor::viewer(source.id, source.engine, workspace, window, cx).wrap_lines(window, cx);
            preview.set_text(start, window, cx);
            preview
        });
        let form = cx.new(|_| Self { source, script, preview });
        WorkDialog::open(words, dp(680.), (form, None), workspace, on_done, window, cx);
        Ok(())
    }
}

impl WorkForm for ScriptForm {
    fn work(&self, _: &App) -> Option<(DataSource, Work)> {
        Some((self.source.clone(), Work::Script(self.script.clone())))
    }
}

impl Render for ScriptForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let keep_going = Checkbox::new("keep-going")
            .label(tr!("Continue after errors"))
            .checked(self.script.keep_going)
            .on_change(cx.listener(|form, on, _, cx| {
                form.script.keep_going = *on;
                cx.notify();
            }));
        let preview =
            div().h(dp(300.)).rounded(dp(6.)).overflow_hidden().bg(palette(cx).island).child(self.preview.clone());
        v_flex().gap(dp(12.)).child(preview).child(keep_going)
    }
}

pub fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}
