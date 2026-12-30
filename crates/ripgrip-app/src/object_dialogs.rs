//! Names, drops and empties one thing in a database.

use std::sync::Arc;

use gpui_kit::{
    App, Context, Entity, FocusHandle, Focusable as _, SharedString, Subscription, Task, WeakEntity, Window,
    assets::IconName,
    component::{
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::{
    Catalog, DataSource, DbObject, Engine,
    change::{self, Item, ModuleText},
    comments::{self, Comments},
    template,
};

use crate::{
    change_dialog::{ChangeDialog, ChangeForm, Look},
    language::{self, counted, tr},
    theme::{dp, palette},
    widgets::{icon_label, spoken, text_field},
    workspace::Workspace,
};

// ----------------------------------------------------------------------------
// Name
// ----------------------------------------------------------------------------

/// Gives something another name, or makes a new schema.
pub struct NameForm {
    engine: Engine,
    item: Option<Item>,
    name: Entity<InputState>,
    /// Only for what keeps its name there too. `None` while it is read.
    text: Option<Result<ModuleText, SharedString>>,
    comments: Option<CommentFields>,
    _typed: Subscription,
    _reading: [Option<Task<()>>; 2],
}

struct CommentFields {
    /// What the database has. `None` while it is read.
    before: Option<Result<Comments, SharedString>>,
    /// The one of the object, and those of its columns.
    fields: Vec<Entity<InputState>>,
    _typed: Vec<Subscription>,
}

impl CommentFields {
    fn after(&self, before: &Comments, cx: &App) -> Comments {
        let mut texts = self.fields.iter().map(|field| field.read(cx).value().to_string());
        let own = texts.next().unwrap_or_default();
        let columns = before.columns.iter().map(|(name, _)| name.clone()).zip(texts).collect();
        Comments { own, columns, stays: before.stays }
    }
}

impl NameForm {
    /// The comments of the object are there too, and those of the columns of a view.
    pub fn with_comments(
        object: DbObject,
        source: DataSource,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(String, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let item = Item::Object(object.clone());
        let title = tr!("Modify {kind} {name}", kind = language::message(item.noun()), name = item.name());
        let look = Look { title, button: tr!("Modify"), width: dp(640.), preview_height: dp(150.) };
        let job = workspace.read(cx).backend.comments(&source, &object);
        let form = cx.new(|cx| {
            let mut form = Self::new(Some(item), &source, workspace, window, cx);
            form.comments = Some(CommentFields { before: None, fields: Vec::new(), _typed: Vec::new() });
            form._reading[1] = Some(cx.spawn_in(window, async move |form, cx| {
                let Ok(result) = job.await else { return };
                let _ = form.update_in(cx, |form: &mut Self, window, cx| {
                    form.show_comments(result.map_err(|error| error.message.into()), window, cx);
                });
            }));
            form
        });
        Self::show(look, form, source, workspace, on_done, window, cx);
    }

    fn show_comments(&mut self, before: Result<Comments, SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(comments) = &mut self.comments else { return };
        if let Ok(before) = &before {
            let texts = std::iter::once(&before.own).chain(before.columns.iter().map(|(_, comment)| comment));
            let field = |text: &String| cx.new(|cx| InputState::new(window, cx).default_value(text.clone()));
            comments.fields = texts.map(field).collect();
            comments._typed = comments.fields.iter().map(|field| follow(field, cx)).collect();
        }
        comments.before = Some(before);
        cx.notify();
    }

    /// Without an item, this makes a schema. `on_done` gets the new name.
    pub fn open(
        item: Option<Item>,
        source: DataSource,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(String, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (title, button) = match &item {
            Some(item) => {
                (tr!("Rename {kind} {name}", kind = language::message(item.noun()), name = item.name()), tr!("Rename"))
            }
            None => (tr!("New Schema in {source}", source = source.title()), tr!("Create")),
        };
        let with_text = item.as_ref().and_then(|item| change::keeps_name_in_text(source.engine, item));
        let preview_height = dp(if with_text.is_some() { 220. } else { 84. });
        let look = Look { title, button, width: dp(480.), preview_height };
        let form = cx.new(|cx| Self::new(item, &source, workspace, window, cx));
        Self::show(look, form, source, workspace, on_done, window, cx);
    }

    fn new(
        item: Option<Item>,
        source: &DataSource,
        workspace: &Entity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let with_text = item.as_ref().and_then(|item| change::keeps_name_in_text(source.engine, item)).cloned();
        let reading = with_text.map(|object| {
            let job = workspace.read(cx).backend.module_text(source, &object);
            cx.spawn(async move |form: WeakEntity<Self>, cx| {
                let Ok(result) = job.await else { return };
                let _ = form.update(cx, |form, cx| {
                    form.text = Some(result.map_err(|error| error.message.into()));
                    cx.notify();
                });
            })
        });
        let old = item.as_ref().map_or("", Item::name).to_owned();
        let name = cx.new(|cx| {
            let end = old.len();
            let mut name = InputState::new(window, cx).default_value(old);
            name.set_selected_range(0..end, cx);
            name
        });
        let typed = follow(&name, cx);
        let engine = source.engine;
        Self { engine, item, name, text: None, comments: None, _typed: typed, _reading: [reading, None] }
    }

    fn show(
        look: Look,
        form: Entity<Self>,
        source: DataSource,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(String, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let name = form.read(cx).name.clone();
        let done = move |window: &mut Window, cx: &mut App| {
            let name = name.read(cx).value().trim().to_owned();
            on_done(name, window, cx);
        };
        ChangeDialog::open(look, form, source, workspace, done, window, cx);
    }

    /// The statements that change the comments. They come first, as they have the old name.
    fn comment_statements(&self, cx: &App) -> Result<Vec<String>, SharedString> {
        let (Some(comments), Some(Item::Object(object))) = (&self.comments, &self.item) else { return Ok(Vec::new()) };
        match &comments.before {
            Some(Ok(before)) => comments::change(self.engine, object, before, &comments.after(before, cx))
                .map_err(|error| error.message.into()),
            Some(Err(error)) => Err(error.clone()),
            None => Err(tr!("Reading the comments of {name}…", name = object.name).into()),
        }
    }
}

fn follow(field: &Entity<InputState>, cx: &mut Context<NameForm>) -> Subscription {
    cx.subscribe(field, |_, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
            cx.notify();
        }
    })
}

impl ChangeForm for NameForm {
    fn statements(&self, cx: &App) -> Result<Vec<String>, SharedString> {
        let name = self.name.read(cx).value();
        let name = name.trim();
        let mut statements = self.comment_statements(cx)?;
        let keeps_name = self.item.as_ref().is_some_and(|item| item.name() == name);
        if keeps_name && self.comments.is_some() {
            return if statements.is_empty() { Err(tr!("Nothing has changed yet").into()) } else { Ok(statements) };
        }
        if name.is_empty() || keeps_name {
            let hint = if self.item.is_some() { tr!("Type a new name") } else { tr!("Type a name") };
            return Err(hint.into());
        }
        if let Some(object) = self.item.as_ref().and_then(|item| change::keeps_name_in_text(self.engine, item)) {
            return match &self.text {
                Some(Ok(text)) => {
                    statements.extend(change::rename_with_text(object, name, text));
                    Ok(statements)
                }
                Some(Err(error)) => Err(error.clone()),
                None => Err(tr!("Reading the definition of {name}…", name = object.name).into()),
            };
        }
        let sql = match &self.item {
            Some(item) => change::rename(self.engine, item, name),
            None => template::schema(self.engine, name),
        };
        let missing = || tr!("{engine} has no statement for this", engine = self.engine.label());
        statements.push(sql.ok_or_else(missing)?);
        Ok(statements)
    }

    fn has_work(&self, cx: &App) -> bool {
        self.comment_statements(cx).is_ok_and(|statements| !statements.is_empty())
    }

    fn first_field(&self, cx: &App) -> Option<FocusHandle> {
        Some(self.name.focus_handle(cx))
    }
}

impl Render for NameForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let line = |label: SharedString, field: Input| {
            let label = div().w(dp(150.)).flex_none().truncate().child(label);
            h_flex().gap(dp(12.)).child(label).child(div().flex_1().child(field))
        };
        let name = text_field(&self.name).aria_label(tr!("Name"));
        let Some(comments) = &self.comments else {
            return h_flex().gap(dp(12.)).child(tr!("Name")).child(div().flex_1().child(name)).into_any_element();
        };
        let form = v_flex().gap(dp(8.)).child(line(tr!("Name").into(), name));
        let Some(Ok(before)) = &comments.before else { return form.into_any_element() };
        let [own, columns @ ..] = &comments.fields[..] else { return form.into_any_element() };
        let own = line(tr!("Comment").into(), text_field(own).aria_label(tr!("Comment")));
        let columns = before.columns.iter().zip(columns).map(|((name, _), field)| {
            let label = tr!("Comment of {name}", name);
            line(name.clone().into(), text_field(field).aria_label(label))
        });
        let columns = v_flex().gap(dp(6.)).children(columns);
        let list = (!before.columns.is_empty()).then(|| {
            let list = div().id("columns").mx(dp(-3.)).max_h(dp(260.)).overflow_y_scroll().child(columns.p(dp(3.)));
            let title = div().pt(dp(6.)).text_color(palette(cx).text_muted).child(tr!("Comments of Columns"));
            v_flex().gap(dp(6.)).child(title).child(list)
        });
        form.child(own).children(list).into_any_element()
    }
}

// ----------------------------------------------------------------------------
// A finished migration
// ----------------------------------------------------------------------------

/// Shows SQL that was made somewhere else, before it runs.
pub struct MigrationForm {
    pub schema: String,
    pub statements: Vec<String>,
    pub warning: Option<String>,
}

impl MigrationForm {
    pub fn open(
        self,
        source: DataSource,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let title = tr!("Change {schema} in {source}", schema = self.schema, source = source.title());
        let look = Look { title, button: tr!("Apply"), width: dp(720.), preview_height: dp(380.) };
        ChangeDialog::open(look, cx.new(|_| self), source, workspace, on_done, window, cx);
    }
}

impl ChangeForm for MigrationForm {
    fn statements(&self, _: &App) -> Result<Vec<String>, SharedString> {
        Ok(self.statements.clone())
    }
}

impl Render for MigrationForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let color = palette(cx).warning;
        match &self.warning {
            Some(warning) => icon_label(IconName::TriangleAlert, warning.clone(), color),
            None => div(),
        }
    }
}

