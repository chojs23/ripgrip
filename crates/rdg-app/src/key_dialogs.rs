//! Makes, renames, copies and deletes keys of Redis, and changes when they expire.

use gpui_kit::{
    App, Context, Div, Entity, FocusHandle, Focusable as _, Pixels, SharedString, Subscription, Window,
    component::{
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        v_flex,
    },
    div,
    prelude::*,
    px,
};
use rdg_db::{
    DataSource, Value,
    key_commands::{self, NewKey},
    keys::KeyKind,
};

use crate::{
    action::counted,
    backend::Command,
    change_dialog::{ChangeDialog, ChangeForm, Look},
    theme::{CODE_FONT, TEXT},
    widgets::choice,
    workspace::Workspace,
};

/// A server has several databases, which can have keys of the same name.
fn place(source: &DataSource) -> String {
    format!("{} / db{}", source.name, source.database_number())
}

const NO_TIME: &str = "Type a time from now, such as 90s, 15m, 2h, 7d or 1d 12h";

fn row(label: &'static str, field: impl IntoElement) -> Div {
    h_flex().gap(px(12.)).child(div().w(px(72.)).flex_none().child(label)).child(div().flex_1().min_w_0().child(field))
}

/// The names of the keys are only in the commands, so these need more space if there are many.
fn preview_height(keys: &[Vec<u8>]) -> Pixels {
    px(if keys.len() > 3 { 200. } else { 84. })
}

// ----------------------------------------------------------------------------
// New
// ----------------------------------------------------------------------------

/// Makes a key with a first value. More can follow in the grid.
pub struct NewKeyForm {
    kind: KeyKind,
    name: Entity<InputState>,
    /// The field of a hash or a stream, or the member of a set.
    part: Entity<InputState>,
    score: Entity<InputState>,
    value: Entity<TextareaState>,
    expiry: Entity<InputState>,
    _typed: [Subscription; 5],
}

impl NewKeyForm {
    /// `on_done` gets the name.
    pub fn open(
        source: DataSource,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(String, KeyKind, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let title = format!("New Key in {}", place(&source));
        let look = Look { title, button: "Create", width: px(560.), preview_height: px(84.) };
        let form = cx.new(|cx| {
            let mut field =
                |hint: &'static str, cx: &mut Context<Self>| cx.new(|cx| InputState::new(window, cx).placeholder(hint));
            let [name, part, score, expiry] =
                ["user:1", "", "0", "never, or 90s, 15m, 2h, 7d"].map(|hint| field(hint, cx));
            let value = cx.new(|cx| TextareaState::new(window, cx));
            let typed = |_: &mut Self, event: &InputEvent, cx: &mut Context<Self>| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            };
            let _typed = [
                cx.subscribe(&name, move |form, _, event, cx| typed(form, event, cx)),
                cx.subscribe(&part, move |form, _, event, cx| typed(form, event, cx)),
                cx.subscribe(&score, move |form, _, event, cx| typed(form, event, cx)),
                cx.subscribe(&expiry, move |form, _, event, cx| typed(form, event, cx)),
                cx.subscribe(&value, move |form, _, event, cx| typed(form, event, cx)),
            ];
            Self { kind: KeyKind::String, name, part, score, value, expiry, _typed }
        });
        let made = form.clone();
        let done = move |window: &mut Window, cx: &mut App| {
            let form = made.read(cx);
            on_done(form.name(cx), form.kind, window, cx);
        };
        ChangeDialog::open(look, form, source, workspace, done, window, cx);
    }

    fn name(&self, cx: &App) -> String {
        self.name.read(cx).value().trim().to_owned()
    }

    /// What the first field of the row is called, if there is one next to the value.
    fn part_label(&self) -> Option<&'static str> {
        match self.kind {
            KeyKind::Hash | KeyKind::Stream => Some("Field"),
            KeyKind::Set | KeyKind::SortedSet => Some("Member"),
            KeyKind::String | KeyKind::List | KeyKind::Json => None,
        }
    }

    fn has_value(&self) -> bool {
        !matches!(self.kind, KeyKind::Set | KeyKind::SortedSet)
    }
}

