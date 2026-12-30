//! Puts the carets back where they were when Undo takes back a command, or Redo does it again.
//!
//! By itself, the library selects what the command has replaced. With carets at both ends of a script that is all of
//! it, and the next letter would take its place.

use std::{cell::RefCell, ops::Range};

use gpui_kit::{
    Context, Window,
    component::input::{EditorState, Rope},
};
use ripgrip_sql::Edit;

use super::SqlEditor;

/// Whoever goes back further finds the replaced text selected.
const MOST: usize = 50;

#[derive(Default)]
pub struct Steps {
    done: Vec<Step>,
    /// Redo can do them again until the user changes the text.
    undone: Vec<Step>,
    /// The text after the last Undo or Redo.
    replayed: Option<Rope>,
}

struct Step {
    before: Moment,
    /// What Undo of the library selects. An edit by hand can go between the same two texts, but it does not leave a
    /// selection that goes backwards over this place.
    replaced: Range<usize>,
    after: Moment,
}

struct Moment {
    text: Rope,
    selections: Vec<(Range<usize>, bool)>,
}

impl Moment {
    fn of(state: &EditorState) -> Self {
        Self { text: state.text().clone(), selections: state.selections() }
    }
}

impl Steps {
    fn add(&mut self, step: Step) {
        self.undone.clear();
        if self.done.len() == MOST {
            self.done.remove(0);
        }
        self.done.push(step);
    }

    /// The selections after Undo, if that has taken back the last step.
    fn undo(&mut self, from: Moment, state: &EditorState) -> Option<Vec<(Range<usize>, bool)>> {
        let is_it = |step: &mut Step| {
            step.after.text == from.text
                && state.selections() == [(step.replaced.clone(), true)]
                && step.before.text == *state.text()
        };
        let mut step = self.done.pop_if(is_it)?;
        step.after = from;
        let selections = step.before.selections.clone();
        self.undone.push(step);
        Some(selections)
    }

    /// The selections after Redo, if that has done the last undone step again.
    fn redo(&mut self, from: &Moment, state: &EditorState) -> Option<Vec<(Range<usize>, bool)>> {
        let is_it = |step: &mut Step| step.before.text == from.text && step.after.text == *state.text();
        let step = self.undone.pop_if(is_it)?;
        let selections = step.after.selections.clone();
        self.done.push(step);
        Some(selections)
    }

    /// Runs after each change. A new edit ends what Redo can do.
    pub fn follow(&mut self, text: &Rope) {
        if !self.undone.is_empty() && self.replayed.as_ref() != Some(text) {
            self.undone.clear();
        }
    }
}

/// Changes the text in a way that one Undo takes back.
pub fn replace_in_step(
    steps: &RefCell<Steps>,
    state: &mut EditorState,
    mut edit: Edit,
    selected: Vec<Range<usize>>,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let before = Moment::of(state);
    if before.text.slice(edit.range.clone()) != edit.text.as_str() {
        // Only a range that is not empty has a direction.
        if edit.range.is_empty() {
            let text = before.text.to_string();
            if let Some(letter) = text[..edit.range.start].chars().next_back() {
                edit.range.start -= letter.len_utf8();
                edit.text.insert(0, letter);
            } else if let Some(letter) = text.chars().next() {
                edit.range.end += letter.len_utf8();
                edit.text.push(letter);
            }
        }
        let replaced = edit.range.clone();
        state.set_selected_range_with_direction(edit.range, true, cx);
        state.replace(edit.text, window, cx);
        let after = Moment::of(state);
        steps.borrow_mut().add(Step { before, replaced, after });
    }
    state.set_selections(selected.into_iter().map(|range| (range, false)).collect(), cx);
}

impl SqlEditor {
    /// Runs right before the library does it.
    pub(super) fn follow_replay(&mut self, undo: bool, cx: &mut Context<Self>) {
        let from = Moment::of(self.state.read(cx));
        self.split_typing();
        let editor = cx.entity();
        cx.defer(move |cx| {
            editor.update(cx, |editor, cx| {
                let state = editor.state.read(cx);
                let mut steps = editor.language.steps.borrow_mut();
                steps.replayed = Some(state.text().clone());
                let selections = if undo { steps.undo(from, state) } else { steps.redo(&from, state) };
                drop(steps);
                if let Some(selections) = selections {
                    editor.state.update(cx, |state, cx| state.set_selections(selections, cx));
                }
                if editor.vim_caret().is_some() {
                    let selected = editor.after_undo(editor.selected_range(cx));
                    editor.state.update(cx, |state, cx| state.set_selected_range(selected, cx));
                }
            });
        });
    }
}