// ----------------------------------------------------------------------------
// Drop and truncate
// ----------------------------------------------------------------------------

/// Removes something, or only the rows in it.
pub struct RemoveForm {
    engine: Engine,
    catalog: Option<Arc<Catalog>>,
    removal: Removal,
    cascade: bool,
}

#[derive(Clone)]
pub enum Removal {
    Drop(Vec<Item>),
    Truncate(Vec<DbObject>),
}

impl RemoveForm {
    pub fn open(
        removal: Removal,
        source: DataSource,
        workspace: &Entity<Workspace>,
        // Hears whether objects that depend on these went along.
        on_done: impl Fn(bool, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (title, button) = match &removal {
            Removal::Drop(items) => match &items[..] {
                [item] => {
                    (tr!("Drop {kind} {name}", kind = language::message(item.noun()), name = item.name()), tr!("Drop"))
                }
                _ => (tr!("Drop {objects}", objects = counted(items.len(), "object")), tr!("Drop")),
            },
            Removal::Truncate(tables) => match &tables[..] {
                [table] => (tr!("Truncate Table {name}", name = table.name), tr!("Truncate")),
                _ => (tr!("Truncate {tables}", tables = counted(tables.len(), "table")), tr!("Truncate")),
            },
        };
        let is_long = match &removal {
            Removal::Drop(items) => items.len() > 1,
            Removal::Truncate(tables) => tables.len() > 1,
        };
        let look = Look { title, button, width: dp(480.), preview_height: dp(if is_long { 200. } else { 84. }) };
        let catalog = workspace.read(cx).shared_catalog(source.id);
        let form = cx.new(|_| Self { engine: source.engine, catalog, removal, cascade: false });
        let asked = form.clone();
        let on_done = move |window: &mut Window, cx: &mut App| on_done(asked.read(cx).cascade, window, cx);
        ChangeDialog::open(look, form, source, workspace, on_done, window, cx);
    }
}

impl ChangeForm for RemoveForm {
    fn statements(&self, _: &App) -> Result<Vec<String>, SharedString> {
        let sql = match &self.removal {
            Removal::Drop(items) => change::drop_all(self.engine, items, self.catalog.as_deref(), self.cascade),
            Removal::Truncate(tables) => {
                Some(change::truncate(self.engine, tables, self.catalog.as_deref(), self.cascade))
            }
        };
        sql.ok_or_else(|| tr!("{engine} has no statement for this", engine = self.engine.label()).into())
    }
}

impl Render for RemoveForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (what, others) = match &self.removal {
            Removal::Drop(items) if items.iter().any(|item| matches!(item, Item::Schema(_))) => {
                (tr!("The schema and all tables in it are lost."), tr!("Drop dependent objects too"))
            }
            Removal::Drop(_) => (tr!("This cannot be undone."), tr!("Drop dependent objects too")),
            Removal::Truncate(tables) => match tables.len() {
                1 => (tr!("All rows of the table are deleted."), tr!("Empty the tables that refer to it too")),
                _ => (tr!("All rows of these tables are deleted."), tr!("Empty the tables that refer to them too")),
            },
        };
        let can_cascade = match self.removal {
            Removal::Drop(_) => change::can_cascade(self.engine),
            Removal::Truncate(_) => change::can_empty_others(self.engine),
        };
        let cascade = can_cascade.then(|| {
            Checkbox::new("cascade").label(others).checked(self.cascade).on_change(cx.listener(|form, on, _, cx| {
                form.cascade = *on;
                cx.notify();
            }))
        });
        v_flex().gap(dp(10.)).child(spoken(what)).children(cascade)
    }
}
