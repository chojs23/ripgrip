//! Deletes keys of Redis, and changes when they expire.

use gpui_kit::{
    App, Context, Entity, FocusHandle, Focusable as _, Pixels, SharedString, Subscription, Window,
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
use rdg_db::{DataSource, keys};

use crate::{
    action::counted,
    change_dialog::{ChangeDialog, ChangeForm, Look},
    workspace::Workspace,
};

/// A server has several databases, which can have keys of the same name.
fn place(source: &DataSource) -> String {
    format!("{} / db{}", source.name, source.database_number())
}

/// The names of the keys are only in the commands, so these need more space if there are many.
fn preview_height(keys: &[Vec<u8>]) -> Pixels {
    px(if keys.len() > 3 { 200. } else { 84. })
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
        Ok(keys::delete(&self.keys))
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
            let old = seconds.map(keys::span_text).unwrap_or_default();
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
            return Ok(keys::expire(&self.keys, None));
        }
        match keys::parse_span(&self.time.read(cx).value()) {
            Some(seconds) => Ok(keys::expire(&self.keys, Some(seconds))),
            None => Err("Type a time from now, such as 90s, 15m, 2h, 7d or 1d 12h".into()),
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
