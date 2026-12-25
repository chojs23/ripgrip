//! Puts what the user has set into effect.

use gpui_kit::{App, Context, Entity, Global, Subscription, px};
use rdg_db::{Result, Settings};

use crate::{keys, theme, workspace::Workspace};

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

/// Changes a setting and saves it. It is in effect even if it cannot be saved.
pub fn change(workspace: &Entity<Workspace>, cx: &mut App, change: impl FnOnce(&mut Settings)) -> Result<()> {
    let mut changed = settings(cx).clone();
    change(&mut changed);
    let saved = workspace.read(cx).store.save_settings(&changed);
    apply(changed, cx);
    saved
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

/// Runs `then` after every change, for as long as the subscription is kept.
pub fn observe<T: 'static>(cx: &mut Context<T>, then: impl Fn(&mut T, &mut Context<T>) + 'static) -> Subscription {
    cx.observe_global::<Current>(then)
}