impl ChangeForm for NewKeyForm {
    fn statements(&self, cx: &App) -> Result<Vec<String>, SharedString> {
        let name = self.name(cx);
        if name.is_empty() {
            return Err("Type a name for the key".into());
        }
        let part = self.part.read(cx).value().to_string();
        if let Some(label) = self.part_label().filter(|_| part.is_empty()) {
            return Err(format!("Type a {}", label.to_lowercase()).into());
        }
        let value = self.value.read(cx).value().to_string();
        let row = match self.kind {
            KeyKind::Json if value.trim().is_empty() => return Err(r#"Type JSON, such as {"name": "Ada"}"#.into()),
            KeyKind::String | KeyKind::Json => vec![Value::Text(value)],
            KeyKind::Hash => vec![Value::Text(part), Value::Text(value)],
            KeyKind::List => vec![Value::Null, Value::Text(value)],
            KeyKind::Set => vec![Value::Text(part)],
            KeyKind::SortedSet => match self.score.read(cx).value().trim() {
                "" => return Err("Type a score".into()),
                score => vec![Value::Text(part), Value::Text(score.to_owned())],
            },
            KeyKind::Stream => {
                let fields = serde_json::Map::from_iter([(part, value.into())]);
                vec![Value::Null, Value::Text(serde_json::Value::Object(fields).to_string())]
            }
        };
        let expiry = match self.expiry.read(cx).value().trim() {
            "" => None,
            text => Some(key_commands::parse_span(text).ok_or(NO_TIME)?),
        };
        Ok(NewKey { name, kind: self.kind, row, expiry }.commands()?)
    }

    fn command(&self, commands: Vec<String>, cx: &App) -> Command {
        Command::MakeKey { name: self.name(cx), commands }
    }

    fn first_field(&self, cx: &App) -> Option<FocusHandle> {
        Some(self.name.focus_handle(cx))
    }
}

impl Render for NewKeyForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = cx.weak_entity();
        let kind = choice(
            "Type of the key",
            KeyKind::ALL,
            self.kind,
            |kind| kind.label().into(),
            move |kind, _, cx| {
                let _ = form.update(cx, |form, cx| {
                    form.kind = kind;
                    cx.notify();
                });
            },
        );
        let input = |label: &'static str, state| row(label, Input::new(state).aria_label(label));
        let value = Textarea::new(&self.value).aria_label("Value").h(px(96.)).text_size(TEXT);
        v_flex()
            .gap(px(10.))
            .child(input("Name", &self.name))
            .child(row("Type", h_flex().child(kind)))
            .children(self.part_label().map(|label| input(label, &self.part)))
            .when(self.kind == KeyKind::SortedSet, |form| form.child(input("Score", &self.score)))
            .when(self.has_value(), |form| form.child(row("Value", div().font_family(CODE_FONT).child(value))))
            .child(input("Expires in", &self.expiry))
    }
}

// ----------------------------------------------------------------------------
// Rename and duplicate
// ----------------------------------------------------------------------------

/// Gives a key another name, or makes a copy of it.
pub struct KeyNameForm {
    key: Vec<u8>,
    is_copy: bool,
    name: Entity<InputState>,
    _typed: Subscription,
}

