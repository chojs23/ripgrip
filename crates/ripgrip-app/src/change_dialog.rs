//! Dialogs that change the structure of a database, or the keys of Redis: a form, and below it
//! the statements that the form stands for. What is written there is what runs, also after the user has changed it.

use std::rc::Rc;

use gpui_kit::{
    App, Context, Div, Entity, FocusHandle, Rems, SharedString, Subscription, Window,
    assets::IconName,
    component::{
        Disableable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogId,
        h_flex, v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::{DataSource, Engine, as_script, change::commits_each};
use ripgrip_sql::split;

use crate::{
    action::Action,
    backend::{Command, Event, SessionHandle},
    editor::{Changed, SqlEditor},
    language::{self, tr},
    theme::{TEXT, dp, palette},
    widgets::{ask_to_discard, dialog_button, icon_button, icon_label, plain, small_text, spinner},
    workspace::Workspace,
};

/// What the user fills in. The dialog follows it through `cx.notify()`.
pub trait ChangeForm: Render {
    /// The SQL for what the form says now, or what is still missing.
    fn statements(&self, cx: &App) -> Result<Vec<String>, SharedString>;

    /// What runs them.
    fn command(&self, statements: Vec<String>, _: &App) -> Command {
        Command::Execute(statements)
    }

    /// Whether the user may change the SQL. A form can have something that it does not show there.
    fn is_editable(&self, _: &App) -> bool {
        true
    }

    /// Whether it would take a while to fill in the form again.
    fn has_work(&self, _: &App) -> bool {
        false
    }

    /// Where typing starts. Without it the focus is on Cancel, so that Enter alone
    /// changes nothing.
    fn first_field(&self, _: &App) -> Option<FocusHandle> {
        None
    }
}

/// How a dialog looks.
pub struct Look {
    pub title: String,
    /// On the button that runs the SQL.
    pub button: &'static str,
    pub width: Rems,
    pub preview_height: Rems,
}

type OnDone = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct ChangeDialog<F: ChangeForm> {
    form: Entity<F>,
    preview: Entity<SqlEditor>,
    preview_height: Rems,
    /// What the form stands for, and how the preview shows it.
    statements: Vec<String>,
    text: String,
    /// The statements in the preview after the user has changed it. Until they go back, the form has no say.
    edited: Option<Vec<String>>,
    source: DataSource,
    workspace: Entity<Workspace>,
    session: SessionHandle,
    running: bool,
    place: Option<DialogId>,
    error: Option<SharedString>,
    on_done: OnDone,
    cancel: FocusHandle,
    _changes: [Subscription; 2],
}

impl<F: ChangeForm> ChangeDialog<F> {
    /// `on_done` is called once the database has changed.
    pub fn open(
        look: Look,
        form: Entity<F>,
        source: DataSource,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Look { title, button, width, preview_height } = look;
        let backend = workspace.read(cx).backend.clone();
        let dialog = cx.new(|cx| {
            let preview = |cx: &mut Context<SqlEditor>| {
                SqlEditor::viewer(source.id, source.engine, workspace, window, cx).wrap_lines(window, cx)
            };
            let preview = cx.new(preview);
            let form_changed = cx.observe_in(&form, window, |dialog: &mut Self, _, window, cx| {
                dialog.show_preview(window, cx);
            });
            let typed = cx.subscribe(&preview, |dialog, _, _: &Changed, cx| dialog.follow_preview(cx));
            let mut dialog = Self {
                preview,
                preview_height,
                statements: Vec::new(),
                text: String::new(),
                edited: None,
                session: backend.session(&source, window, cx, Self::on_event),
                source,
                workspace: workspace.clone(),
                running: false,
                place: None,
                error: None,
                on_done: Rc::new(on_done),
                cancel: cx.focus_handle(),
                _changes: [form_changed, typed],
                form,
            };
            dialog.show_preview(window, cx);
            dialog
        });
        let this = dialog.read(cx);
        let focus = this.form.read(cx).first_field(cx).unwrap_or_else(|| this.cancel.clone());
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        let this = dialog.clone();
        let place = window.open_dialog(cx, move |view, _, cx| {
            let (enter, escape) = (dialog.clone(), dialog.clone());
            plain(view, width, cx)
                .title(title.clone())
                .child(dialog.clone())
                .on_ok(move |_, _, cx| {
                    enter.update(cx, |dialog, cx| dialog.run(cx));
                    // It stays open until the database has answered.
                    false
                })
                .on_cancel(move |_, window, cx| Self::may_close(&escape, window, cx))
                .footer(Self::footer(&dialog, button, cx))
        });
        this.update(cx, |dialog, _| dialog.place = Some(place));
    }

    fn footer(dialog: &Entity<Self>, button: &'static str, cx: &App) -> Div {
        let this = dialog.read(cx);
        let (cancel, run) = (dialog.clone(), dialog.clone());
        let cancel =
            dialog_button(Button::new("cancel").label(tr!("Cancel")).track_focus(&this.cancel), move |window, cx| {
                if Self::may_close(&cancel, window, cx) {
                    window.close_dialog(cx);
                }
            });
        let enabled = !this.running && !this.wanted().is_empty();
        let ok = dialog_button(Button::new("ok").label(button).primary().disabled(!enabled), move |_, cx| {
            run.update(cx, |dialog, cx| dialog.run(cx));
        });
        let busy = this.running.then(|| spinner(cx));
        h_flex().justify_end().gap(dp(8.)).children(busy).child(cancel).child(ok)
    }

    /// Cancel first stops what is running. The dialog then shows what came of it.
    fn may_close(dialog: &Entity<Self>, window: &mut Window, cx: &mut App) -> bool {
        let this = dialog.read(cx);
        if this.running {
            this.session.cancel();
            return false;
        }
        let has_work = this.edited.is_some() || this.form.read(cx).has_work(cx);
        if has_work {
            ask_to_discard(window, cx);
        }
        !has_work
    }

    /// What runs.
    fn wanted(&self) -> &[String] {
        self.edited.as_deref().unwrap_or(&self.statements)
    }

    fn follow_preview(&mut self, cx: &mut Context<Self>) {
        let (text, dialect) = (self.preview.read(cx).text(cx), self.source.engine.dialect());
        self.edited = (text != self.text)
            .then(|| split(&text, dialect).into_iter().map(|statement| text[statement.range].to_owned()).collect());
        self.error = None;
        cx.notify();
    }

    /// Goes back to what the form stands for.
    fn revert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edited = None;
        self.text.clear();
        self.show_preview(window, cx);
    }

    fn show_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.edited.is_some() {
            return;
        }
        let is_redis = self.source.engine == Engine::Redis;
        let (statements, text) = match self.form.read(cx).statements(cx) {
            Ok(commands) if is_redis => (commands.clone(), commands.join("\n")),
            Ok(statements) => {
                let text = as_script(self.source.engine, &statements);
                (statements, text.trim_end().to_owned())
            }
            Err(missing) => {
                let sign = match self.source.engine {
                    Engine::Redis => "#",
                    Engine::MongoDb => "//",
                    _ => "--",
                };
                (Vec::new(), format!("{sign} {}", language::message(&missing)))
            }
        };
        // Drawing the form also lands here, and setting the same text would scroll it back.
        if self.statements != statements || self.text != text {
            let can_edit = !is_redis && !statements.is_empty() && self.form.read(cx).is_editable(cx);
            (self.statements, self.text, self.error) = (statements, text.clone(), None);
            self.preview.update(cx, |preview, cx| {
                preview.set_text(text, window, cx);
                preview.set_read_only(!can_edit, cx);
            });
        }
        cx.notify();
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        if !self.running && !self.wanted().is_empty() {
            (self.running, self.error) = (true, None);
            self.session.send(match &self.edited {
                Some(edited) => Command::Execute(edited.clone()),
                None => self.form.read(cx).command(self.statements.clone(), cx),
            });
            cx.notify();
        }
    }

    fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        let Event::Applied(result) = event else { return };
        self.running = false;
        match result {
            Ok(()) => {
                // Another dialog can have opened above it meanwhile.
                if let Some(place) = self.place {
                    window.close_dialog_by_id(place, cx);
                }
                let on_done = self.on_done.clone();
                window.defer(cx, move |window, cx| on_done(window, cx));
            }
            Err(error) if self.wanted().len() > 1 && commits_each(self.source.engine, self.wanted()) => {
                let note = tr!("The statements before this one have taken effect.");
                self.error = Some(format!("{}\n{note}", error.message).into());
                let id = self.source.id;
                self.workspace.update(cx, |workspace, cx| workspace.refresh(id, cx));
            }
            Err(error) => self.error = Some(error.message.into()),
        }
        cx.notify();
    }
}

