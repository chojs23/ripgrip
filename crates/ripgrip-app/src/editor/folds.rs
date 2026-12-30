//! Folds parts of the text away.

use std::ops::Range;

use gpui_kit::{
    Context,
    component::input::{FoldRange, RopeExt as _},
};

use super::{
    SqlEditor,
    highlight::{SMALL, fold_ranges},
    problems::PAUSE,
};
use crate::action::Action;

/// Going over fewer lines than this needs no way back.
pub(super) const NEAR: usize = 5;

impl SqlEditor {
    /// Finds out what can be folded in a new or changed text.
    pub(super) fn find_folds(&mut self, cx: &mut Context<Self>) {
        self.folding = None;
        if self.state.read(cx).text().len() <= SMALL {
            // The library only looks at the lines that were edited.
            return self.offer_folds(cx);
        }
        let (text, engine) = (self.rope(cx), self.language.engine.get());
        self.folding = Some(cx.spawn(async move |editor, cx| {
            cx.background_executor().timer(PAUSE).await;
            let folds = cx.background_executor().spawn(async move { fold_ranges(&text.to_string(), engine) }).await;
            let _ = editor.update(cx, |editor, cx| {
                editor.folds.replace(folds);
                editor.offer_folds(cx);
            });
        }));
    }

    fn offer_folds(&mut self, cx: &mut Context<Self>) {
        let folds = self.folds.borrow().clone();
        self.state.update(cx, |state, cx| state.apply_highlighter_fold_candidates(folds, cx));
    }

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

    /// Opens what is folded right behind or in front of a caret. The library deletes up to the next
    /// letter in view, and with it everything that is hidden in between.
    pub(super) fn open_before_deleting(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let text = state.text().clone();
            let carets = state.selections().into_iter().map(|(range, _)| range).filter(Range::is_empty);
            let line_end = |caret: usize| if forward { Some(caret) } else { caret.checked_sub(1) };
            let ends = carets.filter_map(|caret| line_end(caret.start));
            for end in ends.filter(|end| *end < text.len() && text.byte(*end) == b'\n') {
                let hidden = if forward { end + 1 } else { end };
                state.unfold_at(text.offset_to_position(hidden), cx);
            }
        });
    }

    /// Goes to another place for the user, who can go back from there.
    pub fn jump(&mut self, offset: usize, cx: &mut Context<Self>) {
        let text = self.state.read(cx).text();
        let (from, line) = (self.caret(cx), |offset| text.offset_to_point(offset).row);
        if line(from).abs_diff(line(offset)) > NEAR {
            cx.emit(Action::Jumped(from));
        }
        self.go_to(offset..offset, cx);
    }

    /// Selects a part of the text, which can be folded away.
    pub fn go_to(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let place = state.text().offset_to_position(range.start);
            state.unfold_at(place, cx);
            state.set_selected_range(range, cx);
        });
    }
}
