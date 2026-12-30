//! The small list above a call with the arguments that it takes. The one at the caret stands out.

use gpui_kit::{
    Anchor, AnyElement, Context, Focusable as _, FontWeight, HighlightStyle, StyledText, Window, anchored,
    base::TestSupportExt as _, component::v_flex, deferred, div, point, prelude::*, px,
};
use ripgrip_db::code::{Call, Form, call_at};

use super::{SqlEditor, highlight::LONG_STATEMENT};
use crate::{
    language::tr,
    settings::settings,
    theme::{SMALL_TEXT, TEXT, code_font, dp, palette},
    widgets::{speaks, spoken},
};

/// More would cover too much of the text above.
const MOST: usize = 5;

#[derive(Default)]
pub(super) struct Arguments {
    /// The place of its name is that in the whole text.
    open: Option<Call>,
    /// The version of the text and the caret that this belongs to.
    at: Option<(usize, usize)>,
    /// Where the call starts whose list the user has closed.
    closed: Option<usize>,
}

impl SqlEditor {
    /// Opens the list when a call is typed, and lets it follow the caret from then on.
    pub(super) fn follow_arguments(&mut self, is_typed: bool, cx: &mut Context<Self>) {
        let is_typed = is_typed && settings(cx).completing.while_typing;
        let caret = self.state.read(cx).selected_range().start;
        let at = Some((self.version, caret));
        // It also runs when the caret blinks.
        if self.arguments.at == at || !is_typed && self.arguments.open.is_none() {
            return;
        }
        self.arguments.at = at;
        let text = self.state.read(cx).text();
        let last = (0..caret).rev().find(|&at| !text.byte(at).is_ascii_whitespace());
        let last_byte = last.map(|at| text.byte(at));
        let is_next = matches!(last_byte, Some(b'(' | b','));
        // SQL Server calls a procedure without parentheses, so there the list opens behind its name.
        let can_open = is_typed && (is_next || last.is_some_and(|last| last + 1 < caret));
        if self.arguments.open.is_none() && !can_open {
            return;
        }
        if is_typed && last_byte == Some(b'(') {
            self.arguments.closed = None;
        }
        let is_open = self.arguments.open.is_some();
        let call = self.call_at_caret(false, cx).filter(|call| {
            let is_behind_name = last.is_some_and(|last| last + 1 == call.name.end);
            self.arguments.closed != Some(call.name.start) && (is_open || is_next || is_behind_name)
        });
        self.show_call(call, cx);
    }

    /// Shows the list for the call at the caret, however the caret got there.
    pub(super) fn show_arguments(&mut self, cx: &mut Context<Self>) {
        self.arguments.closed = None;
        let call = self.call_at_caret(true, cx);
        self.show_call(call, cx);
    }

    /// Returns whether there was a list.
    pub(super) fn close_arguments(&mut self, cx: &mut Context<Self>) -> bool {
        let closed = self.arguments.open.as_ref().map(|call| call.name.start);
        self.arguments.closed = closed.or(self.arguments.closed);
        self.show_call(None, cx);
        closed.is_some()
    }

    fn show_call(&mut self, call: Option<Call>, cx: &mut Context<Self>) {
        if self.arguments.open != call {
            self.arguments.open = call;
            cx.notify();
        }
    }

    fn call_at_caret(&self, is_asked: bool, cx: &Context<Self>) -> Option<Call> {
        let (state, engine) = (self.state.read(cx), self.language.engine.get());
        if state.selections().len() > 1 {
            return None;
        }
        let caret = state.selected_range().start;
        let (catalog, script) = (self.language.catalog(cx), self.language.script.follow(state.text(), engine, cx));
        let around = script.around(caret);
        if !is_asked && around.text.len() > LONG_STATEMENT {
            return None;
        }
        let call = call_at(catalog.as_deref(), engine, &around.text, caret - around.start)?;
        Some(Call { name: around.in_script(call.name), ..call })
    }

    /// Draws the list above the line with the caret, as the completions are below it.
    pub(super) fn argument_list(&self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let call = self.arguments.open.as_ref().filter(|_| self.focus_handle(cx).is_focused(window))?;
        let (state, colors) = (self.state.read(cx), palette(cx));
        let (caret, name) = (state.cursor(), call.name.start);
        let caret = state.range_to_bounds(&(caret..caret))?;
        let name = state.range_to_bounds(&(name..name)).filter(|name| name.top() == caret.top());
        let place = point(name.unwrap_or(caret).left(), caret.top() - px(4.));
        // Those that take what is written already are the ones to read.
        let (fitting, others): (Vec<&Form>, _) = call.forms.iter().partition(|form| form.current.is_some());
        let rows = fitting.into_iter().chain(others).take(MOST).map(|form| {
            let strong = HighlightStyle {
                color: Some(colors.text),
                font_weight: Some(FontWeight::BOLD),
                background_color: Some(colors.usage),
                ..Default::default()
            };
            let current = form.current.clone().map(|current| (current, strong));
            let text = StyledText::new(form.text.clone()).with_highlights(current);
            speaks(div().id(form.text.clone()), form.text.clone()).test_support().child(text)
        });
        let more = call.forms.len().saturating_sub(MOST);
        let more = (more > 0).then(|| spoken(tr!("and {count} more", count = more)).text_size(SMALL_TEXT));
        let list = v_flex()
            .occlude()
            .max_w(dp(640.))
            .px(dp(10.))
            .py(dp(6.))
            .gap(dp(2.))
            .rounded(dp(8.))
            .border_1()
            .border_color(colors.control_edge)
            .bg(colors.popup)
            .shadow_md()
            .font_family(code_font(cx))
            .text_size(TEXT)
            .text_color(colors.text_muted)
            .children(rows)
            .children(more);
        let list = anchored().anchor(Anchor::BottomLeft).position(place).snap_to_window_with_margin(px(8.)).child(list);
        Some(deferred(list).into_any_element())
    }
}
