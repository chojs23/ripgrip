//! The SQL editor: what the user can do with the text, and what is marked in it.

mod arguments;
mod below;
mod changes;
mod choices;
mod columns;
mod dropped;
mod field;
mod folds;
mod frame;
mod highlight;
mod language;
mod lines;
mod marks;
mod overview;
mod pinned;
mod places;
mod problems;
mod ran;
mod statements;
mod stops;
mod undone;
mod used;
mod vim;

use std::{ops::Range, rc::Rc, sync::Arc};

use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable, Subscription, Task, Window,
    actions,
    component::input::{
        Backspace, Copy, Cut, Delete, DeleteToNextWordEnd, DeleteToPreviousWordStart, Editor, EditorState, Enter,
        Escape, GoToDefinition, GutterDecorationCollection, InputEvent, MoveDown, MoveUp, RangeDecoration,
        RangeDecorationCollection, RangeDecorationStyle, Redo, Rope, RopeExt as _, ShowCompletions, Undo,
        highlight_characters,
    },
    div,
    prelude::*,
    relative,
};
use ripgrip_db::{
    Catalog, DataSource, DbObject, EditorLook, Engine, ObjectKind, RunScope, Settings,
    code::{Usages, extend, neighbour, usages},
    complete::Template,
    navigate::Declaration,
    text_search::{FoundLine, TextSearch},
};
use ripgrip_sql::{
    Dialect, Edit, Token, brackets_at, change_parts, format, is_runnable, queries_at, same_place, split, split_part,
    statement_at, tokenize, unquote,
};
use uuid::Uuid;

use self::{
    arguments::Arguments,
    below::Below,
    choices::Choices,
    columns::{Columns, SelectColumns},
    highlight::{Folds, LONG_STATEMENT, highlight},
    language::{IN_DATABASE, SqlLanguage, Typed},
    problems::Problems,
    ran::RanStatements,
    stops::Stops,
    undone::replace_in_step,
    vim::VimKeys,
};
pub use self::{
    below::PlaceId,
    choices::RunChoice,
    field::{ClauseField, FieldEvent},
    highlight::{colored, runs},
    places::Places,
    problems::{Finding, Level},
    ran::Outcome,
};
use crate::{
    action::Action,
    app::Subject,
    clips,
    keys::{Area, Command, bind},
    language::{counted, tr},
    line_dialog::{GoToLine, ask_for_line},
    settings,
    templates_dialog::TemplatesDialog,
    theme::{code_font, code_text, dp, palette, pixels},
    widgets::text_menu,
    workspace::Workspace,
};

actions!(
    sql_editor,
    [
        AcceptCompletion,
        ShowChanges,
        ShowDescription,
        ShowArguments,
        ToggleComment,
        ToggleBlockComment,
        SurroundWith,
        SortLines,
        ReverseLines,
        Format,
        OpenData,
        Rename,
        FindUsages,
        NextUsage,
        PreviousUsage,
        NextProblem,
        PreviousProblem,
        ExtendSelection,
        ShrinkSelection,
        NextStatement,
        PreviousStatement,
        Fold,
        Unfold,
        FoldAll,
        UnfoldAll,
        ShowStatements,
        Duplicate,
        DeleteLine,
        MoveLineUp,
        MoveLineDown,
        JoinLines,
        ToggleCase,
        SelectNextOccurrence,
        ToggleColumns,
        SaveTemplate
    ]
);

/// Moves through the list at the caret. Without one, the arrow keys move the caret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = sql_editor, no_json)]
enum Choice {
    Previous,
    Next,
}

pub fn bind_keys(cx: &mut App) {
    bind("tab", AcceptCompletion, Some("SqlEditor > Input"), cx);
    bind("up", Choice::Previous, Some("SqlEditor > Input"), cx);
    bind("down", Choice::Next, Some("SqlEditor > Input"), cx);
    field::bind_keys(cx);
    choices::bind_keys(cx);
    let in_columns = Some("SqlColumns > Input");
    bind("shift-up", SelectColumns::Up, in_columns, cx);
    bind("shift-down", SelectColumns::Down, in_columns, cx);
    bind("shift-left", SelectColumns::Left, in_columns, cx);
    bind("shift-right", SelectColumns::Right, in_columns, cx);
}

