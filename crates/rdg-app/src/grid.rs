//! The data grid: a table of cells with a movable selection and in-place editing.

use std::{
    collections::BTreeSet,
    ops::{Range, RangeInclusive},
};

use gpui_kit::{
    Action, App, Bounds, Context, ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, SharedString, Subscription, UTF16Selection,
    WeakEntity, Window, actions,
    assets::IconName,
    canvas,
    component::{
        FocusableExt as _, Icon, Sizable as _, Size, Theme, h_flex,
        input::{Copy, Input, InputEvent, InputState, SelectAll},
        menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem, ShowContextMenu},
        table::{Column as TableColumn, DataTable, TableDelegate, TableEvent, TableState},
        tooltip::Tooltip,
    },
    div,
    prelude::{FluentBuilder as _, *},
    px,
};
use rdg_db::{Column, ColumnLayout, Display, Value, status::Stop};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr as _};

use crate::{
    clips,
    keys::{Area, Command, bind},
    language::{counted, tr},
    line_dialog::{GoToLine, ask_for_line},
    settings::settings,
    theme::{SMALL_TEXT, code_font, code_glyph, code_row_height, code_text, dp, palette, text_font, zoom},
    widgets::{MenuKey, icon_button},
};

const PADDING: f32 = 8.;
const MIN_WIDTH: f32 = 40.;
const MAX_AUTO_WIDTH: f32 = 320.;
const PAGE_ROWS: usize = 20;
/// Longer values are cut for display. The value panel shows them in full.
const MAX_CHARS: usize = 300;
/// With more links than this, the menu scrolls.
const MAX_LINKS: usize = 5;
const CONTEXT: &str = "Grid";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowState {
    Unchanged,
    Inserted,
    Deleted,
}

/// What a grid shows. Implemented by query results and by editable table data.
pub trait GridModel: 'static {
    fn columns(&self) -> &[Column];
    fn row_count(&self) -> usize;
    fn value(&self, row: usize, column: usize) -> &Value;
    /// The number in front of a row, or a sign for rows that are not saved yet.
    fn row_label(&self, row: usize) -> String;
    /// `Some(true)` for ascending, `Some(false)` for descending.
    fn sorted(&self, column: usize) -> Option<bool>;

    fn row_state(&self, _row: usize) -> RowState {
        RowState::Unchanged
    }
    fn is_modified(&self, _row: usize, _column: usize) -> bool {
        false
    }
    /// The old value of a modified cell, if the grid should show it next to the new one.
    fn replaced(&self, _row: usize, _column: usize) -> Option<&Value> {
        None
    }
    /// Whether a cell can be without a value.
    fn takes_null(&self) -> bool {
        true
    }
    /// Whether a column can have a default, which the database fills in.
    fn has_defaults(&self) -> bool {
        true
    }
    /// An inserted row gets this cell from the database.
    fn is_default(&self, _row: usize, _column: usize) -> bool {
        false
    }
    fn is_editable(&self, _column: usize) -> bool {
        false
    }
    /// Whether the user can type into this cell, as some rows only come and go as a whole.
    fn can_edit(&self, row: usize, column: usize) -> bool {
        self.is_editable(column) && self.row_state(row) != RowState::Deleted
    }
    /// Whether rows can be added and deleted.
    fn has_editable_rows(&self) -> bool {
        (0..self.columns().len()).any(|column| self.is_editable(column))
    }
    fn is_key(&self, _column: usize) -> bool {
        false
    }
    /// Whether the numbers of a column stand for rows and are no amounts.
    fn has_names(&self, column: usize) -> bool {
        self.is_key(column)
    }
    /// Whether each row stands for a key of Redis, and the user may change those.
    fn has_keys(&self) -> bool {
        false
    }
    /// What the user may do with each row, if they stand for sessions of a server.
    fn stops(&self) -> &'static [Stop] {
        &[]
    }
    /// Names the rows elsewhere that belong to this cell and its row.
    fn links(&self, _row: usize, _column: usize) -> Vec<String> {
        Vec::new()
    }
}

/// What can be done with whole keys of Redis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    New,
    Rename,
    Duplicate,
    ChangeExpiry,
    Delete,
}

/// What the user wants to change. The grid only knows how to show a model, so its
/// owner does the work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GridEvent {
    Sort {
        column: usize,
    },
    Edit {
        row: usize,
        column: usize,
        text: String,
    },
    SetNull,
    SetDefault,
    CloneRow,
    DeleteRows,
    RevertRows,
    /// Only if [`GridModel::has_keys`].
    Keys(KeyAction),
    /// Only one of [`GridModel::stops`].
    Stop(Stop),
    /// Go to what this one of [`GridModel::links`] names.
    Follow(usize),
    /// The columns look different now. Only a grid that [`Grid::keep_layout`] was called
    /// for says so.
    Arranged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    FirstRow,
    LastRow,
    FirstColumn,
    LastColumn,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = grid, no_json)]
struct Move {
    direction: Direction,
    /// Keep the start of the selection, as the shift key does.
    extend: bool,
}

actions!(grid, [Edit, EditNext, CancelEdit, SetNull, SetDefault, CloneRow, DeleteRows, FollowLink]);

pub fn bind_keys(cx: &mut App) {
    let moves = [
        ("up", Direction::Up),
        ("down", Direction::Down),
        ("left", Direction::Left),
        ("right", Direction::Right),
        ("pageup", Direction::PageUp),
        ("pagedown", Direction::PageDown),
        ("home", Direction::FirstColumn),
        ("end", Direction::LastColumn),
        ("secondary-up", Direction::FirstRow),
        ("secondary-down", Direction::LastRow),
        ("secondary-left", Direction::FirstColumn),
        ("secondary-right", Direction::LastColumn),
    ];
    for (key, direction) in moves {
        bind(key, Move { direction, extend: false }, Some(CONTEXT), cx);
        bind(&format!("shift-{key}"), Move { direction, extend: true }, Some(CONTEXT), cx);
    }
    bind("enter", Edit, Some(CONTEXT), cx);
    bind("f2", Edit, Some(CONTEXT), cx);
    bind("tab", EditNext, Some("Grid > Input"), cx);
    bind("escape", CancelEdit, Some("Grid > Input"), cx);
    bind("secondary-c", Copy, Some(CONTEXT), cx);
    bind("secondary-a", SelectAll, Some(CONTEXT), cx);
    bind("secondary-b", FollowLink, Some(CONTEXT), cx);
}

