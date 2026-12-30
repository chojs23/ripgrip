//! Writes the rows of tables into a folder, one file for each table.

use gpui_kit::{
    App, Context, Entity, Window,
    assets::IconName,
    component::{h_flex, v_flex},
    prelude::*,
};
use ripgrip_db::{DataSource, export::FileFormat, export_tables::TablesExport};

use crate::{
    backend::Work,
    dump_dialog::file_name,
    language::{counted, tr},
    settings::settings,
    theme::{dp, palette},
    widgets::{choice, icon_label, small_text},
    work_dialog::{Done, Words, WorkDialog, WorkForm},
    workspace::Workspace,
};

pub struct ExportTablesForm {
    source: DataSource,
    export: TablesExport,
    formats: Vec<FileFormat>,
}

impl ExportTablesForm {
    /// The format of `export` is only a start.
    pub fn open(
        source: DataSource,
        export: TablesExport,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(Done, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let name = match export.tables.as_slice() {
            [table] => table.name.clone(),
            tables => counted(tables.len(), "table"),
        };
        let words = Words {
            title: tr!("Export {name} to {folder}", name, folder = file_name(&export.folder)),
            button: tr!("Export"),
            noun: "row",
            undone: "",
        };
        let formats = TablesExport::formats(source.engine, &settings(cx).csv_styles, &export.tables);
        let form = cx.new(|_| Self { source, export, formats });
        WorkDialog::open(words, dp(440.), (form, None), workspace, on_done, window, cx);
    }
}

impl WorkForm for ExportTablesForm {
    fn work(&self, _: &App) -> Option<(DataSource, Work)> {
        Some((self.source.clone(), Work::ExportTables(Box::new(self.export.clone()))))
    }
}

impl Render for ExportTablesForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let form = cx.entity();
        let labels: Vec<_> = self.formats.iter().map(|format| format.label().to_owned()).collect();
        let current = self.formats.iter().position(|format| *format == self.export.format).unwrap_or(0);
        let format = choice(
            tr!("Format"),
            0..self.formats.len(),
            current,
            move |index| labels[index].clone().into(),
            move |index, _, cx| {
                form.update(cx, |form, cx| {
                    form.export.format = form.formats[index].clone();
                    cx.notify();
                });
            },
        );
        let replaced = self.export.files().iter().filter(|path| path.exists()).count();
        let replaced = (replaced > 0).then(|| {
            let text = tr!("{files} will be replaced", files = counted(replaced, "file"));
            icon_label(IconName::TriangleAlert, text, colors.warning)
        });
        let row = h_flex().gap(dp(8.)).child(small_text(tr!("Format"), colors.text_muted)).child(format);
        v_flex().gap(dp(10.)).child(row).children(replaced)
    }
}