pub fn commands() -> Vec<Command> {
    let area = Area::Editor;
    // On Linux, the usual keys for this already add a caret above or below.
    let (line_up, line_down) = if cfg!(target_os = "linux") {
        ("ctrl-shift-up", "ctrl-shift-down")
    } else {
        ("shift-alt-up", "shift-alt-down")
    };
    // Ctrl+G is one of these on macOS, and the other one elsewhere.
    let (next_occurrence, go_to_line) =
        if cfg!(target_os = "macos") { ("ctrl-g", "cmd-l") } else { ("alt-j", "ctrl-g") };
    // On macOS, Shift and 8 arrive as the sign that they type.
    let columns = if cfg!(target_os = "macos") { "cmd-*" } else { "shift-alt-insert" };
    vec![
        Command::new(area, "editor.complete", "Show Completions", "ctrl-space", ShowCompletions),
        Command::new(area, "editor.changes", "Show Quick Changes", "alt-enter", ShowChanges),
        Command::new(area, "editor.describe", "Show Description", "f1", ShowDescription),
        Command::new(area, "editor.arguments", "Show Arguments", "secondary-shift-space", ShowArguments),
        Command::new(area, "editor.comment", "Comment with Line Comment", "secondary-/", ToggleComment),
        Command::new(area, "editor.block-comment", "Comment with Block Comment", "secondary-alt-/", ToggleBlockComment),
        Command::new(area, "editor.surround", "Surround With", "secondary-alt-t", SurroundWith),
        Command::new(area, "editor.sort-lines", "Sort Lines", None, SortLines),
        Command::new(area, "editor.reverse-lines", "Reverse Lines", None, ReverseLines),
        Command::new(area, "editor.format", "Format SQL", "secondary-alt-l", Format),
        Command::new(area, "editor.definition", "Go to Definition", "secondary-b", GoToDefinition),
        Command::new(area, "editor.data", "Open Data", "f4", OpenData),
        Command::new(area, "editor.rename", "Rename", "shift-f6", Rename),
        Command::new(area, "editor.usages", "Find Usages", "secondary-shift-f7", FindUsages),
        Command::new(area, "editor.next-usage", "Next Usage of the Name", "alt-f7", NextUsage),
        Command::new(area, "editor.previous-usage", "Previous Usage of the Name", "shift-alt-f7", PreviousUsage),
        Command::new(area, "editor.next-problem", "Next Problem", "f2", NextProblem),
        Command::new(area, "editor.previous-problem", "Previous Problem", "shift-f2", PreviousProblem),
        Command::new(area, "editor.extend", "Extend Selection", "alt-up", ExtendSelection),
        Command::new(area, "editor.shrink", "Shrink Selection", "alt-down", ShrinkSelection),
        Command::new(area, "editor.next-statement", "Next Statement", "alt-pagedown", NextStatement),
        Command::new(area, "editor.previous-statement", "Previous Statement", "alt-pageup", PreviousStatement),
        Command::new(area, "editor.fold", "Fold", "secondary--", Fold),
        Command::new(area, "editor.unfold", "Unfold", "secondary-=", Unfold),
        Command::new(area, "editor.fold-all", "Fold All", "secondary-alt--", FoldAll),
        Command::new(area, "editor.unfold-all", "Unfold All", "secondary-alt-=", UnfoldAll),
        Command::new(area, "editor.statements", "Go to Statement", "secondary-f12", ShowStatements),
        Command::new(area, "editor.duplicate", "Duplicate Line or Selection", "secondary-d", Duplicate),
        Command::new(area, "editor.delete-line", "Delete Line", "secondary-shift-k", DeleteLine),
        Command::new(area, "editor.move-line-up", "Move Line Up", line_up, MoveLineUp),
        Command::new(area, "editor.move-line-down", "Move Line Down", line_down, MoveLineDown),
        Command::new(area, "editor.join-lines", "Join Lines", "secondary-shift-j", JoinLines),
        Command::new(area, "editor.case", "Toggle Case", "secondary-shift-u", ToggleCase),
        Command::new(area, "editor.next-occurrence", "Select Next Occurrence", next_occurrence, SelectNextOccurrence),
        Command::new(area, "editor.columns", "Column Selection Mode", columns, ToggleColumns),
        Command::new(area, "editor.line", "Go to Line", go_to_line, GoToLine),
    ]
}