pub fn commands() -> Vec<Command> {
    let area = Area::Grid;
    let go_to_row = if cfg!(target_os = "macos") { "cmd-l" } else { "ctrl-g" };
    vec![
        Command::new(area, "data.null", "Set NULL", "secondary-alt-n", SetNull),
        Command::new(area, "data.default", "Set DEFAULT", "secondary-alt-d", SetDefault),
        Command::new(area, "data.clone", "Clone Row", "secondary-d", CloneRow),
        Command::new(area, "data.delete", "Delete Rows", "secondary-backspace", DeleteRows),
        Command::new(area, "data.follow", "Go to Referenced Row", "f4", FollowLink),
        Command::new(area, "data.row", "Go to Row", go_to_row, GoToLine),
    ]
}

/// Row and column, as they are on the screen. Everyone else counts the columns of the
/// model, which [`Cells::shown`] translates to.
type Cell = (usize, usize);

pub struct Grid<M: GridModel> {
    table: Entity<TableState<Cells<M>>>,
    pub editor: Entity<InputState>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 3],
}

/// The state that a cell needs to draw itself. The table owns it.
pub struct Cells<M: GridModel> {
    model: M,
    /// The width of a letter.
    scale: Scale,
    /// One per column of the model. The gutter is not in here.
    widths: Vec<Pixels>,
    /// The columns of the model that got their width from the user.
    resized: BTreeSet<usize>,
    /// The columns of the model in display order, without the hidden ones.
    shown: Vec<usize>,
    /// This many of them stay at the left while the others scroll.
    pinned: usize,
    /// What the user has made of the columns, for the next time that other ones come. Without
    /// it, those start in the order of the model.
    layout: Option<ColumnLayout>,
    /// Where the selection started, and the cell that moves with the arrow keys.
    selection: Option<(Cell, Cell)>,
    editing: Option<Cell>,
    /// The pointer went down on a cell and is still down.
    dragging: bool,
    menu_key: MenuKey,
    editor: Entity<InputState>,
    grid: WeakEntity<Grid<M>>,
}

impl<M: GridModel> EventEmitter<GridEvent> for Grid<M> {}

