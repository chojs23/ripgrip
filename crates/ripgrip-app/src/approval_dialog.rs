//! Shows a statement that an AI tool wants to run, and asks whether it may.

use std::time::Duration;

use gpui_kit::{
    App, Context, Div, Entity, FocusHandle, Task, Window,
    component::{
        ActiveTheme as _, Disableable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::risks::{RiskLine, Sizes};
use ripgrip_mcp::{Approval, Wish};
use tokio::sync::oneshot;

use crate::{
    app::Windows,
    backend::{Command, Event, SessionHandle},
    concerns::{Concerns, list},
    editor::SqlEditor,
    language::tr,
    logos::logo,
    tasks::{Origin, Tasks},
    theme::{TEXT, dp, palette, source_color},
    widgets::{dialog_button, plain, small_text},
    workspace::{SourceState, Workspace},
};

/// The dialog comes when nobody expects it. A click that was meant for something else must not allow anything.
const READING: Duration = Duration::from_millis(800);
/// Systems do not always let an app come to the front by itself.
const COMING: Duration = Duration::from_secs(1);
const MOST_LINES: usize = 16;
/// How often to look whether the structure is loaded, and for how long in all.
const TICK: Duration = Duration::from_millis(100);
const MOST_TICKS: usize = 50;

struct ApprovalDialog {
    wish: Wish,
    preview: Entity<SqlEditor>,
    lines: usize,
    concerns: Concerns,
    /// What the statement does to its tables. `None` while their sizes are unknown.
    warnings: Option<Vec<RiskLine>>,
    /// Asks for the sizes.
    _session: Option<SessionHandle>,
    workspace: Entity<Workspace>,
    /// Gone after the answer. Without an answer, as when the window closes, nothing runs.
    decide: Option<oneshot::Sender<bool>>,
    can_run: bool,
    /// Has the focus, so that Enter alone runs nothing.
    refuse: FocusHandle,
    _reading: Task<()>,
}

/// The answer is `None` if the user refuses. If nobody waits for it any more, the dialog goes away.
pub fn ask_for_approval(
    wish: Wish,
    mut answer: oneshot::Sender<Option<Approval>>,
    workspace: &Entity<Workspace>,
    cx: &mut App,
) {
    let Some(place) = Windows::in_front(cx) else { return };
    let (decide, decided) = oneshot::channel();
    let source = wish.source.clone();
    let opened = place.update(cx, |_, window, cx| {
        let dialog = cx.new(|cx| ApprovalDialog::new(wish, decide, workspace, window, cx));
        let focus = dialog.read(cx).refuse.clone();
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        window.open_dialog(cx, move |view, _, cx| {
            let (enter, escape) = (dialog.clone(), dialog.clone());
            let asker = dialog.read(cx).wish.asker.clone();
            plain(view, dp(640.), cx)
                .title(tr!("Allow {asker} to run this?", asker))
                .child(dialog.clone())
                .on_ok(move |_, _, cx| enter.update(cx, |dialog, _| dialog.decide(false)))
                .on_cancel(move |_, _, cx| escape.update(cx, |dialog, _| dialog.decide(false)))
                .footer(ApprovalDialog::footer(&dialog, cx))
        })
    });
    let Ok(opened) = opened else { return };
    // Only with it, the rows can be kept as they were before, to undo the statement later.
    workspace.update(cx, |workspace, cx| workspace.ensure_loaded(source.id, cx));
    if cx.active_window().is_none() {
        cx.activate(true);
    }
    let _ = place.update(cx, |_, window, _| window.activate_window());
    let calling = cx.spawn(async move |cx| {
        cx.background_executor().timer(COMING).await;
        cx.update(|cx| {
            if cx.active_window().is_none() {
                Tasks::tell(tr!("An AI tool waits for your answer").into(), "".into(), Origin::Dialog(place), cx);
            }
        });
    });
    let workspace = workspace.clone();
    cx.spawn(async move |cx| {
        let is_allowed = tokio::select! {
            is_allowed = decided => is_allowed.unwrap_or(false),
            () = answer.closed() => {
                let _ = place.update(cx, |_, window, cx| window.close_dialog_by_id(opened, cx));
                return;
            }
        };
        drop(calling);
        for _ in 0..if is_allowed { MOST_TICKS } else { 0 } {
            if !cx.update(|cx| workspace.read(cx).state(source.id).is_some_and(SourceState::is_loading)) {
                break;
            }
            cx.background_executor().timer(TICK).await;
        }
        let approval = cx.update(|cx| Approval { keeper: workspace.read(cx).keeper(&source, None, cx) });
        let _ = answer.send(is_allowed.then_some(approval));
    })
    .detach();
}

impl ApprovalDialog {
    fn new(
        wish: Wish,
        decide: oneshot::Sender<bool>,
        workspace: &Entity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let preview = cx.new(|cx| {
            let mut preview =
                SqlEditor::viewer(wish.source.id, wish.source.engine, workspace, window, cx).wrap_lines(window, cx);
            preview.set_text(wish.sql.clone(), window, cx);
            preview
        });
        let reading = cx.spawn(async move |dialog, cx| {
            cx.background_executor().timer(READING).await;
            let _ = dialog.update(cx, |dialog, cx| {
                // Nobody may allow this before the warnings are there. A slow server is no reason to leave them out.
                if dialog.warnings.is_none() {
                    dialog.warnings = Some(dialog.concerns.lines(&Sizes::default()));
                }
                dialog.can_run = true;
                cx.notify();
            });
        });
        let catalog = workspace.read(cx).shared_catalog(wish.source.id);
        let concerns = Concerns::new([wish.sql.as_str()].into_iter(), &wish.source, catalog.as_deref());
        let tables = concerns.tables();
        let session = (!tables.is_empty()).then(|| {
            let backend = workspace.read(cx).backend.clone();
            let session = backend.session(&wish.source, window, cx, Self::on_event);
            session.send(Command::Weigh(tables));
            session
        });
        Self {
            preview,
            lines: wish.sql.lines().count(),
            warnings: session.is_none().then(|| concerns.lines(&Sizes::default())),
            concerns,
            _session: session,
            workspace: workspace.clone(),
            wish,
            decide: Some(decide),
            can_run: false,
            refuse: cx.focus_handle(),
            _reading: reading,
        }
    }

    fn on_event(&mut self, event: Event, _: &mut Window, cx: &mut Context<Self>) {
        if let Event::Weighed(sizes) = event {
            self.warnings = Some(self.concerns.lines(&sizes.unwrap_or_default()));
            cx.notify();
        }
    }

    /// Returns true, as the dialog can close then.
    fn decide(&mut self, is_allowed: bool) -> bool {
        if let Some(decide) = self.decide.take() {
            let _ = decide.send(is_allowed);
        }
        true
    }

    fn footer(dialog: &Entity<Self>, cx: &App) -> Div {
        let this = dialog.read(cx);
        let button = |button: Button, is_allowed: bool| {
            let dialog = dialog.clone();
            dialog_button(button, move |window, cx| {
                dialog.update(cx, |dialog, _| dialog.decide(is_allowed));
                window.close_dialog(cx);
            })
        };
        let refuse = button(Button::new("refuse").label(tr!("Refuse")).track_focus(&this.refuse), false);
        let run = button(Button::new("run").label(tr!("Run")).primary().disabled(!this.can_run), true);
        h_flex().justify_end().gap(dp(8.)).child(refuse).child(run)
    }
}

impl Render for ApprovalDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (colors, source) = (palette(cx), &self.wish.source);
        let is_mariadb = self.workspace.read(cx).is_mariadb(source.root());
        let (icon, color) = logo(source.engine, is_mariadb, cx.theme().is_dark());
        let mark = source.color.map(|color| div().size(dp(8.)).rounded_full().bg(source_color(color)));
        // A statement can hide something below what is in sight.
        let count =
            (self.lines > MOST_LINES).then(|| small_text(tr!("{count} lines", count = self.lines), colors.text_muted));
        let place = h_flex()
            .gap(dp(8.))
            .child(icon.size(dp(14.)).text_color(color))
            .child(source.title())
            .children(mark)
            .child(div().flex_1())
            .children(count);
        let height = dp(20. * self.lines.clamp(4, MOST_LINES) as f32 + 24.);
        let preview = div().h(height).rounded(dp(6.)).overflow_hidden().bg(colors.surface).child(self.preview.clone());
        let warnings = self.warnings.as_ref().filter(|lines| !lines.is_empty()).map(|lines| list(lines, cx));
        v_flex().text_size(TEXT).gap(dp(12.)).child(place).child(preview).children(warnings)
    }
}