pub struct SqlEditor {
    state: Entity<EditorState>,
    language: SqlLanguage,
    /// The statement at the caret, and the query in it if Execute can also run that alone.
    framed: Vec<Range<usize>>,
    choices: Choices,
    arguments: Arguments,
    /// Fills the places where the name at the caret is used.
    usages: RangeDecorationCollection,
    /// The lines with these places, and where they are there.
    used_lines: Vec<(usize, usize)>,
    /// Fills the bracket at the caret and the one that belongs to it.
    brackets: RangeDecorationCollection,
    /// Counts the changes of the text.
    version: usize,
    /// The version and the selection that the marks belong to.
    marked: Option<(usize, Range<usize>)>,
    /// The selections that Extend Selection started from, and the one it made last.
    extended: (Vec<Range<usize>>, Range<usize>),
    problems: Problems,
    folds: Folds,
    folding: Option<Task<()>>,
    below: Below,
    ran: RanStatements,
    stops: Stops,
    columns: Columns,
    /// Fills the places that Tab goes to later.
    later: RangeDecorationCollection,
    /// The lines that have a bookmark.
    marks: GutterDecorationCollection,
    /// Only a debugged routine has them.
    places: Option<places::Marks>,
    read_only: bool,
    is_template: bool,
    /// The text is something else than SQL.
    is_unchecked: bool,
    /// It is too small for scrolling sideways, whatever the user has set.
    is_small: bool,
    /// Where the user has left the caret, while edits from another editor move it.
    left_at: Option<Range<usize>>,
    /// Where the names go that the user is dragging over the text.
    drop_at: Option<usize>,
    /// What `state` was told last.
    look: Option<EditorLook>,
    vim: Option<VimKeys>,
    _subscriptions: [Subscription; 4],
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
        let language = SqlLanguage::new(workspace, source, engine);
        let (this, folds) = (cx.weak_entity(), Folds::default());
        let state = cx.new(|cx| {
            let end = text.len();
            let mut state = EditorState::new(window, cx).language("sql").soft_wrap(false);
            highlight(&mut state, &language.engine, &language.script, &folds, cx);
            state.set_fold_placeholder_renderer(Some(Rc::new(|_| placeholder())), cx);
            offer_completions(&mut state, &language, cx);
            let lsp = state.lsp_mut();
            lsp.hover_provider = Some(Rc::new(language.clone()));
            lsp.inlay_hint_provider = Some(Rc::new(language.clone()));
            lsp.definition_provider = Some(Rc::new(language.clone()));
            lsp.code_action_providers.push(Rc::new(language.clone()));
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
            state
        });
        let mut decorations =
            || state.update(cx, |state, cx| state.create_range_decorations_collection(Vec::new(), cx));
        let [usages, brackets, later, chosen] = std::array::from_fn(|_| decorations());
        let marks = state.update(cx, |state, cx| state.create_gutter_decorations_collection(Vec::new(), cx));
        let changed = cx.subscribe(&state, |editor, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                editor.version += 1;
                editor.language.steps.borrow_mut().follow(editor.state.read(cx).text());
                editor.find_folds(cx);
                editor.follow_stops(cx);
                editor.follow_marks(cx);
                editor.follow_outcomes(cx);
                editor.follow_caret(cx);
                editor.follow_arguments(true, cx);
                editor.close_choices(cx);
                editor.check_new_text(cx);
                cx.emit(Changed);
            }
        });
        let moved = cx.observe(&state, |editor, _, cx| {
            editor.follow_caret(cx);
            editor.follow_arguments(false, cx);
        });
        // The structure can arrive or change after the text.
        let loaded = cx.observe_in(workspace, window, |editor, _, window, cx| {
            let catalog = editor.language.catalog(cx);
            let is_same = match (&catalog, &editor.problems.catalog) {
                (Some(new), Some(old)) => Arc::ptr_eq(new, old),
                (new, old) => new.is_none() && old.is_none(),
            };
            if !is_same {
                editor.read_again(cx);
                // The user waits for the tables that belong behind this dot.
                let state = editor.state.read(cx);
                let is_after_dot = state.cursor().checked_sub(1).is_some_and(|dot| state.text().byte(dot) == b'.');
                let is_wanted = settings::settings(cx).completing.while_typing;
                if is_after_dot && is_wanted && state.focus_handle(cx).is_focused(window) {
                    window.dispatch_action(Box::new(ShowCompletions), cx);
                }
            }
        });
        let set = settings::observe(cx, Self::read_again);
        let mut editor = Self {
            state,
            language,
            framed: Vec::new(),
            choices: Choices::new(chosen, cx),
            arguments: Arguments::default(),
            usages,
            used_lines: Vec::new(),
            brackets,
            version: 0,
            marked: None,
            extended: (Vec::new(), 0..0),
            problems: Problems::default(),
            folds,
            folding: None,
            below: Below::default(),
            ran: RanStatements::default(),
            stops: Stops::default(),
            columns: Columns::default(),
            later,
            marks,
            places: None,
            read_only: false,
            is_template: false,
            is_unchecked: false,
            is_small: false,
            left_at: None,
            drop_at: None,
            look: None,
            vim: None,
            _subscriptions: [changed, moved, loaded, set],
        };
        editor.find_problems(cx);
        editor.find_folds(cx);
        editor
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

    /// Edits a template. That is no whole SQL, so nothing is checked. Its places are filled instead.
    pub fn for_template(self) -> Self {
        Self { is_template: true, ..self }
    }

    /// Breaks long lines, for small places where nobody wants to scroll sideways.
    pub fn wrap_lines(self, window: &mut Window, cx: &mut Context<Self>) -> Self {
        self.state.update(cx, |state, cx| state.set_folding(false, window, cx));
        Self { is_small: true, ..self }
    }

    fn follow_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let look = settings::settings(cx).editor;
        if self.look.replace(look) != Some(look) {
            let wraps = look.wrap_lines || self.is_small;
            self.state.update(cx, |state, cx| {
                state.set_soft_wrap(wraps, window, cx);
                state.set_show_whitespaces(look.spaces, window, cx);
                state.set_indent_guides(look.indent_guides, window, cx);
            });
        }
    }

    /// Replaces everything, without a way back through Undo.
    pub fn set_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        // These belong to the old text.
        self.left_at = None;
        self.folds.take();
        self.version += 1;
        let marked = self.marked_lines(cx);
        self.marks.clear(cx);
        self.forget_outcomes(cx);
        self.state.update(cx, |state, cx| state.set_value(text, window, cx));
        self.mark_lines(&marked, cx);
        self.check_new_text(cx);
        self.find_folds(cx);
        self.mark_stops(cx);
    }

    /// Counts the changes of the text.
    pub fn version(&self) -> usize {
        self.version
    }

    /// The whole text without copying it.
    pub fn rope(&self, cx: &App) -> Rope {
        self.state.read(cx).text().clone()
    }

    pub fn text(&self, cx: &App) -> String {
        self.state.read(cx).text().to_string()
    }

    /// Looks at the same text again, as something else has changed.
    fn read_again(&mut self, cx: &mut Context<Self>) {
        self.marked = None;
        self.find_problems(cx);
        self.state.update(cx, |state, cx| state.refresh(cx));
    }

    /// Chooses what names without a schema mean. `None` is the default schema of the data source.
    pub fn set_schema(&mut self, schema: Option<&str>, cx: &mut Context<Self>) {
        let old = self.language.schema.replace(schema.map(str::to_owned));
        if old.as_deref() != schema {
            self.read_again(cx);
        }
    }

    pub fn set_source(&mut self, source: &DataSource, cx: &mut Context<Self>) {
        self.set_language(source.id, source.engine, cx);
    }

    /// Reads the text as that of another data source, which may even be gone by now.
    pub fn set_language(&mut self, source: Uuid, engine: Engine, cx: &mut Context<Self>) {
        self.language.source.set(source);
        self.language.engine.set(engine);
        let SqlLanguage { engine, script, .. } = &self.language;
        self.state.update(cx, |state, cx| highlight(state, engine, script, &self.folds, cx));
        self.check_new_text(cx);
        self.find_folds(cx);
    }

    pub fn selected_text(&self, cx: &App) -> String {
        let state = self.state.read(cx);
        state.text().slice(state.selected_range()).to_string()
    }

    /// Selects what a search has found. The text can be another one by now.
    pub fn show_place(&mut self, place: Range<usize>, cx: &mut Context<Self>) {
        if self.text(cx).get(place.clone()).is_none() {
            return;
        }
        // The selection does not show in a preview, which never has the focus.
        if self.read_only {
            let mark = RangeDecoration::new(place.clone()).with_style(RangeDecorationStyle::Fill);
            self.usages.set(vec![mark.with_color(palette(cx).found())], cx);
        }
        self.go_to(place, cx);
    }

    pub fn replace_found(
        &mut self,
        search: &TextSearch,
        with: &str,
        only: Option<&FoundLine>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((edit, _)) = search.replace(&self.text(cx), self.dialect(), with, only) {
            self.change(edit, window, cx);
        }
    }

    /// Changes the text somewhere. The caret stays with what is around it.
    pub fn change(&mut self, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        let end = edit.range.start + edit.text.len();
        let caret = match self.caret(cx) {
            caret if caret <= edit.range.start => caret,
            caret if caret >= edit.range.end => end + caret - edit.range.end,
            // A place inside of a letter would be none.
            caret => (edit.range.start..=caret.min(end))
                .rev()
                .find(|&at| edit.text.is_char_boundary(at - edit.range.start))
                .unwrap_or(end),
        };
        let selected = caret..caret;
        self.apply(edit, vec![selected], window, cx);
    }

    /// Shows the same place as another editor with the same text.
    pub fn start_like(&mut self, other: &Entity<Self>, cx: &mut Context<Self>) {
        let other = other.read(cx);
        let (ran, is_unchecked) = (other.ran.clone(), other.is_unchecked);
        let (selected, scrolled) = (other.selected_range(cx), other.state.read(cx).scroll_offset());
        self.copy_outcomes(&ran, cx);
        if is_unchecked {
            self.leave_unchecked(cx);
        }
        self.state.update(cx, |state, cx| {
            state.set_selected_range(selected, cx);
            state.set_scroll_offset(scrolled, cx);
        });
        // Otherwise the statement at the caret has no frame until the caret blinks.
        self.follow_caret(cx);
    }

    /// Takes over an edit that was made to the same text in another editor. `place` is what to
    /// select, if the user should see the edit.
    pub fn follow_text(
        &mut self,
        text: &str,
        place: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = Edit::between(&self.text(cx), text) else { return };
        let place = place.map(|place| self.after_undo(place));
        if place.is_some() {
            self.split_typing();
        }
        let left = self.left_at.take().unwrap_or_else(|| self.selected_range(cx));
        if place.is_none() {
            self.left_at = Some(edit.moved(left.start)..edit.moved(left.end));
        }
        self.state.update(cx, |state, cx| {
            let scrolled = state.scroll_offset();
            let [start, end] = [edit.range.start, edit.range.end].map(|at| state.text().offset_to_position(at));
            let edit = lsp_types::TextEdit { range: lsp_types::Range { start, end }, new_text: edit.text };
            // Unlike `replace`, this lets a word that was typed be one step for Undo.
            state.apply_lsp_edits(&vec![edit], window, cx);
            match place {
                Some(place) => state.set_selected_range(place, cx),
                None => state.set_scroll_offset(scrolled, cx),
            }
        });
    }

    /// The user comes back from another editor with the same text. Until now the caret was where
    /// the last edit was made there, as moving it would have ended a step of Undo.
    pub fn come_back(&mut self, cx: &mut Context<Self>) {
        if let Some(place) = self.left_at.take() {
            self.state.update(cx, |state, cx| {
                let scrolled = state.scroll_offset();
                state.set_selected_range(place, cx);
                state.set_scroll_offset(scrolled, cx);
            });
        }
    }

    pub fn set_read_only(&mut self, read_only: bool, cx: &mut Context<Self>) {
        if self.read_only != read_only {
            self.read_only = read_only;
            self.read_again(cx);
        }
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    pub fn selected_range(&self, cx: &App) -> Range<usize> {
        self.state.read(cx).selected_range()
    }

    pub fn dialect(&self) -> Dialect {
        self.language.engine.get().dialect()
    }

    /// Opens the SQL that creates what is named at a place in the text.
    fn show_declaration(&mut self, position: lsp_types::Position, cx: &mut Context<Self>) {
        let offset = self.state.read(cx).text().position_to_offset(&position);
        if let Some((_, Declaration::Object { object, column })) = self.language.declaration(&self.rope(cx), offset, cx)
        {
            cx.emit(Action::ShowDdl { source: self.language.source.get(), object, column });
        }
    }

    pub fn caret(&self, cx: &App) -> usize {
        self.state.read(cx).cursor()
    }

    /// Where the caret is, such as `12:5`, and how much is selected.
    pub fn place(&self, cx: &App) -> String {
        let state = self.state.read(cx);
        let caret = self.vim_caret().map(|caret| state.text().offset_to_position(caret));
        let (caret, selections) = (caret.unwrap_or(state.cursor_position()), state.selections());
        let text = format!("{}:{}", caret.line + 1, caret.character + 1);
        if selections.len() > 1 {
            return format!("{text} ({})", counted(selections.len(), "caret"));
        }
        let selected = state.text().slice(state.selected_range()).chars().count();
        if selected == 0 { text } else { format!("{text} ({})", counted(selected, "character")) }
    }

    /// Puts the caret where it was before. The text can be a shorter one by now.
    pub fn set_caret(&mut self, caret: usize, cx: &mut Context<Self>) {
        let caret = self.text(cx).floor_char_boundary(caret);
        self.go_to(caret..caret, cx);
    }

    /// The data source that the text runs on, and its structure.
    pub fn database(&self, cx: &App) -> (Uuid, Option<Arc<Catalog>>) {
        (self.language.source.get(), self.language.catalog(cx))
    }

    /// What the name at the caret stands for in the database.
    pub fn object_at_caret(&self, cx: &App) -> Option<DbObject> {
        self.named_at_caret(cx).map(|(object, _)| object)
    }

    /// The same with the name of the column, if it is one.
    fn named_at_caret(&self, cx: &App) -> Option<(DbObject, Option<String>)> {
        let text = self.rope(cx);
        let declaration = |offset| self.language.declaration(&text, offset, cx).map(|(_, declaration)| declaration);
        let found = match declaration(self.caret(cx)) {
            // An alias stands for a table, which is named where the alias is defined.
            Some(Declaration::Here(place)) => declaration(place.start),
            found => found,
        };
        match found? {
            Declaration::Object { object, column } => Some((object, column)),
            Declaration::Here(_) => None,
        }
    }

    fn find_usages(&mut self, cx: &mut Context<Self>) {
        let source = self.language.source.get();
        cx.emit(match self.named_at_caret(cx) {
            Some((object, column)) => Action::FindUsages(Subject { source, object, column }),
            None => Action::info(tr!("No name at the caret")),
        });
    }

    /// Opens the rows of the table at the caret.
    fn open_data(&mut self, cx: &mut Context<Self>) {
        if let Some(object) = self.object_at_caret(cx)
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
            let range = token.range();
            self.go_to(range, cx);
        }
    }

    /// The places in `text` that Execute can run, which is [`Self::text`]. There is only one if
    /// something is selected.
    pub fn choices_to_run(&self, text: &str, scope: RunScope, cx: &App) -> Vec<(RunScope, Vec<Range<usize>>)> {
        let (state, dialect) = (self.state.read(cx), self.dialect());
        let hidden = settings::settings(cx).parameters.styles().hide(text, dialect);
        let text = &*hidden.text;
        let (selection, caret) = (state.selected_range(), state.cursor());
        if !selection.is_empty() {
            let statements = split_part(text, selection, dialect);
            return vec![(scope, statements.into_iter().map(|statement| statement.range).collect())];
        }
        let Some(current) = statement_at(text, caret, dialect).map(|statement| statement.range) else {
            return Vec::new();
        };
        let from = |start| split(text, dialect).into_iter().map(|s| s.range).filter(|s| s.start >= start).collect();
        // On a line below the statement, it is not a part of the rest, and may have run already.
        let is_below = text.get(current.end..caret).is_some_and(|between| between.contains('\n'));
        let rest: Vec<_> = from(if is_below { caret } else { current.start });
        let rest = if rest.is_empty() { vec![current.clone()] } else { rest };
        match scope {
            RunScope::Statement => vec![(scope, vec![current])],
            RunScope::Query => {
                let query = queries_at(text, caret, dialect).into_iter().next();
                vec![(scope, vec![query.unwrap_or(current)])]
            }
            RunScope::Rest => vec![(scope, rest)],
            RunScope::Everything => vec![(scope, from(0))],
            RunScope::StatementOrQuery | RunScope::Ask => {
                let queries = queries_at(text, caret, dialect).into_iter().map(|query| (RunScope::Query, vec![query]));
                let mut choices: Vec<_> = queries.collect();
                if scope == RunScope::StatementOrQuery {
                    choices.push((RunScope::Statement, vec![current]));
                    return choices;
                }
                let all: Vec<_> = from(0);
                let is_more = rest.len() < all.len() && rest != [current.clone()];
                choices.push((RunScope::Statement, vec![current]));
                if is_more {
                    choices.push((RunScope::Rest, rest));
                }
                if all.len() > 1 {
                    choices.push((RunScope::Everything, all));
                }
                choices
            }
        }
    }

    /// Formats the selected statements, or all of them.
    pub fn format(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.selected(cx).into_iter().filter(|selection| !selection.is_empty()).collect();
        self.format_parts(selected, window, cx);
    }

    pub fn format_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.format_parts(Vec::new(), window, cx);
    }

    /// Without any part, this is about the whole text.
    fn format_parts(&mut self, parts: Vec<Range<usize>>, window: &mut Window, cx: &mut Context<Self>) {
        let (text, dialect) = (self.text(cx), self.dialect());
        let format_part = |part| format_part(&text, part, dialect, settings::settings(cx));
        let changed = if parts.is_empty() {
            format_part(0..0).map(|edit| {
                let Range { start, end } = edit.range;
                let place = |caret: usize| match caret {
                    caret if caret < start => caret,
                    caret if caret > end => caret - end + start + edit.text.len(),
                    caret => start + same_place(&text[start..end], caret - start, &edit.text),
                };
                let selections = self.state.read(cx).selections().into_iter();
                let carets = selections.map(|(range, is_reversed)| if is_reversed { range.start } else { range.end });
                let carets = carets.map(place).map(|caret| caret..caret).collect();
                (edit, carets)
            })
        } else {
            let statements = |part: &Range<usize>| format_part(part.clone()).map_or(part.clone(), |edit| edit.range);
            change_parts(&text, &parts, statements, |part| {
                let edit = format_part(part)?;
                let selected = edit.range.start..edit.range.start + edit.text.len();
                Some((edit, selected))
            })
        };
        if let Some((edit, selected)) = changed {
            self.apply(edit, selected, window, cx);
        }
    }

    /// The library copies by itself, right after this.
    fn remember_copy(&mut self, cx: &mut Context<Self>) {
        if self.state.read(cx).selections().iter().any(|(range, _)| !range.is_empty()) {
            cx.defer(clips::remember_clipboard);
        }
    }

    /// Closes the list of candidates, as what the user does now is not about them.
    pub fn close_list(&self, cx: &mut App) {
        close_list(&self.state, &self.language, cx);
    }

    /// Puts text in the place of the selection, or at the caret.
    pub fn insert(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| state.replace(text.to_owned(), window, cx));
    }

    fn apply(&mut self, edit: Edit, selected: Vec<Range<usize>>, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let steps = &self.language.steps;
        self.state.update(cx, |state, cx| replace_in_step(steps, state, edit, selected, window, cx));
    }

    /// Runs whenever the caret, the text or the popup changes.
    fn follow_caret(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let selection = state.selected_range();
        self.language.popup_open.set(state.completion_menu_state().open);
        self.language.has_carets.set(state.selections().len() > 1);
        // It also runs when the caret blinks, and because of the marks made here.
        let now = Some((self.version, selection.clone()));
        if self.marked == now {
            return;
        }
        self.marked = now;
        // Others show where the caret is.
        cx.notify();
        if self.read_only {
            return;
        }
        let state = self.state.read(cx);
        let script = self.language.script.follow(state.text(), self.language.engine.get(), cx);
        let around = script.around(state.cursor());
        let caret = state.cursor() - around.start;
        let range = if selection.is_empty() { script.statement_at(state.cursor()) } else { None };
        let marks_brackets = selection.is_empty() && around.text.len() <= LONG_STATEMENT;
        let usages = match selection.is_empty() {
            true if around.text.len() > LONG_STATEMENT => None,
            true => range.as_ref().and_then(|_| self.usages(&around.text, caret, false, cx)).map(|usages| {
                let places = usages.places.into_iter();
                places.map(|place| around.in_script(place)).collect()
            }),
            false => Some(same_as(script.source(), selection)),
        };
        let range = range.filter(|range| is_runnable(&script.text()[range.clone()], self.dialect()));
        let scope = settings::settings(cx).run_scope;
        let runs_queries = matches!(scope, RunScope::StatementOrQuery | RunScope::Query | RunScope::Ask);
        let query = range.as_ref().filter(|_| runs_queries && around.text.len() <= LONG_STATEMENT);
        let query = query.and_then(|_| queries_at(&around.text, caret, self.dialect()).into_iter().next());
        let query = query.map(|query| around.in_script(query));
        let range = range.filter(|_| query.is_none() || scope != RunScope::Query);
        let at_caret = state.cursor()..state.cursor();
        let brackets =
            marks_brackets.then(|| brackets_at(script.text(), script.tokens(&at_caret), at_caret.start)).flatten();
        drop(around);
        drop(script);
        let color = palette(cx).usage;
        let fill = |place: Range<usize>| RangeDecoration::new(place).with_style(RangeDecorationStyle::Fill);
        // A name that is used only once needs no attention.
        let usages = usages.filter(|places| places.len() > 1).unwrap_or_default();
        let text = self.state.read(cx).text();
        self.used_lines = usages.iter().map(|place| (text.offset_to_point(place.start).row, place.start)).collect();
        self.usages.set(usages.into_iter().map(|place| fill(place).with_color(color)).collect(), cx);
        let color = palette(cx).bracket;
        self.brackets.set(brackets.into_iter().flatten().map(|place| fill(place).with_color(color)).collect(), cx);
        self.framed = range.into_iter().chain(query).collect();
    }

    /// Describes the name at the caret, or the function whose arguments are being written.
    fn show_description(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.language.around.set(true);
        self.state.update(cx, |state, cx| state.show_hover(window, cx));
        self.language.around.set(false);
    }

    fn usages(&self, text: &str, offset: usize, script: bool, cx: &App) -> Option<Usages> {
        usages(self.language.catalog(cx).as_deref(), self.language.engine.get(), text, offset, script)
    }

    /// Selects every place with the name at the caret, so that typing changes all of them.
    fn rename(&mut self, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let (text, caret) = (self.text(cx), self.state.read(cx).cursor());
        let Some(Usages { mut places, is_local }) = self.usages(&text, caret, true, cx) else {
            return cx.emit(Action::info(tr!("No name at the caret")));
        };
        let current = places.iter().position(|place| place.start <= caret && caret <= place.end).unwrap_or(0);
        let name = text[places[current].clone()].to_owned();
        // The first one gets the caret.
        places.swap(0, current);
        let selections = places.into_iter().map(|place| (place, false)).collect();
        self.state.update(cx, |state, cx| {
            state.unfold_all(cx);
            state.set_selections(selections, cx);
        });
        self.type_with_vim(cx);
        if !is_local {
            cx.emit(Action::info(tr!("{name} changes only in this text", name)));
        }
    }

    fn go_to_usage(&mut self, forward: bool, cx: &mut Context<Self>) {
        let (text, caret) = (self.text(cx), self.state.read(cx).cursor());
        let places = self.usages(&text, caret, true, cx).map(|usages| usages.places).unwrap_or_default();
        let Some(current) = places.iter().position(|place| place.start <= caret && caret <= place.end) else { return };
        let next = (current + if forward { 1 } else { places.len() - 1 }) % places.len();
        self.jump(places[next].start, cx);
        cx.emit(Action::info(tr!("Usage {number} of {all}", number = next + 1, all = places.len())));
    }

    fn extend_selection(&mut self, cx: &mut Context<Self>) {
        let selection = self.state.read(cx).selected_range();
        let (steps, last) = &mut self.extended;
        if *last != selection {
            steps.clear();
        }
        let larger = extend(self.language.engine.get(), &self.state.read(cx).text().to_string(), selection.clone());
        if larger != selection {
            steps.push(selection);
            *last = larger.clone();
            self.state.update(cx, |state, cx| state.set_selected_range(larger, cx));
        }
    }

    /// Goes back to what was selected before.
    fn shrink_selection(&mut self, cx: &mut Context<Self>) {
        let (steps, last) = &mut self.extended;
        if *last == self.state.read(cx).selected_range()
            && let Some(before) = steps.pop()
        {
            *last = before.clone();
            self.state.update(cx, |state, cx| state.set_selected_range(before, cx));
        }
    }

    fn go_to_statement(&mut self, forward: bool, cx: &mut Context<Self>) {
        let (text, caret) = (self.text(cx), self.state.read(cx).cursor());
        if let Some(start) = neighbour(self.language.engine.get(), &text, caret, forward) {
            self.jump(start, cx);
        }
    }

    /// The first line has the number 1.
    pub fn show_line(&mut self, line: usize, cx: &mut Context<Self>) {
        let offset = offset_of(&self.text(cx), line, 1);
        self.jump(offset, cx);
    }

    fn on_go_to_line(&mut self, _: &GoToLine, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let (caret, last) = (state.cursor_position(), state.text().lines_len());
        let now = format!("{}:{}", caret.line + 1, caret.character + 1);
        let editor = cx.weak_entity();
        // The dialog gives the focus back to this editor, which it cannot do in the middle of this.
        window.defer(cx, move |window, cx| {
            let hint = tr!("Line or line:column (1–{last})", last);
            ask_for_line(tr!("Go to Line"), now, hint, window, cx, move |(line, column), _, cx| {
                let _ = editor.update(cx, |editor, cx| {
                    let offset = offset_of(&editor.text(cx), line, column.unwrap_or(1));
                    editor.jump(offset, cx);
                });
                true
            });
        });
    }

    /// Makes a template of the selected SQL, or of the statement at the caret.
    fn save_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (text, selection) = (self.text(cx), self.state.read(cx).selected_range());
        let sql = match selection.is_empty() {
            true => statement_at(&text, selection.start, self.dialect()).map(|s| text[s.range].to_owned()),
            false => Some(text[selection].to_owned()),
        };
        let (workspace, source) = (self.language.workspace.clone(), self.language.source.get());
        // The dialog reads the settings of the workspace, and gives the focus back to this editor.
        window.defer(cx, move |window, cx| {
            TemplatesDialog::open(&workspace, Some(source), Some(sql.unwrap_or_default()), window, cx);
        });
    }

    /// Keeps the places to fill in up to date, and goes to the first one of a new text.
    fn follow_stops(&mut self, cx: &mut Context<Self>) {
        let SqlLanguage { templates, stops, .. } = &self.language;
        // Mostly there is nothing to fill in, and then nobody needs a copy of the text.
        if self.stops.is_empty() && stops.borrow().is_empty() && templates.borrow().is_empty() {
            return self.mark_stops(cx);
        }
        let (text, caret) = (self.text(cx), self.state.read(cx).cursor());
        self.stops.follow(&text, caret);
        let accepted = self.language.templates.borrow().accepted(&text);
        if accepted.is_some() {
            self.language.templates.take();
        }
        let of_change = Some(self.language.stops.take()).filter(|places| !places.is_empty());
        if let Some(places) = accepted.or(of_change) {
            let first = self.stops.enter(text, places);
            self.go_to_stop(first, cx);
        }
        self.mark_stops(cx);
    }

    fn go_to_stop(&mut self, place: Option<Range<usize>>, cx: &mut Context<Self>) {
        if let Some(place) = place {
            self.state.update(cx, |state, cx| state.set_selected_range(place, cx));
            self.type_with_vim(cx);
        }
        self.mark_stops(cx);
    }

    fn mark_stops(&mut self, cx: &mut Context<Self>) {
        let color = palette(cx).usage;
        let fill =
            |place: Range<usize>| RangeDecoration::new(place).with_style(RangeDecorationStyle::Fill).with_color(color);
        let places = if self.is_template { Template::places(&self.text(cx)) } else { self.stops.later().collect() };
        self.later.set(places.into_iter().map(fill).collect(), cx);
    }

    /// Tab takes the selected candidate, or goes to the next place to fill in. It indents when
    /// there is neither.
    fn on_accept(&mut self, _: &AcceptCompletion, window: &mut Window, cx: &mut Context<Self>) {
        let was_typed = close_typed_list(&self.state, &self.language, cx);
        if accept_completion(&self.state, &self.language, window, cx) {
            return;
        }
        let caret = self.state.read(cx).cursor();
        match self.stops.next(caret) {
            Some((edit, place)) => {
                if let Some(edit) = edit {
                    self.apply(edit, vec![place.clone()], window, cx);
                }
                self.go_to_stop(Some(place), cx);
            }
            None if was_typed => {}
            None => cx.propagate(),
        }
    }
}

