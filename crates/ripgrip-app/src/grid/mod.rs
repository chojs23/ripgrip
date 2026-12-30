//! The data grid: a table of cells with a movable selection and in-place editing.

mod block;
mod cells;
mod editing;
mod heat;
mod menu;
mod model;
mod widths;

use std::{collections::BTreeSet, ops::RangeInclusive};

use gpui_kit::{
    Action, App, Context, ElementInputHandler, Entity, EventEmitter, FocusHandle, Focusable, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, SharedString, Subscription, Window, actions, canvas,
    component::{
        FocusableExt as _, Sizable as _, Size, Theme,
        input::{Copy, InputEvent, InputState, Paste, Redo, SelectAll, Undo},
        menu::ShowContextMenu,
        table::{DataTable, TableDelegate as _, TableEvent, TableState},
    },
    div,
    prelude::*,
    px, size,
};
use ripgrip_db::{ColumnLayout, Engine, SourceColor, Value, export::Format, status::Stop};

use cells::{Cell, Cells, Dragging};
use heat::Heats;
use widths::{Scale, fit_widths};

use crate::{
    clips,
    keys::{Area, Command, bind},
    language::tr,
    line_dialog::{GoToLine, ask_for_line},
    theme::{code_row_height, code_text, dp, pixels},
    widgets::MenuKey,
};

pub use block::{Block, read as read_block, write as write_block};
pub use cells::text_of;
pub use heat::Heat;
pub use model::{GridModel, RowState};

const PADDING: f32 = 8.;
const PAGE_ROWS: usize = 20;
const CONTEXT: &str = "Grid";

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
    /// Sort by the column. The others that the rows are sorted by only stay if it `adds` to them.
    Sort {
        column: usize,
        adds: bool,
    },
    /// Ask which values of the column to show.
    Filter {
        column: usize,
    },
    ClearFilter {
        column: usize,
    },
    /// Show the rows that match this one of [`GridModel::conditions`].
    FilterBy(usize),
    /// Give this color to all rows with the value of the current cell, or none. Only if [`GridModel::color_by`]
    /// tells one.
    ColorRows(Option<SourceColor>),
    /// Tell what the values of the column are like.
    Summarize {
        column: usize,
    },
    /// List all columns, with this one of the model selected.
    ManageColumns(Option<usize>),
    /// Put text into cells of the model, the same one into all cells of a part.
    Edit(Vec<(Vec<(usize, usize)>, String)>),
    /// Put SQL into all of these cells of the model.
    EditSql(Vec<(usize, usize)>, String),
    /// Let the user edit the current cell where its text has room for all of its lines.
    EditLines,
    /// Open the list of what can stand in the current cell, and look for this text in it.
    Choose(String),
    /// Put these cells into the rows from this one on, and into these columns.
    Paste {
        row: usize,
        columns: Vec<usize>,
        block: Block,
    },
    /// Put the selected rows on the clipboard.
    CopyRows(Format),
    /// Put the values of the selected cells on the clipboard, as a list for `IN`.
    CopyList,
    Undo,
    Redo,
    SetNull,
    SetDefault,
    SetUuid,
    /// Put what is in a file into the current cell.
    LoadFile,
    SaveFile,
    /// Compare both ends of the selection.
    Compare,
    CloneRow,
    DeleteRows,
    RevertRows,
    /// Only if [`GridModel::has_keys`].
    Keys(KeyAction),
    /// Only one of [`GridModel::stops`].
    Stop(Stop),
    /// Write the selected rows into a file, with those of other tables that belong to them.
    ExportRelated,
    /// Go to what this one of [`GridModel::links`] names.
    Follow(usize),
    /// Show what they lead to below the current cell.
    Peek,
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

actions!(
    grid,
    [
        Edit,
        EditSql,
        ChooseValue,
        EditNext,
        CancelEdit,
        SetNull,
        SetDefault,
        CloneRow,
        DeleteRows,
        FollowLink,
        PeekLink,
        Transpose,
        ManageColumns,
        GenerateUuid,
        LoadFile,
        SaveFile,
        CompareCells
    ]
);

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
    bind("secondary-v", Paste, Some(CONTEXT), cx);
    bind("secondary-a", SelectAll, Some(CONTEXT), cx);
    bind("secondary-b", FollowLink, Some(CONTEXT), cx);
    bind("secondary-z", Undo, Some(CONTEXT), cx);
    bind("secondary-shift-z", Redo, Some(CONTEXT), cx);
    if cfg!(not(target_os = "macos")) {
        bind("ctrl-y", Redo, Some(CONTEXT), cx);
    }
}

