//! Keeps the first lines of what the user scrolls through in view, so that it stays clear which
//! statement this is.

use gpui_kit::{
    AnyElement, App, Context, Pixels, Role, SharedString, StyledText,
    base::TestSupportExt as _,
    component::{ActiveTheme as _, input::RopeExt as _},
    div,
    prelude::*,
    px,
};

use super::{SqlEditor, highlight::runs};
use crate::{
    settings::settings,
    theme::{dp, palette},
};

/// More lines than this would take too much room.
const MOST: usize = 3;
/// What the library leaves free at the left of a code editor.
const PADDING: Pixels = px(6.);
/// Letters of a line that can be seen at most.
const WIDTH: usize = 400;

impl SqlEditor {
    /// The first lines of the statement, and of the parts in it, that go on at the top edge but
    /// start above it.
    fn pinned_lines(&self, cx: &App) -> Vec<usize> {
        let state = self.state.read(cx);
        let Some(height) = state.line_height() else { return Vec::new() };
        let row = (-state.scroll_offset().y / height).max(0.) as usize;
        let map = state.display_map();
        let folds = self.folds.borrow();
        let mut pinned = Vec::new();
        // The lines cover some of the text, so the first one that can be read is further down.
        loop {
            let line = map.display_row_to_buffer_line(row + pinned.len());
            let around = folds.iter().filter(|fold| fold.start_line < line && line + 1 < fold.end_line);
            let mut around: Vec<usize> = around.map(|fold| fold.start_line).collect();
            around.sort_unstable();
            around.dedup();
            around.truncate(MOST);
            if around.len() <= pinned.len() {
                return pinned;
            }
            pinned = around;
        }
    }

    pub(super) fn pinned(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !settings(cx).editor.pinned_lines || self.is_small {
            return None;
        }
        let lines = self.pinned_lines(cx);
        let (first, state) = (lines.first()?, self.state.read(cx));
        // Its own text is still in view.
        if state.scroll_offset().y >= px(0.) || state.display_map().is_folded_at(*first) {
            return None;
        }
        let (height, indent, colors) = (state.line_height()?, PADDING + state.text_origin_offset()?, palette(cx));
        let rows = lines.into_iter().map(|line| {
            let start = state.text().line_start_offset(line);
            let text: String = state.text().slice(start..state.text().line_end_offset(line)).to_string();
            let text: String = text.chars().take(WIDTH).collect();
            let theme = &cx.theme().highlight_theme;
            let styles = runs(&text, self.dialect()).into_iter();
            let styles = styles.filter_map(|(range, name)| Some((range, theme.style(name?)?))).collect::<Vec<_>>();
            div()
                .id(("pinned", line))
                .role(Role::Button)
                .aria_label(SharedString::from(text.clone()))
                .test_support()
                .h(height)
                .pl(indent)
                .cursor_pointer()
                .hover(|row| row.bg(colors.hover))
                .on_click(cx.listener(move |editor, _, _, cx| editor.jump(start, cx)))
                .child(StyledText::new(text).with_highlights(styles))
        });
        let lines = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .line_height(height)
            .text_color(colors.code)
            .bg(colors.island)
            .border_b(dp(1.))
            .border_color(colors.border)
            // The wheel still moves the text below.
            .block_mouse_except_scroll()
            .children(rows);
        Some(lines.into_any_element())
    }
}