/// An empty part stands for the whole text.
fn format_part(text: &str, part: Range<usize>, dialect: Dialect, settings: &Settings) -> Option<Edit> {
    let hidden = settings.parameters.styles().hide(text, dialect);
    let mut edit = format(&hidden.text, part, dialect, settings.format)?;
    edit.text = hidden.restore(edit.range.clone(), &edit.text);
    Some(edit)
}

/// Shows what can be typed at the caret.
fn offer_completions(state: &mut EditorState, language: &SqlLanguage, cx: &App) {
    let lsp = state.lsp_mut();
    lsp.completion_provider = Some(Rc::new(language.clone()));
    lsp.completion_menu.max_width = pixels(dp(540.), cx);
    let templates = language.templates.clone();
    // The editor would also count what is in front of the word.
    lsp.set_completion_highlighter(Rc::new(move |_, item| highlight_characters(templates.borrow().typed(), item)));
}

/// Takes the selected candidate. Returns whether there was one.
fn accept_completion(state: &Entity<EditorState>, language: &SqlLanguage, window: &mut Window, cx: &mut App) -> bool {
    let accept = Enter { secondary: false, shift: false };
    language.popup_open.get() && state.update(cx, |state, cx| state.route_overlay_action(Box::new(accept), window, cx))
}

