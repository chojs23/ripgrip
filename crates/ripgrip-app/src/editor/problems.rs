//! Underlines what is wrong with the SQL.

use std::{collections::BTreeSet, ops::Range, sync::Arc, time::Duration};

use crate::{
    action::Action,
    language::{self, tr},
    settings::{self, settings},
    theme::Palette,
};
use gpui_kit::{
    App, Context, Hsla, Task, Window,
    assets::IconName,
    component::{
        highlighter::{Diagnostic, DiagnosticSeverity},
        input::RopeExt as _,
    },
};
use ripgrip_db::{
    Catalog, Engine, Settings,
    code::{Check, Problem, brief_tables, check},
};
use ripgrip_sql::ParameterStyles;

use super::SqlEditor;

/// Up to this many bytes are checked while the user types. The check of a longer text could be
/// noticed, so it runs in the background.
const SMALL: usize = 50_000;
/// How long typing has to pause before a long text is looked at.
pub const PAUSE: Duration = Duration::from_millis(400);

/// How bad a problem is, with the worst first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// The last run has failed there.
    Error,
    Warning,
    Hint,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Error, Level::Warning, Level::Hint];

    fn of(problem: &Problem) -> Self {
        if problem.is_hint { Level::Hint } else { Level::Warning }
    }

    pub fn look(self, colors: &Palette) -> (IconName, Hsla) {
        match self {
            Level::Error => (IconName::CircleX, colors.danger),
            Level::Warning => (IconName::TriangleAlert, colors.warning),
            Level::Hint => (IconName::Lightbulb, colors.text_muted),
        }
    }
}

/// Something wrong with the text, and where.
pub struct Finding {
    pub start: usize,
    /// The line and the column, both from 1.
    pub at: (u32, u32),
    pub message: String,
    pub level: Level,
}

#[derive(Default)]
pub struct Problems {
    pub found: Vec<Problem>,
    /// Where the last run failed, and why.
    error: Option<(Range<usize>, String)>,
    /// The structure that the text was checked with.
    pub catalog: Option<Arc<Catalog>>,
    check: Option<Task<()>>,
    /// How many there are of each [`Level`].
    pub counts: [usize; 3],
    /// The lines with problems, with the place and the level of the worst one there.
    pub lines: Vec<(usize, usize, Level)>,
    /// Counts the changes of the first two.
    version: usize,
}

/// Picked in the menu of a problem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = editor, no_json)]
pub struct TurnOff(pub Check);

/// What the user wants to know about.
pub struct Wanted {
    styles: ParameterStyles,
    ignored: BTreeSet<String>,
    read_only: bool,
}

impl Wanted {
    pub fn new(settings: &Settings, read_only: bool) -> Self {
        Self { styles: settings.parameters.styles(), ignored: settings.ignored_checks.clone(), read_only }
    }

    pub fn check(&self, catalog: Option<&Catalog>, engine: Engine, text: &str) -> Vec<Problem> {
        let hidden = self.styles.hide(text, engine.dialect());
        let mut found = check(catalog, engine, &hidden.text, self.read_only);
        // Nobody knows yet what will be in the place of a parameter.
        found.retain(|problem| !hidden.has_any_in(&problem.range) && !self.ignored.contains(problem.check.id()));
        found
    }
}

impl SqlEditor {
    /// Checks a text that is new, so that the error of the last run says nothing about it.
    pub(super) fn check_new_text(&mut self, cx: &mut Context<Self>) {
        self.problems.error = None;
        self.find_problems(cx);
    }

    /// This is no SQL, so there is nothing to look for.
    pub fn leave_unchecked(&mut self, cx: &mut Context<Self>) {
        self.is_unchecked = true;
        self.problems.found.clear();
        self.problems.check = None;
        self.mark_problems(cx);
    }

