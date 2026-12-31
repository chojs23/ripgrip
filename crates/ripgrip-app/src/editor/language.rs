//! Answers the questions of the editor library about SQL: what can be typed, and where a name
//! is declared.

use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
    sync::Arc,
};

use gpui_kit::{
    App, AppContext as _, Entity, Result, Task, Window,
    component::input::{CompletionProvider, DefinitionProvider, HoverProvider, InlayHintProvider, Rope, RopeExt as _},
};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionResponse, CompletionTextEdit, CompletionTriggerKind, Documentation,
    Hover, HoverContents, InlayHint, InlayHintKind, InlayHintLabel, LocationLink, MarkupContent, MarkupKind,
};
use ripgrip_db::{
    Catalog, Engine,
    code::{describe, describe_call, hints},
    complete::{Candidate, CandidateKind, Clause, Wishes, complete, complete_clause},
    navigate::{Declaration, declaration},
};
use uuid::Uuid;

use super::{
    changes::Offer,
    highlight::{LONG_STATEMENT, Script},
    undone::Steps,
};
use crate::{
    app::macros,
    language::{self, tr},
    settings::settings,
    workspace::Workspace,
};

/// Where a declaration is, for the editor. It can only go to places in its own text.
const IN_TEXT: &str = "sql:text";
pub const IN_DATABASE: &str = "sql:database";

/// How much of the chosen candidate the user has typed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Typed {
    #[default]
    Part,
    /// All of it, and there are others to choose from.
    All,
    /// All of it, and there is no other.
    AllOfOnly,
}

/// Answers what the editor wants to know about its text. This is shared with the editor,
/// which must not be read while it asks.
#[derive(Clone)]
pub struct SqlLanguage {
    pub workspace: Entity<Workspace>,
    pub source: Rc<Cell<Uuid>>,
    /// What names without a schema mean, unless that is the default one of the data source.
    pub schema: Rc<RefCell<Option<String>>>,
    pub engine: Rc<Cell<Engine>>,
    pub popup_open: Rc<Cell<bool>>,
    /// What this says is about the open popup.
    pub typed: Rc<Cell<Typed>>,
    /// More than one, so that typing goes to several places.
    pub has_carets: Rc<Cell<bool>>,
    /// The next description may be that of the function around the place.
    pub around: Rc<Cell<bool>>,
    /// The candidates in the open popup that have places to fill in.
    pub templates: Rc<RefCell<Offered>>,
    /// What the open menu has, and the text that they belong to.
    pub offered: Rc<RefCell<(String, Vec<Offer>)>>,
    /// The places to fill in of the change that was picked last.
    pub stops: Rc<RefCell<Vec<Range<usize>>>>,
    /// The commands that Undo can take back.
    pub steps: Rc<RefCell<Steps>>,
    pub script: Script,
    /// Set if the text is only a part of the query of a table.
    pub part: Option<Part>,
}

/// The schema and the name of the table are shared, as it can get another name.
#[derive(Clone)]
pub struct Part {
    pub clause: Clause,
    pub table: Rc<RefCell<(String, String)>>,
}

/// What was typed for the popup, and its candidates with places to fill in.
#[derive(Default)]
pub struct Offered {
    text: String,
    replace: Range<usize>,
    candidates: Vec<Candidate>,
}

impl Offered {
    pub fn is_empty(&self) -> bool {
        self.candidates.is_empty()
    }

    pub fn typed(&self) -> &str {
        &self.text[self.replace.clone()]
    }

    /// The places to fill in, if one of the candidates has turned the old text into this one.
    pub fn accepted(&self, text: &str) -> Option<Vec<Range<usize>>> {
        let after = &self.text[self.replace.end..];
        let mut places = self.candidates.iter().map(|candidate| {
            let start = candidate.start.unwrap_or(self.replace.start);
            let is_it = text.len() == start + candidate.insert.len() + after.len()
                && text.starts_with(&self.text[..start])
                && text[start..].starts_with(&candidate.insert)
                && text.ends_with(after);
            is_it.then(|| candidate.stops.iter().map(|stop| start + stop.start..start + stop.end).collect())
        });
        places.find_map(|places| places)
    }
}

