//! Puts what the user has set into effect.

use gpui_kit::{App, Context, Entity, Global, Subscription, Window, component::input::InputState};
use ripgrip_db::{Result, Settings};

use crate::{keys, language, theme, workspace::Workspace};

struct Current(Settings);

impl Global for Current {}

pub fn settings(cx: &App) -> &Settings {
    &cx.global::<Current>().0
}

pub fn apply(settings: Settings, cx: &mut App) {
    language::apply(settings.language);
    theme::apply(&settings, cx);
    keys::apply(&settings, cx);
    cx.set_global(Current(settings));
}

/// Changes a setting and saves it. It is in effect even if it cannot be saved.
pub fn change(workspace: &Entity<Workspace>, cx: &mut App, change: impl FnOnce(&mut Settings)) -> Result<()> {
    let mut changed = settings(cx).clone();
    change(&mut changed);
    let saved = workspace.read(cx).store.save_settings(&changed);
    apply(changed, cx);
    saved
}

/// The first key of a command, as a person reads it.
pub fn shortcut(id: &str, cx: &App) -> Option<String> {
    let command = keys::commands(cx).iter().find(|command| command.id == id)?;
    keys::keys_of(command, settings(cx), cx).first().map(|key| keys::label(key, cx))
}

/// Runs `then` after every change.
pub fn on_change(cx: &mut App, then: impl Fn(&mut App) + 'static) {
    cx.observe_global::<Current>(then).detach();
}

/// Keeps the hint of an empty field in the language of the user.
pub fn hint(field: &Entity<InputState>, text: fn() -> &'static str, window: &mut Window, cx: &mut App) {
    field.update(cx, |field, cx| {
        field.set_placeholder(text(), window, cx);
        cx.observe_global_in::<Current>(window, move |field, window, cx| field.set_placeholder(text(), window, cx))
            .detach();
    });
}

/// Runs `then` after every change, for as long as the subscription is kept.
pub fn observe<T: 'static>(cx: &mut Context<T>, then: impl FnMut(&mut T, &mut Context<T>) + 'static) -> Subscription {
    cx.observe_global::<Current>(then)
}
