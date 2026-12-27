//! Dialogs that change the structure of a database, or the keys of Redis: a form, and below it
//! the statements that the form stands for. Nothing else is ever run.

use std::rc::Rc;

use gpui_kit::{
    App, Context, Div, Entity, FocusHandle, Rems, SharedString, Subscription, Window,
    assets::IconName,
    component::{
        Disableable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::{DataSource, Engine, as_script};

use crate::{
    backend::{Command, Event, SessionHandle},
    editor::SqlEditor,
    language::{self, tr},
    theme::{TEXT, dp, palette},
    widgets::{dialog_button, icon_label, plain, spinner},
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
    statements: Vec<String>,
    source: DataSource,
    workspace: Entity<Workspace>,
    session: SessionHandle,
    running: bool,
    error: Option<SharedString>,
    on_done: OnDone,
    cancel: FocusHandle,
    _form_changed: Subscription,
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
            let mut dialog = Self {
                preview: cx.new(preview),
                preview_height,
                statements: Vec::new(),
                session: backend.session(&source, window, cx, Self::on_event),
                source,
                workspace: workspace.clone(),
                running: false,
                error: None,
                on_done: Rc::new(on_done),
                cancel: cx.focus_handle(),
                _form_changed: cx.observe_in(&form, window, |dialog, _, window, cx| dialog.show_preview(window, cx)),
                form,
            };
            dialog.show_preview(window, cx);
            dialog
        });
        let this = dialog.read(cx);
        let focus = this.form.read(cx).first_field(cx).unwrap_or_else(|| this.cancel.clone());
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        window.open_dialog(cx, move |view, _, cx| {
            let (enter, escape) = (dialog.clone(), dialog.clone());
            plain(view, width, cx)
                .title(title.clone())
                .child(dialog.clone())
                .on_ok(move |_, _, cx| {
                    enter.update(cx, |dialog, cx| dialog.run(cx));
                    // It stays open until the database has answered.
                    false
                })
                .on_cancel(move |_, _, cx| escape.update(cx, |dialog, _| dialog.may_close()))
                .footer(Self::footer(&dialog, button, cx))
        });
    }

    fn footer(dialog: &Entity<Self>, button: &'static str, cx: &App) -> Div {
        let this = dialog.read(cx);
        let (cancel, run) = (dialog.clone(), dialog.clone());
        let cancel =
            dialog_button(Button::new("cancel").label(tr!("Cancel")).track_focus(&this.cancel), move |window, cx| {
                if cancel.update(cx, |dialog, _| dialog.may_close()) {
                    window.close_dialog(cx);
                }
            });
        let enabled = !this.running && !this.statements.is_empty();
        let ok = dialog_button(Button::new("ok").label(button).primary().disabled(!enabled), move |_, cx| {
            run.update(cx, |dialog, cx| dialog.run(cx));
        });
        let busy = this.running.then(|| spinner(cx));
        h_flex().justify_end().gap(dp(8.)).children(busy).child(cancel).child(ok)
    }

    /// Cancel first stops what is running. The dialog then shows what came of it.
    fn may_close(&self) -> bool {
        if self.running {
            self.session.cancel();
        }
        !self.running
    }

    fn show_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        if self.statements != statements || self.preview.read(cx).text(cx) != text {
            self.statements = statements;
            self.error = None;
            self.preview.update(cx, |preview, cx| preview.set_text(text, window, cx));
        }
        cx.notify();
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        if !self.running && !self.statements.is_empty() {
            (self.running, self.error) = (true, None);
            self.session.send(self.form.read(cx).command(self.statements.clone(), cx));
            cx.notify();
        }
    }

    fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        let Event::Applied(result) = event else { return };
        self.running = false;
        match result {
            Ok(()) => {
                window.close_dialog(cx);
                let on_done = self.on_done.clone();
                window.defer(cx, move |window, cx| on_done(window, cx));
            }
            Err(error) if self.source.engine.commits_changes_of_structure() && self.statements.len() > 1 => {
                let note = tr!(
                    "{engine} commits each statement, so those before this one have taken effect.",
                    engine = self.source.engine.label()
                );
                self.error = Some(format!("{}\n{note}", error.message).into());
                let id = self.source.id;
                self.workspace.update(cx, |workspace, cx| workspace.refresh(id, cx));
            }
            Err(error) => self.error = Some(error.message.into()),
        }
        cx.notify();
    }
}

impl<F: ChangeForm> Render for ChangeDialog<F> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let preview = div()
            .h(self.preview_height)
            .rounded(dp(6.))
            .overflow_hidden()
            .bg(colors.island)
            .child(self.preview.clone());
        let error = self.error.clone().map(|error| icon_label(IconName::CircleAlert, error, colors.danger));
        v_flex().text_size(TEXT).gap(dp(12.)).child(self.form.clone()).child(preview).children(error)
    }
}
