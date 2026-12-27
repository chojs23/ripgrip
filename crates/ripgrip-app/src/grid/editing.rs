//! Editing a cell in its place.

use std::ops::Range;

use gpui_kit::{AnyView, App, Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window};

use super::{
    CancelEdit, Edit, EditNext, Grid, GridEvent, GridModel,
    cells::{Editing, Editor},
};

fn has_lines(text: &str) -> bool {
    text.contains(['\r', '\n'])
}

impl<M: GridModel> Grid<M> {
    pub fn is_editing(&self, cx: &App) -> bool {
        self.cells(cx).editing.is_some()
    }

    /// Whether a view is open below a cell.
    pub fn is_open_below(&self, cx: &App) -> bool {
        matches!(self.cells(cx).editing, Some(Editing { editor: Editor::Below(_), .. }))
    }

    fn is_editing_sql(&self, cx: &App) -> bool {
        matches!(self.cells(cx).editing, Some(Editing { editor: Editor::Sql, .. }))
    }

    /// Whether the current cell can be changed.
    pub fn can_edit(&self, cx: &App) -> bool {
        let cells = self.cells(cx);
        cells.selection.is_some_and(|(_, (row, column))| cells.model.can_edit(row, cells.shown[column]))
    }

    /// Opens the cell editor. Typing on a selected cell replaces its value, so then
    /// the editor starts empty.
    pub(super) fn edit(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((row, column)) = self.current(cx).filter(|_| !self.is_editing(cx) && self.can_edit(cx)) else {
            return;
        };
        let model = self.model(cx);
        if keep && model.is_sql(row, column) {
            return self.edit_sql(window, cx);
        }
        let text = model.value(row, column).display().filter(|_| keep).unwrap_or_default();
        self.open_editor(Editor::Text, text, window, cx);
    }

    /// Opens the cell editor for SQL that takes the place of the value.
    pub(super) fn edit_sql(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let can_edit = !self.is_editing(cx) && self.can_edit(cx) && self.model(cx).takes_sql();
        let Some((row, column)) = self.current(cx).filter(|_| can_edit) else { return };
        let sql = self.model(cx).to_sql(row, column);
        if has_lines(&sql) && !self.model(cx).is_sql(row, column) {
            // The value panel only knows from the cell that its text is SQL.
            cx.emit(GridEvent::EditSql(vec![(row, column)], sql.clone()));
        }
        self.open_editor(Editor::Sql, sql, window, cx);
    }