impl<M: GridModel> Focusable for Grid<M> {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl<M: GridModel> Grid<M> {
    pub fn new(model: M, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| InputState::new(window, cx));
        let cells = Cells {
            scale: Scale::now(cx),
            widths: fit_widths(&model, Scale::now(cx)),
            resized: BTreeSet::new(),
            shown: (0..model.columns().len()).collect(),
            pinned: 0,
            layout: None,
            model,
            selection: None,
            editing: None,
            dragging: false,
            menu_key: MenuKey::default(),
            editor: editor.clone(),
            grid: cx.weak_entity(),
        };
        let table = cx.new(|cx| {
            let mut table = TableState::new(cells, window, cx);
            // Selecting, sorting and keys work on ranges of cells, which the table
            // does not know. Only its scrolling and column sizes are in use.
            (table.row_selectable, table.col_selectable, table.cell_selectable) = (false, false, false);
            table.sortable = false;
            table
        });
        let arranged = cx.subscribe(&table, |grid, _, event: &TableEvent, cx| match event {
            TableEvent::ColumnWidthsChanged(widths) => {
                grid.table.update(cx, |table, _| table.delegate_mut().resize(&widths[1..]));
                grid.arranged(cx);
            }
            TableEvent::MoveColumn(..) => grid.arranged(cx),
            _ => {}
        });
        let left = cx.subscribe(&editor, |grid, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Blur) {
                grid.commit(cx);
            }
        });
        let settings = cx.observe_global::<Theme>(|grid, cx| {
            let scale = Scale::now(cx);
            if grid.cells(cx).scale != scale {
                grid.update_cells(cx, |cells| cells.use_scale(scale));
            }
        });
        Self { table, editor, focus: cx.focus_handle(), _subscriptions: [arranged, left, settings] }
    }

    fn cells<'a>(&self, cx: &'a App) -> &'a Cells<M> {
        self.table.read(cx).delegate()
    }

    pub fn model<'a>(&self, cx: &'a App) -> &'a M {
        &self.cells(cx).model
    }

    /// Changes the model and redraws everything that depends on it.
    pub fn change<R>(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut M) -> R) -> R {
        self.update_cells(cx, |cells| {
            let result = change(&mut cells.model);
            cells.clamp_selection();
            result
        })
    }

    /// Shows other data. The layout of the columns stays if they are the same.
    /// `keep_place` is for a reload: the selection and the scroll position stay too.
    pub fn replace(&mut self, model: M, keep_place: bool, cx: &mut Context<Self>) {
        self.update_cells(cx, |cells| {
            let same = cells.model.columns() == model.columns();
            cells.model = model;
            if !same {
                cells.use_layout(&cells.layout.clone().unwrap_or_default());
            }
            cells.editing = None;
            if !keep_place {
                cells.selection = None;
            }
            cells.clamp_selection();
        });
        if !keep_place {
            self.scroll_to_top(cx);
        }
    }

    /// Shows newer rows, which can be in another order. The selection stays on its rows, which this
    /// column tells apart. If one of them is gone, or others got between them, nothing is selected.
    pub fn follow(&mut self, model: M, column: usize, cx: &mut Context<Self>) {
        let cells = self.cells(cx);
        let old = cells.selection.zip(cells.selected_rows()).map(|(selection, rows)| {
            let names: Vec<Value> = rows.map(|row| cells.model.value(row, column).clone()).collect();
            (selection, names)
        });
        self.replace(model, true, cx);
        self.update_cells(cx, |cells| {
            cells.selection = old.and_then(|((anchor, lead), names)| {
                let is_wanted = |row: &usize| names.contains(cells.model.value(*row, column));
                let rows: Vec<usize> = (0..cells.model.row_count()).filter(is_wanted).collect();
                let (first, last) = (*rows.first()?, *rows.last()?);
                let is_whole = rows.len() == names.len() && last - first + 1 == names.len();
                let (from, to) = if anchor.0 <= lead.0 { (first, last) } else { (last, first) };
                is_whole.then_some(((from, anchor.1), (to, lead.1)))
            });
            cells.clamp_selection();
        });
    }

    /// Shows the columns in this layout, and reports what the user changes about it.
    pub fn keep_layout(&mut self, layout: ColumnLayout, cx: &mut Context<Self>) {
        self.update_cells(cx, |cells| {
            cells.use_layout(&layout);
            cells.layout = Some(layout);
        });
    }

    pub fn layout<'a>(&self, cx: &'a App) -> Option<&'a ColumnLayout> {
        self.cells(cx).layout.as_ref()
    }

    /// The user has changed something about the columns.
    fn arranged(&mut self, cx: &mut Context<Self>) {
        let changed = self.table.update(cx, |table, _| {
            let cells = table.delegate_mut();
            let layout = cells.current_layout();
            cells.layout.as_mut().is_some_and(|old| std::mem::replace(old, layout.clone()) != layout)
        });
        if changed {
            cx.emit(GridEvent::Arranged);
        }
    }

    pub fn scroll_to_top(&mut self, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| table.scroll_to_row(0, cx));
    }

    fn update_cells<R>(&mut self, cx: &mut Context<Self>, update: impl FnOnce(&mut Cells<M>) -> R) -> R {
        cx.notify();
        self.table.update(cx, |table, cx| {
            let result = update(table.delegate_mut());
            table.refresh(cx);
            cx.notify();
            result
        })
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.update_cells(cx, |cells| (cells.selection, cells.editing) = (None, None));
    }

    /// Moves to a cell, so that typing goes there.
    pub fn select(&mut self, row: usize, column: usize, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.cells(cx).shown.iter().position(|shown| *shown == column);
        self.move_to((row, shown.unwrap_or(0)), false, window, cx);
    }

    /// The row and column of the model that the selected cell shows.
    pub fn current(&self, cx: &App) -> Option<(usize, usize)> {
        let cells = self.cells(cx);
        cells.selection.map(|(_, (row, column))| (row, cells.shown[column]))
    }

    pub fn selected_rows(&self, cx: &App) -> Option<RangeInclusive<usize>> {
        self.cells(cx).selected_rows()
    }

    /// The columns of the model in the order on the screen, without the hidden ones.
    pub fn shown_columns<'a>(&self, cx: &'a App) -> &'a [usize] {
        &self.cells(cx).shown
    }

    /// The text of a cell, and whether it stands for a value or describes it.
    pub fn text(&self, row: usize, column: usize, cx: &App) -> (SharedString, bool) {
        self.cells(cx).cell_text(row, column)
    }

    pub fn selected_values<'a>(&self, cx: &'a App) -> impl Iterator<Item = &'a Value> + use<'a, M> {
        let cells = self.cells(cx);
        let rows = cells.selected_rows().into_iter().flatten();
        let columns = cells.selected_columns().map(|columns| &cells.shown[columns]).unwrap_or_default();
        rows.flat_map(move |row| columns.iter().map(move |column| cells.model.value(row, *column)))
    }

    /// The rows and columns of the model behind the selected cells that can be changed.
    pub fn editable_cells(&self, cx: &App) -> Vec<(usize, usize)> {
        let cells = self.cells(cx);
        let (Some(rows), Some(columns)) = (cells.selected_rows(), cells.selected_columns()) else { return Vec::new() };
        let columns = &cells.shown[columns];
        let all = rows.flat_map(|row| columns.iter().map(move |&column| (row, column)));
        all.filter(|&(row, column)| cells.model.can_edit(row, column)).collect()
    }

    fn move_to(&mut self, cell: Cell, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.commit(cx);
        self.update_cells(cx, |cells| {
            let anchor = cells.selection.filter(|_| extend).map_or(cell, |(anchor, _)| anchor);
            cells.selection = Some((anchor, cell));
        });
        self.reveal(cell, cx);
        self.focus.focus(window, cx);
    }

    fn reveal(&mut self, (row, column): Cell, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| {
            table.scroll_to_row(row, cx);
            table.scroll_to_col(column + 1, cx);
        });
    }

    fn on_show_menu(&mut self, _: &ShowContextMenu, _: &mut Window, cx: &mut Context<Self>) {
        // The table has a menu of its own for this key, which does not know our selection.
        cx.stop_propagation();
        let cells = self.cells(cx);
        if let (Some((_, cell)), None) = (cells.selection, cells.editing) {
            self.reveal(cell, cx);
            self.update_cells(cx, |cells| cells.menu_key.press());
        }
    }

    /// The numbers are those in front of the rows, so on a later page they do not start with 1.
    fn on_go_to_row(&mut self, _: &GoToLine, window: &mut Window, cx: &mut Context<Self>) {
        let cells = self.cells(cx);
        let label = |row| cells.model.row_label(row);
        let Some(last) = cells.model.row_count().checked_sub(1) else { return };
        let now = cells.selection.map(|(_, (row, column))| format!("{}:{}", label(row), column + 1));
        let hint = tr!("Row or row:column. Rows {first}–{last} are here", first = label(0), last = label(last));
        let grid = cx.weak_entity();
        // The dialog gives the focus back to this grid, which it cannot do in the middle of this.
        window.defer(cx, move |window, cx| {
            ask_for_line(
                tr!("Go to Row"),
                now.unwrap_or_default(),
                hint,
                window,
                cx,
                move |(row, column), window, cx| {
                    let found = grid.update(cx, |grid, cx| {
                        let cells = grid.cells(cx);
                        let wanted = row.to_string();
                        let row = (0..cells.model.row_count()).find(|row| cells.model.row_label(*row) == wanted)?;
                        let current = cells.selection.map_or(0, |(_, (_, column))| column);
                        let column =
                            column.map_or(current, |column| column - 1).min(cells.shown.len().saturating_sub(1));
                        let grid = cx.entity();
                        // The dialog has the focus until it is closed.
                        window.defer(cx, move |window, cx| {
                            grid.update(cx, |grid, cx| grid.move_to((row, column), false, window, cx));
                        });
                        Some(())
                    });
                    matches!(found, Ok(Some(())))
                },
            );
        });
    }

    fn on_move(&mut self, action: &Move, window: &mut Window, cx: &mut Context<Self>) {
        let cells = self.cells(cx);
        let last = (cells.model.row_count().checked_sub(1), cells.shown.len().checked_sub(1));
        let ((Some(last_row), Some(last_column)), None) = (last, cells.editing) else { return };
        let Some((_, (row, column))) = cells.selection else {
            // The first key only shows where the arrow keys start from.
            return self.move_to((0, 0), false, window, cx);
        };
        let cell = match action.direction {
            Direction::Up => (row.saturating_sub(1), column),
            Direction::Down => ((row + 1).min(last_row), column),
            Direction::Left => (row, column.saturating_sub(1)),
            Direction::Right => (row, (column + 1).min(last_column)),
            Direction::PageUp => (row.saturating_sub(PAGE_ROWS), column),
            Direction::PageDown => ((row + PAGE_ROWS).min(last_row), column),
            Direction::FirstRow => (0, column),
            Direction::LastRow => (last_row, column),
            Direction::FirstColumn => (row, 0),
            Direction::LastColumn => (row, last_column),
        };
        self.move_to(cell, action.extend, window, cx);
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        self.update_cells(cx, |cells| {
            if let (Some(row), Some(column)) =
                (cells.model.row_count().checked_sub(1), cells.shown.len().checked_sub(1))
            {
                cells.selection = Some(((0, 0), (row, column)));
            }
        });
    }

    fn on_mouse_down(&mut self, cell: Cell, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.cells(cx).editing == Some(cell) {
            return;
        }
        // The table would take the focus.
        window.prevent_default();
        // A right click inside the selection is for all selected cells.
        if event.button == MouseButton::Right && self.cells(cx).contains(cell) {
            self.focus.focus(window, cx);
            return;
        }
        self.move_to(cell, event.modifiers.shift, window, cx);
        if event.button == MouseButton::Left {
            self.table.update(cx, |table, _| table.delegate_mut().dragging = true);
            if event.click_count == 2 {
                self.edit(true, window, cx);
            }
        }
    }

    fn on_mouse_move(&mut self, cell: Cell, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let cells = self.cells(cx);
        if !cells.dragging || cells.editing.is_some() {
            return;
        }
        let held = event.pressed_button == Some(MouseButton::Left);
        if !held || cells.selection.is_some_and(|(_, lead)| lead != cell) {
            self.update_cells(cx, |cells| {
                cells.dragging = held;
                if let Some((_, lead)) = cells.selection.as_mut().filter(|_| held) {
                    *lead = cell;
                }
            });
        }
    }

    // ------------------------------------------------------------------------
    // Editing
    // ------------------------------------------------------------------------

    fn is_editing(&self, cx: &App) -> bool {
        self.cells(cx).editing.is_some()
    }

    /// Whether the current cell can be changed.
    pub fn can_edit(&self, cx: &App) -> bool {
        let cells = self.cells(cx);
        cells.selection.is_some_and(|(_, (row, column))| cells.model.can_edit(row, cells.shown[column]))
    }

    /// Opens the cell editor. Typing on a selected cell replaces its value, so then
    /// the editor starts empty.
    fn edit(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_editing(cx) || !self.can_edit(cx) {
            return;
        }
        let cells = self.cells(cx);
        let Some((_, cell)) = cells.selection else { return };
        let text = cells.model.value(cell.0, cells.shown[cell.1]).display().filter(|_| keep).unwrap_or_default();
        self.editor.update(cx, |editor, cx| {
            let end = text.len();
            editor.set_value(text, window, cx);
            editor.set_selected_range(end..end, cx);
            editor.focus(window, cx);
        });
        self.update_cells(cx, |cells| {
            cells.selection = Some((cell, cell));
            cells.editing = Some(cell);
        });
    }

    /// The text in the cell editor, if it is open and differs from the cell, with the
    /// row and column of the model.
    fn typed(&self, cx: &App) -> Option<((usize, usize), String)> {
        let cells = self.cells(cx);
        let (row, column) = cells.editing.map(|(row, column)| (row, cells.shown[column]))?;
        let text = self.editor.read(cx).value().to_string();
        // Leaving a cell unchanged must not turn NULL into an empty string.
        let before = self.model(cx).value(row, column).display().unwrap_or_default();
        (before != text).then_some(((row, column), text))
    }

    /// There is text in the cell editor that the model does not have yet.
    pub fn has_uncommitted_text(&self, cx: &App) -> bool {
        self.typed(cx).is_some()
    }

    /// Closes the cell editor and reports its text.
    pub fn commit(&mut self, cx: &mut Context<Self>) {
        let typed = self.typed(cx);
        self.close_editor(cx);
        if let Some(((row, column), text)) = typed {
            cx.emit(GridEvent::Edit { row, column, text });
        }
    }

    fn close_editor(&mut self, cx: &mut Context<Self>) {
        if self.is_editing(cx) {
            self.update_cells(cx, |cells| cells.editing = None);
        }
    }

    /// Enter: opens the editor, or closes it again.
    fn on_edit(&mut self, _: &Edit, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_editing(cx) {
            self.commit(cx);
            self.focus.focus(window, cx);
        } else {
            self.edit(true, window, cx);
        }
    }

    fn on_edit_next(&mut self, _: &EditNext, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((row, column)) = self.cells(cx).editing {
            let last = self.cells(cx).shown.len() - 1;
            self.move_to((row, (column + 1).min(last)), false, window, cx);
        }
    }

    fn on_cancel_edit(&mut self, _: &CancelEdit, window: &mut Window, cx: &mut Context<Self>) {
        self.close_editor(cx);
        self.focus.focus(window, cx);
    }

    /// Copies the selected cells, with tabs and newlines between them, as
    /// spreadsheets expect.
    fn copy(&mut self, cx: &mut Context<Self>) {
        let cells = self.cells(cx);
        let (Some(rows), Some(columns)) = (cells.selected_rows(), cells.selected_columns()) else { return };
        let line = |row| {
            let text = |column: &usize| cells.model.value(row, *column).display().unwrap_or_default();
            cells.shown[columns.clone()].iter().map(text).collect::<Vec<_>>().join("\t")
        };
        let text = rows.map(line).collect::<Vec<_>>().join("\n");
        clips::copy(text, cx);
    }

    /// Changes which columns are shown, and where.
    fn arrange_columns(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Cells<M>)) {
        self.commit(cx);
        self.update_cells(cx, |cells| cells.arrange(change));
        self.arranged(cx);
    }

    fn emit_if_editable(&mut self, event: GridEvent, cx: &mut Context<Self>) {
        if !self.is_editing(cx) && self.current(cx).is_some() && self.model(cx).has_editable_rows() {
            cx.emit(event);
        }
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

impl<M: GridModel> Render for Grid<M> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let table = DataTable::new(&self.table)
            .accessibility_label(tr!("Data"))
            .with_size(Size::Size(code_row_height(cx)))
            .header_row_height(code_row_height(cx) + px(2.))
            .bordered(false)
            .focus_ring(false);
        // Without a handler an input method stays off, so only cells that can be
        // edited get one.
        let input = self.can_edit(cx).then(|| {
            let (focus, grid) = (self.focus.clone(), cx.entity());
            let paint = move |bounds, _, window: &mut Window, cx: &mut App| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, grid), cx);
            };
            canvas(|_, _, _| (), paint).absolute().size_full()
        });
        div()
            .id("grid")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .text_size(code_text(cx))
            .on_action(cx.listener(Self::on_move))
            .on_action(cx.listener(Self::on_go_to_row))
            .on_action(cx.listener(Self::on_edit))
            .on_action(cx.listener(Self::on_edit_next))
            .on_action(cx.listener(Self::on_cancel_edit))
            .capture_action(cx.listener(Self::on_show_menu))
            .on_action(cx.listener(|grid, _: &Copy, _, cx| grid.copy(cx)))
            .on_action(cx.listener(|grid, _: &SelectAll, _, cx| grid.select_all(cx)))
            .on_action(cx.listener(|grid, _: &SetNull, _, cx| grid.emit_if_editable(GridEvent::SetNull, cx)))
            .on_action(cx.listener(|grid, _: &SetDefault, _, cx| grid.emit_if_editable(GridEvent::SetDefault, cx)))
            .on_action(cx.listener(|grid, _: &CloneRow, _, cx| match grid.model(cx).has_keys() {
                true => cx.emit(GridEvent::Keys(KeyAction::Duplicate)),
                false => grid.emit_if_editable(GridEvent::CloneRow, cx),
            }))
            .on_action(cx.listener(|_, _: &FollowLink, _, cx| cx.emit(GridEvent::Follow(0))))
            .on_action(cx.listener(|grid, _: &DeleteRows, _, cx| match grid.model(cx).has_keys() {
                true => cx.emit(GridEvent::Keys(KeyAction::Delete)),
                false => grid.emit_if_editable(GridEvent::DeleteRows, cx),
            }))
            .child(table)
            .children(input)
    }
}