    pub(super) fn find_problems(&mut self, cx: &mut Context<Self>) {
        if self.read_only || self.is_template || self.is_unchecked {
            return;
        }
        let (source, engine) = (self.language.source.get(), self.language.engine.get());
        let workspace = self.language.workspace.read(cx);
        let is_locked = workspace.source(source).is_some_and(|source| source.read_only);
        self.problems.catalog = self.language.catalog(cx);
        let (catalog, text) = (self.problems.catalog.clone(), self.rope(cx));
        let wanted = Wanted::new(settings(cx), is_locked);
        let brief = move |catalog: Option<&Catalog>, text: &str| {
            catalog.map(|catalog| brief_tables(catalog, engine, text)).unwrap_or_default()
        };
        if text.len() <= SMALL {
            let text = text.to_string();
            workspace.look_closer(source, brief(catalog.as_deref(), &text));
            self.problems.found = wanted.check(catalog.as_deref(), engine, &text);
            self.problems.check = None;
            return self.mark_problems(cx);
        }
        self.problems.found.clear();
        self.mark_problems(cx);
        self.problems.check = Some(cx.spawn(async move |editor, cx| {
            cx.background_executor().timer(PAUSE).await;
            let check = async move {
                let (catalog, text) = (catalog.as_deref(), text.to_string());
                (brief(catalog, &text), wanted.check(catalog, engine, &text))
            };
            let (brief, found) = cx.background_executor().spawn(check).await;
            // A change of the text in the meantime has replaced this task.
            let _ = editor.update(cx, |editor, cx| {
                editor.language.workspace.read(cx).look_closer(source, brief);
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

    /// All that is wrong, from the start of the text to its end.
    pub fn findings(&self, cx: &App) -> Vec<Finding> {
        let Problems { found, error, .. } = &self.problems;
        let text = self.state.read(cx).text();
        let finding = |start: usize, message: &str, level| {
            let place = text.offset_to_position(start);
            let message = language::message(message).into_owned();
            Finding { start, at: (place.line + 1, place.character + 1), message, level }
        };
        let errors = error.iter().map(|(range, message)| finding(range.start, message, Level::Error));
        let warnings = found.iter().map(|problem| finding(problem.range.start, &problem.message, Level::of(problem)));
        let mut all: Vec<_> = errors.chain(warnings).collect();
        all.sort_by_key(|finding| finding.start);
        all
    }

    pub fn problems_version(&self) -> usize {
        self.problems.version
    }

    pub fn worst_finding(&self) -> Option<Level> {
        Level::ALL.into_iter().zip(self.problems.counts).find(|(_, count)| *count > 0).map(|(level, _)| level)
    }

    /// A long script can have thousands of problems, and these are asked for in every frame.
    fn count_problems(&mut self, cx: &App) {
        let text = self.state.read(cx).text();
        let Problems { found, error, counts, lines, .. } = &mut self.problems;
        let errors = error.iter().map(|(range, _)| (range.start, Level::Error));
        let all = errors.chain(found.iter().map(|problem| (problem.range.start, Level::of(problem))));
        *counts = [0; 3];
        *lines = all
            .map(|(start, level)| {
                counts[level as usize] += 1;
                (text.offset_to_point(start).row, start, level)
            })
            .collect();
        lines.sort_unstable_by_key(|(line, start, level)| (*line, *level, *start));
        lines.dedup_by_key(|(line, ..)| *line);
    }

    /// Goes to the next place with a problem, or to the one before, and says what it is.
    pub(super) fn go_to_problem(&mut self, forward: bool, cx: &mut Context<Self>) {
        let (caret, mut all) = (self.caret(cx), self.findings(cx));
        // From the last one it goes on with the first.
        let next = match forward {
            true => all.iter().position(|finding| finding.start > caret).unwrap_or(0),
            false => all.iter().rposition(|finding| finding.start < caret).unwrap_or(all.len().saturating_sub(1)),
        };
        if all.is_empty() {
            return cx.emit(Action::info(tr!("No problems found")));
        }
        let Finding { start, message, .. } = all.swap_remove(next);
        self.jump(start, cx);
        cx.emit(Action::info(message));
    }

    pub(super) fn turn_off(&mut self, TurnOff(check): &TurnOff, _: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.language.workspace.clone();
        let saved = settings::change(&workspace, cx, |settings| {
            settings.ignored_checks.insert(check.id().to_owned());
        });
        let check = language::text(check.title());
        cx.emit(match saved {
            Ok(()) => Action::info(tr!("“{check}” is off", check)),
            Err(error) => Action::error(language::message(&error.message)),
        });
    }

    pub fn clear_error(&mut self, cx: &mut Context<Self>) {
        self.problems.error = None;
        self.mark_problems(cx);
    }

    fn mark_problems(&mut self, cx: &mut Context<Self>) {
        self.problems.version += 1;
        self.count_problems(cx);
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
        cx.notify();
    }
}
