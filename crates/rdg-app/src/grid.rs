//! The data grid: draws only the visible cells, so its cost does not depend on the
//! number of rows.

use std::ops::RangeInclusive;

use egui::{
    Align2, Color32, CursorIcon, Event, FontId, IMEPurpose, Id, ImeEvent, Key, Modifiers, Rect, ScrollArea, Sense,
    Stroke, StrokeKind, TextEdit, Ui, UiBuilder, WidgetInfo,
    accesskit::Role,
    output::IMEOutput,
    pos2,
    text::{CCursor, CCursorRange, LayoutJob},
    text_edit::TextEditState,
    vec2,
};
use rdg_db::{Column, Value};

use crate::{
    icons,
    theme::{self, Palette, palette},
};

const HEADER_HEIGHT: f32 = 26.0;
const ROW_HEIGHT: f32 = 24.0;
const PADDING: f32 = 8.0;
const MIN_WIDTH: f32 = 40.0;
const MAX_AUTO_WIDTH: f32 = 320.0;
/// Longer values are cut for display. The value panel shows them in full.
const MAX_CHARS: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowState {
    Unchanged,
    Inserted,
    Deleted,
}

/// What a grid shows. Implemented by query results and by editable table data.
pub trait GridModel {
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
    /// An inserted row gets this cell from the database.
    fn is_default(&self, _row: usize, _column: usize) -> bool {
        false
    }
    fn is_editable(&self, _column: usize) -> bool {
        false
    }
    fn is_key(&self, _column: usize) -> bool {
        false
    }
}

/// What the user did in the grid during this frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GridAction {
    Sort { column: usize },
    Edit { row: usize, column: usize, text: String },
    SetNull,
    DeleteRows,
    Copy,
}

type Cell = (usize, usize);

#[derive(Default)]
pub struct Grid {
    widths: Vec<f32>,
    /// Where the selection started, and the cell that moves with the arrow keys.
    selection: Option<(Cell, Cell)>,
    editing: Option<Editing>,
    reveal: bool,
    /// Take the keyboard focus on the next frame.
    focus: bool,
}

struct Editing {
    cell: Cell,
    text: String,
}

/// The id that has the keyboard focus, for the grid and for its cell editor.
///
/// An input method cancels its composition when the focus moves. With one id for
/// both, the first key of a Korean syllable can open the editor and still become
/// part of that syllable.
fn focus_id(grid: Id) -> Id {
    grid.with("focus")
}