/// Closes the list if its chosen candidate is there already, so that a key does what it does without a list. Returns
/// whether it was so.
fn close_typed_list(state: &Entity<EditorState>, language: &SqlLanguage, cx: &mut App) -> bool {
    let is_typed = language.popup_open.get() && language.typed.get() != Typed::Part;
    if is_typed {
        close_list(state, language, cx);
    }
    is_typed
}

fn close_list(state: &Entity<EditorState>, language: &SqlLanguage, cx: &mut App) {
    language.popup_open.set(false);
    state.update(cx, |state, cx| state.dismiss_completion_overlay(cx));
}

/// Runs before the choice moves in an open list. With nothing else to choose, the caret moves instead.
fn before_step(state: &Entity<EditorState>, language: &SqlLanguage, cx: &mut App) {
    if language.typed.replace(Typed::Part) == Typed::AllOfOnly && language.popup_open.get() {
        close_list(state, language, cx);
    }
}

/// Without an open list, the key is for something else.
fn step_through_list(
    state: &Entity<EditorState>,
    language: &SqlLanguage,
    choice: Choice,
    window: &mut Window,
    cx: &mut App,
) {
    before_step(state, language, cx);
    let step: Box<dyn gpui_kit::Action> = match choice {
        Choice::Previous => Box::new(MoveUp),
        Choice::Next => Box::new(MoveDown),
    };
    if !state.update(cx, |state, cx| state.route_overlay_action(step, window, cx)) {
        cx.propagate();
    }
}

