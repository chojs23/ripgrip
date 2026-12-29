//! The menu with fixes and with other ways to write the SQL at the caret.

use std::{collections::HashSet, ops::Range};

use crate::language::{self, tr};
use gpui_kit::{
    App, Context, Entity, Result, SharedString, Task, Window,
    component::input::{CodeActionItem, CodeActionProvider, EditorState},
};
use lsp_types::CodeAction;
use ripgrip_db::code::{Change, Check, Problem, changes, fix_all, merge, surround};

use unicode_width::UnicodeWidthStr as _;

use super::{
    SqlEditor, SurroundWith,
    language::SqlLanguage,
    problems::{TurnOff, Wanted},
    undone::replace_in_step,
};
use crate::{action::Action, settings::settings};

const PROVIDER: &str = "sql";
/// A wider title would not fit in the menu. A Chinese character is about as wide as two letters.
const TITLE: usize = 41;

/// An entry of the menu.
pub enum Offer {
    Change(Change),
    /// Shows no more problems of this kind.
    TurnOff(Check),
}

impl Offer {
    fn title(&self) -> String {
        match self {
            Offer::Change(change) => {
                // It can contain SQL from several lines.
                let title = change.title.split_whitespace().collect::<Vec<_>>().join(" ");
                language::message(&title).into_owned()
            }
            Offer::TurnOff(check) => tr!("Turn off “{check}”", check = language::text(check.title())),
        }
    }
}

impl SqlLanguage {
    /// First the fixes for what is wrong at the selection, then other ways to write the same.
    fn changes(&self, text: &str, selection: Range<usize>, cx: &App) -> Vec<Offer> {
        let (workspace, engine) = (self.workspace.read(cx), self.engine.get());
        let catalog = self.catalog(cx);
        let catalog = catalog.as_deref();
        let read_only = workspace.source(self.source.get()).is_some_and(|source| source.read_only);
        let all = Wanted::new(settings(cx), read_only).check(catalog, engine, text);
        let is_here = |problem: &&Problem| problem.range.start <= selection.end && selection.start <= problem.range.end;
        let here: Vec<&Problem> = all.iter().filter(is_here).collect();
        let mut checks: Vec<Check> = Vec::new();
        for problem in &here {
            if !checks.contains(&problem.check) {
                checks.push(problem.check);
            }
        }
        let mut found: Vec<Change> = here.iter().flat_map(|problem| problem.fixes.clone()).collect();
        found.extend(checks.iter().filter_map(|check| fix_all(&all, *check)));
        found.extend(changes(catalog, engine, text, selection.clone()));
        let mut titles = HashSet::new();
        found.retain(|change| titles.insert(change.title.clone()));
        found.into_iter().map(Offer::Change).chain(checks.into_iter().map(Offer::TurnOff)).collect()
    }

    /// Remembers what is offered until the user has picked something.
    fn offer(&self, text: &str, found: Vec<Offer>) -> Vec<CodeAction> {
        let widest = found.iter().map(|offer| offer.title().width()).max().unwrap_or(0).min(TITLE);
        let action = |(position, offer): (usize, &Offer)| {
            let mut title = offer.title();
            if title.width() > TITLE {
                while title.width() >= TITLE {
                    title.pop();
                }
                title.push('…');
            }
            // The menu gets as wide as its first entry, so that one is filled up with spaces.
            if position == 0 {
                title.extend(std::iter::repeat_n('\u{a0}', widest.saturating_sub(title.width())));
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
        let (next_stops, steps) = (self.stops.clone(), self.steps.clone());
        let position = action.data.and_then(|data| data.as_u64()).and_then(|position| usize::try_from(position).ok());
        let Some(offer) = position.and_then(|position| found.into_iter().nth(position)) else {
            return Task::ready(Ok(()));
        };
        // The editor is in use by the caller.
        window.defer(cx, move |window, cx| {
            let Change { edits, stops, .. } = match offer {
                Offer::Change(change) => change,
                Offer::TurnOff(check) => return window.dispatch_action(Box::new(TurnOff(check)), cx),
            };
            state.update(cx, |state, cx| {
                // The places belong to the text that the menu was opened for.
                if *state.text() != text {
                    return;
                }
                let carets = state.selections().into_iter();
                let carets = carets.map(|(range, is_reversed)| if is_reversed { range.start } else { range.end });
                if let Some((edit, carets)) = merge(&text, edits, &carets.collect::<Vec<_>>()) {
                    next_stops.replace(stops);
                    let carets = carets.into_iter().map(|caret| caret..caret).collect();
                    replace_in_step(&steps, state, edit, carets, window, cx);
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
        let text = self.text(cx);
        let around = |selection| surround(self.language.engine.get(), &text, selection, &settings(cx).templates);
        let mut offers = self.selected(cx).into_iter().map(around);
        let mut found = offers.next().unwrap_or_default();
        // At several carets, only what is possible at all of them. Tab cannot go through the blanks of each.
        for others in offers {
            found.retain_mut(|change| {
                let same = others.iter().find(|other| other.title == change.title);
                change.edits.extend(same.iter().flat_map(|same| same.edits.clone()));
                change.stops.clear();
                same.is_some()
            });
        }
        self.present(&text, found.into_iter().map(Offer::Change).collect(), cx);
    }

    fn present(&mut self, text: &str, found: Vec<Offer>, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let actions = self.language.offer(text, found);
        if actions.is_empty() {
            return cx.emit(Action::info(tr!("Nothing to change at the caret")));
        }
        let items = actions.into_iter().map(|action| CodeActionItem { provider_id: PROVIDER.into(), action });
        self.state.update(cx, |state, cx| state.present_code_actions(items.collect(), cx));
    }
}