impl<M: GridModel> Cells<M> {
    fn selected_rows(&self) -> Option<RangeInclusive<usize>> {
        self.selection.map(|(a, b)| a.0.min(b.0)..=a.0.max(b.0))
    }

    fn selected_columns(&self) -> Option<RangeInclusive<usize>> {
        self.selection.map(|(a, b)| a.1.min(b.1)..=a.1.max(b.1))
    }

    fn contains(&self, (row, column): Cell) -> bool {
        self.selected_rows().is_some_and(|r| r.contains(&row))
            && self.selected_columns().is_some_and(|c| c.contains(&column))
    }

    fn clamp_selection(&mut self) {
        let (rows, columns) = (self.model.row_count(), self.shown.len());
        if rows == 0 || columns == 0 {
            self.selection = None;
        } else if let Some((anchor, lead)) = &mut self.selection {
            for cell in [anchor, lead] {
                *cell = (cell.0.min(rows - 1), cell.1.min(columns - 1));
            }
        }
        if self.editing.is_some_and(|(row, column)| row >= rows || column >= columns) {
            self.editing = None;
        }
    }

    /// Changes the layout of the columns. The selected cell stays the same one.
    fn arrange(&mut self, change: impl FnOnce(&mut Self)) {
        let of_model = |(row, column): Cell| (row, self.shown[column]);
        let (lead, editing) = (self.selection.map(|(_, lead)| of_model(lead)), self.editing.map(of_model));
        change(self);
        let on_screen = |(row, column)| Some((row, self.shown.iter().position(|shown| *shown == column)?));
        self.selection = lead.and_then(on_screen).map(|cell| (cell, cell));
        self.editing = editing.and_then(on_screen);
    }

