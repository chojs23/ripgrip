//! Edits lines and words, whatever the SQL in them means.

use std::ops::Range;

use gpui_kit::{App, ClipboardItem, Context, Focusable as _, Window, component::input::RopeExt as _};
use ripgrip_sql::{
    Edit, LineChange, change_parts, delete_lines, duplicate, join_lines, move_lines, reverse_lines, sort_lines,
    toggle_block_comment, toggle_case, toggle_comment,
};

use super::{
    DeleteLine, Duplicate, JoinLines, MoveLineDown, MoveLineUp, ReverseLines, SelectNextOccurrence, SortLines,
    SqlEditor, ToggleBlockComment, ToggleCase, ToggleComment,
};
use crate::{action::Action, language::tr};

impl SqlEditor {
    pub(super) fn duplicate(&mut self, _: &Duplicate, window: &mut Window, cx: &mut Context<Self>) {
        self.change_lines(duplicate, window, cx);
    }

    pub(super) fn delete_line(&mut self, _: &DeleteLine, window: &mut Window, cx: &mut Context<Self>) {
        self.change_lines(delete_lines, window, cx);
    }

    pub(super) fn move_line_up(&mut self, _: &MoveLineUp, window: &mut Window, cx: &mut Context<Self>) {
        self.change_lines(|text, selections| move_lines(text, selections, false), window, cx);
    }

    pub(super) fn move_line_down(&mut self, _: &MoveLineDown, window: &mut Window, cx: &mut Context<Self>) {
        self.change_lines(|text, selections| move_lines(text, selections, true), window, cx);
    }

    pub(super) fn join_lines(&mut self, _: &JoinLines, window: &mut Window, cx: &mut Context<Self>) {
        let dialect = self.dialect();
        self.change_lines(|text, selections| join_lines(text, selections, dialect), window, cx);
    }

    pub(super) fn toggle_case(&mut self, _: &ToggleCase, window: &mut Window, cx: &mut Context<Self>) {
        self.change_lines(toggle_case, window, cx);
    }

    pub(super) fn sort_lines(&mut self, _: &SortLines, window: &mut Window, cx: &mut Context<Self>) {
        self.reorder_lines(sort_lines, window, cx);
    }

    pub(super) fn reverse_lines(&mut self, _: &ReverseLines, window: &mut Window, cx: &mut Context<Self>) {
        self.reorder_lines(reverse_lines, window, cx);
    }

    fn reorder_lines(
        &mut self,
        order: fn(&str, &[Range<usize>]) -> Option<LineChange>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if order(&self.text(cx), &self.selected(cx)).is_none() {
            return cx.emit(Action::info(tr!("Select the lines first")));
        }
        self.change_lines(order, window, cx);
    }

    pub(super) fn toggle_block_comment(&mut self, _: &ToggleBlockComment, window: &mut Window, cx: &mut Context<Self>) {
        let dialect = self.dialect();
        self.change_lines(|text, selections| toggle_block_comment(text, selections, dialect), window, cx);
    }

    pub(super) fn toggle_comment(&mut self, _: &ToggleComment, window: &mut Window, cx: &mut Context<Self>) {
        let dialect = self.dialect();
        self.change_lines(|text, selections| toggle_comment(text, selections, dialect), window, cx);
    }

    /// Returns whether it was text with the ends of lines that Windows has. In here, a line ends with `\n` alone, and a
    /// file gets its own ends back when it is saved.
    pub(super) fn paste_from_windows(
        &mut self,
        item: &ClipboardItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // The fields for finding and replacing are in here as well.
        if !self.focus_handle(cx).is_focused(window) {
            return false;
        }
        let Some(pasted) = item.text().filter(|text| text.contains("\r\n")) else { return false };
        let pasted = pasted.replace("\r\n", "\n");
        let carets = self.selected(cx).len();
        // The library then gives a line to each of them, without its end.
        if carets > 1 && pasted.split_terminator('\n').count() == carets {
            return false;
        }
        let paste = |range: Range<usize>| {
            let end = range.start + pasted.len();
            Some((Edit { range, text: pasted.clone() }, end..end))
        };
        self.change_lines(|text, selections| change_parts(text, selections, Range::clone, paste), window, cx);
        true
    }

    /// The places of all carets, the one that the view follows first.
    pub(super) fn selected(&self, cx: &App) -> Vec<Range<usize>> {
        self.state.read(cx).selections().into_iter().map(|(range, _)| range).collect()
    }

    fn change_lines(
        &mut self,
        change: impl FnOnce(&str, &[Range<usize>]) -> Option<LineChange>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((edit, selected)) = change(&self.text(cx), &self.selected(cx)) {
            self.apply(edit, selected, window, cx);
        }
    }

    /// Selects the word at the caret, and with every further call the next place with the same
    /// text, so that typing changes all of them.
    pub(super) fn select_next_occurrence(&mut self, _: &SelectNextOccurrence, _: &mut Window, cx: &mut Context<Self>) {
        let text = self.text(cx);
        let mut selections = self.state.read(cx).selections();
        let last = selections[0].0.clone();
        if last.is_empty() {
            let is_word = |c: char| c.is_alphanumeric() || c == '_';
            let start = text[..last.start].trim_end_matches(is_word).len();
            let end = text.len() - text[last.start..].trim_start_matches(is_word).len();
            return self.go_to(start..end, cx);
        }
        let word = &text[last.clone()];
        let is_free = |start: &usize| !selections.iter().any(|(range, _)| range.start == *start);
        let after = text[last.end..].match_indices(word).map(|(offset, _)| last.end + offset);
        let before = text[..last.start].match_indices(word).map(|(offset, _)| offset);
        let Some(next) = after.chain(before).find(is_free) else { return };
        // The first one is the one that the editor scrolls to.
        selections.insert(0, (next..next + word.len(), false));
        self.state.update(cx, |state, cx| {
            state.unfold_at(state.text().offset_to_position(next), cx);
            state.set_selections(selections, cx);
        });
    }
}
