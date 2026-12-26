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
    csv::{CsvFormat, DELIMITERS, ENCODINGS},
    import::Import,
    records::{Layout, Preview},
    sheet::SheetFormat,
};

use crate::{
    backend::Work,
    language::tr,
    theme::{code_font, dp, palette},
    widgets::{choice, icon_label, spoken},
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

    /// Reads the first records. Without a layout, it is guessed.
    fn read(&mut self, layout: Option<Layout>, cx: &mut Context<Self>) {
        let job = self.workspace.read(cx).backend.preview(self.path.clone(), layout.clone());
        let is_guess = is_first_look(layout.as_ref(), self.preview.as_ref());
        self._reading = cx.spawn(async move |form, cx| {
            let Ok(preview) = job.await else { return };
            let _ = form.update(cx, |form, cx| {
                match preview {
                    Ok(preview) => form.show(preview, is_guess, cx),
                    Err(error) => {
                        form.error = Some(error.message.into());
                        // The choices have to stay, as another one can help.
                        if let (Some(preview), Some(layout)) = (&mut form.preview, layout) {
                            preview.layout = layout;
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
            *field = match preview.layout.has_header() {
                true => preview.fields.iter().position(|field| same_name(field, column)),
                false => Some(index).filter(|index| *index < preview.fields.len()),
            };
        }
        let layout = preview.layout.clone();
        self.preview = Some(preview);
        // None of the names is a column, so they are not names but the first record.
        if is_guess && self.columns.iter().all(|(_, field)| field.is_none()) {
            self.read(Some(layout.with_header(false)), cx);
        }
    }

    /// `None` as long as no column gets a field.
    fn import(&self) -> Option<Import> {
        let preview = self.preview.as_ref().filter(|preview| !preview.records.is_empty())?;
        let columns = self.columns.iter().filter_map(|(column, field)| Some((column.clone(), (*field)?)));
        Some(Import {
            path: self.path.clone(),
            layout: preview.layout.clone(),
            schema: self.schema.clone(),
            table: self.table.clone(),
            create: Vec::new(),
            columns: columns.collect(),
            empty_is_null: self.empty_is_null,
        })
        .filter(|import: &Import| !import.columns.is_empty())
    }

    fn options(&self, preview: &Preview, cx: &Context<Self>) -> Div {
        let form = cx.entity();
        let on_layout =
            move |layout, _: &mut Window, cx: &mut App| form.update(cx, |form, cx| form.read(Some(layout), cx));
        let on_nulls = cx.listener(|form, on: &bool, _, cx| {
            form.empty_is_null = *on;
            cx.notify();
        });
        layout_options(preview, self.empty_is_null, on_layout, on_nulls)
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
            v_flex().gap(dp(14.)).child(self.options(preview, cx)).child(rows)
        });
        v_flex().gap(dp(12.)).children(content).children(error)
    }
}

/// Whether nobody has said yet if the first record has the names. Each sheet can be different.
pub fn is_first_look(layout: Option<&Layout>, shown: Option<&Preview>) -> bool {
    match (layout, shown.map(|preview| &preview.layout)) {
        (Some(Layout::Sheet(layout)), Some(Layout::Sheet(shown))) => layout.sheet != shown.sheet,
        (layout, _) => layout.is_none(),
    }
}

/// How to read the file. Also for a table that does not exist yet.
pub fn layout_options(
    preview: &Preview,
    empty_is_null: bool,
    on_layout: impl Fn(Layout, &mut Window, &mut App) + Clone + 'static,
    on_nulls: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> Div {
    let choices = h_flex().flex_wrap().gap(dp(12.));
    let choices = match &preview.layout {
        Layout::Csv(format) => csv_options(choices, *format, on_layout.clone()),
        Layout::Sheet(format) => {
            let (format, names, on_layout) = (*format, preview.sheets.clone(), on_layout.clone());
            choices.child(choice(
                tr!("Sheet"),
                0..names.len(),
                format.sheet,
                move |sheet| names[sheet].clone().into(),
                move |sheet, window, cx: &mut App| {
                    let has_header = format.has_header || sheet != format.sheet;
                    on_layout(Layout::Sheet(SheetFormat { sheet, has_header }), window, cx);
                },
            ))
        }
    };
    let layout = preview.layout.clone();
    let header = Checkbox::new("header")
        .label(tr!("First row has the names"))
        .checked(layout.has_header())
        .on_change(move |on, window, cx| on_layout(layout.clone().with_header(*on), window, cx));
    let nulls = Checkbox::new("nulls").label(tr!("Empty is NULL")).checked(empty_is_null).on_change(on_nulls);
    choices.child(header).child(nulls)
}

fn csv_options(
    choices: Div,
    format: CsvFormat,
    on_layout: impl Fn(Layout, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let on_format = move |format, window: &mut Window, cx: &mut App| on_layout(Layout::Csv(format), window, cx);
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
        on_format,
    );
    choices.child(delimiter).child(encoding)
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
        .child(spoken(values.join(" · ")))
}
