//! The list at the caret with the parts of the SQL that Execute can run. The selected one is filled in the text.

use std::{ops::Range, rc::Rc};

use gpui_kit::{
    AnyElement, App, Context, FocusHandle, Focusable as _, Role, SharedString, Subscription, Window, anchored,
    base::TestSupportExt as _,
    component::{input::RangeDecoration, input::RangeDecorationCollection, input::RangeDecorationStyle, v_flex},
    deferred, div, point,
    prelude::*,
    px,
};

use super::SqlEditor;
use crate::{
    keys::bind,
    language::tr,
    search_list::search_row,
    theme::{SMALL_TEXT, TEXT, code_font, dp, palette},
    widgets::spoken,
};

const CONTEXT: &str = "RunChoices";

#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = run_choices, no_json)]
enum Key {
    Previous,
    Next,
    Choose,
    Close,
}

pub(super) fn bind_keys(cx: &mut App) {
    bind("up", Key::Previous, Some(CONTEXT), cx);
    bind("down", Key::Next, Some(CONTEXT), cx);
    bind("enter", Key::Choose, Some(CONTEXT), cx);
    bind("escape", Key::Close, Some(CONTEXT), cx);
}

pub struct RunChoice {
    /// The start of its SQL.
    pub title: SharedString,
    /// Stands at the end of the line.
    pub note: SharedString,
    pub places: Vec<Range<usize>>,
}

/// Gets the position of the picked row.
type Choose = Rc<dyn Fn(usize, &mut Window, &mut App)>;

pub(super) struct Choices {
    focus: FocusHandle,
    /// Fills the selected part.
    filled: RangeDecorationCollection,
    open: Option<Open>,
}

struct Open {
    rows: Vec<RunChoice>,
    selected: usize,
    choose: Choose,
    _left: Subscription,
}

impl Choices {
    pub fn new(filled: RangeDecorationCollection, cx: &App) -> Self {
        Self { focus: cx.focus_handle(), filled, open: None }
    }
}

impl SqlEditor {
    /// Lets the user pick what to run. `choose` runs when the list has closed.
    pub fn choose_run(
        &mut self,
        rows: Vec<RunChoice>,
        selected: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
        choose: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) {
        let focus = self.choices.focus.clone();
        let left = cx.on_blur(&focus, window, |editor, _, cx| editor.close_choices(cx));
        self.choices.open = Some(Open { rows, selected, choose: Rc::new(choose), _left: left });
        self.select_choice(selected, cx);
        // The list of all commands gives the focus back when it closes, which comes first.
        window.defer(cx, move |window, cx| focus.focus(window, cx));
    }

    pub(super) fn close_choices(&mut self, cx: &mut Context<Self>) {
        if self.choices.open.take().is_some() {
            self.choices.filled.set(Vec::new(), cx);
            cx.notify();
        }
    }

    fn select_choice(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(open) = &mut self.choices.open else { return };
        open.selected = row.min(open.rows.len().saturating_sub(1));
        let color = palette(cx).success.opacity(0.2);
        let fill = |place: &Range<usize>| {
            RangeDecoration::new(place.clone()).with_style(RangeDecorationStyle::Fill).with_color(color)
        };
        let places = open.rows.get(open.selected).map(|row| row.places.iter().map(fill).collect());
        self.choices.filled.set(places.unwrap_or_default(), cx);
        cx.notify();
    }

    fn on_choice_key(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.choices.open else { return };
        match (key, open.selected) {
            (Key::Previous, row) => self.select_choice(row.saturating_sub(1), cx),
            (Key::Next, row) => self.select_choice(row + 1, cx),
            (Key::Choose, row) => self.pick_choice(row, window, cx),
            (Key::Close, _) => {
                self.close_choices(cx);
                self.focus_handle(cx).focus(window, cx);
            }
        }
    }

    fn pick_choice(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(choose) = self.choices.open.as_ref().map(|open| open.choose.clone()) else { return };
        self.close_choices(cx);
        self.focus_handle(cx).focus(window, cx);
        // It reads this editor, which is not possible while the editor handles a key.
        window.defer(cx, move |window, cx| choose(row, window, cx));
    }

    /// Draws the list below the line with the caret.
    pub(super) fn choice_list(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.choices.open.as_ref()?;
        let (state, colors) = (self.state.read(cx), palette(cx));
        let caret = state.cursor();
        // The caret can be out of view.
        let place = state
            .range_to_bounds(&(caret..caret))
            .map_or(state.input_bounds().origin, |caret| caret.bottom_left() + point(px(0.), px(4.)));
        let rows = open.rows.iter().enumerate().map(|(index, row)| {
            let note = spoken(row.note.clone()).flex_none().text_size(SMALL_TEXT).text_color(colors.text_muted);
            search_row(index, row.title.clone(), index == open.selected, cx)
                .on_click(cx.listener(move |editor, _, window, cx| editor.pick_choice(index, window, cx)))
                .on_hover(cx.listener(move |editor, over: &bool, _, cx| {
                    if *over {
                        editor.select_choice(index, cx);
                    }
                }))
                .child(div().flex_1().min_w_0().truncate().font_family(code_font(cx)).child(row.title.clone()))
                .child(note)
        });
        let list = v_flex()
            .id("run-choices")
            .role(Role::List)
            .aria_label(tr!("Choose What to Execute"))
            .test_support()
            .key_context(CONTEXT)
            .track_focus(&self.choices.focus)
            .on_action(cx.listener(Self::on_choice_key))
            .on_mouse_down_out(cx.listener(|editor, _, _, cx| editor.close_choices(cx)))
            .occlude()
            .w(dp(520.))
            .p(dp(4.))
            .rounded(dp(8.))
            .border_1()
            .border_color(colors.control_edge)
            .bg(colors.popup)
            .shadow_md()
            .text_size(TEXT)
            .children(rows);
        Some(deferred(anchored().position(place).snap_to_window_with_margin(px(8.)).child(list)).into_any_element())
    }
}