impl SqlLanguage {
    pub fn new(workspace: &Entity<Workspace>, source: Uuid, engine: Engine) -> Self {
        Self {
            workspace: workspace.clone(),
            source: Rc::new(Cell::new(source)),
            schema: Rc::default(),
            engine: Rc::new(Cell::new(engine)),
            popup_open: Rc::default(),
            typed: Rc::default(),
            has_carets: Rc::default(),
            around: Rc::default(),
            templates: Rc::default(),
            offered: Rc::default(),
            stops: Rc::default(),
            steps: Rc::default(),
            script: Script::default(),
            part: None,
        }
    }

    /// The structure of the data source, as the session of the text sees it.
    pub fn catalog(&self, cx: &App) -> Option<Arc<Catalog>> {
        self.workspace.read(cx).catalog_in(self.source.get(), self.schema.borrow().as_deref())
    }

    pub fn declaration(&self, text: &Rope, offset: usize, cx: &App) -> Option<(Range<usize>, Declaration)> {
        let (catalog, engine) = (self.catalog(cx), self.engine.get());
        let (catalog, script) = (catalog.as_deref(), self.script.follow(text, engine, cx));
        let around = script.around(offset);
        let (name, declaration) = declaration(catalog, engine, &around.text, offset - around.start)?;
        let declaration = match declaration {
            Declaration::Here(place) => Declaration::Here(around.in_script(place)),
            object => object,
        };
        Some((around.in_script(name), declaration))
    }
}

impl DefinitionProvider for SqlLanguage {
    fn definitions(&self, text: &Rope, offset: usize, _: &mut Window, cx: &mut App) -> Task<Result<Vec<LocationLink>>> {
        let range = |range: Range<usize>| lsp_types::Range {
            start: text.offset_to_position(range.start),
            end: text.offset_to_position(range.end),
        };
        let found = self.declaration(text, offset, cx).map(|(name, declaration)| {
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
        let (catalog, engine) = (self.catalog(cx), self.engine.get());
        let (catalog, script) = (catalog.as_deref(), self.script.follow(text, engine, cx));
        let around = script.around(offset);
        let (sql, caret) = (&*around.text, offset - around.start);
        let explicit = trigger.trigger_kind == CompletionTriggerKind::INVOKED;
        if !explicit && sql.len() > LONG_STATEMENT {
            self.templates.take();
            return Task::ready(Ok(CompletionResponse::Array(Vec::new())));
        }
        let settings = settings(cx);
        let wishes = Wishes { templates: &settings.templates, names: settings.completing };
        let completion = match &self.part {
            Some(Part { clause, table }) => {
                let (schema, table) = &*table.borrow();
                complete_clause(catalog, wishes, engine, (schema, table), *clause, sql, caret)
            }
            None => complete(catalog, wishes, engine, sql, caret),
        };
        let typed = &sql[completion.replace.clone()];
        let is_after_word = sql[..caret].ends_with([' ', '.']) || !typed.is_empty();
        let wanted =
            explicit || sql[..caret].ends_with('.') || is_after_word && typed.chars().count() >= completion.letters;
        if completion.candidates.is_empty() || !wanted {
            self.templates.take();
            return Task::ready(Ok(CompletionResponse::Array(Vec::new())));
        }
        self.typed.set(match &completion.candidates[..] {
            [first, ..] if !first.insert.eq_ignore_ascii_case(typed) => Typed::Part,
            [_] => Typed::AllOfOnly,
            _ => Typed::All,
        });
        let replace = around.in_script(completion.replace);
        let mut candidates = completion.candidates;
        for start in candidates.iter_mut().filter_map(|candidate| candidate.start.as_mut()) {
            *start += around.start;
        }
        let item = |candidate: &Candidate| {
            let start = candidate.start.unwrap_or(replace.start);
            let end = text.offset_to_position(replace.end);
            item(candidate, lsp_types::Range { start: text.offset_to_position(start), end })
        };
        let items = candidates.iter().map(item).collect();
        candidates.retain(|candidate| !candidate.stops.is_empty());
        self.templates.replace(Offered { text: script.source().to_owned(), replace, candidates });
        Task::ready(Ok(CompletionResponse::Array(items)))
    }

    /// The popup opens while a name is typed. Once open, every change updates it.
    fn is_completion_trigger(&self, _: usize, typed: &str, cx: &mut App) -> bool {
        let opens = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '"' | '`' | ' ');
        // A new name for several places is up to the user.
        !self.has_carets.get()
            && !macros::is_at_work(cx)
            && (self.popup_open.get() || settings(cx).completing.while_typing && typed.ends_with(opens))
    }
}

impl HoverProvider for SqlLanguage {
    fn hover(&self, text: &Rope, offset: usize, _: &mut Window, cx: &mut App) -> Task<Result<Option<Hover>>> {
        let (catalog, engine) = (self.catalog(cx), self.engine.get());
        let (catalog, script) = (catalog.as_deref(), self.script.follow(text, engine, cx));
        let around = script.around(offset);
        let (sql, offset) = (&*around.text, offset - around.start);
        let call = || self.around.get().then(|| describe_call(catalog, engine, sql, offset)).flatten();
        let found = describe(catalog, engine, sql, offset).or_else(call);
        let found = found.map(|(place, value)| (around.in_script(place), value));
        let hover = found.map(|(place, value)| Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value: language::message(&value).into_owned(),
            }),
            range: Some(lsp_types::Range {
                start: text.offset_to_position(place.start),
                end: text.offset_to_position(place.end),
            }),
        });
        Task::ready(Ok(hover))
    }
}

