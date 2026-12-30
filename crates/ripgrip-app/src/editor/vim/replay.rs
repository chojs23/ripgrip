//! Undo takes back all that was typed in one go in the insert mode. The library has a step for each part of it.

use gpui_kit::{Context, Task, Window, component::input::Redo, component::input::Rope, component::input::Undo};
use ripgrip_sql::Edit;

use crate::editor::SqlEditor;

/// Whoever goes back further undoes the steps of the library.
const MOST: usize = 200;

#[derive(Default)]
pub(super) struct History {
    typing: Option<Typing>,
    done: Vec<Typed>,
    undone: Vec<Typed>,
    replay: Option<Replay>,
}

/// The user is in the insert mode.
struct Typing {
    before: Rope,
    caret: usize,
    changes: usize,
}

struct Typed {
    before: Rope,
    caret: usize,
    after: Rope,
    /// The library has at most so many steps for it.
    steps: usize,
}

struct Replay {
    undo: bool,
    times: usize,
    /// The text to reach before the next one of these times, and how many steps it can take.
    goal: Option<(Rope, usize)>,
    /// The text before all of it.
    from: Rope,
    /// Where the caret was when the user began to type.
    caret: Option<usize>,
    /// Ends it if there is nothing left to undo.
    _end: Task<()>,
}

impl History {
    /// Runs after each key of Vim, with the text and the caret before it, the text now, and how many changes there are
    /// between them.
    pub fn follow(&mut self, is_typing: bool, (before, caret): (&Rope, usize), (after, changes): (&Rope, usize)) {
        if is_typing {
            self.typing = Some(Typing { before: before.clone(), caret, changes: 0 });
        } else if let Some(typing) = self.typing.take()
            && typing.before != *after
        {
            if self.done.len() == MOST {
                self.done.remove(0);
            }
            let (before, caret, steps) = (typing.before, typing.caret, typing.changes + changes);
            self.done.push(Typed { before, caret, after: after.clone(), steps });
            self.undone.clear();
        }
    }

    pub fn stop_replay(&mut self) {
        self.replay = None;
    }

    /// Whether the library has to go one more step.
    fn has_next(&mut self, text: &Rope) -> bool {
        let Some(replay) = &mut self.replay else { return false };
        if let Some((goal, left)) = &mut replay.goal
            && *left > 0
            && goal != text
        {
            *left -= 1;
            return true;
        }
        replay.goal = None;
        if replay.times == 0 {
            return false;
        }
        replay.times -= 1;
        let (from, to) = match replay.undo {
            true => (&mut self.done, &mut self.undone),
            false => (&mut self.undone, &mut self.done),
        };
        let starts_here = |typed: &mut Typed| *text == if replay.undo { &typed.after } else { &typed.before }.clone();
        let typed = from.pop_if(starts_here);
        replay.caret = typed.as_ref().filter(|_| replay.undo).map(|typed| typed.caret);
        if let Some(typed) = typed {
            let goal = if replay.undo { &typed.before } else { &typed.after };
            replay.goal = Some((goal.clone(), typed.steps.saturating_sub(1)));
            to.push(typed);
        }
        true
    }
}

impl SqlEditor {
    /// Undoes or does again as many changes.
    pub(super) fn replay(&mut self, undo: bool, times: usize, window: &mut Window, cx: &mut Context<Self>) {
        let end = cx.spawn(async move |editor, cx| {
            let _ = editor.update(cx, |editor, _| editor.vim.as_mut().map(|keys| keys.history.stop_replay()));
        });
        let from = self.rope(cx);
        if let Some(keys) = &mut self.vim {
            keys.history.replay = Some(Replay { undo, times, goal: None, from, caret: None, _end: end });
            self.go_on(window, cx);
        }
    }

    /// The change was either typed, or made by a step of the library that was asked for.
    pub(super) fn count_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(keys) = &mut self.vim else { return };
        if let Some(typing) = &mut keys.history.typing {
            typing.changes += 1;
        }
        if keys.history.replay.is_some() {
            // The carets are not where they belong yet.
            cx.defer_in(window, Self::go_on);
        }
    }

    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.rope(cx);
        let Some(keys) = &mut self.vim else { return };
        if keys.history.has_next(&text) {
            let is_undo = keys.history.replay.as_ref().is_some_and(|replay| replay.undo);
            // The editor next to this one can be the one that knows the steps.
            return window.dispatch_action(if is_undo { Box::new(Undo) } else { Box::new(Redo) }, cx);
        }
        let Some(replay) = keys.history.replay.take() else { return };
        let selected = self.selected_range(cx);
        let changed = || Edit::between(&replay.from.to_string(), &text.to_string()).map(|edit| edit.range.start);
        let caret = replay.caret.or_else(|| if selected.is_empty() { None } else { changed() });
        let caret = caret.unwrap_or(selected.start);
        self.state.update(cx, |state, cx| state.set_selected_range(caret..caret, cx));
    }

    /// The user goes back while typing, so it is not one step any more.
    pub(in crate::editor) fn split_typing(&mut self) {
        if let Some(keys) = &mut self.vim {
            keys.history.typing = None;
        }
    }
}