    fn hide(&mut self, position: usize) {
        self.shown.remove(position);
        self.pinned -= usize::from(position < self.pinned);
    }

    /// Pins the column behind the other pinned ones, or puts it back in front of the rest.
    fn toggle_pin(&mut self, position: usize) {
        let column = self.shown.remove(position);
        if position < self.pinned {
            self.pinned -= 1;
            self.shown.insert(self.pinned, column);
        } else {
            self.shown.insert(self.pinned, column);
            self.pinned += 1;
        }
    }

    fn show_all(&mut self) {
        self.show_missing(|_| true);
    }

    /// Puts columns that are not shown behind the one that precedes them in the model.
    fn show_missing(&mut self, which: impl Fn(&Column) -> bool) {
        for column in 0..self.model.columns().len() {
            if !self.shown.contains(&column) && which(&self.model.columns()[column]) {
                let before = (0..column).rev().find_map(|before| self.shown.iter().position(|shown| *shown == before));
                self.shown.insert(before.map_or(0, |before| before + 1).max(self.pinned), column);
            }
        }
    }

    /// The text has another size now. Columns that the user has resized only grow with the zoom.
    fn use_scale(&mut self, scale: Scale) {
        let zoomed = scale.zoom / self.scale.zoom;
        self.scale = scale;
        for (column, width) in fit_widths(&self.model, scale).into_iter().enumerate() {
            let is_resized = self.resized.contains(&column);
            self.widths[column] = if is_resized { self.widths[column] * zoomed } else { width };
        }
    }

