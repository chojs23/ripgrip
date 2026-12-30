//! Puts the records of a file into a table.

use std::path::PathBuf;

use gpui_kit::{
    App, Context, Div, Entity, SharedString, Task, Window,
    assets::IconName,
    component::{checkbox::Checkbox, h_flex, v_flex},
    div,
    prelude::*,
};
use ripgrip_db::{
    ColumnInfo, CsvStyle, DataSource, Table,
    copy::match_names,
    csv::{CsvFormat, DELIMITERS, ENCODINGS},
    import::Import,
    records::{Layout, Preview},
    sheet::SheetFormat,
};

use crate::{
    backend::Work,
    language::tr,
    settings::settings,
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
        let found = if preview.layout.has_header() {
            let names: Vec<&str> = self.columns.iter().map(|(column, _)| column.name.as_str()).collect();
            let fields: Vec<&str> = preview.fields.iter().map(String::as_str).collect();
            match_names(&names, &fields, true)
        } else {
            (0..self.columns.len()).map(|index| Some(index).filter(|index| *index < preview.fields.len())).collect()
        };
        for ((_, field), found) in self.columns.iter_mut().zip(found) {
            *field = found;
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
            fields: preview.fields.clone(),
            schema: self.schema.clone(),
            table: self.table.clone(),
            create: Vec::new(),
            columns: columns.collect(),
            empty_is_null: self.empty_is_null || preview.layout.names_null(),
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
        layout_options(preview, (tr!("Empty is NULL"), self.empty_is_null), on_layout, on_nulls, cx)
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

/// How to read the file. Also for a table that does not exist yet. `empty` is the choice for fields without a value.
pub fn layout_options(
    preview: &Preview,
    (empty, is_on): (&'static str, bool),
    on_layout: impl Fn(Layout, &mut Window, &mut App) + Clone + 'static,
    on_nulls: impl Fn(&bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let choices = h_flex().flex_wrap().gap(dp(12.));
    let choices = match &preview.layout {
        Layout::Csv(format) => csv_options(choices, format, on_layout.clone(), &settings(cx).csv_styles),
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
    // With a text for NULL, an empty field is an empty text.
    let nulls =
        (!preview.layout.names_null()).then(|| Checkbox::new("nulls").label(empty).checked(is_on).on_change(on_nulls));
    choices.child(header).children(nulls)
}

pub fn delimiter_name(delimiter: u8) -> &'static str {
    match delimiter {
        b',' => tr!("Comma"),
        b';' => tr!("Semicolon"),
        b'\t' => tr!("Tab"),
        _ => tr!("Pipe"),
    }
}

fn csv_options(
    choices: Div,
    format: &CsvFormat,
    on_layout: impl Fn(Layout, &mut Window, &mut App) + Clone + 'static,
    own: &[CsvStyle],
) -> Div {
    let on_format = move |format, window: &mut Window, cx: &mut App| on_layout(Layout::Csv(format), window, cx);
    let usual = DELIMITERS.map(|delimiter| {
        (
            SharedString::from(delimiter_name(delimiter)),
            CsvFormat { delimiter, quote: b'"', null: String::new(), ..format.clone() },
        )
    });
    let own = own.iter().map(|style| (style.name.clone().into(), style.format()));
    let known: Vec<(SharedString, CsvFormat)> = usual.into_iter().chain(own).collect();
    let marks = |format: &CsvFormat| (format.delimiter, format.quote, format.null.clone());
    let name = known.iter().find(|(_, known)| known == format);
    let name = name.or_else(|| known.iter().find(|(_, known)| marks(known) == marks(format)));
    let current = (name.map(|(name, _)| name.clone()).unwrap_or_default(), format.clone());
    let on_known = on_format.clone();
    let delimiter = choice(
        tr!("Delimiter"),
        known,
        current,
        |(name, _)| name,
        move |(_, format), window, cx: &mut App| on_known(format, window, cx),
    );
    let encoding = choice(
        tr!("Encoding"),
        ENCODINGS.map(|encoding| CsvFormat { encoding, ..format.clone() }),
        format.clone(),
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
