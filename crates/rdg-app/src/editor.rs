//! The SQL editor: highlighting, the current statement and completion.

use std::{cell::Cell, ops::Range, rc::Rc};

use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, HighlightStyle, Result, SharedString, Subscription,
    Task, Window, actions,
    component::{
        highlighter::{Diagnostic, DiagnosticSeverity},
        input::{
            CompletionProvider, DefinitionProvider, Editor, EditorState, Enter, FoldRange, GoToDefinition,
            HighlightStyleResolver, InputEdit, InputEvent, InputHighlighter, RangeDecoration,
            RangeDecorationCollection, Rope, RopeExt as _, ShowCompletions,
        },
    },
    div,
    prelude::*,
    px, relative,
};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionResponse, CompletionTextEdit, CompletionTriggerKind, LocationLink,
};
use rdg_db::{
    DataSource, Engine, ObjectKind,
    complete::{Candidate, CandidateKind, complete},
    navigate::{Declaration, declaration},
};
use rdg_sql::{
    Dialect, Edit, Token, TokenKind, format, inspect, same_place, split, statement_at, toggle_comment, tokenize,
    unquote,
};
use uuid::Uuid;

use crate::{
    action::Action,
    keys::{Area, Command, bind},
    theme::{CODE_FONT, code_text, palette},
    workspace::Workspace,
};

actions!(sql_editor, [AcceptCompletion, ToggleComment, Format, OpenData]);

/// Where a declaration is, for the editor. It can only go to places in its own text.
const IN_TEXT: &str = "sql:text";
const IN_DATABASE: &str = "sql:database";

pub fn bind_keys(cx: &mut App) {
    bind("tab", AcceptCompletion, Some("SqlEditor > Input"), cx);
}

pub fn commands() -> Vec<Command> {
    let area = Area::Editor;
    vec![
        Command::new(area, "editor.complete", "Show Completions", "ctrl-space", ShowCompletions),
        Command::new(area, "editor.comment", "Comment with Line Comment", "secondary-/", ToggleComment),
        Command::new(area, "editor.format", "Format SQL", "secondary-alt-l", Format),
        Command::new(area, "editor.definition", "Go to Definition", "secondary-b", GoToDefinition),
        Command::new(area, "editor.data", "Open Data", "f4", OpenData),
    ]
}

pub struct SqlEditor {
    state: Entity<EditorState>,
    language: SqlLanguage,
    /// A thin frame around the statement that Execute would run.
    frame: RangeDecorationCollection,
    framed: Option<Range<usize>>,
    read_only: bool,
    _subscriptions: [Subscription; 2],
}

/// The text was changed by the user.
pub struct Changed;

impl EventEmitter<Changed> for SqlEditor {}
impl EventEmitter<Action> for SqlEditor {}

impl Focusable for SqlEditor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.focus_handle(cx)
    }
}

