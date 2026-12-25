//! Copies a table to another schema or data source.

use gpui_kit::{
    App, Context, Div, Entity, Focusable as _, SharedString, Subscription, Window,
    component::{
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::*,
};
use rdg_db::{DataSource, DbObject, Table, copy::TableCopy, edit::EditTarget};

use crate::{
    backend::Work,
    editor::SqlEditor,
    language::{self, tr},
    place::{Place, place_picker},
    theme::{dp, palette},
    widgets::small_text,
    work_dialog::{Done, Words, WorkDialog, WorkForm},
    workspace::Workspace,
};

pub struct CopyForm {
    source: DataSource,
    schema: String,
    table: Table,
    place: Place,
    name: Entity<InputState>,
    with_rows: bool,
    /// The SQL that creates the table.
    preview: Entity<SqlEditor>,
    workspace: Entity<Workspace>,
    _subscriptions: [Subscription; 2],
}

impl CopyForm {
    pub fn open(
        source: DataSource,
        object: &DbObject,
        table: Table,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(Done, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let words = Words {
            title: tr!("Copy Table {name}", name = table.name),
            button: tr!("Copy"),
            noun: "row",
            undone: tr!("Nothing was copied."),
        };
        let form = cx.new(|cx| {
            let name = cx.new(|cx| InputState::new(window, cx).default_value(format!("{}_copy", table.name)));
            let typed = cx.subscribe_in(&name, window, |form: &mut Self, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    form.show_preview(window, cx);
                }
            });
            let preview = |cx: &mut Context<SqlEditor>| {
                SqlEditor::viewer(source.id, source.engine, workspace, window, cx).wrap_lines(window, cx)
            };
            let mut form = Self {
                place: Place::new(source.id, object.schema.clone()),
                preview: cx.new(preview),
                source,
                schema: object.schema.clone(),
                table,
                name,
                with_rows: true,
                workspace: workspace.clone(),
                _subscriptions: [
                    typed,
                    cx.observe_in(workspace, window, |form, _, window, cx| form.follow(window, cx)),
                ],
            };
            form.show_preview(window, cx);
            form
        });
        let focus = form.read(cx).name.focus_handle(cx);
        WorkDialog::open(words, dp(620.), (form, Some(focus)), workspace, on_done, window, cx);
    }

    fn name(&self, cx: &App) -> String {
        self.name.read(cx).value().trim().to_owned()
    }

    fn choose(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        let is_default = self.name(cx) == format!("{}_copy", self.table.name);
        self.place = place;
        // Elsewhere, the same name is free most of the time.
        if is_default {
            let name = self.table.name.clone();
            self.name.update(cx, |input, cx| input.set_value(name, window, cx));
        }
        if let Some(id) = self.place.source {
            self.workspace.update(cx, |workspace, cx| workspace.ensure_loaded(id, cx));
        }
        self.follow(window, cx);
    }

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let here = Place::new(self.source.id, self.schema.clone());
        self.place.settle(&here, self.workspace.read(cx));
        self.show_preview(window, cx);
    }

    /// What will be done, or what is missing.
    fn copy(&self, cx: &App) -> Result<(DataSource, TableCopy), SharedString> {
        let workspace = self.workspace.read(cx);
        let (source, schema) = self.place.resolve(workspace).ok_or(tr!("Choose where to copy the table to"))?;
        let name = self.name(cx);
        if name.is_empty() {
            return Err(tr!("Type a name").into());
        }
        if (source.id, &schema, &name) == (self.source.id, &self.schema, &self.table.name) {
            return Err(tr!("Type another name, or choose another schema").into());
        }
        let from =
            EditTarget { engine: self.source.engine, schema: self.schema.clone(), table: self.table.name.clone() };
        let existing = workspace.table(source.id, &schema, &name);
        let to = EditTarget { engine: source.engine, schema, table: name };
        let copy = match existing {
            Some(existing) if existing.kind.is_view() => Err(tr!("{name} is a view", name = existing.name)),
            Some(existing) => TableCopy::into_existing(from, &self.table, to, existing),
            None => TableCopy::into_new(from, &self.table, to, self.with_rows),
        };
        Ok((source, copy?))
    }

    fn show_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = match self.copy(cx) {
            Ok((source, copy)) => {
                self.preview.update(cx, |preview, cx| preview.set_source(&source, cx));
                match copy.create.is_empty() {
                    true => format!(
                        "-- {}\n-- {}",
                        tr!("The table is already there. It gets the rows of these columns:"),
                        copy.filled().join(", ")
                    ),
                    false => copy.create.iter().map(|sql| format!("{sql};")).collect::<Vec<_>>().join("\n\n"),
                }
            }
            Err(missing) => format!("-- {}", language::message(&missing)),
        };
        // The workspace also notifies for other reasons, and the same text would scroll back.
        if self.preview.read(cx).text(cx) != text {
            self.preview.update(cx, |preview, cx| preview.set_text(text, window, cx));
        }
        cx.notify();
    }

    fn line(label: &'static str, field: impl IntoElement, cx: &App) -> Div {
        let label = div().w(dp(60.)).flex_none().child(small_text(label, palette(cx).text_muted));
        h_flex().gap(dp(8.)).child(label).child(field)
    }
}

impl WorkForm for CopyForm {
    fn work(&self, cx: &App) -> Option<(DataSource, Work)> {
        let (target, copy) = self.copy(cx).ok()?;
        let from = (!self.source.is_same_database(&target)).then(|| Box::new(self.source.clone()));
        Some((target, Work::Copy { copy, from }))
    }
}

impl Render for CopyForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let on_choose = move |place: Place, window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |form, cx| form.choose(place, window, cx));
        };
        let names = [tr!("Target data source"), tr!("Target schema")];
        let place = place_picker(names, &self.place, &self.workspace, |source| !source.read_only, on_choose, cx);
        let name = div().flex_1().child(Input::new(&self.name).aria_label(tr!("Name of the copy")));
        let rows = Checkbox::new("rows").label(tr!("Copy the rows too")).checked(self.with_rows).on_change(
            cx.listener(|form, on, window, cx| {
                form.with_rows = *on;
                form.show_preview(window, cx);
            }),
        );
        // For a table that is there, the rows are all there is to copy.
        let is_new = self.copy(cx).map_or(true, |(_, copy)| !copy.create.is_empty());
        let preview =
            div().h(dp(240.)).rounded(dp(6.)).overflow_hidden().bg(palette(cx).island).child(self.preview.clone());
        v_flex()
            .gap(dp(12.))
            .child(Self::line(tr!("To"), place, cx))
            .child(Self::line(tr!("Name"), name, cx))
            .children(is_new.then_some(rows))
            .child(preview)
    }
}
