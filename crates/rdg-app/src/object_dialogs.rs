//! Renames, drops and empties one thing in a database.

use gpui_kit::{
    App, Context, Entity, FocusHandle, Focusable as _, SharedString, Subscription, Window,
    component::{
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::*,
    px,
};
use rdg_db::{
    DataSource, DbObject, Engine,
    change::{self, Item},
};

use crate::{
    change_dialog::{ChangeDialog, ChangeForm, Look},
    workspace::Workspace,
};

// ----------------------------------------------------------------------------
// Rename
// ----------------------------------------------------------------------------

pub struct RenameForm {
    engine: Engine,
    item: Item,
    name: Entity<InputState>,
    _typed: Subscription,
}

impl RenameForm {
    /// `on_done` gets the new name.
    pub fn open(
        item: Item,
        source: DataSource,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(String, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let look = Look {
            title: format!("Rename {} {}", item.noun(), item.name()),
            button: "Rename",
            width: px(480.),
            preview_height: px(84.),
        };
        let form = cx.new(|cx| {
            let name = cx.new(|cx| {
                let mut name = InputState::new(window, cx).default_value(item.name().to_owned());
                name.set_selected_range(0..item.name().len(), cx);
                name
            });
            let typed = cx.subscribe(&name, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
            Self { engine: source.engine, item, name, _typed: typed }
        });
        let name = form.read(cx).name.clone();
        let done = move |window: &mut Window, cx: &mut App| {
            let name = name.read(cx).value().trim().to_owned();
            on_done(name, window, cx);
        };
        ChangeDialog::open(look, form, source, workspace, done, window, cx);
    }
}

impl ChangeForm for RenameForm {
    fn statements(&self, cx: &App) -> Result<Vec<String>, SharedString> {
        let name = self.name.read(cx).value();
        match name.trim() {
            name if name.is_empty() || name == self.item.name() => Err("Type a new name".into()),
            name => change::rename(self.engine, &self.item, name)
                .map(|sql| vec![sql])
                .ok_or_else(|| format!("{} cannot rename this", self.engine.label()).into()),
        }
    }

    fn first_field(&self, cx: &App) -> Option<FocusHandle> {
        Some(self.name.focus_handle(cx))
    }
}

impl Render for RenameForm {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let field = div().flex_1().child(Input::new(&self.name).aria_label("New Name"));
        h_flex().gap(px(12.)).child("New name").child(field)
    }
}

// ----------------------------------------------------------------------------
// Drop and truncate
// ----------------------------------------------------------------------------

/// Removes something, or only the rows in it.
pub struct RemoveForm {
    engine: Engine,
    removal: Removal,
    cascade: bool,
}

#[derive(Clone)]
pub enum Removal {
    Drop(Item),
    Truncate(DbObject),
}

impl RemoveForm {
    pub fn open(
        removal: Removal,
        source: DataSource,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (title, button) = match &removal {
            Removal::Drop(item) => (format!("Drop {} {}", item.noun(), item.name()), "Drop"),
            Removal::Truncate(table) => (format!("Truncate Table {}", table.name), "Truncate"),
        };
        let look = Look { title, button, width: px(480.), preview_height: px(84.) };
        let form = cx.new(|_| Self { engine: source.engine, removal, cascade: false });
        ChangeDialog::open(look, form, source, workspace, on_done, window, cx);
    }
}

impl ChangeForm for RemoveForm {
    fn statements(&self, _: &App) -> Result<Vec<String>, SharedString> {
        let sql = match &self.removal {
            Removal::Drop(item) => change::drop(self.engine, item, self.cascade),
            Removal::Truncate(table) => Some(change::truncate(self.engine, table, self.cascade)),
        };
        sql.map(|sql| vec![sql]).ok_or_else(|| format!("{} cannot drop this", self.engine.label()).into())
    }
}

impl Render for RemoveForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (what, others) = match &self.removal {
            Removal::Drop(Item::Schema(_)) => {
                ("The schema and all tables in it are lost.", "Drop dependent objects too")
            }
            Removal::Drop(_) => ("This cannot be undone.", "Drop dependent objects too"),
            Removal::Truncate(_) => ("All rows of the table are deleted.", "Empty the tables that refer to it too"),
        };
        let cascade = change::can_cascade(self.engine).then(|| {
            Checkbox::new("cascade").label(others).checked(self.cascade).on_change(cx.listener(|form, on, _, cx| {
                form.cascade = *on;
                cx.notify();
            }))
        });
        v_flex().gap(px(10.)).child(what).children(cascade)
    }
}
