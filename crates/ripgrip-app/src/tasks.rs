//! Everything that takes long, in all windows: imports, queries, exports. The status bar lists
//! it, so that the user can go on with something else and still stop it. The system tells them
//! about its end while they are in another app.

use std::time::{Duration, Instant};

use gpui_kit::{AnyEntity, AnyWindowHandle, App, Entity, EntityId, Global, SharedString, WeakEntity, prelude::*};
use gpui_kit::{SystemNotification, SystemNotificationResponse};

use crate::{language::tr, settings::settings};

/// Most queries are done before anybody could read that they run.
const SHOWN_AFTER: Duration = Duration::from_secs(1);
/// How often the times are updated.
const TICK: Duration = Duration::from_secs(1);

/// Something that runs. Whoever has started it keeps it, so it leaves the list together with a
/// tab that the user closes.
pub struct LongTask {
    pub title: SharedString,
    /// How far it is, if it counts anything.
    pub progress: Option<SharedString>,
    pub started: Instant,
    pub is_stopping: bool,
    pub origin: Origin,
    stop: Box<dyn Fn(&mut App)>,
}

/// Where the user has started it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Tab(EntityId),
    /// A dialog of this window. The work ends together with the window.
    Dialog(AnyWindowHandle),
    /// The app itself has started it.
    App,
}

impl Origin {
    /// Names it for the system.
    pub fn tag(self) -> SharedString {
        format!("{self:?}").into()
    }
}

#[derive(Default)]
pub struct Tasks {
    list: Vec<WeakEntity<LongTask>>,
    is_ticking: bool,
    /// Dialogs that are closed, but still have work to finish.
    in_background: Vec<AnyEntity>,
    /// Where each notification of the system leads to, by its tag.
    told: Vec<(SharedString, Origin)>,
}

impl Global for Tasks {}

impl LongTask {
    pub fn start(
        title: impl Into<SharedString>,
        origin: Origin,
        stop: impl Fn(&mut App) + 'static,
        cx: &mut App,
    ) -> Entity<Self> {
        let (title, stop) = (title.into(), Box::new(stop));
        let task =
            cx.new(|_| Self { title, progress: None, started: Instant::now(), is_stopping: false, origin, stop });
        let tasks = cx.default_global::<Tasks>();
        tasks.list.push(task.downgrade());
        if !std::mem::replace(&mut tasks.is_ticking, true) {
            Tasks::tick(cx);
        }
        task
    }

    pub fn set_progress(task: &Entity<Self>, progress: String, cx: &mut App) {
        task.update(cx, |task, _| task.progress = Some(progress.into()));
        cx.default_global::<Tasks>();
    }

    pub fn stop(task: &Entity<Self>, cx: &mut App) {
        // Only once, as a second cancel could hit the rollback.
        if !task.update(cx, |task, _| std::mem::replace(&mut task.is_stopping, true)) {
            // It may change the task, which is why it is not called from inside of it.
            let stop = task.update(cx, |task, _| std::mem::replace(&mut task.stop, Box::new(|_| ())));
            stop(cx);
        }
        cx.default_global::<Tasks>();
    }

    /// `error` is why it has failed.
    pub fn end(task: &Entity<Self>, error: Option<&str>, cx: &mut App) {
        let id = task.entity_id();
        let LongTask { title, started, is_stopping, origin, .. } = task.read(cx);
        let (title, origin, took) = (title.clone(), *origin, started.elapsed());
        let is_long = settings(cx).tell_after.is_some_and(|seconds| took >= Duration::from_secs(seconds.into()));
        let is_told = is_long && !is_stopping && cx.active_window().is_none();
        let tasks = cx.default_global::<Tasks>();
        tasks.list.retain(|other| other.entity_id() != id);
        if is_told {
            let body = match error {
                Some(error) => tr!("Failed after {time}: {error}", time = duration(took), error),
                None => tr!("Done after {time}", time = duration(took)),
            };
            Tasks::tell(title, body.into(), origin, cx);
        }
    }
}

impl Tasks {
    /// What runs for long enough to be worth a look, the oldest first.
    pub fn shown(cx: &App) -> Vec<Entity<LongTask>> {
        Self::all(cx).filter(|task| task.read(cx).started.elapsed() >= SHOWN_AFTER).collect()
    }

    /// What the end of a window would end too.
    pub fn of_window(window: AnyWindowHandle, cx: &App) -> Vec<Entity<LongTask>> {
        Self::all(cx).filter(|task| task.read(cx).origin == Origin::Dialog(window)).collect()
    }

    fn all(cx: &App) -> impl Iterator<Item = Entity<LongTask>> {
        cx.try_global::<Self>().into_iter().flat_map(|tasks| &tasks.list).filter_map(WeakEntity::upgrade)
    }

    /// Lets the work of a dialog go on without it, until [`Self::release`].
    pub fn keep(dialog: AnyEntity, cx: &mut App) {
        cx.default_global::<Self>().in_background.push(dialog);
    }

    pub fn release(dialog: EntityId, cx: &mut App) {
        cx.default_global::<Self>().in_background.retain(|kept| kept.entity_id() != dialog);
    }

    /// Lets the system say something. A click on it leads to the origin.
    pub fn tell(title: SharedString, body: SharedString, origin: Origin, cx: &mut App) {
        // The next one from the same place takes the place of this one.
        let (tag, told) = (origin.tag(), &mut cx.default_global::<Self>().told);
        told.retain(|(other, _)| *other != tag);
        told.push((tag.clone(), origin));
        cx.show_system_notification(SystemNotification { tag, title, body, actions: Vec::new() });
    }

    /// Where a notification of the system leads to.
    pub fn told(response: &SystemNotificationResponse, cx: &mut App) -> Option<Origin> {
        let told = &mut cx.default_global::<Self>().told;
        let index = told.iter().position(|(tag, _)| *tag == response.tag)?;
        Some(told.remove(index).1)
    }

    /// Draws the list again from time to time, for as long as there is one.
    fn tick(cx: &mut App) {
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let is_over = cx.update(|cx| {
                    let tasks = cx.default_global::<Self>();
                    tasks.list.retain(|task| task.upgrade().is_some());
                    tasks.is_ticking = !tasks.list.is_empty();
                    !tasks.is_ticking
                });
                if is_over {
                    break;
                }
            }
        })
        .detach();
    }
}

/// The same as [`duration`], but exact for what takes less than a minute, such as `445 ms` or
/// `1 s 234 ms`.
pub fn time_taken(time: Duration) -> String {
    let ms = time.subsec_millis();
    match time.as_secs() {
        0 => tr!("{ms} ms", ms),
        seconds @ 1..60 => tr!("{seconds} s {ms} ms", seconds, ms),
        _ => duration(time),
    }
}

/// How long something has taken, such as `1 min 12 s`.
pub fn duration(time: Duration) -> String {
    match time.as_secs() {
        seconds @ 0..60 => tr!("{seconds} s", seconds),
        seconds @ 60..3600 => tr!("{minutes} min {seconds} s", minutes = seconds / 60, seconds = seconds % 60),
        seconds => tr!("{hours} h {minutes} min", hours = seconds / 3600, minutes = seconds / 60 % 60),
    }
}
