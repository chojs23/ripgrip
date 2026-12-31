//! Makes a table for the records of a file.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use gpui_kit::{
    App, Context, Div, Entity, Focusable as _, Rems, SharedString, Subscription, Task, Window,
    assets::IconName,
    component::{
        Disableable as _,
        checkbox::Checkbox,
        h_flex,
        input::{InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::{
    ColumnInfo, DataSource, DbError,
    design::{Design, DesignedColumn},
    guess::{FieldGuess, is_value},
    import::Import,
    records::{Layout, Preview},
};

use crate::{
    backend::{Backend, Work},
    editor::SqlEditor,
    import_dialog::{first_values, is_first_look, layout_options},
    language::{self, tr},
    theme::{dp, palette},
    widgets::{icon_label, small_text, text_field},
    work_dialog::{Done, Words, WorkDialog, WorkForm},
    workspace::Workspace,
};

pub struct ImportNewForm {
    path: PathBuf,
    source: DataSource,
    schema: String,
    name: Entity<InputState>,
    /// One for each field of the file.
    columns: Vec<NewColumn>,
    empty_is_null: bool,
    preview: Option<Preview>,
    /// Empty until the whole file is read.
    guesses: Vec<FieldGuess>,
    /// The SQL that creates the table.
    sql: Entity<SqlEditor>,
    workspace: Entity<Workspace>,
    error: Option<SharedString>,
    _reading: Task<()>,
    _subscriptions: [Subscription; 2],
}

struct NewColumn {
    is_used: bool,
    is_key: bool,
    name: Entity<InputState>,
    type_name: Entity<InputState>,
    /// The guess, which a type of the user no longer follows.
    guessed: String,
    _typed: [Subscription; 2],
}

/// `Sales 2024 (final).csv` becomes `Sales_2024_final`.
pub fn table_name(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let words = stem.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join("_")
}

/// A table cannot have two columns with the same name.
pub fn column_names(fields: &[String]) -> Vec<String> {
    let mut taken = HashSet::new();
    let unique = |field: &String| {
        let name = field.trim();
        let mut names = std::iter::once(name.to_owned()).chain((2..).map(|number| format!("{name}_{number}")));
        names.find(|name| taken.insert(name.to_lowercase())).expect("the numbers do not end")
    };
    fields.iter().map(unique).collect()
}

/// Reads the first records. Without a choice of the user, values where the names should be are the first one.
pub async fn first_records(
    backend: &Backend,
    path: &Path,
    layout: Option<Layout>,
    is_guess: bool,
) -> Option<Result<Preview, DbError>> {
    let preview = backend.preview(path.to_owned(), layout).await.ok()?;
    match &preview {
        Ok(Preview { layout, fields, .. }) if is_guess && fields.iter().any(|field| is_value(field)) => {
            backend.preview(path.to_owned(), Some(layout.clone().with_header(false))).await.ok()
        }
        _ => Some(preview),
    }
}

impl ImportNewForm {
    /// `on_done` is called once the table is there with its rows.
    pub fn open(
        path: PathBuf,
        schema: String,
        source: DataSource,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(Done, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let words = Words {
            title: tr!("Import {file} into a New Table", file),
            button: tr!("Import"),
            noun: "row",
            undone: tr!("Nothing was imported."),
        };
        let form = cx.new(|cx| {
            let name = cx.new(|cx| InputState::new(window, cx).default_value(table_name(&path)));
            let typed = Self::follow(&name, window, cx);
            let viewer = |cx: &mut Context<SqlEditor>| {
                SqlEditor::viewer(source.id, source.engine, workspace, window, cx).wrap_lines(window, cx)
            };
            let sql = cx.new(viewer);
            sql.update(cx, |sql, cx| sql.set_source(&source, cx));
            let mut form = Self {
                path,
                source,
                schema,
                name,
                columns: Vec::new(),
                empty_is_null: true,
                preview: None,
                guesses: Vec::new(),
                sql,
                workspace: workspace.clone(),
                error: None,
                _reading: Task::ready(()),
                _subscriptions: [
                    typed,
                    cx.observe_in(workspace, window, |form, _, window, cx| form.show_sql(window, cx)),
                ],
            };
            form.read(None, window, cx);
            form
        });
        let focus = form.read(cx).name.focus_handle(cx);
        WorkDialog::open(words, dp(760.), (form, Some(focus)), workspace, on_done, window, cx);
    }

    /// Shows the SQL again when the text changes.
    fn follow(input: &Entity<InputState>, window: &Window, cx: &mut Context<Self>) -> Subscription {
        cx.subscribe_in(input, window, |form, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                form.show_sql(window, cx);
            }
        })
    }

    /// First shows the first records, and then finds the types in all of them.
    fn read(&mut self, layout: Option<Layout>, window: &Window, cx: &mut Context<Self>) {
        self.guesses.clear();
        let is_guess = is_first_look(layout.as_ref(), self.preview.as_ref());
        let backend = self.workspace.read(cx).backend.clone();
        let path = self.path.clone();
        self._reading = cx.spawn_in(window, async move |form, cx| {
            let Some(preview) = first_records(&backend, &path, layout.clone(), is_guess).await else { return };
            let preview = match preview {
                Ok(preview) => preview,
                Err(error) => {
                    let _ = form.update(cx, |form, cx| form.fail(error.message, layout, cx));
                    return;
                }
            };
            let layout = preview.layout.clone();
            let _ = form.update_in(cx, |form, window, cx| form.show(preview, window, cx));
            let Ok(guesses) = backend.guess(path, layout.clone()).await else { return };
            let _ = form.update_in(cx, |form, window, cx| match guesses {
                Ok(guesses) => form.show_types(guesses, window, cx),
                Err(error) => form.fail(error.message, Some(layout), cx),
            });
        });
        cx.notify();
    }

    fn fail(&mut self, error: String, layout: Option<Layout>, cx: &mut Context<Self>) {
        self.error = Some(error.into());
        // The choices have to stay, as another one can help.
        if let (Some(preview), Some(layout)) = (&mut self.preview, layout) {
            preview.layout = layout;
        }
        cx.notify();
    }

    fn show(&mut self, preview: Preview, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        let new_column = |name: String| {
            let name = cx.new(|cx| InputState::new(window, cx).default_value(name));
            let type_name = cx.new(|cx| InputState::new(window, cx));
            let _typed = [Self::follow(&name, window, cx), Self::follow(&type_name, window, cx)];
            NewColumn { is_used: true, is_key: false, name, type_name, guessed: String::new(), _typed }
        };
        self.columns = column_names(&preview.fields).into_iter().map(new_column).collect();
        self.preview = Some(preview);
        self.show_sql(window, cx);
    }

    fn show_types(&mut self, guesses: Vec<FieldGuess>, window: &mut Window, cx: &mut Context<Self>) {
        // Without a key, the rows of the new table could not be told apart.
        let is_key = |(column, guess): (&NewColumn, &FieldGuess)| {
            column.name.read(cx).value().eq_ignore_ascii_case("id") && guess.counts_up()
        };
        let key = self.columns.iter().zip(&guesses).position(is_key);
        if let Some(column) = key.and_then(|key| self.columns.get_mut(key)) {
            column.is_key = true;
        }
        self.guesses = guesses;
        self.set_types(window, cx);
    }

    /// Types of the user stay as they are.
    fn set_types(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (column, guess) in self.columns.iter_mut().zip(&self.guesses) {
            let guessed = guess.type_name(self.source.engine, self.empty_is_null, column.is_key);
            if column.type_name.read(cx).value() == column.guessed.as_str() {
                column.type_name.update(cx, |input, cx| input.set_value(guessed.clone(), window, cx));
            }
            column.guessed = guessed;
        }
        self.show_sql(window, cx);
    }

    /// What will be done, or what is missing.
    fn import(&self, cx: &App) -> Result<Import, SharedString> {
        let preview = self.preview.as_ref().ok_or(tr!("Reading the file…"))?;
        if preview.fields.is_empty() {
            return Err(tr!("The file is empty").into());
        }
        if self.guesses.is_empty() {
            return Err(tr!("Reading the file…").into());
        }
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let table = text(&self.name);
        if self.workspace.read(cx).table(self.source.id, &self.schema, &table).is_some() {
            return Err(tr!("There already is a table with the name {name}", name = table).into());
        }
        let used = self.columns.iter().enumerate().filter(|(_, column)| column.is_used);
        let info = |(field, column): (usize, &NewColumn)| {
            let (name, type_name, is_key) = (text(&column.name), text(&column.type_name), column.is_key);
            (ColumnInfo { name, type_name, primary_key: is_key, not_null: is_key, ..ColumnInfo::default() }, field)
        };
        let columns: Vec<(ColumnInfo, usize)> = used.map(info).collect();
        let designed = columns.iter().map(|(info, _)| DesignedColumn { origin: None, info: info.clone() });
        let design = Design {
            schema: self.schema.clone(),
            name: table.clone(),
            columns: designed.collect(),
            ..Design::default()
        };
        Ok(Import {
            path: self.path.clone(),
            layout: preview.layout.clone(),
            fields: preview.fields.clone(),
            schema: self.schema.clone(),
            table,
            create: design.create(self.source.engine)?,
            columns,
            empty_is_null: self.empty_is_null || preview.layout.names_null(),
        })
    }

    fn show_sql(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = match self.import(cx) {
            Ok(import) => import.create.iter().map(|sql| format!("{sql};")).collect::<Vec<_>>().join("\n\n"),
            Err(missing) => format!("-- {}", language::message(&missing)),
        };
        // The workspace also notifies for other reasons, and the same text would scroll back.
        if self.sql.read(cx).text(cx) != text {
            self.sql.update(cx, |sql, cx| sql.set_text(text, window, cx));
        }
        cx.notify();
    }

    fn options(&self, preview: &Preview, cx: &Context<Self>) -> Div {
        let form = cx.entity();
        let on_layout = move |layout, window: &mut Window, cx: &mut App| {
            form.update(cx, |form, cx| form.read(Some(layout), window, cx));
        };
        let on_nulls = cx.listener(|form, on: &bool, window, cx| {
            form.empty_is_null = *on;
            form.set_types(window, cx);
        });
        layout_options(preview, (tr!("Empty is NULL"), self.empty_is_null), on_layout, on_nulls, cx)
    }

    /// Whether the field is used, its column, and the first values.
    fn row(&self, index: usize, preview: &Preview, cx: &Context<Self>) -> Div {
        let column = &self.columns[index];
        let field = &preview.fields[index];
        let check = |id: &'static str, label: String, checked: bool, set: fn(&mut NewColumn, bool)| {
            Checkbox::new((id, index)).aria_label(label).checked(checked).on_change(cx.listener(
                move |form, on: &bool, window, cx| {
                    set(&mut form.columns[index], *on);
                    form.set_types(window, cx);
                },
            ))
        };
        let used = check("used", tr!("Import {field}", field), column.is_used, |column, on| column.is_used = on);
        let key =
            check("key", tr!("{field} is in the primary key", field), column.is_key, |column, on| column.is_key = on);
        let input = |state, label: String| text_field(state).aria_label(label).disabled(!column.is_used);
        h_flex()
            .gap(dp(10.))
            .child(div().w(USED).flex_none().child(used))
            .child(div().w(NAME).flex_none().child(input(&column.name, tr!("Name for {field}", field))))
            .child(div().w(TYPE).flex_none().child(input(&column.type_name, tr!("Type of {field}", field))))
            .child(div().w(KEY).flex_none().child(key.disabled(!column.is_used)))
            .child(first_values(preview, index, cx))
    }

    fn head(cx: &App) -> Div {
        let title = |text: &'static str| small_text(text, palette(cx).text_muted);
        h_flex()
            .gap(dp(10.))
            .px(dp(3.))
            .child(div().w(USED).flex_none())
            .child(div().w(NAME).flex_none().child(title(tr!("Column"))))
            .child(div().w(TYPE).flex_none().child(title(tr!("Type"))))
            .child(div().w(KEY).flex_none().child(title(tr!("Key"))))
            .child(title(tr!("First values")))
    }
}

