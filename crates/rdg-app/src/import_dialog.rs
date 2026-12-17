//! Puts the records of a file into a table.

use std::path::PathBuf;

use gpui_kit::{
    App, Context, Div, Entity, SharedString, Task, Window,
    assets::IconName,
    component::{checkbox::Checkbox, h_flex, v_flex},
    div,
    prelude::*,
    px,
};
use rdg_db::{
    ColumnInfo, DataSource, Table,
    csv::{CsvFormat, DELIMITERS, ENCODINGS, Preview},
    import::Import,
};

use crate::{
    backend::Work,
    theme::{CODE_FONT, palette},
    widgets::{choice, icon_label},
    work_dialog::{Done, Words, WorkDialog, WorkForm},
    workspace::Workspace,
};

pub struct ImportForm {
    path: PathBuf,
    source: DataSource,
    schema: String,
    table: String,
    /// The columns that can be filled, each with the field it gets.
    columns: Vec<(ColumnInfo, Option<usize>)>,
    empty_is_null: bool,
    preview: Option<Preview>,
    workspace: Entity<Workspace>,
    error: Option<SharedString>,
    _reading: Task<()>,
}

impl ImportForm {
    /// `on_done` is called once the rows are in the table.
    pub fn open(
        path: PathBuf,
        (schema, table): (String, &Table),
        source: DataSource,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(Done, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let words = Words {
            title: format!("Import {file} into {}", table.name),
            button: "Import",
            noun: "row",
            undone: "Nothing was imported.",
        };
        let columns = table.columns.iter().filter(|column| !column.generated);
        let form = cx.new(|cx| {
            let mut form = Self {
                path,
                source,
                schema,
                table: table.name.clone(),
                columns: columns.map(|column| (column.clone(), None)).collect(),
                empty_is_null: true,
                preview: None,
                workspace: workspace.clone(),
                error: None,
                _reading: Task::ready(()),
            };
            form.read(None, cx);
            form
        });
        WorkDialog::open(words, px(680.), (form, None), workspace, on_done, window, cx);
    }

    /// Reads the first records. Without a format, it is guessed.
    fn read(&mut self, format: Option<CsvFormat>, cx: &mut Context<Self>) {
        let job = self.workspace.read(cx).backend.preview(self.path.clone(), format);
        self._reading = cx.spawn(async move |form, cx| {
            let Ok(preview) = job.await else { return };
            let _ = form.update(cx, |form, cx| {
                match preview {
                    Ok(preview) => form.show(preview, format.is_none(), cx),
                    Err(error) => {
                        form.error = Some(error.message.into());
                        // The choices have to stay, as another one can help.
                        if let (Some(preview), Some(format)) = (&mut form.preview, format) {
                            preview.format = format;
                            preview.records.clear();
                        }
                    }
                }
                cx.notify();
            });
        });
    }

    fn show(&mut self, preview: Preview, is_guess: bool, cx: &mut Context<Self>) {
        self.error = None;
        let same_name = |field: &String, column: &ColumnInfo| {
            let letters =
                |name: &str| name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
            let [field, column]: [String; 2] = [letters(field), letters(&column.name)];
            field == column
        };
        for (index, (column, field)) in self.columns.iter_mut().enumerate() {
            *field = match preview.format.has_header {
                true => preview.fields.iter().position(|field| same_name(field, column)),
                false => Some(index).filter(|index| *index < preview.fields.len()),
            };
        }
        let format = preview.format;
        self.preview = Some(preview);
        // None of the names is a column, so they are not names but the first record.
        if is_guess && self.columns.iter().all(|(_, field)| field.is_none()) {
            self.read(Some(CsvFormat { has_header: false, ..format }), cx);
        }
    }

    /// `None` as long as no column gets a field.
    fn import(&self) -> Option<Import> {
        let preview = self.preview.as_ref().filter(|preview| !preview.records.is_empty())?;
        let columns = self.columns.iter().filter_map(|(column, field)| Some((column.clone(), (*field)?)));
        Some(Import {
            path: self.path.clone(),
            format: preview.format,
            schema: self.schema.clone(),
            table: self.table.clone(),
            columns: columns.collect(),
            empty_is_null: self.empty_is_null,
        })
        .filter(|import: &Import| !import.columns.is_empty())
    }

    fn options(&self, format: CsvFormat, cx: &Context<Self>) -> Div {
        let form = cx.entity();
        let reread = move |change: fn(&mut CsvFormat, CsvFormat)| {
            let form = form.clone();
            move |wanted: CsvFormat, _: &mut Window, cx: &mut App| {
                form.update(cx, |form, cx| {
                    let Some(preview) = &form.preview else { return };
                    let mut format = preview.format;
                    change(&mut format, wanted);
                    form.read(Some(format), cx);
                });
            }
        };
        let delimiters = DELIMITERS.map(|delimiter| CsvFormat { delimiter, ..format });
        let delimiter = choice(
            "Delimiter",
            delimiters,
            format,
            |format| match format.delimiter {
                b',' => "Comma".into(),
                b';' => "Semicolon".into(),
                b'\t' => "Tab".into(),
                _ => "Pipe".into(),
            },
            reread(|format, wanted| format.delimiter = wanted.delimiter),
        );
        let encodings = ENCODINGS.map(|encoding| CsvFormat { encoding, ..format });
        let encoding = choice(
            "Encoding",
            encodings,
            format,
            |format| match format.encoding.name() {
                "EUC-KR" => "Korean (EUC-KR, CP949)".into(),
                "Shift_JIS" => "Japanese (Shift JIS)".into(),
                "windows-1252" => "Western (Windows-1252)".into(),
                name => name.into(),
            },
            reread(|format, wanted| format.encoding = wanted.encoding),
        );
        let header = reread(|format, wanted| format.has_header = wanted.has_header);
        let header = Checkbox::new("header")
            .label("First row has the names")
            .checked(format.has_header)
            .on_change(move |on, window, cx| header(CsvFormat { has_header: *on, ..format }, window, cx));
        let nulls = Checkbox::new("nulls").label("Empty is NULL").checked(self.empty_is_null).on_change(cx.listener(
            |form, on, _, cx| {
                form.empty_is_null = *on;
                cx.notify();
            },
        ));
        h_flex().flex_wrap().gap(px(12.)).child(delimiter).child(encoding).child(header).child(nulls)
    }

    /// A table column, the field that goes into it, and the first values.
    fn row(&self, index: usize, preview: &Preview, cx: &Context<Self>) -> Div {
        let colors = palette(cx);
        let (column, field) = &self.columns[index];
        let form = cx.entity();
        let fields = std::iter::once(None).chain((0..preview.fields.len()).map(Some));
        let names = preview.fields.clone();
        let label = move |field: Option<usize>| match field {
            Some(field) => names[field].clone().into(),
            None => SharedString::from("(not imported)"),
        };
        let field_choice =
            choice(format!("Field for {}", column.name), fields, *field, label, move |field, _, cx: &mut App| {
                form.update(cx, |form, cx| {
                    form.columns[index].1 = field;
                    cx.notify();
                });
            });
        let values = field.map(|field| {
            let shown = |text: &Option<String>| match text {
                Some(text) if text.is_empty() => "\"\"".to_owned(),
                Some(text) => text.replace('\n', " "),
                None => "—".to_owned(),
            };
            preview.records.iter().map(|record| shown(&record[field])).collect::<Vec<_>>().join(" · ")
        });
        h_flex()
            .gap(px(12.))
            .child(
                h_flex()
                    .w(px(220.))
                    .flex_none()
                    .gap(px(8.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(column.name.clone())
                    .child(div().text_color(colors.text_faint).child(column.type_name.clone())),
            )
            .child(div().w(px(190.)).flex_none().child(field_choice))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(CODE_FONT)
                    .text_color(colors.text_muted)
                    .children(values),
            )
    }
}

impl WorkForm for ImportForm {
    fn work(&self, _: &App) -> Option<(DataSource, Work)> {
        Some((self.source.clone(), Work::Import(self.import()?)))
    }
}

impl Render for ImportForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let error = self.error.clone().map(|error| icon_label(IconName::CircleAlert, error, colors.danger));
        let content = self.preview.as_ref().map(|preview| {
            let rows = (0..self.columns.len()).map(|index| self.row(index, preview, cx));
            let rows = v_flex().id("fields").max_h(px(320.)).overflow_y_scroll().p(px(3.)).gap(px(6.)).children(rows);
            v_flex().gap(px(14.)).child(self.options(preview.format, cx)).child(rows)
        });
        v_flex().gap(px(12.)).children(content).children(error)
    }
}
