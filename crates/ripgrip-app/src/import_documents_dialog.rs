//! Puts the records of a file into a collection of MongoDB.

use std::path::PathBuf;

use gpui_kit::{
    App, Context, Div, Entity, Focusable as _, Rems, SharedString, Subscription, Task, Window,
    assets::IconName,
    component::{
        Disableable as _,
        button::Button,
        checkbox::Checkbox,
        h_flex,
        input::{InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::{
    DataSource, DbError,
    documents::{self, Content, DocumentImport, Empty, Field},
    guess::FieldGuess,
    records::{Layout, Preview},
    shell::FIELD_TYPES,
};

use crate::{
    backend::Work,
    editor::SqlEditor,
    import_dialog::{first_values, is_first_look, layout_options},
    import_new_dialog::{column_names, first_records, table_name},
    language::{self, tr},
    theme::{dp, palette},
    widgets::{choice_from, icon_label, small_text, text_field},
    work_dialog::{Done, Words, WorkDialog, WorkForm},
    workspace::Workspace,
};

pub struct ImportDocumentsForm {
    path: PathBuf,
    source: DataSource,
    database: String,
    collection: Entity<InputState>,
    /// The first documents of a file with JSON, where there is nothing to choose.
    json: Option<Vec<String>>,
    /// The start of any other file.
    preview: Option<Preview>,
    /// One for each field of that file.
    fields: Vec<NewField>,
    are_types_known: bool,
    leaves_out_empty: bool,
    /// The first documents.
    shown: Entity<SqlEditor>,
    workspace: Entity<Workspace>,
    error: Option<SharedString>,
    _reading: Task<()>,
    _typed: Subscription,
}

struct NewField {
    is_used: bool,
    name: Entity<InputState>,
    type_name: &'static str,
    /// Set by the user, so the guess does not change it.
    is_chosen: bool,
    _typed: Subscription,
}

impl ImportDocumentsForm {
    /// Without a collection, it gets the name of the file. `on_done` is called once the documents are there.
    pub fn open(
        path: PathBuf,
        (database, collection): (String, Option<String>),
        source: DataSource,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(Done, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let words = Words {
            title: tr!("Import {file} as Documents", file),
            button: tr!("Import"),
            noun: "document",
            // The message says what is left, as that depends on the server.
            undone: "",
        };
        let form = cx.new(|cx| {
            let collection = collection.unwrap_or_else(|| table_name(&path));
            let collection = cx.new(|cx| InputState::new(window, cx).default_value(collection));
            let _typed = Self::follow(&collection, window, cx);
            let shown =
                cx.new(|cx| SqlEditor::viewer(source.id, source.engine, workspace, window, cx).wrap_lines(window, cx));
            let mut form = Self {
                path,
                source,
                database,
                collection,
                json: None,
                preview: None,
                fields: Vec::new(),
                are_types_known: false,
                leaves_out_empty: true,
                shown,
                workspace: workspace.clone(),
                error: None,
                _reading: Task::ready(()),
                _typed,
            };
            form.read(None, window, cx);
            form
        });
        let focus = form.read(cx).collection.focus_handle(cx);
        WorkDialog::open(words, dp(760.), (form, Some(focus)), workspace, on_done, window, cx);
    }

    fn follow(input: &Entity<InputState>, window: &Window, cx: &mut Context<Self>) -> Subscription {
        cx.subscribe_in(input, window, |form, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                form.show_documents(window, cx);
            }
        })
    }

    /// First shows the first records, and then finds the types in all of them.
    fn read(&mut self, layout: Option<Layout>, window: &mut Window, cx: &mut Context<Self>) {
        self.are_types_known = false;
        let is_guess = is_first_look(layout.as_ref(), self.preview.as_ref());
        let is_new = self.preview.is_none();
        let backend = self.workspace.read(cx).backend.clone();
        let path = self.path.clone();
        self._reading = cx.spawn_in(window, async move |form, cx| {
            if is_new {
                let Ok(documents) = backend.json_documents(path.clone()).await else { return };
                let shown = form.update_in(cx, |form, window, cx| match documents {
                    Ok(None) => false,
                    Ok(json) => {
                        form.json = json;
                        form.show_documents(window, cx);
                        true
                    }
                    Err(error) => {
                        form.fail(error, None, cx);
                        true
                    }
                });
                if !matches!(shown, Ok(false)) {
                    return;
                }
            }
            let preview = match first_records(&backend, &path, layout.clone(), is_guess).await {
                Some(Ok(preview)) => preview,
                Some(Err(error)) => {
                    let _ = form.update(cx, |form, cx| form.fail(error, layout, cx));
                    return;
                }
                None => return,
            };
            let layout = preview.layout.clone();
            let _ = form.update_in(cx, |form, window, cx| form.show(preview, window, cx));
            let Ok(guesses) = backend.guess(path, layout.clone()).await else { return };
            let _ = form.update_in(cx, |form, window, cx| match guesses {
                Ok(guesses) => form.show_types(&guesses, window, cx),
                Err(error) => form.fail(error, Some(layout), cx),
            });
        });
        self.show_documents(window, cx);
    }

    fn fail(&mut self, error: DbError, layout: Option<Layout>, cx: &mut Context<Self>) {
        self.error = Some(language::message(&error.message).into_owned().into());
        // The choices have to stay, as another one can help.
        if let (Some(preview), Some(layout)) = (&mut self.preview, layout) {
            preview.layout = layout;
        }
        cx.notify();
    }

    fn show(&mut self, preview: Preview, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        let new_field = |name: String| {
            let name = cx.new(|cx| InputState::new(window, cx).default_value(name));
            let _typed = Self::follow(&name, window, cx);
            NewField { is_used: true, name, type_name: "string", is_chosen: false, _typed }
        };
        self.fields = column_names(&preview.fields).into_iter().map(new_field).collect();
        self.preview = Some(preview);
        self.show_documents(window, cx);
    }

    fn show_types(&mut self, guesses: &[FieldGuess], window: &mut Window, cx: &mut Context<Self>) {
        for (field, guess) in self.fields.iter_mut().zip(guesses).filter(|(field, _)| !field.is_chosen) {
            field.type_name = guess.field_type();
        }
        self.are_types_known = true;
        self.show_documents(window, cx);
    }

    fn content(&self, cx: &App) -> Result<Content, SharedString> {
        if let Some(json) = &self.json {
            return if json.is_empty() { Err(tr!("The file is empty").into()) } else { Ok(Content::Json) };
        }
        let preview = self.preview.as_ref().ok_or(tr!("Reading the file…"))?;
        if preview.records.is_empty() {
            return Err(tr!("The file is empty").into());
        }
        if !self.are_types_known {
            return Err(tr!("Reading the file…").into());
        }
        let used = self.fields.iter().enumerate().filter(|(_, field)| field.is_used);
        let field = |(position, field): (usize, &NewField)| Field {
            name: field.name.read(cx).value().trim().to_owned(),
            type_name: field.type_name.to_owned(),
            position,
        };
        let empty = match self.leaves_out_empty {
            // The file says which fields are NULL.
            _ if preview.layout.names_null() => Empty::Null,
            true => Empty::LeftOut,
            false => Empty::Text,
        };
        let fields: Vec<Field> = used.map(field).collect();
        if fields.is_empty() || fields.iter().any(|field| field.name.is_empty()) {
            return Err(tr!("Every field needs a name").into());
        }
        Ok(Content::Records { layout: preview.layout.clone(), names: preview.fields.clone(), fields, empty })
    }

    /// The first documents as the shell writes them, or what is wrong or missing.
    fn first_documents(&self, cx: &App) -> Result<Vec<String>, SharedString> {
        match (self.content(cx)?, &self.preview) {
            (Content::Records { fields, empty, .. }, Some(preview)) => {
                documents::documents_of(&preview.records, &fields, empty)
                    .map_err(|error| language::message(&error.message).into_owned().into())
            }
            _ => Ok(self.json.clone().unwrap_or_default()),
        }
    }

    fn show_documents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = match self.first_documents(cx) {
            Ok(documents) => documents.join("\n"),
            Err(missing) => format!("// {missing}"),
        };
        // The same text would scroll back.
        if self.shown.read(cx).text(cx) != text {
            self.shown.update(cx, |shown, cx| shown.set_text(text, window, cx));
        }
        cx.notify();
    }

    fn import(&self, cx: &App) -> Option<DocumentImport> {
        let collection = self.collection.read(cx).value().trim().to_owned();
        self.first_documents(cx).ok().filter(|_| !collection.is_empty() && self.error.is_none())?;
        let (path, database) = (self.path.clone(), self.database.clone());
        Some(DocumentImport { path, database, collection, content: self.content(cx).ok()? })
    }

    fn options(&self, preview: &Preview, cx: &Context<Self>) -> Div {
        let form = cx.entity();
        let on_layout = move |layout, window: &mut Window, cx: &mut App| {
            form.update(cx, |form, cx| form.read(Some(layout), window, cx));
        };
        let on_empty = cx.listener(|form, on: &bool, window, cx| {
            form.leaves_out_empty = *on;
            form.show_documents(window, cx);
        });
        layout_options(preview, (tr!("Leave out empty fields"), self.leaves_out_empty), on_layout, on_empty, cx)
    }

    /// Whether the field is used, its name and type, and the first values.
    fn row(&self, index: usize, preview: &Preview, cx: &Context<Self>) -> Div {
        let field = &self.fields[index];
        let old_name = &preview.fields[index];
        let used = Checkbox::new(("used", index))
            .aria_label(tr!("Import {field}", field = old_name))
            .checked(field.is_used)
            .on_change(cx.listener(move |form, on: &bool, window, cx| {
                form.fields[index].is_used = *on;
                form.show_documents(window, cx);
            }));
        let name =
            text_field(&field.name).aria_label(tr!("Name for {field}", field = old_name)).disabled(!field.is_used);
        let form = cx.entity();
        let type_name = choice_from(
            Button::new(("type", index))
                .accessibility_label(tr!("Type of {field}", field = old_name))
                .disabled(!field.is_used),
            FIELD_TYPES,
            field.type_name,
            SharedString::from,
            move |type_name, window, cx| {
                form.update(cx, |form, cx| {
                    let field = &mut form.fields[index];
                    (field.type_name, field.is_chosen) = (type_name, true);
                    form.show_documents(window, cx);
                });
            },
        );
        h_flex()
            .gap(dp(10.))
            .child(div().w(USED).flex_none().child(used))
            .child(div().w(NAME).flex_none().child(name))
            .child(div().w(TYPE).flex_none().child(type_name))
            .child(first_values(preview, index, cx))
    }

    fn head(cx: &App) -> Div {
        let title = |text: &'static str| small_text(text, palette(cx).text_muted);
        h_flex()
            .gap(dp(10.))
            .px(dp(3.))
            .child(div().w(USED).flex_none())
            .child(div().w(NAME).flex_none().child(title(tr!("Field"))))
            .child(div().w(TYPE).flex_none().child(title(tr!("Type"))))
            .child(title(tr!("First values")))
    }
}

// The widths of the parts of a row.
const USED: Rems = dp(18.);
const NAME: Rems = dp(200.);
const TYPE: Rems = dp(110.);

impl WorkForm for ImportDocumentsForm {
    fn work(&self, cx: &App) -> Option<(DataSource, Work)> {
        Some((self.source.clone(), Work::ImportDocuments(self.import(cx)?)))
    }
}

impl Render for ImportDocumentsForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let error = self.error.clone().map(|error| icon_label(IconName::CircleAlert, error, colors.danger));
        let collection = text_field(&self.collection).aria_label(tr!("Name of the collection"));
        let collection = h_flex()
            .gap(dp(8.))
            .child(small_text(tr!("Collection"), colors.text_muted))
            .child(div().w(dp(260.)).child(collection))
            .child(small_text(tr!("in {place}", place = self.database), colors.text_muted));
        let fields = self.preview.as_ref().map(|preview| {
            let rows = (0..self.fields.len()).map(|index| self.row(index, preview, cx));
            let rows = v_flex().id("fields").max_h(dp(260.)).overflow_y_scroll().p(dp(3.)).gap(dp(6.)).children(rows);
            v_flex()
                .gap(dp(12.))
                .child(self.options(preview, cx))
                .child(v_flex().gap(dp(4.)).child(Self::head(cx)).child(rows))
        });
        let height = if self.json.is_some() { dp(320.) } else { dp(150.) };
        let shown = div().h(height).rounded(dp(6.)).overflow_hidden().bg(colors.surface).child(self.shown.clone());
        let shown = v_flex().gap(dp(4.)).child(small_text(tr!("The first documents"), colors.text_muted)).child(shown);
        v_flex().gap(dp(12.)).child(collection).children(fields).child(shown).children(error)
    }
}
