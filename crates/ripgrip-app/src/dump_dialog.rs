//! Writes a schema or some tables into an SQL file, and runs such files.

use std::path::{Path, PathBuf};

use gpui_kit::{
    App, Context, Div, Entity, Role, Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{checkbox::Checkbox, h_flex, v_flex},
    div,
    prelude::*,
};
use ripgrip_db::{
    DataSource, Result,
    dump::Dump,
    script::{self, Script},
};

use crate::{
    backend::Work,
    editor::SqlEditor,
    language::{self, counted, tr},
    theme::{ROW_HEIGHT, dp, palette},
    widgets::{icon_button, with_help},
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
    /// The one of the files that `preview` shows the start of.
    shown: usize,
    preview: Entity<SqlEditor>,
}

impl ScriptForm {
    /// Without a schema, the connection decides where names without one belong.
    pub fn open(
        source: DataSource,
        schema: Option<String>,
        paths: Vec<PathBuf>,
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
            title: tr!("Run {file} in {place}", file = files_name(&paths), place),
            button: tr!("Run"),
            noun: "line",
            undone: "",
        };
        let start = script::start(&paths[0])?;
        let script = Script { paths, schema, keep_going: false };
        let preview = cx.new(|cx| {
            let mut preview = SqlEditor::viewer(source.id, source.engine, workspace, window, cx).wrap_lines(window, cx);
            preview.set_text(start, window, cx);
            preview
        });
        let form = cx.new(|_| Self { source, script, shown: 0, preview });
        WorkDialog::open(words, dp(680.), (form, None), workspace, on_done, window, cx);
        Ok(())
    }

    fn show(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = index;
        let start = script::start(&self.script.paths[index]);
        let start = start.unwrap_or_else(|error| format!("-- {}", language::message(&error.message)));
        self.preview.update(cx, |preview, cx| preview.set_text(start, window, cx));
        cx.notify();
    }

    fn shift(&mut self, to: usize, cx: &mut Context<Self>) {
        self.script.paths.swap(self.shown, to);
        self.shown = to;
        cx.notify();
    }

    /// The files in the order in which they run.
    fn files(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let (shown, count) = (self.shown, self.script.paths.len());
        let rows = self.script.paths.iter().enumerate().map(|(index, path)| {
            h_flex()
                .id(("file", index))
                .role(Role::ListItem)
                .aria_label(file_name(path))
                .test_support()
                .h(ROW_HEIGHT)
                .px(dp(8.))
                .rounded(dp(4.))
                .when(index == shown, |row| row.bg(colors.selected))
                .when(index != shown, |row| row.hover(|style| style.bg(colors.hover)))
                .on_click(cx.listener(move |form, _, window, cx| form.show(index, window, cx)))
                .child(div().min_w_0().truncate().child(file_name(path)))
        });
        let list = v_flex().id("files").flex_1().min_w_0().max_h(dp(150.)).overflow_y_scroll().children(rows);
        let up = icon_button(IconName::ArrowUp, tr!("Up"), shown > 0, cx)
            .on_click(cx.listener(move |form, _, _, cx| form.shift(shown - 1, cx)));
        let down = icon_button(IconName::ArrowDown, tr!("Down"), shown + 1 < count, cx)
            .on_click(cx.listener(move |form, _, _, cx| form.shift(shown + 1, cx)));
        let remove = icon_button(IconName::Minus, tr!("Remove"), count > 1, cx).on_click(cx.listener(
            move |form, _, window, cx| {
                form.script.paths.remove(shown);
                form.show(shown.min(count - 2), window, cx);
            },
        ));
        h_flex().items_start().gap(dp(8.)).child(list).child(v_flex().child(up).child(down).child(remove))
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
        let files = (self.script.paths.len() > 1).then(|| self.files(cx));
        v_flex().gap(dp(12.)).children(files).child(preview).child(keep_going)
    }
}

/// The name of the only file, or how many there are.
pub fn files_name(paths: &[PathBuf]) -> String {
    if let [path] = paths { file_name(path) } else { counted(paths.len(), "file") }
}

pub fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}