impl Grid {
    /// Forgets widths and selection, for a result with other columns.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn clear_selection(&mut self) {
        self.selection = None;
        self.editing = None;
    }

    /// Moves to a cell, so that typing goes there.
    pub fn select(&mut self, row: usize, column: usize) {
        self.selection = Some(((row, column), (row, column)));
        self.reveal = true;
        self.focus = true;
    }

    pub fn current(&self) -> Option<Cell> {
        self.selection.map(|(_, lead)| lead)
    }

    pub fn selected_rows(&self) -> Option<RangeInclusive<usize>> {
        self.selection.map(|(a, b)| a.0.min(b.0)..=a.0.max(b.0))
    }

    pub fn selected_columns(&self) -> Option<RangeInclusive<usize>> {
        self.selection.map(|(a, b)| a.1.min(b.1)..=a.1.max(b.1))
    }

    fn contains(&self, row: usize, column: usize) -> bool {
        self.selected_rows().is_some_and(|r| r.contains(&row))
            && self.selected_columns().is_some_and(|c| c.contains(&column))
    }

    pub fn show(&mut self, ui: &mut Ui, id: Id, model: &dyn GridModel) -> Vec<GridAction> {
        let mut actions = Vec::new();
        let colors = palette(ui);
        self.fit_widths(ui, model);
        self.clamp_selection(model);

        let outer = ui.available_rect_before_wrap();
        ui.allocate_rect(outer, Sense::hover());
        let gutter = gutter_width(ui, model);
        let body = Rect::from_min_max(outer.min + vec2(gutter, HEADER_HEIGHT), outer.max);
        if body.width() <= 0.0 || body.height() <= 0.0 {
            return actions;
        }

        let mut body_ui = ui.new_child(UiBuilder::new().max_rect(body).id_salt(id));
        body_ui.set_clip_rect(body.intersect(ui.clip_rect()));
        let content = vec2(self.widths.iter().sum::<f32>(), model.row_count() as f32 * ROW_HEIGHT);
        let scroll = ScrollArea::both().id_salt(id).auto_shrink(false).show_viewport(&mut body_ui, |ui, viewport| {
            ui.set_min_size(content);
            let origin = ui.min_rect().min;
            self.interact(ui, id, origin, model, &mut actions);
            self.paint_cells(ui, origin, viewport, model, colors);
            self.show_editor(ui, id, origin, model, &mut actions);
            if std::mem::take(&mut self.reveal)
                && let Some(cell) = self.current()
            {
                ui.scroll_to_rect(self.cell_rect(origin, cell), None);
            }
        });

        let offset = scroll.state.clamped_offset();
        self.show_header(ui, id, outer, gutter, offset.x, model, &mut actions);
        self.paint_gutter(ui, outer, gutter, offset.y, model);
        actions
    }

    /// Picks column widths from the header and the first rows.
    fn fit_widths(&mut self, ui: &Ui, model: &dyn GridModel) {
        let columns = model.columns();
        if self.widths.len() == columns.len() {
            return;
        }
        let glyph = ui.ctx().fonts_mut(|f| f.glyph_width(&theme::code(), '0'));
        self.widths = (0..columns.len())
            .map(|c| {
                let cells = (0..model.row_count().min(100)).map(|r| text_length(model.value(r, c))).max().unwrap_or(0);
                // The header also holds the sort arrow and, for keys, an icon.
                let header = columns[c].name.chars().count() + 4;
                (cells.max(header) as f32 * glyph + 2.0 * PADDING).clamp(60.0, MAX_AUTO_WIDTH)
            })
            .collect();
    }

    fn clamp_selection(&mut self, model: &dyn GridModel) {
        let (rows, columns) = (model.row_count(), model.columns().len());
        if rows == 0 || columns == 0 {
            self.selection = None;
        } else if let Some((anchor, lead)) = &mut self.selection {
            for cell in [anchor, lead] {
                *cell = (cell.0.min(rows - 1), cell.1.min(columns - 1));
            }
        }
        if self.editing.as_ref().is_some_and(|e| e.cell.0 >= rows || e.cell.1 >= columns) {
            self.editing = None;
        }
    }

    fn column_left(&self, column: usize) -> f32 {
        self.widths[..column].iter().sum()
    }

    fn cell_rect(&self, origin: egui::Pos2, (row, column): Cell) -> Rect {
        let min = origin + vec2(self.column_left(column), row as f32 * ROW_HEIGHT);
        Rect::from_min_size(min, vec2(self.widths[column], ROW_HEIGHT))
    }

    fn cell_at(&self, position: egui::Vec2, model: &dyn GridModel) -> Option<Cell> {
        if model.row_count() == 0 || self.widths.is_empty() {
            return None;
        }
        let row = (position.y / ROW_HEIGHT).max(0.0) as usize;
        let mut right = 0.0;
        let column = self.widths.iter().position(|w| {
            right += w;
            position.x < right
        });
        Some((row.min(model.row_count() - 1), column.unwrap_or(self.widths.len() - 1)))
    }

    fn interact(
        &mut self,
        ui: &mut Ui,
        id: Id,
        origin: egui::Pos2,
        model: &dyn GridModel,
        actions: &mut Vec<GridAction>,
    ) {
        let area = ui.clip_rect();
        let response = ui.interact(area, id.with("cells"), Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(Role::Grid, true, "Data"));
        if self.editing.is_none() {
            ui.interact(area, focus_id(id), Sense::focusable_noninteractive());
        }
        if std::mem::take(&mut self.focus) {
            ui.memory_mut(|m| m.request_focus(focus_id(id)));
        }
        let pointer = response.interact_pointer_pos().and_then(|p| self.cell_at(p - origin, model));

        if let Some(cell) = pointer {
            let pressed = ui.input(|i| i.pointer.any_pressed());
            let secondary = ui.input(|i| i.pointer.secondary_down());
            if pressed {
                self.focus = true;
                let keep = secondary && self.contains(cell.0, cell.1);
                let extend = ui.input(|i| i.modifiers.shift);
                match &mut self.selection {
                    _ if keep => {}
                    Some((_, lead)) if extend => *lead = cell,
                    selection => *selection = Some((cell, cell)),
                }
            } else if response.dragged_by(egui::PointerButton::Primary)
                && let Some((_, lead)) = &mut self.selection
            {
                *lead = cell;
            }
            if response.double_clicked() {
                self.start_editing(ui, id, model, false);
            }
        }
        if ui.memory(|m| m.has_focus(focus_id(id))) && self.editing.is_none() {
            // Arrow keys move the cell, not the focus.
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    focus_id(id),
                    egui::EventFilter { tab: false, horizontal_arrows: true, vertical_arrows: true, escape: true },
                );
            });
            self.accept_input_method(ui, origin, model);
            self.keyboard(ui, id, model, actions);
        }

        let editable = self.current().is_some_and(|(_, column)| model.is_editable(column));
        response.context_menu(|ui| {
            if ui.button("Copy").clicked() {
                actions.push(GridAction::Copy);
            }
            if editable {
                if ui.button("Edit").clicked() {
                    self.start_editing(ui, id, model, false);
                    self.focus = true;
                }
                if ui.button("Set NULL").clicked() {
                    actions.push(GridAction::SetNull);
                }
                ui.separator();
                if ui.button("Delete Rows").clicked() {
                    actions.push(GridAction::DeleteRows);
                }
            }
        });
    }

    /// Tells the system that text can be typed here. Without this, an input method
    /// stays off while a cell is selected.
    fn accept_input_method(&self, ui: &Ui, origin: egui::Pos2, model: &dyn GridModel) {
        if let Some(cell) = self.current().filter(|cell| model.is_editable(cell.1)) {
            let rect = self.cell_rect(origin, cell);
            ui.output_mut(|o| {
                o.ime = Some(IMEOutput {
                    purpose: IMEPurpose::Normal,
                    rect,
                    cursor_rect: rect,
                    should_interrupt_composition: false,
                });
            });
        }
    }

    fn keyboard(&mut self, ui: &mut Ui, id: Id, model: &dyn GridModel, actions: &mut Vec<GridAction>) {
        let Some((anchor, lead)) = self.selection else { return };
        let (rows, columns) = (model.row_count(), model.columns().len());
        let events = ui.input(|i| i.events.clone());
        let editable = model.is_editable(lead.1);
        for event in events {
            match event {
                Event::Copy => actions.push(GridAction::Copy),
                Event::Text(_) if editable => self.start_editing(ui, id, model, true),
                Event::Ime(ImeEvent::Preedit { text, .. } | ImeEvent::Commit(text)) if editable && !text.is_empty() => {
                    self.start_editing(ui, id, model, true);
                }
                Event::Key { key, pressed: true, modifiers, .. } => {
                    let (mut row, mut column) = lead;
                    let jump = modifiers.command;
                    match key {
                        Key::ArrowUp => row = if jump { 0 } else { row.saturating_sub(1) },
                        Key::ArrowDown => row = if jump { rows - 1 } else { (row + 1).min(rows - 1) },
                        Key::ArrowLeft => column = if jump { 0 } else { column.saturating_sub(1) },
                        Key::ArrowRight => column = if jump { columns - 1 } else { (column + 1).min(columns - 1) },
                        Key::PageUp => row = row.saturating_sub(20),
                        Key::PageDown => row = (row + 20).min(rows - 1),
                        Key::Home => column = 0,
                        Key::End => column = columns - 1,
                        Key::A if jump => {
                            self.selection = Some(((0, 0), (rows - 1, columns - 1)));
                            continue;
                        }
                        Key::Enter | Key::F2 if editable && modifiers == Modifiers::NONE => {
                            // Otherwise the new editor sees the same Enter and closes.
                            ui.input_mut(|i| i.consume_key(modifiers, key));
                            self.start_editing(ui, id, model, false);
                            continue;
                        }
                        Key::N if editable && modifiers.command && modifiers.alt => {
                            actions.push(GridAction::SetNull);
                            continue;
                        }
                        Key::Backspace if editable && modifiers.command => {
                            actions.push(GridAction::DeleteRows);
                            continue;
                        }
                        _ => continue,
                    }
                    let lead = (row, column);
                    self.selection = Some((if modifiers.shift { anchor } else { lead }, lead));
                    self.reveal = true;
                }
                _ => {}
            }
        }
    }

    /// Opens the cell editor. Typing on a selected cell replaces its value, so then
    /// the editor starts empty. It handles the typed text itself, in the same frame.
    fn start_editing(&mut self, ui: &Ui, id: Id, model: &dyn GridModel, typed: bool) {
        let Some(cell) = self.current() else { return };
        if self.editing.is_some() || !model.is_editable(cell.1) || model.row_state(cell.0) == RowState::Deleted {
            return;
        }
        let text = if typed { String::new() } else { model.value(cell.0, cell.1).display().unwrap_or_default() };
        let mut state = TextEditState::default();
        state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(text.chars().count()))));
        state.store(ui.ctx(), focus_id(id));
        self.editing = Some(Editing { cell, text });
    }

    fn show_editor(
        &mut self,
        ui: &mut Ui,
        id: Id,
        origin: egui::Pos2,
        model: &dyn GridModel,
        actions: &mut Vec<GridAction>,
    ) {
        let Some(mut editing) = self.editing.take() else { return };
        let (row, column) = editing.cell;
        let rect = self.cell_rect(origin, editing.cell);
        let (cancel, next) = ui.input(|i| (i.key_pressed(Key::Escape), i.key_pressed(Key::Tab)));
        let clicked_away =
            ui.input(|i| i.pointer.any_pressed() && i.pointer.latest_pos().is_some_and(|p| !rect.contains(p)));
        let colors = palette(ui);
        ui.painter().rect(rect, 0.0, colors.island, Stroke::new(1.5, colors.accent), StrokeKind::Inside);
        let edit = TextEdit::singleline(&mut editing.text)
            .id(focus_id(id))
            .font(theme::code())
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::symmetric(PADDING as i8, 3));
        let response = ui.put(rect, edit);
        if response.has_focus() && !clicked_away && !cancel {
            self.editing = Some(editing);
            return;
        }
        // Leaving the cell unchanged must not turn NULL into an empty string.
        if !cancel && model.value(row, column).display().unwrap_or_default() != editing.text {
            actions.push(GridAction::Edit { row, column, text: editing.text });
        }
        if next && !cancel && column + 1 < model.columns().len() {
            self.select(row, column + 1);
        }
        // Enter, Tab and Escape go back to the grid. After a click somewhere else,
        // whatever was clicked keeps the focus.
        if !clicked_away {
            self.focus = true;
        }
    }

    fn paint_cells(&self, ui: &Ui, origin: egui::Pos2, viewport: Rect, model: &dyn GridModel, colors: &Palette) {
        let painter = ui.painter();
        let first = (viewport.top() / ROW_HEIGHT).max(0.0) as usize;
        let last = ((viewport.bottom() / ROW_HEIGHT).ceil() as usize).min(model.row_count());
        let line = Stroke::new(1.0, colors.border);

        let mut left = 0.0;
        for column in 0..model.columns().len() {
            let width = self.widths[column];
            let visible = left + width >= viewport.left() && left <= viewport.right();
            if visible {
                for row in first..last {
                    let rect = self.cell_rect(origin, (row, column));
                    let background = if self.contains(row, column) {
                        Some(colors.selected)
                    } else {
                        match model.row_state(row) {
                            RowState::Inserted => Some(colors.inserted),
                            RowState::Deleted => Some(colors.deleted),
                            RowState::Unchanged => model.is_modified(row, column).then_some(colors.modified),
                        }
                    };
                    if let Some(color) = background {
                        painter.rect_filled(rect, 0.0, color);
                    }
                    paint_value(painter, rect, model, row, column, colors);
                }
                let x = origin.x + left + width;
                let bottom = origin.y + last as f32 * ROW_HEIGHT;
                painter.vline(x, origin.y + viewport.top()..=bottom, line);
            }
            left += width;
        }
        let right = origin.x + left;
        for row in first..last {
            let y = origin.y + (row + 1) as f32 * ROW_HEIGHT;
            painter.hline(origin.x + viewport.left()..=right.min(origin.x + viewport.right()), y, line);
        }
        if let Some(cell) = self.current() {
            let rect = self.cell_rect(origin, cell);
            painter.rect_stroke(rect, 0.0, Stroke::new(1.5, colors.accent), StrokeKind::Inside);
        }
    }

    #[expect(clippy::too_many_arguments, reason = "only called from `show`, with its local geometry")]
    fn show_header(
        &mut self,
        ui: &mut Ui,
        id: Id,
        outer: Rect,
        gutter: f32,
        scroll: f32,
        model: &dyn GridModel,
        actions: &mut Vec<GridAction>,
    ) {
        let colors = palette(ui);
        let header = Rect::from_min_max(outer.min, pos2(outer.right(), outer.top() + HEADER_HEIGHT));
        ui.painter().rect_filled(header, 0.0, colors.island);
        let clip = Rect::from_min_max(pos2(outer.left() + gutter, outer.top()), header.max);
        let painter = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
        let line = Stroke::new(1.0, colors.border);

        let mut left = clip.left() - scroll;
        for (column, info) in model.columns().iter().enumerate() {
            let rect = Rect::from_min_size(pos2(left, outer.top()), vec2(self.widths[column], HEADER_HEIGHT));
            left += self.widths[column];
            let visible = rect.intersect(clip);
            if visible.width() <= 0.0 {
                continue;
            }
            let response = ui.interact(visible, id.with(("header", column)), Sense::click());
            response.widget_info(|| WidgetInfo::labeled(Role::ColumnHeader, true, &info.name));
            if self.selected_columns().is_some_and(|c| c.contains(&column)) {
                painter.rect_filled(rect, 0.0, colors.selected_inactive);
            } else if response.hovered() {
                painter.rect_filled(rect, 0.0, colors.hover);
            }
            if response.clicked() {
                actions.push(GridAction::Sort { column });
            }
            let tooltip = if info.type_name.is_empty() {
                info.name.clone()
            } else {
                format!("{}: {}", info.name, info.type_name)
            };
            response.on_hover_text(tooltip);

            let mut text_left = rect.left() + PADDING;
            if model.is_key(column) {
                let at = pos2(text_left, rect.center().y);
                painter.text(at, Align2::LEFT_CENTER, icons::KEY, theme::icon(13.0), colors.warning);
                text_left += 18.0;
            }
            let arrow = model.sorted(column);
            let text_right = rect.right() - if arrow.is_some() { 22.0 } else { PADDING };
            paint_text(&painter, rect, (text_left, text_right), &info.name, theme::body(), colors.text, false);
            if let Some(ascending) = arrow {
                let icon = if ascending { icons::CARET_UP } else { icons::CARET_DOWN };
                let at = pos2(rect.right() - 8.0, rect.center().y);
                painter.text(at, Align2::RIGHT_CENTER, icon, theme::icon(12.0), colors.link);
            }
            painter.vline(rect.right(), rect.y_range(), line);

            let handle = Rect::from_center_size(pos2(rect.right(), rect.center().y), vec2(7.0, HEADER_HEIGHT));
            let resize = ui.interact(handle.intersect(clip), id.with(("resize", column)), Sense::drag());
            if resize.hovered() || resize.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
            self.widths[column] = (self.widths[column] + resize.drag_delta().x).max(MIN_WIDTH);
        }
        ui.painter().hline(header.x_range(), header.bottom(), line);
    }

    fn paint_gutter(&self, ui: &Ui, outer: Rect, width: f32, scroll: f32, model: &dyn GridModel) {
        let colors = palette(ui);
        let gutter =
            Rect::from_min_max(outer.min + vec2(0.0, HEADER_HEIGHT), pos2(outer.left() + width, outer.bottom()));
        let painter = ui.painter().with_clip_rect(gutter.intersect(ui.clip_rect()));
        painter.rect_filled(gutter, 0.0, colors.island);
        let first = (scroll / ROW_HEIGHT).max(0.0) as usize;
        let last = (((scroll + gutter.height()) / ROW_HEIGHT).ceil() as usize).min(model.row_count());
        let selected = self.selected_rows();
        for row in first..last {
            let top = gutter.top() + row as f32 * ROW_HEIGHT - scroll;
            let rect = Rect::from_min_size(pos2(gutter.left(), top), vec2(width, ROW_HEIGHT));
            if selected.as_ref().is_some_and(|r| r.contains(&row)) {
                painter.rect_filled(rect, 0.0, colors.selected_inactive);
            }
            let at = pos2(rect.right() - PADDING, rect.center().y);
            painter.text(at, Align2::RIGHT_CENTER, model.row_label(row), theme::small(), colors.text_faint);
        }
        ui.painter().vline(outer.left() + width, outer.y_range(), Stroke::new(1.0, colors.border));
    }
}