impl SqlEditor {
    pub fn new(
        text: String,
        source: Uuid,
        engine: Engine,
        workspace: &Entity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let language = SqlLanguage {
            workspace: workspace.clone(),
            source: Rc::new(Cell::new(source)),
            engine: Rc::new(Cell::new(engine)),
            popup_open: Rc::new(Cell::new(false)),
        };
        let this = cx.weak_entity();
        let state = cx.new(|cx| {
            let end = text.len();
            let mut state = EditorState::new(window, cx).language("sql").folding(false).soft_wrap(false);
            highlight(&mut state, &language.engine, cx);
            let lsp = state.lsp_mut();
            lsp.completion_provider = Some(Rc::new(language.clone()));
            lsp.completion_menu.max_width = px(420.);
            lsp.definition_provider = Some(Rc::new(language.clone()));
            lsp.show_document = Some(Rc::new(move |document, window, cx| {
                let place = document.selection.filter(|_| document.uri.as_str() == IN_DATABASE);
                let Some(place) = place else { return false };
                let this = this.clone();
                // The text is in use by the caller.
                window.defer(cx, move |_, cx| {
                    let _ = this.update(cx, |editor, cx| editor.show_declaration(place.start, cx));
                });
                true
            }));
            state.set_value(text, window, cx);
            state.set_selected_range(end..end, cx);
            mark_problems(&mut state, engine, None, cx);
            state
        });
        let frame = state.update(cx, |state, cx| state.create_range_decorations_collection(Vec::new(), cx));
        let changed = cx.subscribe(&state, |editor, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                editor.mark_problems(None, cx);
                cx.emit(Changed);
            }
        });
        let moved = cx.observe(&state, |editor, _, cx| editor.follow_caret(cx));
        Self { state, language, frame, framed: None, read_only: false, _subscriptions: [changed, moved] }
    }

    /// Shows SQL that can be selected and copied, but not changed.
    pub fn viewer(
        source: Uuid,
        engine: Engine,
        workspace: &Entity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self { read_only: true, ..Self::new(String::new(), source, engine, workspace, window, cx) }
    }

    /// Folds long lines, for places where nobody wants to scroll sideways.
    pub fn wrap_lines(self, window: &mut Window, cx: &mut Context<Self>) -> Self {
        self.state.update(cx, |state, cx| state.set_soft_wrap(true, window, cx));
        self
    }

    /// Replaces everything, without a way back through Undo.
    pub fn set_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| state.set_value(text, window, cx));
        self.mark_problems(None, cx);
    }

    pub fn text(&self, cx: &App) -> String {
        self.state.read(cx).text().to_string()
    }

    pub fn set_source(&mut self, source: &DataSource, cx: &mut Context<Self>) {
        self.language.source.set(source.id);
        self.language.engine.set(source.engine);
        self.state.update(cx, |state, cx| highlight(state, &self.language.engine, cx));
        self.mark_problems(None, cx);
    }

    fn dialect(&self) -> Dialect {
        self.language.engine.get().dialect()
    }

    /// Opens the SQL that creates what is named at a place in the text.
    fn show_declaration(&mut self, position: lsp_types::Position, cx: &mut Context<Self>) {
        let offset = self.state.read(cx).text().position_to_offset(&position);
        if let Some((_, Declaration::Object { object, column })) = self.language.declaration(&self.text(cx), offset, cx)
        {
            cx.emit(Action::ShowDdl { source: self.language.source.get(), object, column });
        }
    }

    /// Opens the rows of the table at the caret.
    fn open_data(&mut self, cx: &mut Context<Self>) {
        let text = self.text(cx);
        let declaration = |offset| self.language.declaration(&text, offset, cx).map(|(_, declaration)| declaration);
        let found = match declaration(self.state.read(cx).cursor()) {
            // An alias stands for a table, which is named where the alias is defined.
            Some(Declaration::Here(place)) => declaration(place.start),
            found => found,
        };
        if let Some(Declaration::Object { object, .. }) = found
            && let ObjectKind::Table(_) = object.kind
        {
            let source = self.language.source.get();
            cx.emit(Action::OpenTable { source, schema: object.schema, table: object.name, filter: None });
        }
    }

    /// Selects the definition of a column in the SQL that creates its table.
    pub fn select_column(&mut self, name: &str, cx: &mut Context<Self>) {
        let text = self.text(cx);
        let tokens = tokenize(&text, self.dialect());
        let named = |token: &&Token| unquote(&text[token.range()]) == name;
        // The names of the table itself come before the list of its columns.
        let columns = tokens.iter().skip_while(|token| &text[token.range()] != "(");
        if let Some(token) = columns.into_iter().find(named).or_else(|| tokens.iter().find(named)) {
            self.state.update(cx, |state, cx| state.set_selected_range(token.range(), cx));
        }
    }

    /// The statements that Execute runs: those in the selection, or the one at the
    /// caret. Ranges refer to `text`, which is [`Self::text`].
    pub fn statements_to_run(&self, text: &str, cx: &App) -> Vec<Range<usize>> {
        let (state, dialect) = (self.state.read(cx), self.dialect());
        let selection = state.selected_range();
        if selection.is_empty() {
            return statement_at(text, state.cursor(), dialect).map(|s| s.range).into_iter().collect();
        }
        let statements = split(&text[selection.clone()], dialect);
        statements.into_iter().map(|s| s.range.start + selection.start..s.range.end + selection.start).collect()
    }

    fn on_toggle_comment(&mut self, _: &ToggleComment, window: &mut Window, cx: &mut Context<Self>) {
        let (text, selection) = (self.text(cx), self.state.read(cx).selected_range());
        let edit = toggle_comment(&text, selection.clone(), self.dialect());
        let start = edit.range.start;
        let changed = start..start + edit.text.len();
        // Without a selection the caret goes to the next line, ready for the next press.
        let next_line = changed.end + usize::from(edit.range.end < text.len());
        self.apply(edit, if selection.is_empty() { next_line..next_line } else { changed }, window, cx);
    }

    /// Formats the selected statements, or all of them.
    pub fn format(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (text, selection) = (self.text(cx), self.state.read(cx).selected_range());
        let Some(edit) = format(&text, selection.clone(), self.dialect()) else { return };
        let Range { start, end } = edit.range;
        let selected = if !selection.is_empty() {
            start..start + edit.text.len()
        } else {
            let caret = match self.state.read(cx).cursor() {
                caret if caret < start => caret,
                caret if caret > end => caret - end + start + edit.text.len(),
                caret => start + same_place(&text[start..end], caret - start, &edit.text),
            };
            caret..caret
        };
        self.apply(edit, selected, window, cx);
    }

    /// Puts text in the place of the selection, or at the caret.
    pub fn insert(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| state.replace(text.to_owned(), window, cx));
    }

    /// Changes the text in a way that one Undo takes back.
    fn apply(&mut self, edit: Edit, selected: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        self.state.update(cx, |state, cx| {
            if state.text().slice(edit.range.clone()) != edit.text.as_str() {
                state.set_selected_range(edit.range, cx);
                state.replace(edit.text, window, cx);
            }
            state.set_selected_range(selected, cx);
        });
    }

    /// Underlines the word where a statement failed.
    pub fn show_error(&mut self, offset: usize, message: &str, cx: &mut Context<Self>) {
        let text = self.text(cx);
        let Some(rest) = text.get(offset..) else { return };
        let word = rest.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(rest.len());
        let length = word.max(rest.chars().next().map_or(0, char::len_utf8));
        self.mark_problems(Some((offset..offset + length, message.to_owned())), cx);
    }

    pub fn clear_error(&mut self, cx: &mut Context<Self>) {
        self.mark_problems(None, cx);
    }

    fn mark_problems(&mut self, error: Option<(Range<usize>, String)>, cx: &mut Context<Self>) {
        if !self.read_only {
            self.state.update(cx, |state, cx| mark_problems(state, self.language.engine.get(), error, cx));
        }
    }

    /// Runs whenever the caret, the text or the popup changes.
    fn follow_caret(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        self.language.popup_open.set(state.completion_menu_state().open);
        let statement = match state.selected_range().is_empty() && !self.read_only {
            true => statement_at(&state.text().to_string(), state.cursor(), self.dialect()),
            false => None,
        };
        let range = statement.map(|s| s.range);
        // Setting the frame notifies this observer again, so stop when it is right.
        if self.framed != range {
            let color = palette(cx).control_edge;
            let frame = range.iter().map(|range| RangeDecoration::new(range.clone()).with_color(color)).collect();
            self.frame.set(frame, cx);
            self.framed = range;
        }
    }

    /// Tab takes the selected candidate, and indents when there is none.
    fn on_accept(&mut self, _: &AcceptCompletion, window: &mut Window, cx: &mut Context<Self>) {
        let accept = Enter { secondary: false, shift: false };
        let accepted = self.language.popup_open.get()
            && self.state.update(cx, |state, cx| state.route_overlay_action(Box::new(accept), window, cx));
        if !accepted {
            cx.propagate();
        }
    }
}

