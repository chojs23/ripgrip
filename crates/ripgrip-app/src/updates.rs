//! Tells the user about a newer version of the app, and brings it.

use std::time::Duration;

use gpui_kit::{
    Action, AnyElement, App, Entity, Global, SharedString, Task,
    component::{
        button::{Button, ButtonVariants as _},
        h_flex,
    },
    prelude::*,
};
use ripgrip_db::{
    ErrorKind, NewVersions,
    update::{Channel, Place, Ready, Update},
};
use tokio::sync::watch;

use crate::{
    about,
    action::size_text,
    app::{CheckForUpdates, RestartToUpdate},
    backend::Backend,
    language::{self, tr},
    settings::settings,
    theme::{dp, palette},
    widgets::{small_text, spinner},
    workspace::Workspace,
};

/// Opening the tabs of the last time comes first.
const FIRST_LOOK: Duration = Duration::from_secs(10);
const BETWEEN_LOOKS: Duration = Duration::from_secs(24 * 60 * 60);

pub struct Updates {
    backend: Backend,
    channel: Channel,
    /// What an update replaces. `None` if the user has to install it.
    place: Option<Place>,
    state: State,
    /// Dropping it stops the check or the download.
    _work: Option<Task<()>>,
}

#[derive(Debug, Clone, Default)]
pub enum State {
    /// Nobody has asked yet.
    #[default]
    Unknown,
    Checking,
    Newest,
    Found(Update),
    /// How many bytes are here already.
    Loading(Update, u64),
    /// It is installed when the app ends.
    Ready(Update, Ready),
    Failed(String),
}

impl Global for Updates {}

impl Updates {
    /// Looks for new versions from time to time, if the user wants that.
    pub fn follow(workspace: &Entity<Workspace>, cx: &mut App) {
        let (backend, place) = (workspace.read(cx).backend.clone(), Place::current());
        if let Some(place) = place.clone() {
            // The version before this one is still there after an update.
            cx.background_spawn(async move { place.tidy() }).detach();
        }
        cx.set_global(Self { backend, channel: Channel::official(), place, state: State::Unknown, _work: None });
        cx.on_app_quit(|cx| {
            if let State::Ready(_, ready) = Self::state(cx)
                && let Err(error) = ready.install(false)
            {
                log::error!("{error}");
            }
            async {}
        })
        .detach();
        // One that somebody has built from the source is not a release.
        if !about::is_package() {
            return;
        }
        cx.spawn(async move |cx| {
            cx.background_executor().timer(FIRST_LOOK).await;
            loop {
                cx.update(|cx| {
                    if settings(cx).new_versions != NewVersions::Ignore {
                        Self::check(false, cx);
                    }
                });
                cx.background_executor().timer(BETWEEN_LOOKS).await;
            }
        })
        .detach();
    }

    /// Takes the releases of a test.
    #[cfg(all(test, unix))]
    pub fn use_releases(channel: Channel, place: Place, cx: &mut App) {
        let updates = cx.global_mut::<Self>();
        (updates.channel, updates.place) = (channel, Some(place));
    }

    pub fn state(cx: &App) -> State {
        cx.try_global::<Self>().map(|updates| updates.state.clone()).unwrap_or_default()
    }

    fn set(state: State, cx: &mut App) {
        cx.global_mut::<Self>().state = state;
    }

    /// Looks for a new version, unless one is on its way already. Only the user hears why that did not work.
    pub fn check(by_user: bool, cx: &mut App) {
        let updates = cx.global::<Self>();
        if matches!(updates.state, State::Checking | State::Loading(..) | State::Ready(..)) {
            return;
        }
        let asked = updates.backend.look_for_update(updates.channel.clone(), env!("CARGO_PKG_VERSION"));
        if by_user {
            Self::set(State::Checking, cx);
        }
        let work = cx.spawn(async move |cx| {
            let Ok(found) = asked.await else { return };
            cx.update(|cx| match found {
                Ok(Some(update)) => {
                    let is_wanted = settings(cx).new_versions == NewVersions::Install;
                    let can_install = Self::can_install(&update, cx);
                    Self::set(State::Found(update), cx);
                    if is_wanted && can_install {
                        Self::download(cx);
                    }
                }
                Ok(None) => Self::set(State::Newest, cx),
                Err(error) if by_user => Self::set(State::Failed(error.message), cx),
                Err(error) => log::info!("nobody knows whether there is an update: {error}"),
            });
        });
        cx.global_mut::<Self>()._work = Some(work);
    }