// The widths of the parts of a row.
const USED: Rems = dp(18.);
const NAME: Rems = dp(180.);
const TYPE: Rems = dp(210.);
const KEY: Rems = dp(56.);

impl WorkForm for ImportNewForm {
    fn work(&self, cx: &App) -> Option<(DataSource, Work)> {
        Some((self.source.clone(), Work::Import(self.import(cx).ok()?)))
    }
}

impl Render for ImportNewForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let error = self.error.clone().map(|error| icon_label(IconName::CircleAlert, error, colors.danger));
        let name = text_field(&self.name).aria_label(tr!("Name of the table"));
        let name = h_flex()
            .gap(dp(8.))
            .child(small_text(tr!("Table"), colors.text_muted))
            .child(div().w(dp(260.)).child(name))
            .child(small_text(tr!("in {place}", place = self.schema), colors.text_muted));
        let content = self.preview.as_ref().map(|preview| {
            let rows = (0..self.columns.len()).map(|index| self.row(index, preview, cx));
            let rows = v_flex().id("fields").max_h(dp(260.)).overflow_y_scroll().p(dp(3.)).gap(dp(6.)).children(rows);
            let sql = div().h(dp(150.)).rounded(dp(6.)).overflow_hidden().bg(colors.surface).child(self.sql.clone());
            v_flex()
                .gap(dp(12.))
                .child(self.options(preview, cx))
                .child(v_flex().gap(dp(4.)).child(Self::head(cx)).child(rows))
                .child(sql)
        });
        v_flex().gap(dp(12.)).child(name).children(content).children(error)
    }
}