impl Render for SqlEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = Editor::new(&self.state).readonly(self.read_only);
        div()
            .size_full()
            .key_context("SqlEditor")
            .font_family(CODE_FONT)
            .text_size(code_text(cx))
            .on_action(cx.listener(Self::on_accept))
            .on_action(cx.listener(Self::on_toggle_comment))
            .on_action(cx.listener(|editor, _: &Format, window, cx| editor.format(window, cx)))
            .on_action(cx.listener(|editor, _: &OpenData, _, cx| editor.open_data(cx)))
            .child(editor.h(relative(1.)).aria_label("SQL").appearance(false).text_size(code_text(cx)))
    }
}

/// Underlines what a check of the SQL finds, and the error of the last run.
fn mark_problems(
    state: &mut EditorState,
    engine: Engine,
    error: Option<(Range<usize>, String)>,
    cx: &mut Context<EditorState>,
) {
    let warnings = inspect(&state.text().to_string(), engine.dialect()).into_iter();
    let mut problems: Vec<_> = warnings.map(|w| (w.range, w.message, DiagnosticSeverity::Warning)).collect();
    problems.extend(error.map(|(range, message)| (range, message, DiagnosticSeverity::Error)));
    // The editor looks them up by their place.
    problems.sort_by_key(|(range, ..)| range.start);
    let text = state.text().clone();
    let Some(marks) = state.diagnostics_mut().filter(|marks| !marks.is_empty() || !problems.is_empty()) else { return };
    marks.reset(&text);
    marks.extend(problems.into_iter().map(|(range, message, severity)| {
        let range = text.offset_to_position(range.start)..text.offset_to_position(range.end);
        Diagnostic::new(range, message).with_severity(severity)
    }));
    cx.notify();
}