/// All places with the same text as the selected one, if that is a word or a part of a line.
fn same_as(text: &str, selection: Range<usize>) -> Vec<Range<usize>> {
    /// Marks for more than this say nothing any more.
    const MOST: usize = 1000;
    let selected = &text[selection];
    if selected.trim().chars().count() < 2 || selected.contains('\n') {
        return Vec::new();
    }
    text.match_indices(selected).map(|(start, _)| start..start + selected.len()).take(MOST).collect()
}

/// Stands behind the first line of what is folded.
fn placeholder() -> AnyElement {
    div().ml(dp(6.)).px(dp(4.)).rounded(dp(3.)).opacity(0.6).child("…").into_any_element()
}

/// Changes the text in a way that one Undo takes back.
fn replace(
    state: &mut EditorState,
    edit: Edit,
    selected: Vec<Range<usize>>,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    if state.text().slice(edit.range.clone()) != edit.text.as_str() {
        state.set_selected_range(edit.range, cx);
        state.replace(edit.text, window, cx);
    }
    state.set_selections(selected.into_iter().map(|range| (range, false)).collect(), cx);
}

/// Where a line and a column are in the text, which both start with 1. What comes after the end
/// stands for the end.
fn offset_of(text: &str, line: usize, column: usize) -> usize {
    let line = text.split_inclusive('\n').take(line).last().unwrap_or_default();
    let start = line.as_ptr().addr() - text.as_ptr().addr();
    let line = line.trim_end_matches(['\r', '\n']);
    start + line.char_indices().nth(column - 1).map_or(line.len(), |(index, _)| index)
}