pub fn commands() -> Vec<Command> {
    let area = Area::Grid;
    let go_to_row = if cfg!(target_os = "macos") { "cmd-l" } else { "ctrl-g" };
    vec![
        Command::new(area, "data.sql", "Edit as SQL", "shift-f2", EditSql),
        Command::new(area, "data.choose", "Choose Value", "alt-down", ChooseValue),
        Command::new(area, "data.null", "Set NULL", "secondary-alt-n", SetNull),
        Command::new(area, "data.default", "Set DEFAULT", "secondary-alt-d", SetDefault),
        Command::new(area, "data.uuid", "Generate UUID", None, GenerateUuid),
        Command::new(area, "data.load-file", "Load Value from File", None, LoadFile),
        Command::new(area, "data.save-file", "Save Value to File", None, SaveFile),
        Command::new(area, "data.compare", "Compare Cells", None, CompareCells),
        Command::new(area, "data.clone", "Clone Row", "secondary-d", CloneRow),
        Command::new(area, "data.delete", "Delete Rows", "secondary-backspace", DeleteRows),
        Command::new(area, "data.follow", "Go to Referenced Row", "f4", FollowLink),
        Command::new(area, "data.peek", "Preview Referenced Rows", "f1", PeekLink),
        Command::new(area, "data.transpose", "Transpose", None, Transpose),
        Command::new(area, "data.columns", "Manage Columns", "secondary-f12", ManageColumns),
        Command::new(area, "data.row", "Go to Row", go_to_row, GoToLine),
    ]
}

pub struct Grid<M: GridModel> {
    table: Entity<TableState<Cells<M>>>,
    pub editor: Entity<InputState>,
    /// What was in the cell editor at first.
    opened_with: String,
    focus: FocusHandle,
    _subscriptions: [Subscription; 3],
}

impl<M: GridModel> EventEmitter<GridEvent> for Grid<M> {}