impl KeyNameForm {
    /// `on_done` gets the new name.
    pub fn open(
        key: Vec<u8>,
        is_copy: bool,
        source: DataSource,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(String, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (verb, button) = if is_copy { ("Duplicate", "Duplicate") } else { ("Rename", "Rename") };
        let title = format!("{verb} Key in {}", place(&source));
        let look = Look { title, button, width: px(520.), preview_height: px(84.) };
        let form = cx.new(|cx| {
            // A name that is no text cannot be shown in a field, so typing starts from nothing.
            let old = String::from_utf8(key.clone()).unwrap_or_default();
            let name = cx.new(|cx| {
                let end = old.len();
                let mut name = InputState::new(window, cx).default_value(old);
                name.set_selected_range(0..end, cx);
                name
            });
            let typed = cx.subscribe(&name, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
            Self { key, is_copy, name, _typed: typed }
        });
        let made = form.clone();
        let done = move |window: &mut Window, cx: &mut App| on_done(made.read(cx).name(cx), window, cx);
        ChangeDialog::open(look, form, source, workspace, done, window, cx);
    }

    fn name(&self, cx: &App) -> String {
        self.name.read(cx).value().trim().to_owned()
    }
}

impl ChangeForm for KeyNameForm {
    fn statements(&self, cx: &App) -> Result<Vec<String>, SharedString> {
        let name = self.name(cx);
        if name.is_empty() || name.as_bytes() == self.key {
            return Err("Type a new name".into());
        }
        let command = if self.is_copy { key_commands::copy } else { key_commands::rename };
        Ok(vec![command(&self.key, &name)])
    }

    fn command(&self, commands: Vec<String>, cx: &App) -> Command {
        Command::MakeKey { name: self.name(cx), commands }
    }

    fn first_field(&self, cx: &App) -> Option<FocusHandle> {
        Some(self.name.focus_handle(cx))
    }
}

impl Render for KeyNameForm {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        row("New name", Input::new(&self.name).aria_label("New name"))
    }
}

// ----------------------------------------------------------------------------
// Delete
// ----------------------------------------------------------------------------

pub struct DeleteForm {
    keys: Vec<Vec<u8>>,
}

impl DeleteForm {
    pub fn open(
        keys: Vec<Vec<u8>>,
        source: DataSource,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let title = format!("Delete {} in {}", counted(keys.len(), "Key"), place(&source));
        let look = Look { title, button: "Delete", width: px(520.), preview_height: preview_height(&keys) };
        ChangeDialog::open(look, cx.new(|_| Self { keys }), source, workspace, on_done, window, cx);
    }
}

impl ChangeForm for DeleteForm {
    fn statements(&self, _: &App) -> Result<Vec<String>, SharedString> {
        Ok(key_commands::delete(&self.keys))
    }
}

impl Render for DeleteForm {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child("The keys and everything in them are lost. This cannot be undone.")
    }
}

// ----------------------------------------------------------------------------
// Expiry
// ----------------------------------------------------------------------------

pub struct ExpiryForm {
    keys: Vec<Vec<u8>>,
    time: Entity<InputState>,
    is_never: bool,
    _typed: Subscription,
}

impl ExpiryForm {
    /// `seconds` is what is left now, if that is the same for all keys.
    pub fn open(
        keys: Vec<Vec<u8>>,
        seconds: Option<u64>,
        source: DataSource,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let title = format!("Change Expiry of {} in {}", counted(keys.len(), "Key"), place(&source));
        let look = Look { title, button: "Change", width: px(520.), preview_height: preview_height(&keys) };
        let form = cx.new(|cx| {
            let old = seconds.map(key_commands::span_text).unwrap_or_default();
            let time = cx.new(|cx| {
                let end = old.len();
                let mut time = InputState::new(window, cx).placeholder("90s, 15m, 2h or 7d").default_value(old);
                time.set_selected_range(0..end, cx);
                time
            });
            let typed = cx.subscribe(&time, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
            Self { keys, time, is_never: false, _typed: typed }
        });
        ChangeDialog::open(look, form, source, workspace, on_done, window, cx);
    }
}

impl ChangeForm for ExpiryForm {
    fn statements(&self, cx: &App) -> Result<Vec<String>, SharedString> {
        if self.is_never {
            return Ok(key_commands::expire(&self.keys, None));
        }
        match key_commands::parse_span(&self.time.read(cx).value()) {
            Some(seconds) => Ok(key_commands::expire(&self.keys, Some(seconds))),
            None => Err(NO_TIME.into()),
        }
    }

    fn first_field(&self, cx: &App) -> Option<FocusHandle> {
        Some(self.time.focus_handle(cx))
    }
}

impl Render for ExpiryForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let time = Input::new(&self.time).aria_label("Expires in").disabled(self.is_never);
        let never = Checkbox::new("never").label("Never expires").checked(self.is_never);
        let never = never.on_change(cx.listener(|form, on, _, cx| {
            form.is_never = *on;
            cx.notify();
        }));
        let time = h_flex().gap(px(12.)).child("Expires in").child(div().flex_1().child(time));
        v_flex().gap(px(10.)).child(time).child(never)
    }
}
