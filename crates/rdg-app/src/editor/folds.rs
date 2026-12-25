//! Folds parts of the text away.

use std::ops::Range;

use gpui_kit::{
    Context,
    component::input::{FoldRange, RopeExt as _},
};

use super::SqlEditor;

impl SqlEditor {
    /// Folds the smallest part around the caret that is still open.
    pub(super) fn fold(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let line = state.text().offset_to_point(state.cursor()).row;
            let is_around = |fold: &&FoldRange| fold.start_line <= line && line < fold.end_line;
            let is_open = |fold: &&FoldRange| !state.display_map().is_folded_at(fold.start_line);
            let folds = state.fold_candidates().iter().filter(is_around).filter(is_open);
            let Some(start) = folds.map(|fold| fold.start_line).max() else { return };
            // The caret must not stay where nobody can see it.
            if start < line {
                let end = state.text().line_end_offset(start);
                state.set_selected_range(end..end, cx);
            }
            state.set_folded(start, true, cx);
        });
    }

    pub(super) fn unfold(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let line = state.text().offset_to_point(state.cursor()).row;
            state.set_folded(line, false, cx);
        });
    }

    /// Selects a part of the text, which can be folded away.
    pub(super) fn go_to(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let place = state.text().offset_to_position(range.start);
            state.unfold_at(place, cx);
            state.set_selected_range(range, cx);
        });
    }
}
