//! Shows what somebody else has changed since the user loaded it, and asks whose version stays.

use std::{ops::Range, rc::Rc};

use gpui_kit::{
    App, Div, FocusHandle, SharedString, UniformListScrollHandle, Window,
    component::{WindowExt as _, button::Button, h_flex, scroll::ScrollableElement as _, v_flex},
    div,
    prelude::*,
    uniform_list,
};
use ripgrip_sql::Dialect;

use crate::{
    diff_view::DiffView,
    language::tr,
    theme::{ROW_HEIGHT, TEXT, code_font, dp, palette},
    widgets::{dialog_button, plain, small_text, spoken},
};

/// Half of a line shows that there are more.
const MOST_LINES: f32 = 8.5;

/// A cell with the value of the user and the one in the database.
pub struct Clash {
    /// The primary key of its row.
    pub key: SharedString,
    pub column: SharedString,
    pub mine: SharedString,
    pub now: SharedString,
}

/// `on_choice` gets whether the values of the user stay. Cancel changes nothing.
pub fn ask_whose(
    table: &str,
    clashes: Vec<Clash>,
    window: &mut Window,
    cx: &mut App,
    on_choice: impl Fn(bool, &mut Window, &mut App) + 'static,
) {
    let title: SharedString = tr!("Newer Values in {table}", table).into();
    let (on_choice, cancel) = (Rc::new(on_choice), cx.focus_handle());
    let (clashes, scroll) = (Rc::from(clashes), UniformListScrollHandle::new());
    let focus = cancel.clone();
    window.defer(cx, move |window, cx| focus.focus(window, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        plain(dialog, dp(640.), cx)
            .title(title.clone())
            .child(list(&clashes, &scroll, cx))
            // Enter alone must not choose.
            .on_ok(|_, _, _| false)
            .footer(footer(tr!("Load New Values"), &on_choice, &cancel))
    });
}

/// The same for the definition of an object. `texts` are the one in the database and that of the user.
pub fn ask_whose_definition(
    name: &str,
    texts: [String; 2],
    dialect: Dialect,
    window: &mut Window,
    cx: &mut App,
    on_choice: impl Fn(bool, &mut Window, &mut App) + 'static,
) {
    let title: SharedString = tr!("Newer Definition of {name}", name).into();
    let (on_choice, cancel) = (Rc::new(on_choice), cx.focus_handle());
    let view = cx.new(|cx| {
        let mut view = DiffView::new([tr!("In the Database").into(), tr!("Yours").into()], cx);
        view.compare(texts, Some(dialect), false, cx);
        view
    });
    let focus = cancel.clone();
    window.defer(cx, move |window, cx| focus.focus(window, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        plain(dialog, dp(1000.), cx)
            .title(title.clone())
            .child(div().h(dp(420.)).child(view.clone()))
            // Enter alone must not choose.
            .on_ok(|_, _, _| false)
            .footer(footer(tr!("Load New Definition"), &on_choice, &cancel))
    });
}

fn footer(
    load: &'static str,
    on_choice: &Rc<impl Fn(bool, &mut Window, &mut App) + 'static>,
    cancel: &FocusHandle,
) -> Div {
    let choice = |id: &'static str, label: &'static str, keeps_mine: bool| {
        let on_choice = on_choice.clone();
        dialog_button(Button::new(id).label(label), move |window, cx| {
            window.close_dialog(cx);
            on_choice(keeps_mine, window, cx);
        })
    };
    let cancel = Button::new("cancel").label(tr!("Cancel")).track_focus(cancel);
    h_flex()
        .justify_end()
        .gap(dp(8.))
        .child(dialog_button(cancel, |window, cx| window.close_dialog(cx)))
        .child(choice("load", load, false))
        .child(choice("save", tr!("Save Anyway"), true))
}

fn list(clashes: &Rc<[Clash]>, scroll: &UniformListScrollHandle, cx: &App) -> Div {
    let colors = palette(cx);
    let line = || h_flex().w_full().gap(dp(12.));
    let place = |text| div().flex_1().min_w_0().child(text);
    let names = [tr!("Key"), tr!("Column"), tr!("Yours"), tr!("In the Database")];
    let head = line().children(names.map(|name| place(small_text(name, colors.text_muted).into_any_element())));
    let (count, clashes) = (clashes.len(), clashes.clone());
    let rows = uniform_list("cells", count, move |range: Range<usize>, _, _| {
        let row = |Clash { key, column, mine, now }: &Clash| {
            let texts = [key, column, mine, now].map(|text| spoken(text.clone()).truncate().into_any_element());
            line().h(ROW_HEIGHT).children(texts.map(place))
        };
        clashes[range].iter().map(row).collect()
    });
    let rows = div()
        .h(ROW_HEIGHT * (count as f32).min(MOST_LINES))
        .font_family(code_font(cx))
        .child(rows.track_scroll(scroll).size_full())
        .vertical_scrollbar(scroll);
    v_flex().text_size(TEXT).gap(dp(8.)).child(head).child(rows)
}
