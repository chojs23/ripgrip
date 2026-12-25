//! Answers the questions of the editor library about SQL: what can be typed, and where a name
//! is declared.

use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
};

use gpui_kit::{
    App, Entity, Result, Task, Window,
    component::input::{CompletionProvider, DefinitionProvider, Rope, RopeExt as _},
};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionResponse, CompletionTextEdit, CompletionTriggerKind, LocationLink,
};
use rdg_db::{
    Engine,
    code::Change,
    complete::{Candidate, CandidateKind, complete},
    navigate::{Declaration, declaration},
};
use uuid::Uuid;

use crate::workspace::Workspace;

/// Where a declaration is, for the editor. It can only go to places in its own text.
const IN_TEXT: &str = "sql:text";
pub const IN_DATABASE: &str = "sql:database";

/// Answers what the editor wants to know about its text. This is shared with the editor,
/// which must not be read while it asks.
#[derive(Clone)]
pub struct SqlLanguage {
    pub workspace: Entity<Workspace>,
    pub source: Rc<Cell<Uuid>>,
    pub engine: Rc<Cell<Engine>>,
    pub popup_open: Rc<Cell<bool>>,
    /// More than one, so that typing goes to several places.
    pub has_carets: Rc<Cell<bool>>,
    /// The changes in the open menu, and the text that they belong to.
    pub offered: Rc<RefCell<(String, Vec<Change>)>>,
}

impl SqlLanguage {
    pub fn declaration(&self, text: &str, offset: usize, cx: &App) -> Option<(Range<usize>, Declaration)> {
        declaration(self.workspace.read(cx).catalog(self.source.get()), self.engine.get(), text, offset)
    }
}

impl DefinitionProvider for SqlLanguage {
    fn definitions(&self, text: &Rope, offset: usize, _: &mut Window, cx: &mut App) -> Task<Result<Vec<LocationLink>>> {
        let range = |range: Range<usize>| lsp_types::Range {
            start: text.offset_to_position(range.start),
            end: text.offset_to_position(range.end),
        };
        let found = self.declaration(&text.to_string(), offset, cx).map(|(name, declaration)| {
            let (uri, target) = match declaration {
                Declaration::Here(place) => (IN_TEXT, place),
                // The answer to this can hold no object, only the question again.
                Declaration::Object { .. } => (IN_DATABASE, name.clone()),
            };
            LocationLink {
                origin_selection_range: Some(range(name)),
                target_uri: uri.parse().expect("a constant"),
                target_range: range(target.clone()),
                target_selection_range: range(target),
            }
        });
        Task::ready(Ok(found.into_iter().collect()))
    }
}

impl CompletionProvider for SqlLanguage {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        trigger: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let sql = text.to_string();
        let completion = complete(self.workspace.read(cx).catalog(self.source.get()), self.engine.get(), &sql, offset);
        let typed = &sql[completion.replace.clone()];
        // Nothing left to complete once the only match is already typed out.
        let done = completion.candidates.first().is_none_or(|c| c.insert.eq_ignore_ascii_case(typed));
        let explicit = trigger.trigger_kind == CompletionTriggerKind::INVOKED;
        let wanted = explicit || !typed.is_empty() || sql[..offset].ends_with('.');
        let mut items = Vec::new();
        if wanted && !done {
            let replace = lsp_types::Range {
                start: text.offset_to_position(completion.replace.start),
                end: text.offset_to_position(completion.replace.end),
            };
            items.extend(completion.candidates.into_iter().map(|candidate| item(candidate, replace)));
        }
        Task::ready(Ok(CompletionResponse::Array(items)))
    }

    /// The popup opens while a name is typed. Once open, every change updates it.
    fn is_completion_trigger(&self, _: usize, typed: &str, _: &mut App) -> bool {
        // A new name for several places is up to the user.
        !self.has_carets.get()
            && (self.popup_open.get()
                || typed.ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '"' | '`')))
    }
}

fn item(candidate: Candidate, replace: lsp_types::Range) -> CompletionItem {
    let kind = match candidate.kind {
        CandidateKind::Column => "column",
        CandidateKind::Table => "table",
        CandidateKind::View => "view",
        CandidateKind::Schema => "schema",
        CandidateKind::Function => "function",
        CandidateKind::Keyword => "",
    };
    let detail = if candidate.detail.is_empty() { kind.to_owned() } else { candidate.detail };
    CompletionItem {
        label: candidate.label,
        detail: Some(detail),
        text_edit: Some(CompletionTextEdit::Edit(lsp_types::TextEdit { range: replace, new_text: candidate.insert })),
        ..Default::default()
    }
}
