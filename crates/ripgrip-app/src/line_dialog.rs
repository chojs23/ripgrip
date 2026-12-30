//! Asks for one short text, such as the number of a line.

use std::rc::Rc;

use gpui_kit::{
    App, Focusable as _, Window, actions,
    component::{WindowExt as _, input::InputState, v_flex},
    prelude::*,
};

use crate::{
    language::tr,
    theme::{TEXT, dp, palette},
    widgets::{dialog_footer, plain, small_text, text_field},
};

actions!(line, [GoToLine]);

/// The line to go to, and the place in it if the user has given one. Both start with 1.
pub type LineAndColumn = (usize, Option<usize>);

/// `now` is where the user is, such as `12:5`. `on_ok` says whether there is such a line, and
/// the dialog stays open if not.
pub fn ask_for_line(
    title: &'static str,
    now: String,
    hint: String,
    window: &mut Window,
    cx: &mut App,
    on_ok: impl Fn(LineAndColumn, &mut Window, &mut App) -> bool + 'static,
) {
    let on_ok =
        move |text: &str, window: &mut Window, cx: &mut App| parse(text).is_some_and(|line| on_ok(line, window, cx));
    let question = Question { title, label: tr!("Line Number"), hint: Some(hint), button: tr!("Go") };
    ask(question, now, window, cx, on_ok);
}

/// Asks for a number of at least one.
pub fn ask_for_number(
    title: &'static str,
    now: String,
    window: &mut Window,
    cx: &mut App,
    on_ok: impl Fn(usize, &mut Window, &mut App) + 'static,
) {
    let question = Question { title, label: title, hint: None, button: tr!("OK") };
    ask(question, now, window, cx, move |text, window, cx| {
        let number = text.trim().parse().ok().filter(|number| *number > 0);
        number.inspect(|number| on_ok(*number, window, cx)).is_some()
    });
}

/// `now` is the text so far.
pub fn ask_for_text(
    title: &'static str,
    label: &'static str,
    now: String,
    window: &mut Window,
    cx: &mut App,
    on_ok: impl Fn(&str, &mut Window, &mut App) + 'static,
) {
    ask_with_hint((title, label, None), now, window, cx, on_ok);
}

/// With the title, the label and the hint of the field.
pub fn ask_with_hint(
    (title, label, hint): (&'static str, &'static str, Option<String>),
    now: String,
    window: &mut Window,
    cx: &mut App,
    on_ok: impl Fn(&str, &mut Window, &mut App) + 'static,
) {
    let question = Question { title, label, hint, button: tr!("Save") };
    ask(question, now, window, cx, move |text, window, cx| {
        on_ok(text, window, cx);
        true
    });
}

struct Question {
    title: &'static str,
    label: &'static str,
    hint: Option<String>,
    button: &'static str,
}

/// The dialog stays open as long as `on_ok` says no.
fn ask(
    question: Question,
    now: String,
    window: &mut Window,
    cx: &mut App,
    on_ok: impl Fn(&str, &mut Window, &mut App) -> bool + 'static,
) {
    let Question { title, label, hint, button } = question;
    let field = cx.new(|cx| {
        let end = now.len();
        let mut field = InputState::new(window, cx).default_value(now);
        // Typing replaces what is there.
        field.set_selected_range(0..end, cx);
        field
    });
    let focus = field.focus_handle(cx);
    window.defer(cx, move |window, cx| focus.focus(window, cx));
    let on_ok = Rc::new(on_ok);
    window.open_dialog(cx, move |dialog, _, cx| {
        let (typed, on_ok) = (field.clone(), on_ok.clone());
        let go = Rc::new(move |window: &mut Window, cx: &mut App| {
            let text = typed.read(cx).value();
            on_ok(&text, window, cx)
        });
        let enter = go.clone();
        let footer = dialog_footer(button, true, move |window, cx| {
            if go(window, cx) {
                window.close_dialog(cx);
            }
        });
        let content = v_flex()
            .text_size(TEXT)
            .gap(dp(8.))
            .child(text_field(&field).aria_label(label))
            .children(hint.clone().map(|hint| small_text(hint, palette(cx).text_muted).whitespace_normal()));
        plain(dialog, dp(320.), cx)
            .title(title)
            .overlay_closable(true)
            .child(content)
            .on_ok(move |_, window, cx| enter(window, cx))
            .footer(footer)
    });
}

/// `12`, `12:5` or `:5` for a place in the first line.
fn parse(text: &str) -> Option<LineAndColumn> {
    let (line, column) = match text.trim().split_once([':', ',']) {
        Some((line, column)) => (line.trim(), Some(column.trim())),
        None => (text.trim(), None),
    };
    let number = |text: &str| text.parse::<usize>().ok().filter(|number| *number > 0);
    let line = if line.is_empty() && column.is_some() { 1 } else { number(line)? };
    match column {
        None | Some("") => Some((line, None)),
        Some(column) => Some((line, Some(number(column)?))),
    }
}