impl<M: GridModel> Focusable for Grid<M> {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl<M: GridModel> Grid<M> {
    /// The engine is the one that the rows come from.
    pub fn new(model: M, engine: Engine, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| InputState::new(window, cx));
        let cells = Cells {
            scale: Scale::now(cx),
            widths: fit_widths(&model, Scale::now(cx)),
            resized: BTreeSet::new(),
            shown: (0..model.columns().len()).collect(),
            pinned: 0,
            layout: None,
            turned: None,
            heats: Heats::default(),
            row_colors: None,
            model,
            selection: None,
            editing: None,
            dragging: None,
            engine,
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
            // What opens below the cell instead takes the focus too.
            if matches!(event, InputEvent::Blur) && !grid.is_open_below(cx) {
                grid.commit(cx);
            }
        });
        let settings = cx.observe_global::<Theme>(|grid, cx| {
            let scale = Scale::now(cx);
            if grid.cells(cx).scale != scale {
                grid.update_cells(cx, |cells| cells.use_scale(scale));
            }
        });
        let subscriptions = [arranged, left, settings];
        Self { table, editor, opened_with: String::new(), focus: cx.focus_handle(), _subscriptions: subscriptions }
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
            cells.forget_colors();
            cells.clamp_selection();
            result
        })
    }

    /// The same for a change that adds columns.
    pub fn change_columns<R>(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut M) -> R) -> R {
        self.update_cells(cx, |cells| {
            let layout = cells.current_layout();
            let result = change(&mut cells.model);
            cells.forget_colors();
            cells.use_layout(&layout);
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
            cells.forget_colors();
            if !same {
                cells.use_layout(&cells.layout.clone().unwrap_or_default());
            }
            if !same || !keep_place {
                cells.set_turned(cells.turned.is_some());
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
        let is_turned = self.is_turned(cx);
        self.table.update(cx, |table, cx| match is_turned {
            true => table.scroll_to_col(0, cx),
            false => table.scroll_to_row(0, cx),
        });
    }

    pub fn heat(&self, cx: &App) -> Option<Heat> {
        self.cells(cx).heats.compared
    }

    pub fn set_heat(&mut self, heat: Option<Heat>, cx: &mut Context<Self>) {
        self.update_cells(cx, |cells| cells.heats = Heats::new(heat));
    }

    /// Whether the rows stand next to each other, with a line for each column.
    pub fn is_turned(&self, cx: &App) -> bool {
        self.cells(cx).turned.is_some()
    }

    pub fn set_turned(&mut self, turned: bool, cx: &mut Context<Self>) {
        self.commit(cx);
        self.update_cells(cx, |cells| cells.set_turned(turned));
        if let Some((_, lead)) = self.cells(cx).selection {
            self.reveal(lead, cx);
        }
    }

    /// The room that it takes to show all of its cells. The table leaves some of it free behind the last column.
    pub fn full_size(&self, cx: &App) -> gpui_kit::Size<Pixels> {
        let cells = self.cells(cx);
        let widths = (0..cells.columns_count(cx)).map(|index| cells.column(index, cx).width);
        size(
            widths.sum::<Pixels>() + pixels(dp(12.), cx),
            header_height(cx) + code_row_height(cx) * cells.rows_count(cx) as f32,
        )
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

    /// Selects a cell and scrolls to it, while the focus stays where it is.
    pub fn show(&mut self, row: usize, column: usize, cx: &mut Context<Self>) {
        let shown = self.cells(cx).shown.iter().position(|shown| *shown == column);
        let cell = (row, shown.unwrap_or(0));
        self.update_cells(cx, |cells| cells.select(cell, cell));
        self.reveal(cell, cx);
    }

    /// The row and column of the model that the selected cell shows.
    pub fn current(&self, cx: &App) -> Option<(usize, usize)> {
        let cells = self.cells(cx);
        cells.selection.map(|(_, (row, column))| (row, cells.shown[column]))
    }

    /// The cells of the model where the selection starts and ends, if there are several.
    pub fn ends(&self, cx: &App) -> Option<[(usize, usize); 2]> {
        let cells = self.cells(cx);
        let (first, last) = cells.selection.filter(|(first, last)| first != last)?;
        Some([first, last].map(|(row, column)| (row, cells.shown[column])))
    }

    pub fn selected_rows(&self, cx: &App) -> Option<RangeInclusive<usize>> {
        self.cells(cx).selected_rows()
    }

    /// The columns of the model that have the selected cells, in the order on the screen.
    pub fn selected_columns<'a>(&self, cx: &'a App) -> Option<&'a [usize]> {
        let cells = self.cells(cx);
        Some(&cells.shown[cells.selected_columns()?])
    }

    /// The columns of the model in the order on the screen, without the hidden ones.
    pub fn shown_columns<'a>(&self, cx: &'a App) -> &'a [usize] {
        &self.cells(cx).shown
    }

    /// The same with the hidden ones, and whether each is shown.
    pub fn all_columns(&self, cx: &App) -> Vec<(usize, bool)> {
        let cells = self.cells(cx);
        let mut all: Vec<_> = cells.shown.iter().map(|column| (*column, true)).collect();
        for column in 0..cells.model.columns().len() {
            if !cells.shown.contains(&column) {
                let before = all.iter().rposition(|(before, _)| *before + 1 == column);
                all.insert(before.map_or(0, |before| before + 1), (column, false));
            }
        }
        all
    }

    /// Shows only these columns of the model, in this order.
    pub fn show_in_order(&mut self, columns: Vec<usize>, cx: &mut Context<Self>) {
        self.arrange_columns(cx, |cells| cells.show_in_order(columns));
    }

    pub fn engine(&self, cx: &App) -> Engine {
        self.cells(cx).engine
    }

    /// The text of a cell, and whether it stands for a value or describes it.
    pub fn text(&self, row: usize, column: usize, cx: &App) -> (SharedString, bool) {
        self.cells(cx).cell_text(row, column)
    }

    /// The text that a value has in this column.
    pub fn describe(&self, value: &Value, column: usize, cx: &App) -> SharedString {
        self.cells(cx).describe(value, column).0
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
            cells.select(anchor, cell);
        });
        self.reveal(cell, cx);
        self.focus.focus(window, cx);
    }

    fn reveal(&mut self, cell: Cell, cx: &mut Context<Self>) {
        let (line, place) = self.cells(cx).turn(cell);
        self.table.update(cx, |table, cx| {
            table.scroll_to_row(line, cx);
            table.scroll_to_col(place + 1, cx);
        });
    }

    fn on_show_menu(&mut self, _: &ShowContextMenu, _: &mut Window, cx: &mut Context<Self>) {
        // The key is for what is open below the cell.
        if self.is_open_below(cx) {
            return;
        }
        // The table has a menu of its own for this key, which does not know our selection.
        cx.stop_propagation();
        let cells = self.cells(cx);
        if let (Some((_, cell)), None) = (cells.selection, &cells.editing) {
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
        let hint = tr!("Row or row:column ({first}–{last})", first = label(0), last = label(last));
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
        let ((Some(last_row), Some(last_column)), None) = (last, &cells.editing) else { return };
        let (last_row, last_column) = cells.turn((last_row, last_column));
        let Some((row, column)) = cells.selection.map(|(_, lead)| cells.turn(lead)) else {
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
        self.move_to(cells.turn(cell), action.extend, window, cx);
    }

    fn select_column(&mut self, position: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(last) = self.model(cx).row_count().checked_sub(1) {
            self.commit(cx);
            self.update_cells(cx, |cells| cells.select((last, position), (0, position)));
            self.focus.focus(window, cx);
        }
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        self.update_cells(cx, |cells| {
            if let (Some(row), Some(column)) =
                (cells.model.row_count().checked_sub(1), cells.shown.len().checked_sub(1))
            {
                cells.select((0, 0), (row, column));
            }
        });
    }

    fn on_mouse_down(&mut self, cell: Cell, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.cells(cx).edited() == Some(cell) && !self.is_open_below(cx) {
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
            self.table.update(cx, |table, _| table.delegate_mut().dragging = Some(Dragging::Cells));
            if event.click_count == 2 {
                self.edit(true, window, cx);
            }
        }
    }

    /// The number of a row stands for all of its cells.
    fn on_row_mouse_down(&mut self, row: usize, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.prevent_default();
        self.focus.focus(window, cx);
        let Some(last) = self.cells(cx).shown.len().checked_sub(1) else { return };
        let is_left = event.button == MouseButton::Left;
        if !is_left && self.cells(cx).contains((row, 0)) && self.cells(cx).contains((row, last)) {
            return;
        }
        self.commit(cx);
        self.update_cells(cx, |cells| {
            let from = cells.selection.filter(|_| event.modifiers.shift).map_or(row, |(anchor, _)| anchor.0);
            cells.select((from, last), (row, 0));
            cells.dragging = is_left.then_some(Dragging::Rows);
        });
    }

    fn on_mouse_move(&mut self, cell: Cell, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let cells = self.cells(cx);
        let Some(dragging) = cells.dragging.filter(|_| cells.editing.is_none()) else { return };
        let cell = if dragging == Dragging::Rows { (cell.0, 0) } else { cell };
        let held = event.pressed_button == Some(MouseButton::Left);
        if !held || cells.selection.is_some_and(|(_, lead)| lead != cell) {
            self.update_cells(cx, |cells| {
                cells.dragging = held.then_some(dragging);
                if let Some((anchor, _)) = cells.selection.filter(|_| held) {
                    cells.select(anchor, cell);
                }
            });
        }
    }

    /// Copies the selected cells as they are on the screen.
    fn copy(&mut self, cx: &mut Context<Self>) {
        let cells = self.cells(cx);
        let (Some(rows), Some(columns)) = (cells.selected_rows(), cells.selected_columns()) else { return };
        let text = |line, place| {
            let (row, position) = cells.turn((line, place));
            cells.model.value(row, cells.shown[position]).display()
        };
        let (lines, places) = if cells.turned.is_some() { (columns, rows) } else { (rows, columns) };
        let block = lines.map(|line| places.clone().map(|place| text(line, place)).collect()).collect();
        clips::copy_block(block, cx);
    }

    /// Puts the cells of the clipboard where the selection starts. If they fit into the selection
    /// several times, they fill it. Without a selection they come behind the last row.
    fn paste(&mut self, cx: &mut Context<Self>) {
        let cells = self.cells(cx);
        let (rows, columns) = (cells.selected_rows(), cells.selected_columns());
        let (turned, last) = (cells.turned.is_some(), cells.model.row_count());
        let (row, column) =
            (rows.as_ref().map_or(last, |rows| *rows.start()), columns.as_ref().map_or(0, |all| *all.start()));
        let columns_there = cells.shown[column..].to_vec();
        if self.is_editing(cx) || !cells.model.has_editable_rows() {
            return;
        }
        let block = clips::block(cx);
        let block = if turned { block::turn(&block) } else { block };
        let count = |range: Option<RangeInclusive<usize>>| range.map_or(0, Iterator::count);
        let block = block::fill(block, count(rows), count(columns));
        if !block.is_empty() {
            cx.emit(GridEvent::Paste { row, columns: columns_there, block });
        }
    }

    /// Selects this many rows and columns from a cell of the model on.
    pub fn select_block(&mut self, (row, column): (usize, usize), rows: usize, columns: usize, cx: &mut Context<Self>) {
        self.update_cells(cx, |cells| {
            let first = cells.shown.iter().position(|shown| *shown == column).unwrap_or(0);
            let last = (row + rows.saturating_sub(1), first + columns.saturating_sub(1));
            cells.select(last, (row, first));
        });
    }

    /// Selects the cells of the model from the first to the last of these, and scrolls to them.
    pub fn select_cells(&mut self, cells: &[(usize, usize)], cx: &mut Context<Self>) {
        let position = |column: usize| self.shown_columns(cx).iter().position(|shown| *shown == column);
        let cells: Vec<Cell> = cells.iter().filter_map(|&(row, column)| Some((row, position(column)?))).collect();
        let ends = |part: fn(&Cell) -> usize| cells.iter().map(part).min().zip(cells.iter().map(part).max());
        let (Some((top, bottom)), Some((left, right))) = (ends(|cell| cell.0), ends(|cell| cell.1)) else { return };
        self.update_cells(cx, |cells| cells.select((bottom, right), (top, left)));
        self.reveal((top, left), cx);
    }

    /// Changes which columns are shown, and where.
    fn arrange_columns(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Cells<M>)) {
        self.commit(cx);
        self.update_cells(cx, |cells| cells.arrange(change));
        self.arranged(cx);
    }

    /// A cell editor passes these on if its text has no way back.
    fn replay(&mut self, event: GridEvent, cx: &mut Context<Self>) {
        if !self.is_editing(cx) && self.model(cx).has_editable_rows() {
            cx.emit(event);
        }
    }

    fn emit_if_editable(&mut self, event: GridEvent, cx: &mut Context<Self>) {
        if !self.is_editing(cx) && self.current(cx).is_some() && self.model(cx).has_editable_rows() {
            cx.emit(event);
        }
    }
}

