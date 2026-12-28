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

use super::{SqlEditor, replace};

/// Whoever goes back further finds the replaced text selected.
const MOST: usize = 50;

#[derive(Default)]
pub struct Steps {
    all: Vec<Step>,
    /// How many of them are done. Redo can do the others again.
    done: usize,
}

struct Step {
    before: Moment,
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
        self.all.truncate(self.done);
        if self.all.len() == MOST {
            self.all.remove(0);
        }
        self.all.push(step);
        self.done = self.all.len();
    }

    /// The selections after Undo or Redo, if that has gone over the next step.
    fn replay(&mut self, undo: bool, old: &Rope, new: &Rope) -> Option<Vec<(Range<usize>, bool)>> {
        let index = if undo { self.done.checked_sub(1)? } else { self.done };
        let Step { before, after } = self.all.get(index)?;
        let (from, to) = if undo { (after, before) } else { (before, after) };
        if from.text != *old || to.text != *new {
            return None;
        }
        self.done = if undo { index } else { index + 1 };
        Some(to.selections.clone())
    }
}

/// Does what [`replace`] does as a step.
pub fn replace_in_step(
    steps: &RefCell<Steps>,
    state: &mut EditorState,
    edit: Edit,
    selected: Vec<Range<usize>>,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let before = Moment::of(state);
    replace(state, edit, selected, window, cx);
    let after = Moment::of(state);
    if before.text != after.text {
        steps.borrow_mut().add(Step { before, after });
    }
}

impl SqlEditor {
    /// Runs right before the library does it.
    pub(super) fn follow_replay(&mut self, undo: bool, cx: &mut Context<Self>) {
        let old = self.state.read(cx).text().clone();
        let editor = cx.entity();
        cx.defer(move |cx| {
            editor.update(cx, |editor, cx| {
                let replayed = editor.language.steps.borrow_mut().replay(undo, &old, editor.state.read(cx).text());
                if let Some(selections) = replayed {
                    editor.state.update(cx, |state, cx| state.set_selections(selections, cx));
                }
            });
        });
    }
}
