//! Dialogs that start long work: a form, then a number that counts up, and a way to stop.

use std::{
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
        h_flex, v_flex,
    },
    prelude::*,
};
use rdg_db::{DataSource, ErrorKind, Outcome};

use crate::{
    backend::{Backend, Command, Event, SessionHandle, Work},
    language::{self, counted, tr},
    theme::{TEXT, dp, palette},
    widgets::{dialog_button, icon_label, plain, small_text, spinner},
    workspace::Workspace,
};

/// What the user fills in. The dialog follows it through `cx.notify()`.
pub trait WorkForm: Render {
    /// What to do and where, or `None` while something is missing.
    fn work(&self, cx: &App) -> Option<(DataSource, Work)>;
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

type OnDone = Rc<dyn Fn(Done, &mut Window, &mut App)>;

pub struct WorkDialog<F: WorkForm> {
    form: Entity<F>,
    words: Words,
    workspace: Entity<Workspace>,
    backend: Backend,
    session: Option<SessionHandle>,
    started: Option<(DataSource, Arc<Work>)>,
    /// The number so far.
    running: Option<usize>,
    /// Tells the work that runs now to stop. Each time, it is a new one.
    stop: Arc<AtomicBool>,
    error: Option<SharedString>,
    on_done: OnDone,
    cancel: FocusHandle,
    _form_changed: Subscription,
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
        let backend = workspace.read(cx).backend.clone();
        let dialog = cx.new(|cx| Self {
            words,
            workspace: workspace.clone(),
            backend,
            session: None,
            started: None,
            running: None,
            stop: Arc::default(),
            error: None,
            on_done: Rc::new(on_done),
            cancel: cx.focus_handle(),
            _form_changed: cx.observe(&form, |_, _, cx| cx.notify()),
            form,
        });
        let focus = focus.unwrap_or_else(|| dialog.read(cx).cancel.clone());
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        window.open_dialog(cx, move |view, _, cx| {
            let (enter, escape) = (dialog.clone(), dialog.clone());
            plain(view, width, cx)
                .title(dialog.read(cx).words.title.clone())
                .child(dialog.clone())
                .on_ok(move |_, window, cx| {
                    enter.update(cx, |dialog, cx| dialog.run(window, cx));
                    false
                })
                .on_cancel(move |_, _, cx| escape.update(cx, |dialog, cx| dialog.may_close(cx)))
                .footer(Self::footer(&dialog, cx))
        });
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
        let enabled = this.running.is_none() && this.form.read(cx).work(cx).is_some();
        let ok = Button::new("ok").label(this.words.button).primary().disabled(!enabled);
        let ok = dialog_button(ok, move |window, cx| run.update(cx, |dialog, cx| dialog.run(window, cx)));
        let progress = this.running.map(|count| {
            let stopping = this.stop.load(Ordering::Relaxed);
            let text = if stopping { tr!("Stopping…").into() } else { counted(count, this.words.noun) };
            h_flex().gap(dp(8.)).child(spinner(cx)).child(small_text(text, palette(cx).text_muted))
        });
        h_flex().justify_end().gap(dp(8.)).children(progress).child(cancel).child(ok)
    }

    /// Cancel first stops the work. The dialog then says what is left of it.
    fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.running.is_some() {
            // Only once, as a second cancel could hit the rollback.
            if !self.stop.swap(true, Ordering::Relaxed)
                && let Some(session) = &self.session
            {
                session.cancel();
            }
            cx.notify();
        }
        self.running.is_none()
    }

    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.running.is_some() {
            return;
        }
        let Some((source, work)) = self.form.read(cx).work(cx) else { return };
        (self.running, self.error) = (Some(0), None);
        self.stop = Arc::default();
        let session = self.backend.session(&source, window, cx, Self::on_event);
        let work = Arc::new(work);
        session.send(Command::Work { work: work.clone(), stop: self.stop.clone() });
        self.started = Some((source, work));
        self.session = Some(session);
        cx.notify();
    }

    fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Progress(count) => self.running = Some(count),
            Event::WorkDone(result) => {
                self.running = None;
                let undone = self.words.undone;
                match result {
                    Ok(outcome) => {
                        window.close_dialog(cx);
                        if let Some((source, work)) = self.started.take() {
                            let on_done = self.on_done.clone();
                            window.defer(cx, move |window, cx| on_done(Done { source, work, outcome }, window, cx));
                        }
                    }
                    Err(error) => {
                        self.error = Some(match error.kind {
                            _ if undone.is_empty() => error.message.into(),
                            ErrorKind::Cancelled => tr!("Stopped. {result}", result = undone).into(),
                            _ => format!("{undone} {}", language::message(&error.message)).into(),
                        });
                        if let Some((source, work)) = self.started.take()
                            && work.leaves_parts()
                        {
                            self.workspace.update(cx, |workspace, cx| workspace.refresh(source.id, cx));
                        }
                    }
                }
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
