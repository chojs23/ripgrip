//! The line at the bottom where the user writes a command or what to search.

use gpui_kit::{
    AnyElement, Context, Entity, Focusable as _, Subscription, Window,
    component::{
        Sizable as _, h_flex,
        input::{Backspace, Escape, InputEvent, InputState},
    },
    prelude::*,
};
use ripgrip_sql::vim::Prompt;

use crate::{
    editor::SqlEditor,
    language::tr,
    theme::{code_font, code_text, dp, palette},
    widgets::text_field,
};

pub(super) struct Line {
    prompt: Prompt,
    field: Entity<InputState>,
    _events: Subscription,
}

impl SqlEditor {
    /// `text` is there already.
    pub(super) fn ask_for_vim_line(
        &mut self,
        prompt: Prompt,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let end = text.len();
        let field = cx.new(|cx| {
            let mut field = InputState::new(window, cx).default_value(text);
            field.set_selected_range(end..end, cx);
            field
        });
        field.focus_handle(cx).focus(window, cx);
        let events = cx.subscribe_in(&field, window, |editor, field, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                let text = field.read(cx).value();
                editor.do_vim_line(&text, window, cx);
            }
            InputEvent::Blur => editor.leave_vim_line(cx),
            InputEvent::Change | InputEvent::Focus => {}
        });
        if let Some(keys) = &mut self.vim {
            keys.line = Some(Line { prompt, field, _events: events });
        }
    }

    fn do_vim_line(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = self.vim.as_mut().and_then(|keys| keys.line.take()) else { return };
        self.focus_handle(cx).focus(window, cx);
        let outcome = self.ask_vim(cx, |vim, before, selections, view, memory| {
            vim.line((line.prompt, text), before, selections, view, memory)
        });
        if let Some(outcome) = outcome {
            self.follow_outcome(outcome, window, cx);
        }
    }

    fn leave_vim_line(&mut self, cx: &mut Context<Self>) {
        if let Some(keys) = &mut self.vim {
            keys.line = None;
            keys.vim.cancel();
            cx.notify();
        }
    }

    pub(in crate::editor) fn vim_line(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let Line { prompt, field, .. } = self.vim.as_ref()?.line.as_ref()?;
        let (sign, label) = match prompt {
            Prompt::Command => (":", tr!("Vim command")),
            Prompt::Search { forward: true } => ("/", tr!("Search")),
            Prompt::Search { forward: false } => ("?", tr!("Search")),
        };
        let colors = palette(cx);
        let line = h_flex()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .px(dp(14.))
            .py(dp(3.))
            .bg(colors.surface)
            .border_t(dp(1.))
            .border_color(colors.border)
            .font_family(code_font(cx))
            .text_size(code_text(cx))
            .text_color(colors.text)
            .occlude()
            .on_action(cx.listener(|editor, _: &Escape, window, cx| {
                editor.leave_vim_line(cx);
                editor.focus_handle(cx).focus(window, cx);
            }))
            // Going back over the sign leaves the line, as in Vim.
            .capture_action(cx.listener(|editor, _: &Backspace, window, cx| {
                let line = editor.vim.as_ref().and_then(|keys| keys.line.as_ref());
                if line.is_some_and(|line| line.field.read(cx).value().is_empty()) {
                    cx.stop_propagation();
                    editor.leave_vim_line(cx);
                    editor.focus_handle(cx).focus(window, cx);
                }
            }))
            .child(sign)
            .child(text_field(field).aria_label(label).appearance(false).small().flex_1());
        Some(line.into_any_element())
    }
}