// ----------------------------------------------------------------------------
// Highlighting
// ----------------------------------------------------------------------------

fn highlight(state: &mut EditorState, engine: &Rc<Cell<Engine>>, cx: &mut Context<EditorState>) {
    let engine = engine.clone();
    state.set_highlighter_factory(Rc::new(move |_| Some(Box::new(SqlHighlighter::new(engine.clone())))), cx);
}

/// Colours SQL with our own lexer. It knows the dialects, and it stays exact while a
/// statement is half typed.
pub struct SqlHighlighter {
    engine: Rc<Cell<Engine>>,
    /// Neighbouring ranges that cover the whole text, with their style names.
    runs: Vec<(Range<usize>, Option<&'static str>)>,
}

impl SqlHighlighter {
    pub fn new(engine: Rc<Cell<Engine>>) -> Self {
        Self { engine, runs: Vec::new() }
    }
}

impl InputHighlighter for SqlHighlighter {
    fn language(&self) -> SharedString {
        "sql".into()
    }

    fn update(&mut self, _: Option<InputEdit>, text: &Rope, _: bool, _: &mut Window, _: &mut Context<EditorState>) {
        let text = text.to_string();
        let mut after_dot = false;
        let style = |token: rdg_sql::Token| {
            let called = text[token.end..].starts_with('(');
            let name = match token.kind {
                TokenKind::Keyword => Some("keyword"),
                TokenKind::String => Some("string"),
                TokenKind::Number => Some("number"),
                TokenKind::Comment => Some("comment"),
                TokenKind::Param => Some("property"),
                TokenKind::Ident if called => Some("function"),
                TokenKind::Ident | TokenKind::QuotedIdent if after_dot => Some("property"),
                _ => None,
            };
            after_dot = &text[token.range()] == ".";
            (token.range(), name)
        };
        self.runs = tokenize(&text, self.engine.get().dialect()).into_iter().map(style).collect();
    }

    fn styles(&self, range: &Range<usize>, theme: &dyn HighlightStyleResolver) -> Vec<(Range<usize>, HighlightStyle)> {
        let first = self.runs.partition_point(|(run, _)| run.end <= range.start);
        let visible = self.runs[first..].iter().take_while(|(run, _)| run.start < range.end);
        let mut styles: Vec<_> = visible
            .map(|(run, name)| {
                let style = name.and_then(|name| theme.style(name)).unwrap_or_default();
                (run.start.max(range.start)..run.end.min(range.end), style)
            })
            .collect();
        // The result has to cover the range, also when the text is newer than the runs.
        let end = styles.last().map_or(range.start, |(run, _)| run.end);
        if end < range.end {
            styles.push((end..range.end, HighlightStyle::default()));
        }
        styles
    }

    fn fold_ranges(&self, _: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}

// ----------------------------------------------------------------------------
// Completion and declarations
// ----------------------------------------------------------------------------

/// Answers what the editor wants to know about its text. This is shared with the editor,
/// which must not be read while it asks.
#[derive(Clone)]
struct SqlLanguage {
    workspace: Entity<Workspace>,
    source: Rc<Cell<Uuid>>,
    engine: Rc<Cell<Engine>>,
    popup_open: Rc<Cell<bool>>,
}

impl SqlLanguage {
    fn declaration(&self, text: &str, offset: usize, cx: &App) -> Option<(Range<usize>, Declaration)> {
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
        self.popup_open.get() || typed.ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '"' | '`'))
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