impl Render for SqlEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_look(window, cx);
        let (state, read_only) = (self.state.clone(), self.read_only);
        // The commands of Redis have none.
        let has_no_templates = self.is_template || self.language.engine.get() == Engine::Redis;
        let paste = cx.entity();
        let paste = move |item: &ClipboardItem, window: &mut Window, cx: &mut App| {
            paste.update(cx, |editor, cx| editor.paste_from_windows(item, window, cx))
        };
        let editor = Editor::new(&self.state).readonly(read_only).on_paste(paste).context_menu(move |menu, _, cx| {
            let can = state.read(cx).context_menu_capabilities();
            let menu = menu
                .menu_with_disabled(tr!("Go to Definition"), !can.has_definition(), Box::new(GoToDefinition))
                .menu_with_disabled(tr!("Show Quick Changes"), read_only, Box::new(ShowChanges))
                .menu_with_disabled(tr!("Rename"), read_only, Box::new(Rename))
                .menu(tr!("Next Usage"), Box::new(NextUsage))
                .menu(tr!("Find Usages"), Box::new(FindUsages))
                .menu_with_disabled(tr!("Surround With…"), read_only, Box::new(SurroundWith))
                .separator()
                .menu(tr!("Open Data"), Box::new(OpenData))
                .menu_with_disabled(tr!("Format SQL"), read_only, Box::new(Format))
                .menu_with_disabled(tr!("Save as Template…"), has_no_templates, Box::new(SaveTemplate))
                .separator();
            text_menu(menu, can)
        });
        let text = div()
            .relative()
            .size_full()
            .key_context(if self.columns.are_on { "SqlEditor SqlColumns" } else { "SqlEditor" })
            .font_family(code_font(cx))
            .text_size(code_text(cx))
            .on_action(cx.listener(Self::on_accept))
            .on_action(cx.listener(|editor, choice: &Choice, window, cx| {
                step_through_list(&editor.state, &editor.language, *choice, window, cx);
            }))
            .capture_action(cx.listener(|editor, _: &Enter, _, cx| {
                close_typed_list(&editor.state, &editor.language, cx);
            }))
            .capture_action(cx.listener(|editor, _: &MoveUp, _, cx| before_step(&editor.state, &editor.language, cx)))
            .capture_action(cx.listener(|editor, _: &MoveDown, _, cx| before_step(&editor.state, &editor.language, cx)))
            .capture_action(cx.listener(|editor, _: &Undo, _, cx| editor.follow_replay(true, cx)))
            .capture_action(cx.listener(|editor, _: &Redo, _, cx| editor.follow_replay(false, cx)))
            .capture_action(cx.listener(|editor, _: &Copy, _, cx| editor.remember_copy(cx)))
            .capture_action(cx.listener(|editor, _: &Cut, _, cx| editor.remember_copy(cx)))
            .capture_action(cx.listener(|editor, _: &Backspace, _, cx| editor.open_before_deleting(false, cx)))
            .capture_action(cx.listener(|editor, _: &Delete, _, cx| editor.open_before_deleting(true, cx)))
            .capture_action(
                cx.listener(|editor, _: &DeleteToPreviousWordStart, _, cx| editor.open_before_deleting(false, cx)),
            )
            .capture_action(cx.listener(|editor, _: &DeleteToNextWordEnd, _, cx| editor.open_before_deleting(true, cx)))
            .on_action(cx.listener(Self::toggle_comment))
            .on_action(cx.listener(|editor, _: &Format, window, cx| editor.format(window, cx)))
            .on_action(cx.listener(|editor, _: &OpenData, _, cx| editor.open_data(cx)))
            .on_action(cx.listener(|editor, _: &ShowChanges, _, cx| editor.show_changes(cx)))
            .on_action(cx.listener(|editor, _: &ShowDescription, window, cx| editor.show_description(window, cx)))
            .on_action(cx.listener(|editor, _: &ShowArguments, _, cx| editor.show_arguments(cx)))
            // The editor itself comes first, and closes what is open there.
            .on_action(cx.listener(|editor, _: &Escape, _, cx| {
                if !editor.close_arguments(cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|editor, _: &Rename, _, cx| editor.rename(cx)))
            .on_action(cx.listener(|editor, _: &FindUsages, _, cx| editor.find_usages(cx)))
            .on_action(cx.listener(|editor, _: &NextUsage, _, cx| editor.go_to_usage(true, cx)))
            .on_action(cx.listener(|editor, _: &PreviousUsage, _, cx| editor.go_to_usage(false, cx)))
            .on_action(cx.listener(Self::turn_off))
            .on_action(cx.listener(|editor, _: &NextProblem, _, cx| editor.go_to_problem(true, cx)))
            .on_action(cx.listener(|editor, _: &PreviousProblem, _, cx| editor.go_to_problem(false, cx)))
            .on_action(cx.listener(|editor, _: &ExtendSelection, _, cx| editor.extend_selection(cx)))
            .on_action(cx.listener(|editor, _: &ShrinkSelection, _, cx| editor.shrink_selection(cx)))
            .on_action(cx.listener(|editor, _: &NextStatement, _, cx| editor.go_to_statement(true, cx)))
            .on_action(cx.listener(|editor, _: &PreviousStatement, _, cx| editor.go_to_statement(false, cx)))
            .on_action(cx.listener(Self::show_statements))
            .on_action(cx.listener(Self::on_go_to_line))
            .on_action(cx.listener(Self::duplicate))
            .on_action(cx.listener(Self::delete_line))
            .on_action(cx.listener(Self::move_line_up))
            .on_action(cx.listener(Self::move_line_down))
            .on_action(cx.listener(Self::join_lines))
            .on_action(cx.listener(Self::toggle_case))
            .on_action(cx.listener(Self::toggle_block_comment))
            .on_action(cx.listener(Self::sort_lines))
            .on_action(cx.listener(Self::reverse_lines))
            .on_action(cx.listener(Self::surround))
            .on_action(cx.listener(Self::select_next_occurrence))
            .on_action(cx.listener(Self::toggle_columns))
            .on_action(cx.listener(Self::select_columns))
            .on_action(cx.listener(|editor, _: &SaveTemplate, window, cx| editor.save_template(window, cx)))
            .on_action(cx.listener(|editor, _: &Fold, _, cx| editor.fold(cx)))
            .on_action(cx.listener(|editor, _: &Unfold, _, cx| editor.unfold(cx)))
            .on_action(
                cx.listener(|editor, _: &FoldAll, _, cx| editor.state.update(cx, |state, cx| state.fold_all(cx))),
            )
            .on_action(
                cx.listener(|editor, _: &UnfoldAll, _, cx| editor.state.update(cx, |state, cx| state.unfold_all(cx))),
            )
            .child(editor.h(relative(1.)).aria_label("SQL").appearance(false).text_size(code_text(cx)))
            .when(self.columns.are_on, |area| area.child(self.column_drag()))
            .on_drag_move(cx.listener(Self::on_names_over))
            .on_drop(cx.listener(Self::on_names_dropped))
            .children(self.frame(cx))
            .children(self.vim_block(cx))
            .children(self.times(cx))
            .children(self.drop_mark(cx))
            .children(self.argument_list(window, cx))
            .children(self.choice_list(cx));
        // The keys of the editor are not for the results in it.
        div()
            .relative()
            .size_full()
            .child(text)
            .children(self.below(cx))
            .children(self.pinned(cx))
            .children(self.overview(cx))
            .children(self.problem_counts(cx))
            .children(self.vim_line(cx))
    }
}