impl<F: ChangeForm> ChangeDialog<F> {
    fn open_in_console(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let action = Action::NewQuery { source: self.source.id, sql: self.preview.read(cx).text(cx) };
        window.close_dialog(cx);
        self.workspace.update(cx, |_, cx| cx.emit(action));
    }

    /// What can be done with the SQL of the preview.
    fn preview_bar(&self, cx: &mut Context<Self>) -> Div {
        let (is_edited, is_shown) = (self.edited.is_some(), self.form.read(cx).is_editable(cx));
        let revert = icon_button(IconName::Undo2, tr!("Revert Changes"), !self.running, cx)
            .on_click(cx.listener(|dialog, _, window, cx| dialog.revert(window, cx)));
        let can_open = !self.running && !self.wanted().is_empty();
        let open = icon_button(IconName::SquareTerminal, tr!("Open in Console"), can_open, cx)
            .on_click(cx.listener(|dialog, _, window, cx| dialog.open_in_console(window, cx)));
        h_flex()
            .h(dp(26.))
            .gap(dp(4.))
            .child(small_text(tr!("Preview"), palette(cx).text_muted))
            .child(div().flex_1())
            .when(is_edited, |bar| bar.child(revert))
            .when(is_shown, |bar| bar.child(open))
    }
}

impl<F: ChangeForm> Render for ChangeDialog<F> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let preview = div()
            .h(self.preview_height)
            .rounded(dp(6.))
            .overflow_hidden()
            .bg(colors.surface)
            .child(self.preview.clone());
        let error = self.error.clone().map(|error| icon_label(IconName::CircleAlert, error, colors.danger));
        // It does not know what the user has written into the preview.
        let cover = self.edited.is_some().then(|| div().absolute().inset_0().occlude().bg(colors.popup.opacity(0.6)));
        let form = div().relative().child(self.form.clone()).children(cover);
        let preview = v_flex().gap(dp(2.)).child(self.preview_bar(cx)).child(preview);
        v_flex().text_size(TEXT).gap(dp(12.)).child(form).child(preview).children(error)
    }
}