    /// Takes over the widths of the shown columns.
    fn resize(&mut self, widths: &[Pixels]) {
        for (&column, &width) in self.shown.iter().zip(widths) {
            if self.widths[column] != width {
                self.widths[column] = width;
                self.resized.insert(column);
            }
        }
    }

    fn current_layout(&self) -> ColumnLayout {
        let name = |column: usize| self.model.columns()[column].name.clone();
        let names = |columns: &[usize]| columns.iter().map(|&column| name(column)).collect();
        let (pinned, others) = self.shown.split_at(self.pinned);
        let hidden = (0..self.model.columns().len()).filter(|column| !self.shown.contains(column));
        ColumnLayout {
            pinned: names(pinned),
            order: if others.is_sorted() { Vec::new() } else { names(others) },
            hidden: hidden.map(name).collect(),
            widths: self
                .resized
                .iter()
                .map(|&column| (name(column), (self.widths[column] / self.scale.zoom).into()))
                .collect(),
        }
    }

    fn use_layout(&mut self, layout: &ColumnLayout) {
        let columns = self.model.columns();
        let find = |name: &String| columns.iter().position(|column| column.name == *name);
        self.widths = fit_widths(&self.model, self.scale);
        self.resized.clear();
        for (column, &width) in layout.widths.iter().filter_map(|(name, width)| Some((find(name)?, width))) {
            self.widths[column] = self.scale.pixels(width);
            self.resized.insert(column);
        }
        self.shown = layout.pinned.iter().filter_map(find).collect();
        self.pinned = self.shown.len();
        self.shown.extend(layout.order.iter().filter_map(find));
        self.show_missing(|column| !layout.hidden.contains(&column.name));
        // The other columns may be gone by now.
        if self.shown.is_empty() {
            self.show_all();
        }
    }

    fn hidden(&self) -> usize {
        self.model.columns().len() - self.shown.len()
    }

    fn gutter_width(&self) -> Pixels {
        let digits = self.model.row_count().checked_sub(1).map_or(1, |last| self.model.row_label(last).chars().count());
        let scale = self.scale;
        (scale.glyph * digits as f32 + scale.pixels(2. * PADDING + 4.)).max(scale.pixels(36.))
    }

    fn gutter_cell(&self, row: usize, cx: &App) -> impl IntoElement + use<M> {
        let colors = palette(cx);
        let selected = self.selected_rows().is_some_and(|rows| rows.contains(&row));
        h_flex()
            .size_full()
            .justify_end()
            .px(dp(PADDING))
            .border_r_1()
            .border_color(colors.border)
            .text_size(SMALL_TEXT)
            .text_color(colors.text_faint)
            .when(selected, |cell| cell.bg(colors.selected_inactive))
            .child(self.model.row_label(row))
    }

    fn header_menu(
        &self,
        position: usize,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        let (grid, pinned) = (self.grid.clone(), position < self.pinned);
        let (can_hide, has_hidden) = (self.shown.len() > 1, self.hidden() > 0);
        let is_arranged = self.current_layout() != ColumnLayout::default();
        move |menu, _, _| {
            let item = |label: &'static str, change: fn(&mut Self, usize)| {
                let grid = grid.clone();
                PopupMenuItem::new(label).on_click(move |_, _, cx| {
                    let _ = grid.update(cx, |grid, cx| grid.arrange_columns(cx, |cells| change(cells, position)));
                })
            };
            menu.item(item(if pinned { tr!("Unpin Column") } else { tr!("Pin Column") }, Self::toggle_pin))
                .item(item(tr!("Hide Column"), Self::hide).disabled(!can_hide))
                .when(has_hidden, |menu| menu.item(item(tr!("Show All Columns"), |cells, _| cells.show_all())))
                .separator()
                .item(
                    item(tr!("Reset Columns"), |cells, _| cells.use_layout(&ColumnLayout::default()))
                        .disabled(!is_arranged),
                )
        }
    }

    /// As in [`Grid::text`].
    fn cell_text(&self, row: usize, column: usize) -> (SharedString, bool) {
        if self.model.is_default(row, column) {
            return ("<default>".into(), false);
        }
        self.describe(self.model.value(row, column), column)
    }

    fn describe(&self, value: &Value, column: usize) -> (SharedString, bool) {
        match shown(&self.model, value, column, self.scale.display) {
            Some(text) => (text.into(), true),
            None => describe(value),
        }
    }
}

/// The text of a value, if the user wants to see it in another way than the database has sent it.
fn shown(model: &impl GridModel, value: &Value, column: usize, display: Display) -> Option<String> {
    // Nobody reads the number of a customer as an amount.
    let is_name = matches!(value, Value::Number(_)) && model.has_names(column);
    if is_name { None } else { display.text(value, model.columns()[column].kind) }
}

fn describe(value: &Value) -> (SharedString, bool) {
    match value {
        Value::Null => ("<null>".into(), false),
        Value::Number(text) | Value::Text(text) | Value::Document(text) => (one_line(text).into(), true),
        Value::Bytes(bytes) => {
            let shown = Value::Bytes(bytes[..bytes.len().min(32)].to_vec()).display().unwrap_or_default();
            let size = if bytes.len() > 32 { format!("{shown}… ({})", counted(bytes.len(), "byte")) } else { shown };
            (size.into(), true)
        }
    }
}

impl<M: GridModel> TableDelegate for Cells<M> {
    fn columns_count(&self, _: &App) -> usize {
        self.shown.len() + 1
    }

    fn rows_count(&self, _: &App) -> usize {
        self.model.row_count()
    }

    /// Column 0 is the gutter with the row numbers.
    fn column(&self, index: usize, _: &App) -> TableColumn {
        let Some(position) = index.checked_sub(1) else {
            let gutter = TableColumn::new("gutter", "").width(self.gutter_width()).p_0();
            return gutter.fixed_left().resizable(false).movable(false);
        };
        let column = self.shown[position];
        let name = self.model.columns()[column].name.clone();
        let shown = TableColumn::new(column.to_string(), name)
            .width(self.widths[column])
            .min_width(self.scale.pixels(MIN_WIDTH));
        if position < self.pinned { shown.p_0().fixed_left() } else { shown.p_0() }
    }

