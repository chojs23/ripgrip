//! Asks before sessions of a server are stopped, and shows whose they are.

use std::rc::Rc;

use gpui_kit::{
    App, Entity, Window,
    component::{
        WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::{
    DataSource, Engine,
    status::{ListedSession, Stop},
};

use crate::{
    editor::SqlEditor,
    language::tr,
    theme::{SMALL_TEXT, TEXT, code_font, dp, palette},
    widgets::{dialog_button, plain, small_text},
    workspace::Workspace,
};

/// The statements below still name every one of them.
const MAX_SHOWN: usize = 4;

/// The focus is on Cancel, so that Enter alone stops nothing.
pub fn ask_to_stop(
    sessions: &[ListedSession],
    stop: Stop,
    source: &DataSource,
    workspace: &Entity<Workspace>,
    window: &mut Window,
    cx: &mut App,
    on_yes: impl Fn(&mut Window, &mut App) + 'static,
) {
    let many = sessions.len() > 1;
    let (title, button) = match stop {
        Stop::Query if many => {
            (tr!("Stop {count} Queries on {source}", count = sessions.len(), source = source.title()), tr!("Stop"))
        }
        Stop::Query => (tr!("Stop Query on {source}", source = source.title()), tr!("Stop")),
        Stop::Session if many => (
            tr!("Disconnect {count} Sessions from {source}", count = sessions.len(), source = source.title()),
            tr!("Disconnect"),
        ),
        Stop::Session => (tr!("Disconnect Session from {source}", source = source.title()), tr!("Disconnect")),
    };
    let effect = match stop {
        Stop::Query if many => tr!("The programs that run them get an error, but stay connected."),
        Stop::Query => tr!("The program that runs it gets an error, but stays connected."),
        Stop::Session if source.engine == Engine::Redis => tr!("Most programs connect again by themselves."),
        Stop::Session => tr!("An open transaction is undone. Most programs connect again by themselves."),
    };
    let end = if source.engine == Engine::Redis { "" } else { ";" };
    let commands: Vec<_> = sessions.iter().map(|session| format!("{}{end}", session.command(stop))).collect();
    let height = dp(20. * commands.len().clamp(1, 6) as f32 + 24.);
    let preview = cx.new(|cx| {
        let mut preview = SqlEditor::viewer(source.id, source.engine, workspace, window, cx);
        preview.set_text(commands.join("\n"), window, cx);
        preview
    });
    let (sessions, on_yes) = (sessions.to_vec(), Rc::new(on_yes));
    let focus = cx.focus_handle();
    let first = focus.clone();
    window.defer(cx, move |window, cx| first.focus(window, cx));
    window.open_dialog(cx, move |view, _, cx| {
        let colors = palette(cx);
        let session = |session: &ListedSession| {
            let part = |part: &Option<String>| part.clone().unwrap_or_else(|| tr!("unknown").into());
            let who = match &session.client {
                Some(client) => tr!("{name} from {client}", name = part(&session.user), client),
                None => part(&session.user),
            };
            // A statement can be very long, and its start tells enough.
            let query = session.query.as_ref().map(|query| {
                let line: String = query.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect();
                div().font_family(code_font(cx)).text_size(SMALL_TEXT).line_clamp(2).child(line)
            });
            v_flex().w_full().child(who).children(query)
        };
        let hidden = sessions.len().saturating_sub(MAX_SHOWN);
        let body = v_flex()
            .text_size(TEXT)
            .gap(dp(12.))
            .children(sessions.iter().take(MAX_SHOWN).map(session))
            .when(hidden > 0, |body| body.child(small_text(tr!("and {count} more", count = hidden), colors.text_muted)))
            .child(small_text(effect, colors.text_muted))
            .child(div().h(height).rounded(dp(6.)).overflow_hidden().bg(colors.island).child(preview.clone()));
        let (enter, click) = (on_yes.clone(), on_yes.clone());
        let cancel = Button::new("cancel").label(tr!("Cancel")).track_focus(&focus);
        let ok = dialog_button(Button::new("ok").label(button).primary(), move |window, cx| {
            window.close_dialog(cx);
            click(window, cx);
        });
        plain(view, dp(520.), cx)
            .title(title.clone())
            .child(body)
            .on_ok(move |_, window, cx| {
                enter(window, cx);
                true
            })
            .footer(
                h_flex()
                    .justify_end()
                    .gap(dp(8.))
                    .child(dialog_button(cancel, |window, cx| window.close_dialog(cx)))
                    .child(ok),
            )
    });
}