fn gutter_width(ui: &Ui, model: &dyn GridModel) -> f32 {
    let digits = model.row_count().checked_sub(1).map_or(1, |last| model.row_label(last).chars().count());
    let glyph = ui.ctx().fonts_mut(|f| f.glyph_width(&theme::small(), '0'));
    (digits as f32 * glyph + 2.0 * PADDING + 4.0).max(36.0)
}

fn text_length(value: &Value) -> usize {
    match value {
        Value::Null => 6,
        Value::Number(text) | Value::Text(text) => text.lines().next().unwrap_or("").chars().take(60).count(),
        Value::Bytes(bytes) => (bytes.len() * 2 + 2).min(40),
    }
}

fn paint_value(
    painter: &egui::Painter,
    rect: Rect,
    model: &dyn GridModel,
    row: usize,
    column: usize,
    colors: &Palette,
) {
    let span = (rect.left() + PADDING, rect.right() - PADDING);
    if model.is_default(row, column) {
        return paint_text(painter, rect, span, "<default>", theme::code(), colors.text_faint, false);
    }
    let value = model.value(row, column);
    let (text, color) = match value {
        Value::Null => ("<null>".to_owned(), colors.text_faint),
        Value::Number(text) | Value::Text(text) => (one_line(text), colors.text),
        Value::Bytes(bytes) => {
            let shown = Value::Bytes(bytes[..bytes.len().min(32)].to_vec()).display().unwrap_or_default();
            let size = if bytes.len() > 32 { format!("{shown}… ({} bytes)", bytes.len()) } else { shown };
            (size, colors.text_muted)
        }
    };
    let right = matches!(value, Value::Number(_));
    paint_text(painter, rect, span, &text, theme::code(), color, right);
}

fn one_line(text: &str) -> String {
    text.chars().take(MAX_CHARS).map(|c| if c == '\n' { '↵' } else { c }).filter(|c| !c.is_control()).collect()
}

/// Paints one line between two x positions and cuts it with `…` when it is longer.
fn paint_text(
    painter: &egui::Painter,
    rect: Rect,
    (left, right): (f32, f32),
    text: &str,
    font: FontId,
    color: Color32,
    align_right: bool,
) {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap.max_width = (right - left).max(0.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = painter.layout_job(job);
    let x = if align_right { (right - galley.size().x).max(left) } else { left };
    let y = rect.center().y - galley.size().y / 2.0;
    painter.galley(pos2(x, y), galley, color);
}