    fn move_column(&mut self, from: usize, to: usize, _: &mut Window, _: &mut Context<TableState<Self>>) {
        self.arrange(|cells| {
            let column = cells.shown.remove(from - 1);
            cells.shown.insert(to - 1, column);
        });
    }

    fn render_th(&mut self, index: usize, _: &mut Window, cx: &mut Context<TableState<Self>>) -> impl IntoElement {
        let colors = palette(cx);
        // The table keeps room for its own sort arrow at the right. The header has
        // one already, so it covers that too.
        let header = h_flex().absolute().inset_0().border_r_1().border_b_1().border_color(colors.border);
        let Some(position) = index.checked_sub(1) else {
            if self.hidden() == 0 {
                return header.into_any_element();
            }
            let grid = self.grid.clone();
            let button =
                icon_button(IconName::EyeOff, tr!("Show Hidden Columns"), true, cx).on_click(move |_, _, cx| {
                    let _ = grid.update(cx, |grid, cx| grid.arrange_columns(cx, Cells::show_all));
                });
            return header.justify_center().child(button).into_any_element();
        };
        let column = self.shown[position];
        let info = &self.model.columns()[column];
        let tooltip = match &*info.type_name {
            "" => info.name.clone(),
            type_name => format!("{}: {type_name}", info.name),
        };
        let selected = self.selected_columns().is_some_and(|columns| columns.contains(&position));
        let grid = self.grid.clone();
        let menu = self.header_menu(position);
        let arrow = self.model.sorted(column).map(|ascending| {
            let icon = if ascending { IconName::ChevronUp } else { IconName::ChevronDown };
            Icon::new(icon).size(dp(13.)).text_color(colors.link)
        });
        let key =
            self.model.is_key(column).then(|| Icon::new(IconName::KeyRound).size(dp(13.)).text_color(colors.warning));
        header
            .id(("header", column))
            .px(dp(PADDING))
            .gap(dp(5.))
            .font_family(text_font(cx))
            .map(|header| match selected {
                true => header.bg(colors.selected_inactive),
                false => header.hover(|style| style.bg(colors.hover)),
            })
            .children(key)
            .child(div().flex_1().min_w_0().truncate().child(info.name.clone()))
            .children(arrow)
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .on_click(move |_, _, cx| {
                let _ = grid.update(cx, |_, cx| cx.emit(GridEvent::Sort { column }));
            })
            .context_menu(menu)
            .into_any_element()
    }

    /// The cells draw the lines, so that these end with the last column.
    fn render_tr(
        &mut self,
        row: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        // Set here and not on the grid, as menus would get this font too.
        div().id(("row", row)).border_b_0().font_family(code_font(cx))
    }

    fn render_td(
        &mut self,
        row: usize,
        index: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(position) = index.checked_sub(1) else { return self.gutter_cell(row, cx).into_any_element() };
        let colors = palette(cx);
        let (cell, column) = ((row, position), self.shown[position]);
        let background = match self.model.row_state(row) {
            _ if self.contains(cell) => Some(colors.selected),
            RowState::Inserted => Some(colors.inserted),
            RowState::Deleted => Some(colors.deleted),
            RowState::Unchanged => self.model.is_modified(row, column).then_some(colors.modified),
        };
        let current = self.selection.is_some_and(|(_, lead)| lead == cell);
        let press = |button| {
            let grid = self.grid.clone();
            move |element: gpui_kit::Stateful<gpui_kit::Div>| {
                element.on_mouse_down(button, move |event, window, cx| {
                    let _ = grid.update(cx, |grid, cx| grid.on_mouse_down(cell, event, window, cx));
                })
            }
        };
        let grid = self.grid.clone();
        let element = h_flex()
            .id(("cell", row * self.model.columns().len() + column))
            .relative()
            .size_full()
            .px(dp(PADDING))
            .border_r_1()
            .border_b_1()
            .border_color(colors.border)
            .when_some(background, |element, color| element.bg(color))
            .map(press(MouseButton::Left))
            .map(press(MouseButton::Right))
            .on_mouse_move(move |event, _, cx| {
                let _ = grid.update(cx, |grid, cx| grid.on_mouse_move(cell, event, cx));
            });
        let frame = div().absolute().inset_0().border_2().border_color(colors.accent);

        if self.editing == Some(cell) {
            // The same padding as the text, so that it does not jump.
            let height = code_row_height(cx) - px(2.);
            let name = self.model.columns()[column].name.clone();
            let input =
                Input::new(&self.editor).aria_label(name).appearance(false).px_0().h(height).text_size(code_text(cx));
            return element.bg(colors.island).child(frame).child(input).into_any_element();
        }
        let (text, is_value) = self.cell_text(row, column);
        let value = self.model.value(row, column);
        let color = match value {
            Value::Bytes(_) => colors.text_muted,
            _ if is_value => colors.text,
            _ => colors.text_faint,
        };
        let right = matches!(value, Value::Number(_));
        let text = div().truncate().text_color(color).when(right, |text| text.text_right()).child(text);
        let text = match self.model.replaced(row, column) {
            Some(old) => {
                let old = div()
                    .min_w_0()
                    .truncate()
                    .line_through()
                    .text_color(colors.text_muted)
                    .child(self.describe(old, column).0);
                h_flex().w_full().gap(dp(8.)).when(right, |pair| pair.justify_end()).child(old).child(text.flex_none())
            }
            None => text.w_full(),
        };
        element
            .child(text)
            .when(current, |element| element.child(frame).child(self.menu_key.target()))
            .into_any_element()
    }

    fn cell_label(&self, row: usize, index: usize, _: &App) -> Option<SharedString> {
        Some(match index.checked_sub(1) {
            Some(position) => {
                let column = self.shown[position];
                let (text, _) = self.cell_text(row, column);
                match self.model.replaced(row, column) {
                    Some(old) => {
                        tr!("{value} instead of {old}", value = text, old = self.describe(old, column).0).into()
                    }
                    None => text,
                }
            }
            None => self.model.row_label(row).into(),
        })
    }