/// Hints are worked out after every change, and in a text longer than this it would take a while.
const LONGEST: usize = 500_000;

impl InlayHintProvider for SqlLanguage {
    fn inlay_hints(&self, text: &Rope, _: Range<usize>, _: &mut Window, cx: &mut App) -> Task<Result<Vec<InlayHint>>> {
        if !settings(cx).column_names || text.len() > LONGEST {
            return Task::ready(Ok(Vec::new()));
        }
        let (catalog, engine) = (self.catalog(cx), self.engine.get());
        let text = text.clone();
        cx.background_spawn(async move {
            let hint = |hint: ripgrip_db::code::Hint| InlayHint {
                position: text.offset_to_position(hint.offset),
                label: InlayHintLabel::String(hint.text),
                kind: Some(InlayHintKind::PARAMETER),
                text_edits: None,
                tooltip: None,
                padding_left: None,
                padding_right: Some(true),
                data: None,
            };
            Ok(hints(catalog.as_deref(), engine, &text.to_string()).into_iter().map(hint).collect())
        })
    }
}

/// More would push the name out of the popup.
const DETAIL: usize = 34;

fn item(candidate: &Candidate, replace: lsp_types::Range) -> CompletionItem {
    let kind = match candidate.kind {
        CandidateKind::Column => tr!("column"),
        CandidateKind::Table => tr!("table"),
        CandidateKind::View => tr!("view"),
        CandidateKind::Schema => tr!("schema"),
        CandidateKind::Alias => tr!("alias"),
        CandidateKind::Function => tr!("function"),
        CandidateKind::Variable => tr!("variable"),
        CandidateKind::Keyword | CandidateKind::Condition | CandidateKind::Template | CandidateKind::OwnTemplate => "",
    };
    let mut detail =
        if candidate.detail.is_empty() { kind.to_owned() } else { language::message(&candidate.detail).into_owned() };
    if detail.chars().count() > DETAIL {
        detail = detail.chars().take(DETAIL - 1).chain(['…']).collect();
    }
    let about = candidate.about.clone().map(|value| MarkupContent { kind: MarkupKind::Markdown, value });
    CompletionItem {
        label: candidate.label.clone(),
        detail: Some(detail),
        documentation: about.map(Documentation::MarkupContent),
        text_edit: Some(CompletionTextEdit::Edit(lsp_types::TextEdit {
            range: replace,
            new_text: candidate.insert.clone(),
        })),
        ..Default::default()
    }
}