    fn can_install(update: &Update, cx: &App) -> bool {
        update.has_package() && cx.global::<Self>().place.is_some()
    }

    fn download(cx: &mut App) {
        let updates = cx.global::<Self>();
        let (State::Found(update), Some(place)) = (updates.state.clone(), updates.place.clone()) else { return };
        let (progress, mut loaded) = watch::channel(0);
        let done = updates.backend.download_update(update.clone(), place, progress);
        Self::set(State::Loading(update.clone(), 0), cx);
        let work = cx.spawn(async move |cx| {
            while loaded.changed().await.is_ok() {
                let bytes = *loaded.borrow_and_update();
                cx.update(|cx| Self::set(State::Loading(update.clone(), bytes), cx));
            }
            let state = match done.await {
                Ok(Ok(ready)) => State::Ready(update, ready),
                Ok(Err(error)) if error.kind == ErrorKind::Cancelled => State::Found(update),
                Ok(Err(error)) => State::Failed(error.message),
                Err(_) => return,
            };
            cx.update(|cx| Self::set(state, cx));
        });
        cx.global_mut::<Self>()._work = Some(work);
    }

    /// Starts the new version in place of this one. Everything has to be saved before. Returns whether this one ends.
    pub fn restart(cx: &mut App) -> bool {
        let State::Ready(_, ready) = Self::state(cx) else { return false };
        // Nothing is left to do when the app ends then.
        Self::set(State::Unknown, cx);
        if let Err(error) = ready.install(true) {
            Self::set(State::Failed(error.message), cx);
            return false;
        }
        match ready.restarts_from() {
            Some(path) => {
                cx.set_restart_path(path.to_owned());
                cx.restart();
            }
            None => cx.quit(),
        }
        true
    }

    /// What is known, and what the user can do about it.
    pub fn control(cx: &App) -> AnyElement {
        let colors = palette(cx);
        let button = |id: &'static str, label: &'static str| Button::new(id).label(label);
        let check = || button("check", tr!("Check Now")).on_click(|_, _, cx| Self::check(true, cx));
        let found = |update: &Update| small_text(available(update), colors.text);
        let row = h_flex().flex_none().max_w(dp(520.)).gap(dp(10.));
        let row = match Self::state(cx) {
            State::Unknown => row.child(check()),
            State::Checking => row.child(spinner(cx)),
            State::Newest => row.child(small_text(tr!("ripgrip is up to date"), colors.text_muted)).child(check()),
            State::Found(update) => {
                let page = update.page.clone();
                let notes = button("notes", tr!("Release Notes")).on_click(move |_, _, cx| cx.open_url(&page));
                let page = update.page.clone();
                let get = match Self::can_install(&update, cx) {
                    true => button("update", tr!("Update")).on_click(|_, _, cx| Self::download(cx)),
                    false => button("page", tr!("Download Page")).on_click(move |_, _, cx| cx.open_url(&page)),
                };
                // The page of the download has the notes too.
                let notes = Self::can_install(&update, cx).then_some(notes);
                row.child(found(&update)).children(notes).child(get.primary())
            }
            State::Loading(update, bytes) => {
                let loaded = tr!("{part} of {all}", part = size_text(bytes), all = size_text(update.size()));
                let stop = button("stop", tr!("Cancel")).on_click(|_, _, cx| {
                    if let State::Loading(update, _) = Self::state(cx) {
                        cx.global_mut::<Self>()._work = None;
                        Self::set(State::Found(update), cx);
                    }
                });
                row.child(spinner(cx)).child(small_text(loaded, colors.text_muted)).child(stop)
            }
            State::Ready(update, _) => {
                let restart = button("restart", tr!("Restart to Update")).primary();
                let restart = restart.on_click(|_, window, cx| window.dispatch_action(Box::new(RestartToUpdate), cx));
                row.child(found(&update)).child(restart)
            }
            State::Failed(error) => {
                let error = SharedString::from(language::message(&error).into_owned());
                row.child(small_text(error, colors.danger).min_w_0().truncate()).child(check())
            }
        };
        row.into_any_element()
    }

    /// What the status bar offers, and what that does.
    pub fn notice(cx: &App) -> Option<(String, Box<dyn Action>)> {
        match Self::state(cx) {
            State::Found(update) => Some((available(&update), Box::new(CheckForUpdates))),
            State::Ready(..) => Some((tr!("Restart to Update").to_owned(), Box::new(RestartToUpdate))),
            _ => None,
        }
    }
}

fn available(update: &Update) -> String {
    tr!("Version {version} is available", version = update.version)
}
