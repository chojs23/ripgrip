//! Puts what the user has set into effect.

use gpui_kit::{App, Global, px};
use rdg_db::Settings;

use crate::{keys, theme};

struct Current(Settings);

impl Global for Current {}

pub fn settings(cx: &App) -> &Settings {
    &cx.global::<Current>().0
}

pub fn apply(settings: Settings, cx: &mut App) {
    theme::set_code_text(px(settings.code_size as f32), cx);
    keys::apply(&settings.shortcuts, cx);
    cx.set_global(Current(settings));
}

/// The key of a command, as a person reads it.
pub fn shortcut(id: &str, cx: &App) -> Option<String> {
    let command = keys::commands(cx).iter().find(|command| command.id == id)?;
    keys::label_of(command, &settings(cx).shortcuts, cx)
}

/// Runs `then` after every change.
pub fn on_change(cx: &mut App, then: impl Fn(&mut App) + 'static) {
    cx.observe_global::<Current>(then).detach();
}
