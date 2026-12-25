//! Puts the records of a file into a table.

use std::path::PathBuf;

use gpui_kit::{
    App, Context, Div, Entity, SharedString, Task, Window,
    assets::IconName,
    component::{checkbox::Checkbox, h_flex, v_flex},
    div,
    prelude::*,
};
use rdg_db::{
    ColumnInfo, DataSource, Table,
    csv::{CsvFormat, DELIMITERS, ENCODINGS, Preview},
    import::Import,
};

use crate::{
    backend::Work,
    language::tr,
    theme::{code_font, dp, palette},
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
            title: tr!("Import {file} into {name}", file, name = table.name),
            button: tr!("Import"),
            noun: "row",
            undone: tr!("Nothing was imported."),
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
        WorkDialog::open(words, dp(680.), (form, None), workspace, on_done, window, cx);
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
            create: Vec::new(),
            columns: columns.collect(),
            empty_is_null: self.empty_is_null,
        })
        .filter(|import: &Import| !import.columns.is_empty())
    }

    fn options(&self, format: CsvFormat, cx: &Context<Self>) -> Div {
        let form = cx.entity();
        let on_format =
            move |format, _: &mut Window, cx: &mut App| form.update(cx, |form, cx| form.read(Some(format), cx));
        let on_nulls = cx.listener(|form, on: &bool, _, cx| {
            form.empty_is_null = *on;
            cx.notify();
        });
        format_options(format, self.empty_is_null, on_format, on_nulls)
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
            None => SharedString::from(tr!("(not imported)")),
        };
        let field_choice = choice(
            tr!("Field for {column}", column = column.name),
            fields,
            *field,
            label,
            move |field, _, cx: &mut App| {
                form.update(cx, |form, cx| {
                    form.columns[index].1 = field;
                    cx.notify();
                });
            },
        );
        let values = field.map(|field| first_values(preview, field, cx));
        h_flex()
            .gap(dp(12.))
            .child(
                h_flex()
                    .w(dp(220.))
                    .flex_none()
                    .gap(dp(8.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(column.name.clone())
                    .child(div().text_color(colors.text_faint).child(column.type_name.clone())),
            )
            .child(div().w(dp(190.)).flex_none().child(field_choice))
            .children(values)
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
            let rows = v_flex().id("fields").max_h(dp(320.)).overflow_y_scroll().p(dp(3.)).gap(dp(6.)).children(rows);
            v_flex().gap(dp(14.)).child(self.options(preview.format, cx)).child(rows)
        });
        v_flex().gap(dp(12.)).children(content).children(error)
    }
}

/// How to read the file. Also for a table that does not exist yet.
pub fn format_options(
    format: CsvFormat,
    empty_is_null: bool,
    on_format: impl Fn(CsvFormat, &mut Window, &mut App) + Clone + 'static,
    on_nulls: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> Div {
    let delimiter = choice(
        tr!("Delimiter"),
        DELIMITERS.map(|delimiter| CsvFormat { delimiter, ..format }),
        format,
        |format| match format.delimiter {
            b',' => tr!("Comma").into(),
            b';' => tr!("Semicolon").into(),
            b'\t' => tr!("Tab").into(),
            _ => tr!("Pipe").into(),
        },
        on_format.clone(),
    );
    let encoding = choice(
        tr!("Encoding"),
        ENCODINGS.map(|encoding| CsvFormat { encoding, ..format }),
        format,
        |format| match format.encoding.name() {
            "EUC-KR" => tr!("Korean (EUC-KR, CP949)").into(),
            "Shift_JIS" => tr!("Japanese (Shift JIS)").into(),
            "windows-1252" => tr!("Western (Windows-1252)").into(),
            name => name.into(),
        },
        on_format.clone(),
    );
    let header = Checkbox::new("header")
        .label(tr!("First row has the names"))
        .checked(format.has_header)
        .on_change(move |on, window, cx| on_format(CsvFormat { has_header: *on, ..format }, window, cx));
    let nulls = Checkbox::new("nulls").label(tr!("Empty is NULL")).checked(empty_is_null).on_change(on_nulls);
    h_flex().flex_wrap().gap(dp(12.)).child(delimiter).child(encoding).child(header).child(nulls)
}

/// Shows what the first records have in a field.
pub fn first_values(preview: &Preview, field: usize, cx: &App) -> Div {
    let shown = |text: &Option<String>| match text {
        Some(text) if text.is_empty() => "\"\"".to_owned(),
        Some(text) => text.replace('\n', " "),
        None => "—".to_owned(),
    };
    let values: Vec<String> = preview.records.iter().map(|record| shown(&record[field])).collect();
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .font_family(code_font(cx))
        .text_color(palette(cx).text_muted)
        .child(values.join(" · "))
}