    fn open_editor(&mut self, kind: Editor, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, cell)) = self.cells(cx).selection else { return };
        // The field has one line and would drop the breaks, even if the user changes nothing.
        if has_lines(&text) {
            return cx.emit(GridEvent::EditLines);
        }
        self.opened_with.clone_from(&text);
        self.editor.update(cx, |editor, cx| {
            let end = text.len();
            editor.set_value(text, window, cx);
            editor.set_selected_range(end..end, cx);
            editor.focus(window, cx);
        });
        self.update_cells(cx, |cells| cells.editing = Some(Editing { cell, editor: kind }));
    }

    /// Asks for the list of what can stand in the current cell, or closes it again. What the user has typed into the
    /// cell is what to look for.
    pub(super) fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_open_below(cx) {
            return self.cancel_edit(window, cx);
        }
        let has_choices = self.current(cx).is_some_and(|(row, column)| self.model(cx).has_choices(row, column));
        if has_choices && !self.is_editing_sql(cx) {
            let typed = self.typed(cx).unwrap_or_default();
            self.close_editor(cx);
            cx.emit(GridEvent::Choose(typed));
        }
    }

    /// Asks for the rows that belong to the current cell. They are those of the text in its editor.
    pub(super) fn peek(&mut self, cx: &mut Context<Self>) {
        self.commit(cx);
        cx.emit(GridEvent::Peek);
    }

    /// Opens a view below the current cell.
    pub fn open_below(&mut self, view: AnyView, cx: &mut Context<Self>) {
        let Some((_, cell)) = self.cells(cx).selection else { return };
        self.reveal(cell, cx);
        self.update_cells(cx, |cells| cells.editing = Some(Editing { cell, editor: Editor::Below(view) }));
    }

    /// Closes the list and puts what was picked into all selected cells. A key over several columns comes with a text
    /// for each of them, which goes into the selected rows.
    pub fn pick(&mut self, texts: &[(usize, String)], window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.selected_rows(cx).into_iter().flatten();
        let cells_in = |column: usize| {
            let cells = rows.clone().map(|row| (row, column));
            cells.filter(|&(row, column)| self.model(cx).can_edit(row, column)).collect()
        };
        let parts = match texts {
            [(_, text)] => vec![(self.editable_cells(cx), text.clone())],
            texts => texts.iter().map(|(column, text)| (cells_in(*column), text.clone())).collect(),
        };
        self.cancel_edit(window, cx);
        cx.emit(GridEvent::Edit(parts));
    }

    pub fn pick_null(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_edit(window, cx);
        cx.emit(GridEvent::SetNull);
    }

    /// The text in the cell editor goes to all selected cells.
    fn fills_selection(&self, cx: &App) -> bool {
        let cells = self.cells(cx);
        cells.selection.is_some_and(|(first, lead)| first != lead && Some(lead) == cells.edited())
    }

    /// The text in the cell editor, if it is open and there is something new in it.
    pub(super) fn typed(&self, cx: &App) -> Option<String> {
        let cells = self.cells(cx);
        let Editing { cell: (row, column), editor } = cells.editing.as_ref()?;
        let (row, column) = (*row, cells.shown[*column]);
        let text = self.editor.read(cx).value().to_string();
        match editor {
            Editor::Text => {}
            Editor::Sql => return (self.opened_with != text).then_some(text),
            Editor::Below(_) => return None,
        }
        // Leaving a cell unchanged must not turn NULL into an empty string.
        let before = self.model(cx).value(row, column).display().unwrap_or_default();
        // What this cell has already can be new for the others.
        let is_new = before != text || self.fills_selection(cx) && self.opened_with != text;
        is_new.then_some(text)
    }

    /// There is text in the cell editor that the model does not have yet.
    pub fn has_uncommitted_text(&self, cx: &App) -> bool {
        self.typed(cx).is_some()
    }

    /// Closes the cell editor and reports its text.
    pub fn commit(&mut self, cx: &mut Context<Self>) {
        let cells = self.cells(cx);
        if let Some(text) = self.typed(cx) {
            let cell = cells.edited().map(|(row, column)| (row, cells.shown[column]));
            let cells = if self.fills_selection(cx) { self.editable_cells(cx) } else { cell.into_iter().collect() };
            cx.emit(match self.is_editing_sql(cx) {
                true => GridEvent::EditSql(cells, text),
                false => GridEvent::Edit(vec![(cells, text)]),
            });
        }
        self.close_editor(cx);
    }

    pub(super) fn close_editor(&mut self, cx: &mut Context<Self>) {
        if self.is_editing(cx) {
            self.update_cells(cx, |cells| cells.editing = None);
        }
    }

    /// Enter: opens the editor, or closes it again.
    pub(super) fn on_edit(&mut self, _: &Edit, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_editing(cx) {
            self.commit(cx);
            self.focus.focus(window, cx);
        } else {
            self.edit(true, window, cx);
        }
    }

    pub(super) fn on_edit_next(&mut self, _: &EditNext, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((row, column)) = self.cells(cx).edited() {
            let last = self.cells(cx).shown.len() - 1;
            self.move_to((row, (column + 1).min(last)), false, window, cx);
        }
    }

    pub(super) fn on_cancel_edit(&mut self, _: &CancelEdit, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_edit(window, cx);
    }

    pub fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_editor(cx);
        self.focus.focus(window, cx);
    }
}

/// Receives typed text while a cell is selected, opens the editor, and passes the
/// text on. An input method can so start a syllable on the selected cell and finish
/// it in the editor.
impl<M: GridModel> EntityInputHandler for Grid<M> {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        if !self.is_editing(cx) {
            return None;
        }
        self.editor.update(cx, |editor, cx| editor.text_for_range(range, adjusted, window, cx))
    }

    fn selected_text_range(
        &mut self,
        ignore_disabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if !self.is_editing(cx) {
            return Some(UTF16Selection { range: 0..0, reversed: false });
        }
        self.editor.update(cx, |editor, cx| editor.selected_text_range(ignore_disabled, window, cx))
    }

    fn marked_text_range(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Range<usize>> {
        if !self.is_editing(cx) {
            return None;
        }
        self.editor.update(cx, |editor, cx| editor.marked_text_range(window, cx))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_editing(cx) {
            self.editor.update(cx, |editor, cx| editor.unmark_text(window, cx));
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(false, window, cx);
        if self.is_editing(cx) {
            self.editor.update(cx, |editor, cx| editor.replace_text_in_range(range, text, window, cx));
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(false, window, cx);
        if self.is_editing(cx) {
            self.editor
                .update(cx, |editor, cx| editor.replace_and_mark_text_in_range(range, text, selected, window, cx));
        }
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }
}
