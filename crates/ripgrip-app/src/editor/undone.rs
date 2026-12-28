//! Puts the carets back where they were when Undo takes back a command.
//!
//! By itself, the library selects what the command has replaced. With carets at both ends of a script that is all of
//! it, and the next letter would take its place.

use std::ops::Range;

use gpui_kit::{Context, component::input::Rope};

use super::SqlEditor;

/// Whoever goes back further finds the replaced text selected.
const MOST: usize = 50;

#[derive(Default)]
pub struct Steps(Vec<Step>);

struct Step {
    /// Before the command.
    text: Rope,
    replaced: Range<usize>,
    selections: Vec<(Range<usize>, bool)>,
}

impl SqlEditor {
    /// Has to come before the command changes the text.
    pub(super) fn remember_carets(&mut self, replaced: Range<usize>, cx: &Context<Self>) {
        let state = self.state.read(cx);
        let Steps(steps) = &mut self.steps;
        if steps.len() == MOST {
            steps.remove(0);
        }
        steps.push(Step { text: state.text().clone(), replaced, selections: state.selections() });
    }

    pub(super) fn follow_undo(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let selected = state.selected_range();
        let is_back = |step: &Step| step.replaced == selected && step.text == *state.text();
        let Some(step) = self.steps.0.iter().rfind(|step| is_back(step)) else { return };
        let selections = step.selections.clone();
        self.state.update(cx, |state, cx| state.set_selections(selections, cx));
    }
}
