//! Copies a table, or the rows of a result, to another schema or data source.

use gpui_kit::{
    App, Context, Div, Entity, Focusable as _, SharedString, Subscription, Window,
    component::{
        checkbox::Checkbox,
        h_flex,
        input::{InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::{
    DataSource, DbObject, Engine, Table,
    copy::TableCopy,
    copy_result::{CopiedRows, ResultCopy},
    edit::EditTarget,
};

use crate::{
    action::CopiedResult,
    backend::Work,
    editor::SqlEditor,
    language::{self, counted, tr},
    place::{Place, place_picker},
    theme::{dp, palette},
    widgets::{small_text, text_field},
    work_dialog::{Done, Words, WorkDialog, WorkForm},
    workspace::Workspace,
};

enum Copied {
    Table { schema: String, table: Table },
    Result(CopiedResult),
}

/// All that the form has to know before the copy can start.
struct Ready {
    target: DataSource,
    work: Work,
    /// Makes the table, unless it is there.
    create: Vec<String>,
    /// The columns that get values.
    columns: Vec<String>,
}

pub struct CopyForm {
    source: DataSource,
    copied: Copied,
    place: Place,
    name: Entity<InputState>,
    /// For a table whether its rows come along, and for a result whether the rows that are not
    /// loaded do.
    all_rows: bool,
    /// The SQL that creates the table.
    preview: Entity<SqlEditor>,
    workspace: Entity<Workspace>,
    _subscriptions: [Subscription; 2],
}

impl CopyForm {
    /// Without a place to copy the table to, the user starts with the one that it is in.
    pub fn open_table(
        source: DataSource,
        (object, table): (&DbObject, Table),
        to: Option<Place>,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(Done, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let title = tr!("Copy Table {name}", name = table.name);
        let (name, place) = match to {
            Some(to) => (table.name.clone(), to),
            None => (format!("{}_copy", table.name), Place::new(source.id, object.schema.clone())),
        };
        if let Some(id) = place.source {
            workspace.update(cx, |workspace, cx| workspace.ensure_loaded(id, cx));
        }
        let copied = Copied::Table { schema: object.schema.clone(), table };
        Self::open(source, copied, (title, name, place), workspace, on_done, window, cx);
    }

    pub fn open_result(
        source: DataSource,
        result: CopiedResult,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(Done, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (title, name) = (tr!("Copy Rows to a Table").to_owned(), format!("{}_copy", result.name));
        let origin = result.loaded.columns.iter().find_map(|column| column.origin.as_ref());
        let default = workspace.read(cx).catalog(source.id).and_then(|catalog| catalog.default_schema.clone());
        let schema = origin.map(|origin| origin.schema.clone()).or(default);
        // Nothing can be written to the source itself if it is read-only.
        let fits = source.engine.is_relational() && !source.read_only;
        let place = if fits { Place { source: Some(source.id), schema } } else { Place::default() };
        Self::open(source, Copied::Result(result), (title, name, place), workspace, on_done, window, cx);
    }

    fn open(
        source: DataSource,
        copied: Copied,
        (title, name, place): (String, String, Place),
        workspace: &Entity<Workspace>,
        on_done: impl Fn(Done, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let words = Words { title, button: tr!("Copy"), noun: "row", undone: tr!("Nothing was copied.") };
        let all_rows = match &copied {
            Copied::Table { .. } => true,
            Copied::Result(result) => result.has_more(),
        };
        let form = cx.new(|cx| {
            let name = cx.new(|cx| InputState::new(window, cx).default_value(name));
            let typed = cx.subscribe_in(&name, window, |form: &mut Self, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    form.show_preview(window, cx);
                }
            });
            let preview = |cx: &mut Context<SqlEditor>| {
                SqlEditor::viewer(source.id, source.engine, workspace, window, cx).wrap_lines(window, cx)
            };
            let mut form = Self {
                place,
                preview: cx.new(preview),
                source,
                copied,
                name,
                all_rows,
                workspace: workspace.clone(),
                _subscriptions: [
                    typed,
                    cx.observe_in(workspace, window, |form, _, window, cx| form.follow(window, cx)),
                ],
            };
            form.follow(window, cx);
            form
        });
        let focus = form.read(cx).name.focus_handle(cx);
        WorkDialog::open(words, dp(620.), (form, Some(focus)), workspace, on_done, window, cx);
    }

    fn name(&self, cx: &App) -> String {
        self.name.read(cx).value().trim().to_owned()
    }

    /// The schema of what is copied, and the name that it has there.
    fn here(&self) -> (Option<&str>, &str) {
        match &self.copied {
            Copied::Table { schema, table } => (Some(schema), &table.name),
            Copied::Result(result) => (None, &result.name),
        }
    }

    fn choose(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.here().1.to_owned();
        let is_default = self.name(cx) == format!("{name}_copy");
        self.place = place;
        // Elsewhere, the same name is free most of the time.
        if is_default {
            self.name.update(cx, |input, cx| input.set_value(name, window, cx));
        }
        if let Some(id) = self.place.source {
            self.workspace.update(cx, |workspace, cx| workspace.ensure_loaded(id, cx));
        }
        self.follow(window, cx);
    }

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let here = Place { source: Some(self.source.id), schema: self.here().0.map(str::to_owned) };
        self.place.settle(&here, self.workspace.read(cx));
        self.show_preview(window, cx);
    }

    /// What will be done, or what is missing.
    fn ready(&self, cx: &App) -> Result<Ready, SharedString> {
        let workspace = self.workspace.read(cx);
        let (target, schema) = self.place.resolve(workspace).ok_or(tr!("Choose where to copy the table to"))?;
        let name = self.name(cx);
        if name.is_empty() {
            return Err(tr!("Type a name").into());
        }
        let existing = workspace.table(target.id, &schema, &name);
        if existing.is_some_and(|existing| existing.kind.is_view()) {
            return Err(tr!("{name} is a view", name).into());
        }
        if existing.is_some_and(|existing| existing.is_brief) {
            return Err(tr!("Reading the structure of {source}…", source = target.title()).into());
        }
        let to = EditTarget { engine: target.engine, schema, table: name };
        let from = (!self.source.is_same_database(&target)).then(|| Box::new(self.source.clone()));
        let engine = self.source.engine;
        let (work, create, columns) = match &self.copied {
            Copied::Table { schema, table } => {
                if (target.id, &to.schema, &to.table) == (self.source.id, schema, &table.name) {
                    return Err(tr!("Choose another name or schema").into());
                }
                let old = EditTarget { engine, schema: schema.clone(), table: table.name.clone() };
                let copy = match existing {
                    Some(existing) => TableCopy::into_existing(old, table, to, existing),
                    None => TableCopy::into_new(old, table, to, self.all_rows),
                }?;
                let (create, columns) = (copy.create.clone(), names(copy.filled()));
                (Work::Copy { copy, from }, create, columns)
            }
            Copied::Result(CopiedResult { loaded, query, .. }) => {
                let query = query.clone().filter(|_| self.all_rows);
                let from = match &query {
                    Some(_) => from,
                    // Only MySQL has times whose zone nobody can see.
                    None => from.filter(|_| (engine, target.engine) == (Engine::Mysql, Engine::Mysql)),
                };
                let rows = query.map_or_else(|| CopiedRows::Loaded(loaded.clone()), CopiedRows::OfQuery);
                let copy = match existing {
                    Some(existing) => ResultCopy::into_existing(engine, loaded, rows, to, existing),
                    None => ResultCopy::into_new(engine, loaded, workspace.catalog(self.source.id), rows, to),
                }?;
                let (create, columns) = (copy.create.clone(), names(copy.filled()));
                (Work::CopyResult { copy, from }, create, columns)
            }
        };
        Ok(Ready { target, work, create, columns })
    }

    fn show_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = match self.ready(cx) {
            Ok(Ready { target, create, columns, .. }) => {
                self.preview.update(cx, |preview, cx| preview.set_source(&target, cx));
                match create.is_empty() {
                    true => {
                        format!("-- {}\n-- {}", tr!("Adds rows to the existing table. Columns:"), columns.join(", "))
                    }
                    false => create.iter().map(|sql| format!("{sql};")).collect::<Vec<_>>().join("\n\n"),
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
        let Ready { target, work, .. } = self.ready(cx).ok()?;
        Some((target, work))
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
        let name = div().flex_1().child(text_field(&self.name).aria_label(tr!("Name of the copy")));
        let rows = match &self.copied {
            // For a table that is there, the rows are all there is to copy.
            Copied::Table { .. } => {
                let is_new = self.ready(cx).map_or(true, |ready| !ready.create.is_empty());
                is_new.then(|| tr!("Copy the rows too").to_owned())
            }
            Copied::Result(result) => {
                let loaded = counted(result.loaded.rows.len(), "row");
                result.has_more().then(|| tr!("All rows of the query, not only the {loaded} here", loaded))
            }
        };
        let rows = rows.map(|label| {
            Checkbox::new("rows").label(label).checked(self.all_rows).on_change(cx.listener(|form, on, window, cx| {
                form.all_rows = *on;
                form.show_preview(window, cx);
            }))
        });
        let preview =
            div().h(dp(240.)).rounded(dp(6.)).overflow_hidden().bg(palette(cx).island).child(self.preview.clone());
        v_flex()
            .gap(dp(12.))
            .child(Self::line(tr!("To"), place, cx))
            .child(Self::line(tr!("Name"), name, cx))
            .children(rows)
            .child(preview)
    }
}

fn names(columns: Vec<&str>) -> Vec<String> {
    columns.into_iter().map(str::to_owned).collect()
}