fn header_height(cx: &App) -> Pixels {
    code_row_height(cx) + px(2.)
}

impl<M: GridModel> Render for Grid<M> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let table = DataTable::new(&self.table)
            .accessibility_label(tr!("Data"))
            .with_size(Size::Size(code_row_height(cx)))
            .header_row_height(header_height(cx))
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
            .on_action(cx.listener(|grid, _: &EditSql, window, cx| grid.edit_sql(window, cx)))
            .on_action(cx.listener(|grid, _: &ChooseValue, window, cx| grid.choose(window, cx)))
            .on_action(cx.listener(Self::on_edit_next))
            .on_action(cx.listener(Self::on_cancel_edit))
            .capture_action(cx.listener(Self::on_show_menu))
            .on_action(cx.listener(|grid, _: &Copy, _, cx| grid.copy(cx)))
            .on_action(cx.listener(|grid, _: &Paste, _, cx| grid.paste(cx)))
            .on_action(cx.listener(|grid, _: &SelectAll, _, cx| grid.select_all(cx)))
            .on_action(cx.listener(|grid, _: &Undo, _, cx| grid.replay(GridEvent::Undo, cx)))
            .on_action(cx.listener(|grid, _: &Redo, _, cx| grid.replay(GridEvent::Redo, cx)))
            .on_action(cx.listener(|grid, _: &SetNull, _, cx| grid.emit_if_editable(GridEvent::SetNull, cx)))
            .on_action(cx.listener(|grid, _: &SetDefault, _, cx| grid.emit_if_editable(GridEvent::SetDefault, cx)))
            .on_action(cx.listener(|grid, _: &GenerateUuid, _, cx| grid.emit_if_editable(GridEvent::SetUuid, cx)))
            .on_action(cx.listener(|grid, _: &LoadFile, _, cx| grid.emit_if_editable(GridEvent::LoadFile, cx)))
            .on_action(cx.listener(|_, _: &SaveFile, _, cx| cx.emit(GridEvent::SaveFile)))
            .on_action(cx.listener(|_, _: &CompareCells, _, cx| cx.emit(GridEvent::Compare)))
            .on_action(cx.listener(|grid, _: &CloneRow, _, cx| match grid.model(cx).has_keys() {
                true => cx.emit(GridEvent::Keys(KeyAction::Duplicate)),
                false => grid.emit_if_editable(GridEvent::CloneRow, cx),
            }))
            .on_action(cx.listener(|grid, _: &Transpose, _, cx| grid.set_turned(!grid.is_turned(cx), cx)))
            .on_action(cx.listener(|grid, _: &ManageColumns, _, cx| {
                cx.emit(GridEvent::ManageColumns(grid.current(cx).map(|(_, column)| column)));
            }))
            .on_action(cx.listener(|_, _: &FollowLink, _, cx| cx.emit(GridEvent::Follow(0))))
            .on_action(cx.listener(|grid, _: &PeekLink, _, cx| grid.peek(cx)))
            .on_action(cx.listener(|grid, _: &DeleteRows, _, cx| match grid.model(cx).has_keys() {
                true => cx.emit(GridEvent::Keys(KeyAction::Delete)),
                false => grid.emit_if_editable(GridEvent::DeleteRows, cx),
            }))
            .child(table)
            .children(input)
    }
}