    fn context_menu(
        &mut self,
        _: usize,
        menu: PopupMenu,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        // The table keeps an outline around the row, also after the menu is closed. The
        // selection already shows what the menu acts on.
        let table = cx.entity();
        cx.defer(move |cx| table.update(cx, |table, cx| table.set_right_clicked_row(None, cx)));
        let item = |label: &'static str, run: fn(&mut Grid<M>, &mut Window, &mut Context<Grid<M>>)| {
            let grid = self.grid.clone();
            PopupMenuItem::new(label).on_click(move |_, window, cx| {
                let _ = grid.update(cx, |grid, cx| run(grid, window, cx));
            })
        };
        let menu = menu.item(item(tr!("Copy"), |grid, _, cx| grid.copy(cx)));
        let Some((row, column)) = self.selection.map(|(_, (row, column))| (row, self.shown[column])) else {
            return menu;
        };
        let edit = |menu: PopupMenu| {
            let cell = self.model.can_edit(row, column);
            menu.when(cell, |menu| menu.item(item(tr!("Edit"), |grid, window, cx| grid.edit(true, window, cx))))
                .when(cell && self.model.takes_null(), |menu| {
                    menu.item(item(tr!("Set NULL"), |_, _, cx| cx.emit(GridEvent::SetNull)))
                })
                .when(cell && self.model.has_defaults(), |menu| {
                    menu.item(item(tr!("Set DEFAULT"), |_, _, cx| cx.emit(GridEvent::SetDefault)))
                })
                .separator()
                .item(item(tr!("Clone Row"), |_, _, cx| cx.emit(GridEvent::CloneRow)))
                .item(item(tr!("Delete Rows"), |_, _, cx| cx.emit(GridEvent::DeleteRows)))
                .item(item(tr!("Revert Rows"), |_, _, cx| cx.emit(GridEvent::RevertRows)))
        };
        let links = self.model.links(row, column);
        let follow = |menu: PopupMenu, (index, name): (usize, String)| {
            let grid = self.grid.clone();
            menu.item(PopupMenuItem::new(tr!("Go to {name}", name = short(&name))).on_click(move |_, _, cx| {
                let _ = grid.update(cx, |_, cx| cx.emit(GridEvent::Follow(index)));
            }))
        };
        let is_one = self.selected_rows().is_some_and(|rows| rows.start() == rows.end());
        let keys = |menu: PopupMenu| {
            menu.separator()
                .item(item(tr!("New Key…"), |_, _, cx| cx.emit(GridEvent::Keys(KeyAction::New))))
                .when(is_one, |menu| {
                    menu.item(item(tr!("Rename Key…"), |_, _, cx| cx.emit(GridEvent::Keys(KeyAction::Rename))))
                        .item(item(tr!("Duplicate Key…"), |_, _, cx| cx.emit(GridEvent::Keys(KeyAction::Duplicate))))
                })
                .separator()
                .item(item(tr!("Change Expiry…"), |_, _, cx| cx.emit(GridEvent::Keys(KeyAction::ChangeExpiry))))
                .item(item(tr!("Delete Keys…"), |_, _, cx| cx.emit(GridEvent::Keys(KeyAction::Delete))))
        };
        let stops = self.model.stops();
        let stop = |menu: PopupMenu, stop: &Stop| match stop {
            Stop::Query => menu.item(item(tr!("Stop Query…"), |_, _, cx| cx.emit(GridEvent::Stop(Stop::Query)))),
            Stop::Session => menu.item(item(tr!("Disconnect…"), |_, _, cx| cx.emit(GridEvent::Stop(Stop::Session)))),
        };
        menu.when(self.model.has_editable_rows(), edit)
            .when(self.model.has_keys(), keys)
            .when(!stops.is_empty(), |menu| stops.iter().fold(menu.separator(), stop))
            // Dozens of tables can refer to a central one.
            .scrollable(links.len() > MAX_LINKS)
            .when(!links.is_empty(), |menu| links.into_iter().enumerate().fold(menu.separator(), follow))
    }

    fn render_empty(&mut self, _: &mut Window, _: &mut Context<TableState<Self>>) -> impl IntoElement {
        // The pager already says "0 rows".
        div()
    }
}

/// What the widths of the columns depend on, apart from the values.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Scale {
    /// The width of a letter.
    glyph: Pixels,
    zoom: f32,
    display: Display,
}

impl Scale {
    fn now(cx: &App) -> Self {
        Self { glyph: code_glyph(cx), zoom: zoom(cx), display: settings(cx).display }
    }

    fn pixels(self, length: f32) -> Pixels {
        px(length * self.zoom)
    }
}

/// Picks column widths from the header and the first rows.
fn fit_widths(model: &impl GridModel, scale: Scale) -> Vec<Pixels> {
    let columns = model.columns().iter().enumerate();
    let width = |(index, column): (usize, &Column)| {
        let text_length = |value: &Value| {
            shown(model, value, index, scale.display).map_or_else(|| text_length(value), |text| text.width())
        };
        let length = |row: usize| {
            let replaced = model.replaced(row, index).map_or(0, |old| text_length(old) + 1);
            text_length(model.value(row, index)) + replaced
        };
        let cells = (0..model.row_count().min(100)).map(length).max().unwrap_or(0);
        // The header also holds the sort arrow and, for keys, an icon.
        let header = column.name.width() + 4;
        let width = scale.glyph * cells.max(header) as f32 + scale.pixels(2. * PADDING + 2.);
        width.clamp(scale.pixels(60.), scale.pixels(MAX_AUTO_WIDTH))
    };
    columns.map(width).collect()
}

/// In columns of the code font. A letter of Korean, Chinese or Japanese takes two.
fn text_length(value: &Value) -> usize {
    match value {
        Value::Null => 6,
        Value::Number(text) | Value::Text(text) | Value::Document(text) => {
            text.lines().next().unwrap_or("").chars().take(60).filter_map(UnicodeWidthChar::width).sum()
        }
        Value::Bytes(bytes) => (bytes.len() * 2 + 2).min(40),
    }
}

/// Fits into a menu, whatever the key looks like.
fn short(name: &str) -> String {
    const MAX: usize = 60;
    if name.chars().count() <= MAX { name.to_owned() } else { name.chars().take(MAX).chain(['…']).collect() }
}

fn one_line(text: &str) -> String {
    text.chars().take(MAX_CHARS).map(|c| if c == '\n' { '↵' } else { c }).filter(|c| !c.is_control()).collect()
}
