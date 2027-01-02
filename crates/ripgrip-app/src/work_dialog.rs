//! Dialogs that start long work: a form, then a number that counts up, and a way to stop. The
//! work can also go on without its dialog. The status bar then shows it.

use std::{
    collections::VecDeque,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use gpui_kit::{
    App, Context, Div, Entity, FocusHandle, Rems, SharedString, Subscription, Window,
    assets::IconName,
    component::{
        Disableable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogId,
        h_flex, v_flex,
    },
    prelude::*,
};
use ripgrip_db::{DataSource, ErrorKind, Outcome};

use crate::{
    action::Action,
    backend::{Backend, Command, Event, SessionHandle, Work},
    language::{self, counted, tr},
    tasks::{LongTask, Origin, Tasks},
    theme::{TEXT, dp, palette},
    widgets::{dialog_button, icon_label, plain, small_text, spinner},
    workspace::Workspace,
};

/// What the user fills in. The dialog follows it through `cx.notify()`.
pub trait WorkForm: Render {
    /// What to do and where, or `None` while something is missing.
    fn work(&self, cx: &App) -> Option<(DataSource, Work)>;

    /// The same for a form that can have several places. They get their work one after the other.
    fn all_work(&self, cx: &App) -> Vec<(DataSource, Work)> {
        Vec::from_iter(self.work(cx))
    }

    /// In place of that in [`Words`], if it depends on what the user fills in.
    fn title(&self) -> Option<String> {
        None
    }
}

/// The words of a dialog.
pub struct Words {
    pub title: String,
    /// On the button that starts the work.
    pub button: &'static str,
    /// What is counted.
    pub noun: &'static str,
    /// What is left after the work was stopped or has failed. Empty if the error says it.
    pub undone: &'static str,
}

/// Work that was done as a whole. The form may show something else by now.
pub struct Done {
    pub source: DataSource,
    pub work: Arc<Work>,
    pub outcome: Outcome,
}

type OnDone = Rc<dyn Fn(Vec<Done>, &mut Window, &mut App)>;

pub struct WorkDialog<F: WorkForm> {
    form: Entity<F>,
    words: Words,
    workspace: Entity<Workspace>,
    backend: Backend,
    session: Option<SessionHandle>,
    started: Option<(DataSource, Arc<Work>)>,
    waiting: VecDeque<(DataSource, Work)>,
    /// What was done since the user has started it.
    done: Vec<Done>,
    running: Option<Running>,
    /// Tells the work that runs now to stop. Each time, it is a new one.
    stop: Arc<AtomicBool>,
    /// The dialog is closed, and the work goes on.
    in_background: bool,
    place: Option<DialogId>,
    error: Option<SharedString>,
    on_done: OnDone,
    cancel: FocusHandle,
    _form_changed: Subscription,
}

struct Running {
    /// The number so far.
    count: usize,
    task: Entity<LongTask>,
}

impl<F: WorkForm> WorkDialog<F> {
    /// `on_done` is called once all of the work is done. `focus` is where typing starts.
    pub fn open(
        words: Words,
        width: Rems,
        (form, focus): (Entity<F>, Option<FocusHandle>),
        workspace: &Entity<Workspace>,
        on_done: impl Fn(Done, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let on_done = move |all: Vec<Done>, window: &mut Window, cx: &mut App| {
            all.into_iter().for_each(|done| on_done(done, window, cx));
        };
        Self::open_for_all(words, width, (form, focus), workspace, on_done, window, cx);
    }

    /// For a form with [several places](WorkForm::all_work).
    pub fn open_for_all(
        words: Words,
        width: Rems,
        (form, focus): (Entity<F>, Option<FocusHandle>),
        workspace: &Entity<Workspace>,
        on_done: impl Fn(Vec<Done>, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let backend = workspace.read(cx).backend.clone();
        let dialog = cx.new(|cx| Self {
            words,
            workspace: workspace.clone(),
            backend,
            session: None,
            started: None,
            waiting: VecDeque::new(),
            done: Vec::new(),
            running: None,
            stop: Arc::default(),
            in_background: false,
            place: None,
            error: None,
            on_done: Rc::new(on_done),
            cancel: cx.focus_handle(),
            _form_changed: cx.observe(&form, |_, _, cx| cx.notify()),
            form,
        });
        let focus = focus.unwrap_or_else(|| dialog.read(cx).cancel.clone());
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        let this = dialog.clone();
        let place = window.open_dialog(cx, move |view, _, cx| {
            let (enter, escape) = (dialog.clone(), dialog.clone());
            plain(view, width, cx)
                .title(dialog.read(cx).title(cx))
                .child(dialog.clone())
                .on_ok(move |_, window, cx| {
                    enter.update(cx, |dialog, cx| dialog.run(window, cx));
                    false
                })
                .on_cancel(move |_, _, cx| escape.update(cx, |dialog, cx| dialog.may_close(cx)))
                .footer(Self::footer(&dialog, cx))
        });
        this.update(cx, |dialog, _| dialog.place = Some(place));
    }

    fn title(&self, cx: &App) -> String {
        self.form.read(cx).title().unwrap_or_else(|| self.words.title.clone())
    }

    fn footer(dialog: &Entity<Self>, cx: &App) -> Div {
        let this = dialog.read(cx);
        let (cancel, run) = (dialog.clone(), dialog.clone());
        let cancel =
            dialog_button(Button::new("cancel").label(tr!("Cancel")).track_focus(&this.cancel), move |window, cx| {
                if cancel.update(cx, |dialog, cx| dialog.may_close(cx)) {
                    window.close_dialog(cx);
                }
            });
        let ok = match this.running {
            Some(_) => {
                let button = Button::new("background").label(tr!("Run in Background"));
                dialog_button(button, move |window, cx| run.update(cx, |dialog, cx| dialog.leave(window, cx)))
            }
            None => {
                let is_ready = !this.form.read(cx).all_work(cx).is_empty();
                let button = Button::new("ok").label(this.words.button).primary().disabled(!is_ready);
                dialog_button(button, move |window, cx| run.update(cx, |dialog, cx| dialog.run(window, cx)))
            }
        };
        let progress = this.running.as_ref().map(|running| {
            let stopping = this.stop.load(Ordering::Relaxed);
            let text = if stopping { tr!("Stopping…").into() } else { this.progress(running.count) };
            h_flex().gap(dp(8.)).child(spinner(cx)).child(small_text(text, palette(cx).text_muted))
        });
        h_flex().justify_end().gap(dp(8.)).children(progress).child(cancel).child(ok)
    }

    /// How far it is. With several places, it also says which one it is.
    fn progress(&self, count: usize) -> String {
        let text = counted(count, self.words.noun);
        let (done, all) = (self.done.len(), self.done.len() + 1 + self.waiting.len());
        match &self.started {
            Some((source, _)) if all > 1 => format!("{} ({}/{all}): {text}", source.title(), done + 1),
            _ => text,
        }
    }

    /// Cancel first stops the work. The dialog then says what is left of it.
    fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(Running { task, .. }) = &self.running {
            let task = task.clone();
            // It calls this dialog.
            cx.defer(move |cx| LongTask::stop(&task, cx));
        }
        self.running.is_none()
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(session) = &self.session {
            session.cancel();
        }
        cx.notify();
    }

    /// Closes the dialog without stopping the work.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.running.is_some() && !self.in_background {
            self.in_background = true;
            Tasks::keep(cx.entity().into_any(), cx);
            window.close_dialog(cx);
        }
    }

    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.running.is_some() {
            return;
        }
        self.waiting = self.form.read(cx).all_work(cx).into();
        if self.waiting.is_empty() {
            return;
        }
        let dialog = cx.weak_entity();
        let stop = move |cx: &mut App| {
            let _ = dialog.update(cx, |dialog, cx| dialog.stop(cx));
        };
        let origin = Origin::Dialog(window.window_handle());
        let task = LongTask::start(self.title(cx), origin, stop, cx);
        (self.running, self.error) = (Some(Running { count: 0, task }), None);
        self.stop = Arc::default();
        self.done.clear();
        self.start_next(window, cx);
    }

    fn start_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((source, work)) = self.waiting.pop_front() else { return };
        let session = self.backend.session(&source, window, cx, Self::on_event);
        let work = Arc::new(work);
        session.send(Command::Work { work: work.clone(), stop: self.stop.clone() });
        self.started = Some((source, work));
        self.session = Some(session);
        cx.notify();
    }

    fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Progress(count) => {
                if let Some(running) = &mut self.running {
                    running.count = count;
                    let task = running.task.clone();
                    LongTask::set_progress(&task, self.progress(count), cx);
                }
            }
            Event::WorkDone(mut result) => {
                // The next place can be better, and at the end the user reads about all of them.
                if let Err(error) = &result
                    && error.kind != ErrorKind::Cancelled
                    && self.started.as_ref().is_some_and(|(_, work)| work.goes_on())
                    && self.done.len() + self.waiting.len() > 0
                {
                    result = Ok(Outcome { count: 0, warning: Some(error.message.clone()) });
                }
                if !self.waiting.is_empty()
                    && let Ok(outcome) = result
                {
                    let done = self.started.take().map(|(source, work)| Done { source, work, outcome });
                    self.done.extend(done);
                    return self.start_next(window, cx);
                }
                if let Some(Running { task, .. }) = self.running.take() {
                    LongTask::end(&task, result.as_ref().err().map(|error| error.message.as_str()), cx);
                }
                let undone = self.words.undone;
                match result {
                    Ok(outcome) => {
                        // Another dialog can have opened above it meanwhile.
                        if let Some(place) = self.place.filter(|_| !self.in_background) {
                            window.close_dialog_by_id(place, cx);
                        }
                        let last = self.started.take().map(|(source, work)| Done { source, work, outcome });
                        self.done.extend(last);
                        let (on_done, done) = (self.on_done.clone(), std::mem::take(&mut self.done));
                        window.defer(cx, move |window, cx| on_done(done, window, cx));
                    }
                    Err(error) => {
                        let text = match error.kind {
                            ErrorKind::Cancelled if !undone.is_empty() => tr!("Stopped. {result}", result = undone),
                            kind if kind == ErrorKind::Partial || undone.is_empty() => {
                                language::message(&error.message).into_owned()
                            }
                            _ => format!("{undone} {}", language::message(&error.message)),
                        };
                        let text = match &self.started {
                            Some((source, _)) if self.done.len() + self.waiting.len() > 0 => {
                                format!("{}: {text}", source.title())
                            }
                            _ => text,
                        };
                        let names = self.done.iter().map(|done| done.source.title()).collect::<Vec<_>>().join(", ");
                        let text = match names.is_empty() {
                            true => text,
                            false => format!("{text}\n{}", tr!("Finished before that: {names}", names)),
                        };
                        self.waiting.clear();
                        if self.in_background {
                            let text = format!("{}: {text}", self.title(cx));
                            self.workspace.update(cx, |_, cx| cx.emit(Action::error(text)));
                        } else {
                            self.error = Some(text.into());
                        }
                        let failed = self.started.take().filter(|(_, work)| work.leaves_parts());
                        let done = std::mem::take(&mut self.done).into_iter().map(|done| done.source);
                        for source in done.chain(failed.map(|(source, _)| source)) {
                            self.workspace.update(cx, |workspace, cx| workspace.refresh(source.id, cx));
                        }
                    }
                }
                Tasks::release(cx.entity_id(), cx);
            }
            _ => {}
        }
        cx.notify();
    }
}

impl<F: WorkForm> Render for WorkDialog<F> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let danger = palette(cx).danger;
        let error = self.error.clone().map(|error| icon_label(IconName::CircleAlert, error, danger));
        v_flex().text_size(TEXT).gap(dp(12.)).child(self.form.clone()).children(error)
    }
}
