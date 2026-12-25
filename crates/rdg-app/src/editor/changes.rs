//! The menu with fixes and with other ways to write the SQL at the caret.

use std::ops::Range;

use crate::language::{self, tr};
use gpui_kit::{
    App, Context, Entity, Result, SharedString, Task, Window,
    component::input::{CodeActionItem, CodeActionProvider, EditorState},
};
use lsp_types::CodeAction;
use rdg_db::code::{Change, changes, merge, surround};

use super::{SqlEditor, SurroundWith, language::SqlLanguage, replace};
use crate::{action::Action, settings::settings};

const PROVIDER: &str = "sql";
/// A longer title would not fit in the menu.
const TITLE: usize = 41;

impl SqlLanguage {
    fn changes(&self, text: &str, selection: Range<usize>, cx: &App) -> Vec<Change> {
        changes(self.workspace.read(cx).catalog(self.source.get()), self.engine.get(), text, selection)
    }

    /// Remembers the changes until the user has picked one of them.
    fn offer(&self, text: &str, found: Vec<Change>) -> Vec<CodeAction> {
        let length = |change: &Change| language::message(&change.title).chars().count();
        let longest = found.iter().map(length).max().unwrap_or(0).min(TITLE);
        let action = |(position, change): (usize, &Change)| {
            let mut title: String = language::message(&change.title).split_whitespace().collect::<Vec<_>>().join(" ");
            if length(change) > TITLE {
                title = title.chars().take(TITLE - 1).chain(['…']).collect();
            }
            // The menu gets as wide as its first entry, so that one is filled up with spaces.
            // All letters in it have the same width.
            if position == 0 {
                title.extend(std::iter::repeat_n('\u{a0}', longest.saturating_sub(title.chars().count())));
            }
            CodeAction { title, data: Some(position.into()), ..Default::default() }
        };
        let actions = found.iter().enumerate().map(action).collect();
        self.offered.replace((text.to_owned(), found));
        actions
    }
}

impl CodeActionProvider for SqlLanguage {
    fn id(&self) -> SharedString {
        PROVIDER.into()
    }

    fn code_actions(
        &self,
        state: Entity<EditorState>,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<CodeAction>>> {
        let text = state.read(cx).text().to_string();
        Task::ready(Ok(self.offer(&text, self.changes(&text, range, cx))))
    }

    fn perform_code_action(
        &self,
        state: Entity<EditorState>,
        action: CodeAction,
        _: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<()>> {
        let (text, found) = self.offered.take();
        let next_stops = self.stops.clone();
        let position = action.data.and_then(|data| data.as_u64()).and_then(|position| usize::try_from(position).ok());
        let change = position.and_then(|position| found.into_iter().nth(position));
        // The editor is in use by the caller.
        window.defer(cx, move |window, cx| {
            state.update(cx, |state, cx| {
                // The places belong to the text that the menu was opened for.
                let change = change.filter(|_| *state.text() == text);
                let Some(Change { edits, stops, .. }) = change else { return };
                if let Some((edit, caret)) = merge(&text, edits, state.cursor()) {
                    next_stops.replace(stops);
                    replace(state, edit, caret..caret, window, cx);
                }
            });
        });
        Task::ready(Ok(()))
    }
}

impl SqlEditor {
    pub(super) fn show_changes(&mut self, cx: &mut Context<Self>) {
        let (text, selection) = (self.text(cx), self.state.read(cx).selected_range());
        self.present(&text, self.language.changes(&text, selection, cx), cx);
    }

    pub(super) fn surround(&mut self, _: &SurroundWith, _: &mut Window, cx: &mut Context<Self>) {
        let (text, selection) = (self.text(cx), self.state.read(cx).selected_range());
        self.present(&text, surround(self.language.engine.get(), &text, selection, &settings(cx).templates), cx);
    }

    fn present(&mut self, text: &str, found: Vec<Change>, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let actions = self.language.offer(text, found);
        if actions.is_empty() {
            return cx.emit(Action::info(tr!("There is nothing to change at the caret")));
        }
        let items = actions.into_iter().map(|action| CodeActionItem { provider_id: PROVIDER.into(), action });
        self.state.update(cx, |state, cx| state.present_code_actions(items.collect(), cx));
    }
}
