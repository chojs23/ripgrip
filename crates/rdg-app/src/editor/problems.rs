//! Underlines what is wrong with the SQL.

use std::{ops::Range, sync::Arc, time::Duration};

use crate::language;
use gpui_kit::{
    Context, Task,
    component::{
        highlighter::{Diagnostic, DiagnosticSeverity},
        input::RopeExt as _,
    },
};
use rdg_db::{
    Catalog,
    code::{Problem, check},
};

use super::SqlEditor;

/// Up to this many bytes are checked while the user types. The check of a longer text could be
/// noticed, so it runs in the background.
const SMALL: usize = 50_000;
/// How long typing has to pause before a long text is looked at.
pub const PAUSE: Duration = Duration::from_millis(400);

#[derive(Default)]
pub struct Problems {
    pub found: Vec<Problem>,
    /// Where the last run failed, and why.
    error: Option<(Range<usize>, String)>,
    /// The structure that the text was checked with.
    pub catalog: Option<Arc<Catalog>>,
    check: Option<Task<()>>,
}

impl SqlEditor {
    /// Checks a text that is new, so that the error of the last run says nothing about it.
    pub(super) fn check_new_text(&mut self, cx: &mut Context<Self>) {
        self.problems.error = None;
        self.find_problems(cx);
    }

    pub(super) fn find_problems(&mut self, cx: &mut Context<Self>) {
        if self.read_only || self.is_template {
            return;
        }
        let (source, engine) = (self.language.source.get(), self.language.engine.get());
        let workspace = self.language.workspace.read(cx);
        let is_locked = workspace.source(source).is_some_and(|source| source.read_only);
        self.problems.catalog = workspace.shared_catalog(source);
        let (catalog, text) = (self.problems.catalog.clone(), self.text(cx));
        if text.len() <= SMALL {
            self.problems.found = check(catalog.as_deref(), engine, &text, is_locked);
            self.problems.check = None;
            return self.mark_problems(cx);
        }
        self.problems.found.clear();
        self.mark_problems(cx);
        self.problems.check = Some(cx.spawn(async move |editor, cx| {
            cx.background_executor().timer(PAUSE).await;
            let check = async move { check(catalog.as_deref(), engine, &text, is_locked) };
            let found = cx.background_executor().spawn(check).await;
            // A change of the text in the meantime has replaced this task.
            let _ = editor.update(cx, |editor, cx| {
                editor.problems.found = found;
                editor.mark_problems(cx);
            });
        }));
    }

    /// Underlines the word where a statement failed.
    pub fn show_error(&mut self, offset: usize, message: &str, cx: &mut Context<Self>) {
        let text = self.text(cx);
        let Some(rest) = text.get(offset..) else { return };
        let word = rest.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(rest.len());
        let length = word.max(rest.chars().next().map_or(0, char::len_utf8));
        self.problems.error = Some((offset..offset + length, message.to_owned()));
        self.mark_problems(cx);
    }

    pub fn clear_error(&mut self, cx: &mut Context<Self>) {
        self.problems.error = None;
        self.mark_problems(cx);
    }

    fn mark_problems(&mut self, cx: &mut Context<Self>) {
        let Problems { found, error, .. } = &self.problems;
        let severity = |problem: &Problem| match problem.is_hint {
            true => DiagnosticSeverity::Hint,
            false => DiagnosticSeverity::Warning,
        };
        let mut marks: Vec<_> =
            found.iter().map(|p| (p.range.clone(), language::message(&p.message).into_owned(), severity(p))).collect();
        marks.extend(
            error
                .clone()
                .map(|(range, message)| (range, language::message(&message).into_owned(), DiagnosticSeverity::Error)),
        );
        // The editor looks them up by their place.
        marks.sort_by_key(|(range, ..)| range.start);
        self.state.update(cx, |state, cx| {
            let text = state.text().clone();
            let shown = state.diagnostics_mut().filter(|shown| !shown.is_empty() || !marks.is_empty());
            let Some(shown) = shown else { return };
            shown.reset(&text);
            shown.extend(marks.into_iter().map(|(range, message, severity)| {
                let range = text.offset_to_position(range.start)..text.offset_to_position(range.end);
                Diagnostic::new(range, message).with_severity(severity)
            }));
            cx.notify();
        });
    }
}
