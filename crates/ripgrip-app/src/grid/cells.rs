//! The cells of a grid: which are shown and selected, and what they look like.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::RangeInclusive,
};

use gpui_kit::{
    Anchor, AnchoredPositionMode, AnyView, App, Bounds, Context, Div, Entity, MouseButton, Pixels, Point, Rems, Role,
    SharedString, WeakEntity, Window, anchored,
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        Icon, h_flex,
        input::{Input, InputState},
        menu::{ContextMenuExt as _, PopupMenu},
        table::{Column as TableColumn, TableDelegate, TableState},
        tooltip::Tooltip,
    },
    deferred, div,
    prelude::{FluentBuilder as _, *},
    px, size,
};
use ripgrip_db::{Column, ColumnLayout, Display, Engine, SourceColor, Value, ValueKind};
use unicode_width::UnicodeWidthStr as _;

use super::{
    Grid, GridEvent, GridModel, PADDING, RowState,
    heat::Heats,
    widths::{Scale, fit_names, fit_rows, fit_widths, name_length},
};
use crate::{
    action::size_text,
    editor::colored,
    language::{counted, tr},
    theme::{SMALL_TEXT, code_font, code_row_height, code_text, dp, palette, pixels, text_font},
    widgets::{MenuKey, icon_button, tall_menu, text_field},
};

const MIN_WIDTH: f32 = 40.;
/// Nobody wants to scroll for minutes because of one long text.
const MAX_FITTED_WIDTH: f32 = 1000.;
/// Longer values are cut for display. The value panel shows them in full.
const MAX_CHARS: usize = 300;
const CHOICES_WIDTH: Rems = dp(20.);
/// A column of numbers has no room for SQL.
const SQL_WIDTH: Rems = dp(280.);

/// Row and column, as they are on the screen. Everyone else counts the columns of the
/// model, which [`Cells::shown`] translates to.
pub(super) type Cell = (usize, usize);

/// A cell that is open.
#[derive(Clone)]
pub(super) struct Editing {
    pub(super) cell: Cell,
    pub(super) editor: Editor,
}

#[derive(Clone)]
pub(super) enum Editor {
    /// The field of [`Cells::editor`], in the place of the value.
    Text,
    /// The same field, for SQL that takes the place of the value.
    Sql,
    /// What opens below the cell: a list to pick from, or the rows that belong to it.
    Below(AnyView),
}

/// What the pointer selects while it is down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Dragging {
    Cells,
    /// It went down on the number of a row.
    Rows,
}

/// The state that a cell needs to draw itself. The table owns it.
pub struct Cells<M: GridModel> {
    pub(super) model: M,
    /// The width of a letter.
    pub(super) scale: Scale,
    /// One per column of the model. The gutter is not in here.
    pub(super) widths: Vec<Pixels>,
    /// The columns of the model that got their width from the user.
    pub(super) resized: BTreeSet<usize>,
    /// The columns of the model in display order, without the hidden ones.
    pub(super) shown: Vec<usize>,
    /// This many of them stay at the left while the others scroll.
    pub(super) pinned: usize,
    /// What the user has made of the columns, for the next time that other ones come. Without
    /// it, those start in the order of the model.
    pub(super) layout: Option<ColumnLayout>,
    /// The rows stand next to each other, and each column is a line.
    pub(super) turned: Option<Turned>,
    pub(super) heats: Heats,
    /// One per row. The first cell that is drawn after a change finds them out.
    pub(super) row_colors: Option<Vec<Option<SourceColor>>>,
    /// Where the selection started, and the cell that moves with the arrow keys.
    pub(super) selection: Option<(Cell, Cell)>,
    pub(super) editing: Option<Editing>,
    pub(super) dragging: Option<Dragging>,
    /// The one that the rows come from. It has its own SQL.
    pub(super) engine: Engine,
    pub(super) menu_key: MenuKey,
    pub(super) editor: Entity<InputState>,
    pub(super) grid: WeakEntity<Grid<M>>,
}

/// How wide the rows are when they stand next to each other.
pub(super) struct Turned {
    width: Pixels,
    /// Those that got another one from the user.
    resized: BTreeMap<usize, Pixels>,
}

impl<M: GridModel> Cells<M> {
    /// Where a cell is in the table, or the cell that is in this place: a line, and a place in it
    /// without the gutter.
    pub(super) fn turn(&self, (row, column): Cell) -> Cell {
        if self.turned.is_some() { (column, row) } else { (row, column) }
    }

    pub(super) fn set_turned(&mut self, turned: bool) {
        let width = || fit_rows(&self.model, &self.shown, self.scale);
        self.turned = turned.then(|| Turned { width: width(), resized: BTreeMap::new() });
    }

    /// Has to follow every change of the model.
    pub(super) fn forget_colors(&mut self) {
        self.heats.forget();
        self.row_colors = None;
    }

    fn row_color(&mut self, row: usize) -> Option<SourceColor> {
        let find = || (0..self.model.row_count()).map(|row| self.model.row_color(row)).collect();
        self.row_colors.get_or_insert_with(find)[row]
    }

    pub(super) fn selected_rows(&self) -> Option<RangeInclusive<usize>> {
        self.selection.map(|(a, b)| a.0.min(b.0)..=a.0.max(b.0))
    }

    pub(super) fn selected_columns(&self) -> Option<RangeInclusive<usize>> {
        self.selection.map(|(a, b)| a.1.min(b.1)..=a.1.max(b.1))
    }

    pub(super) fn contains(&self, (row, column): Cell) -> bool {
        self.selected_rows().is_some_and(|r| r.contains(&row))
            && self.selected_columns().is_some_and(|c| c.contains(&column))
    }

    /// Selects the cells between these two, as far as there are any. A table can be empty, and a click can still be for
    /// rows that are gone by now.
    pub(super) fn select(&mut self, anchor: Cell, lead: Cell) {
        self.selection = Some((anchor, lead));
        self.clamp_selection();
    }

    pub(super) fn clamp_selection(&mut self) {
        let (rows, columns) = (self.model.row_count(), self.shown.len());
        if rows == 0 || columns == 0 {
            self.selection = None;
        } else if let Some((anchor, lead)) = &mut self.selection {
            for cell in [anchor, lead] {
                *cell = (cell.0.min(rows - 1), cell.1.min(columns - 1));
            }
        }
        if self.edited().is_some_and(|(row, column)| row >= rows || column >= columns) {
            self.editing = None;
        }
    }

    pub(super) fn edited(&self) -> Option<Cell> {
        self.editing.as_ref().map(|editing| editing.cell)
    }

    /// Changes the layout of the columns. The selected cell stays the same one.
    pub(super) fn arrange(&mut self, change: impl FnOnce(&mut Self)) {
        let of_model = |(row, column): Cell| (row, self.shown[column]);
        let (lead, edited) = (self.selection.map(|(_, lead)| of_model(lead)), self.edited().map(of_model));
        change(self);
        let on_screen = |(row, column)| Some((row, self.shown.iter().position(|shown| *shown == column)?));
        self.selection = lead.and_then(on_screen).map(|cell| (cell, cell));
        let editor = self.editing.take().map(|editing| editing.editor);
        self.editing = edited.and_then(on_screen).zip(editor).map(|(cell, editor)| Editing { cell, editor });
    }

    pub(super) fn hide(&mut self, position: usize) {
        self.shown.remove(position);
        self.pinned -= usize::from(position < self.pinned);
    }

    pub(super) fn hide_others(&mut self, position: usize) {
        self.pinned = usize::from(position < self.pinned);
        self.shown = vec![self.shown[position]];
    }

    /// As many columns as before stay pinned, and one that comes back between them is one more.
    pub(super) fn show_in_order(&mut self, columns: Vec<usize>) {
        let before = std::mem::replace(&mut self.shown, columns);
        let mut left = before[..self.pinned].iter().filter(|column| self.shown.contains(column)).count();
        let pinned = self.shown.iter().take_while(|column| {
            let is_pinned = left > 0;
            left -= usize::from(is_pinned && before.contains(column));
            is_pinned
        });
        self.pinned = pinned.count();
    }

    /// Pins the column behind the other pinned ones, or puts it back in front of the rest.
    pub(super) fn toggle_pin(&mut self, position: usize) {
        let column = self.shown.remove(position);
        if position < self.pinned {
            self.pinned -= 1;
            self.shown.insert(self.pinned, column);
        } else {
            self.shown.insert(self.pinned, column);
            self.pinned += 1;
        }
    }

    pub(super) fn show_all(&mut self) {
        self.show_missing(|_| true);
    }

    /// Puts columns that are not shown behind the one that precedes them in the model.
    pub(super) fn show_missing(&mut self, which: impl Fn(&Column) -> bool) {
        for column in 0..self.model.columns().len() {
            if !self.shown.contains(&column) && which(&self.model.columns()[column]) {
                let before = (0..column).rev().find_map(|before| self.shown.iter().position(|shown| *shown == before));
                self.shown.insert(before.map_or(0, |before| before + 1).max(self.pinned), column);
            }
        }
    }

    /// The text has another size now. Columns that the user has resized only grow with the zoom.
    pub(super) fn use_scale(&mut self, scale: Scale) {
        let zoomed = scale.zoom / self.scale.zoom;
        self.scale = scale;
        self.set_turned(self.turned.is_some());
        for (column, width) in fit_widths(&self.model, scale).into_iter().enumerate() {
            let is_resized = self.resized.contains(&column);
            self.widths[column] = if is_resized { self.widths[column] * zoomed } else { width };
        }
    }

    /// Takes over the widths that the user has made.
    pub(super) fn resize(&mut self, widths: &[Pixels]) {
        if let Some(Turned { width: all, resized }) = &mut self.turned {
            let changed = widths.iter().enumerate().filter(|(row, width)| resized.get(row).unwrap_or(all) != *width);
            let changed: Vec<_> = changed.map(|(row, width)| (row, *width)).collect();
            return resized.extend(changed);
        }
        for (&column, &width) in self.shown.iter().zip(widths) {
            if self.widths[column] != width {
                self.widths[column] = width;
                self.resized.insert(column);
            }
        }
    }

    pub(super) fn current_layout(&self) -> ColumnLayout {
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

    pub(super) fn use_layout(&mut self, layout: &ColumnLayout) {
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

    pub(super) fn hidden(&self) -> usize {
        self.model.columns().len() - self.shown.len()
    }

    pub(super) fn gutter_width(&self) -> Pixels {
        if self.turned.is_some() {
            return fit_names(&self.model, &self.shown, self.scale);
        }
        let digits = self.model.row_count().checked_sub(1).map_or(1, |last| self.model.row_label(last).chars().count());
        let scale = self.scale;
        (scale.glyph * digits as f32 + scale.pixels(2. * PADDING + 4.)).max(scale.pixels(36.))
    }

    pub(super) fn gutter_cell(&self, row: usize, cx: &App) -> impl IntoElement + use<M> {
        let colors = palette(cx);
        let selected = self.selected_rows().is_some_and(|rows| rows.contains(&row));
        self.selecting_row(row, h_flex())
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

    /// The name of a column, which can do more than show it.
    fn name_cell(&self, position: usize, cx: &App) -> impl IntoElement + use<M> {
        let colors = palette(cx);
        let column = self.shown[position];
        let info = &self.model.columns()[column];
        let tooltip = match &*info.type_name {
            "" => info.name.clone(),
            type_name => format!("{}: {type_name}", info.name),
        };
        let selected = self.selected_columns().is_some_and(|columns| columns.contains(&position));
        let sorted = self.model.sorted();
        let arrow = sorted.iter().position(|(sorted, _)| *sorted == column).map(|place| {
            // When the rows stand next to each other, they are sorted from left to right.
            let icon = match (sorted[place].1, self.turned.is_some()) {
                (true, false) => IconName::ChevronUp,
                (false, false) => IconName::ChevronDown,
                (true, true) => IconName::ChevronLeft,
                (false, true) => IconName::ChevronRight,
            };
            let number = (sorted.len() > 1).then(|| div().text_size(dp(10.)).child((place + 1).to_string()));
            let arrow = Icon::new(icon).size(dp(13.));
            h_flex().flex_none().text_color(colors.link).child(arrow).children(number)
        });
        let filter = self
            .model
            .is_filtered(column)
            .then(|| Icon::new(IconName::Funnel).size(dp(13.)).flex_none().text_color(colors.link));
        let key =
            self.model.is_key(column).then(|| Icon::new(IconName::KeyRound).size(dp(13.)).text_color(colors.warning));
        let grid = self.grid.clone();
        h_flex()
            .id(("header", column))
            .size_full()
            .border_r_1()
            .border_b_1()
            .border_color(colors.border)
            .px(dp(PADDING))
            .gap(dp(5.))
            .font_family(text_font(cx))
            .map(|header| match selected {
                true => header.bg(colors.selected_inactive),
                false => header.hover(|style| style.bg(colors.hover)),
            })
            .children(key)
            .child(div().flex_1().min_w_0().truncate().child(info.name.clone()))
            .children(filter)
            .children(arrow)
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .on_click(move |event, _, cx| {
                let adds = event.modifiers().shift;
                let _ = grid.update(cx, |_, cx| cx.emit(GridEvent::Sort { column, adds }));
            })
            .context_menu(self.header_menu(position))
    }

    /// The number of a row, above it.
    fn row_header(&self, row: usize, cx: &App) -> impl IntoElement + use<M> {
        let colors = palette(cx);
        let selected = self.selected_rows().is_some_and(|rows| rows.contains(&row));
        self.selecting_row(row, h_flex())
            .size_full()
            .px(dp(PADDING))
            .border_r_1()
            .border_b_1()
            .border_color(colors.border)
            .text_size(SMALL_TEXT)
            .text_color(colors.text_faint)
            .when(selected, |cell| cell.bg(colors.selected_inactive))
            .child(self.model.row_label(row))
    }

    /// Selects a whole row with a click on its number, and several with a drag.
    fn selecting_row(&self, row: usize, number: Div) -> Div {
        let press = |button| {
            let grid = self.grid.clone();
            move |number: Div| {
                number.on_mouse_down(button, move |event, window, cx| {
                    let _ = grid.update(cx, |grid, cx| grid.on_row_mouse_down(row, event, window, cx));
                })
            }
        };
        let grid = self.grid.clone();
        number.map(press(MouseButton::Left)).map(press(MouseButton::Right)).on_mouse_move(move |event, _, cx| {
            let _ = grid.update(cx, |grid, cx| grid.on_mouse_move((row, 0), event, cx));
        })
    }

    /// Opens the list of what can be picked for the current cell.
    fn choices_button(&self, cx: &App) -> impl IntoElement + use<M> {
        let (grid, colors) = (self.grid.clone(), palette(cx));
        h_flex()
            .id("choices")
            .role(Role::Button)
            .aria_label(tr!("Choose Value"))
            .test_support()
            .absolute()
            .top_0()
            .right_0()
            .h_full()
            .w(CHOICES_WIDTH)
            .justify_center()
            .cursor_pointer()
            .text_color(colors.text_muted)
            .hover(|style| style.text_color(colors.text))
            .child(Icon::new(IconName::ChevronDown).size(dp(13.)))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                // The cell would only select itself.
                cx.stop_propagation();
                window.prevent_default();
                let _ = grid.update(cx, |grid, cx| grid.choose(window, cx));
            })
    }

    /// Places a view next to a cell, wherever there is room in the window.
    fn below_cell(&self, view: AnyView, index: usize, cx: &App) -> impl IntoElement + use<M> {
        let cell = size(self.column(index, cx).width, code_row_height(cx));
        let view = div().min_w(cell.width).child(view);
        let place = anchored()
            .attach(Bounds::new(Point::default(), cell), Anchor::BottomLeft)
            .position_mode(AnchoredPositionMode::Local)
            .snap_to_window_with_margin(px(8.));
        div().absolute().top_0().left_0().child(deferred(place.child(view)))
    }

    /// Places the field for SQL over a cell. It can be wider than its column.
    fn sql_editor(&self, input: Input, frame: Div, index: usize, cx: &App) -> impl IntoElement + use<M> {
        let colors = palette(cx);
        let editor = h_flex()
            .occlude()
            .relative()
            .w(self.column(index, cx).width.max(pixels(SQL_WIDTH, cx)))
            .h(code_row_height(cx))
            .px(dp(PADDING))
            .gap(dp(8.))
            .bg(colors.surface)
            .child(frame)
            .child(div().flex_1().min_w_0().child(input))
            .child(div().flex_none().text_size(SMALL_TEXT).text_color(colors.keyword).child("SQL"));
        let place = anchored().position_mode(AnchoredPositionMode::Local).snap_to_window_with_margin(px(8.));
        div().absolute().top_0().left_0().child(deferred(place.child(editor)))
    }

    /// As in [`Grid::text`].
    pub(super) fn cell_text(&self, row: usize, column: usize) -> (SharedString, bool) {
        if self.model.is_default(row, column) {
            return (if self.model.is_field(column) { "<removed>" } else { "<default>" }.into(), false);
        }
        if self.model.is_sql(row, column) {
            return (describe(self.model.value(row, column)), true);
        }
        self.describe(self.model.value(row, column), column)
    }

    pub(super) fn describe(&self, value: &Value, column: usize) -> (SharedString, bool) {
        match shown(&self.model, value, column, self.scale.display) {
            Some(text) => (text.into(), true),
            None if *value == Value::Null => (self.scale.display.nulls.text().into(), false),
            None => (describe(value), true),
        }
    }
}

/// The text of a value, if the user wants to see it in another way than the database has sent it.
pub(super) fn shown(model: &impl GridModel, value: &Value, column: usize, display: Display) -> Option<String> {
    if model.is_size(column) {
        return value.display()?.parse().ok().map(size_text);
    }
    arranged(value, model.columns()[column].kind, model.has_names(column), display)
}

fn arranged(value: &Value, kind: ValueKind, is_name: bool, display: Display) -> Option<String> {
    // Nobody reads the number of a customer as an amount.
    let is_name = is_name && matches!(value, Value::Number(_));
    if is_name { None } else { display.text(value, kind) }
}

/// A value that is not NULL, as a cell of such a column shows it.
pub fn text_of(value: &Value, kind: ValueKind, is_name: bool, display: Display) -> SharedString {
    arranged(value, kind, is_name, display).map_or_else(|| describe(value), Into::into)
}

fn describe(value: &Value) -> SharedString {
    match value {
        Value::Null => "".into(),
        Value::Number(text) | Value::Text(text) | Value::Document(text) => one_line(text).into(),
        Value::Bytes(bytes) => {
            let shown = Value::Bytes(bytes[..bytes.len().min(32)].to_vec()).display().unwrap_or_default();
            let size = if bytes.len() > 32 { format!("{shown}… ({})", counted(bytes.len(), "byte")) } else { shown };
            size.into()
        }
    }
}

impl<M: GridModel> TableDelegate for Cells<M> {
    fn columns_count(&self, _: &App) -> usize {
        1 + if self.turned.is_some() { self.model.row_count() } else { self.shown.len() }
    }

    fn rows_count(&self, _: &App) -> usize {
        if self.turned.is_some() { self.shown.len() } else { self.model.row_count() }
    }

    /// Column 0 is the gutter with the row numbers, or with the names of the columns.
    fn column(&self, index: usize, _: &App) -> TableColumn {
        let Some(position) = index.checked_sub(1) else {
            let gutter = TableColumn::new("gutter", "").width(self.gutter_width()).p_0();
            return gutter.fixed_left().resizable(false).movable(false);
        };
        if let Some(Turned { width, resized }) = &self.turned {
            let row = TableColumn::new(position.to_string(), self.model.row_label(position));
            let width = resized.get(&position).copied().unwrap_or(*width);
            return row.width(width).min_width(self.scale.pixels(MIN_WIDTH)).movable(false).p_0();
        }
        let column = self.shown[position];
        let name = self.model.columns()[column].name.clone();
        let shown = TableColumn::new(column.to_string(), name)
            .width(self.widths[column])
            .min_width(self.scale.pixels(MIN_WIDTH));
        if position < self.pinned { shown.p_0().fixed_left() } else { shown.p_0() }
    }

    /// A double click on the edge of a column makes room for all of its text, also where it is longer
    /// than what a column gets by itself.
    fn fit_column(&mut self, index: usize, _: &mut Window, _: &mut Context<TableState<Self>>) -> Option<Pixels> {
        let position = index.checked_sub(1)?;
        let length = |(row, column): (usize, usize)| {
            let old = self.model.replaced(row, column).map_or(0, |old| self.describe(old, column).0.width() + 1);
            self.cell_text(row, column).0.width() + old
        };
        let longest = match self.turned {
            Some(_) => self.shown.iter().map(|column| length((position, *column))).max(),
            None => {
                let column = self.shown[position];
                let cells = (0..self.model.row_count()).map(|row| length((row, column)));
                cells.chain([name_length(&self.model.columns()[column])]).max()
            }
        };
        Some(self.scale.of_text(longest?).min(self.scale.pixels(MAX_FITTED_WIDTH)))
    }

    fn move_column(&mut self, from: usize, to: usize, _: &mut Window, _: &mut Context<TableState<Self>>) {
        self.arrange(|cells| {
            let column = cells.shown.remove(from - 1);
            cells.shown.insert(to - 1, column);
        });
    }

    fn render_th(&mut self, index: usize, _: &mut Window, cx: &mut Context<TableState<Self>>) -> impl IntoElement {
        // The table keeps room for its own sort arrow at the right. The header has
        // one already, so it covers that too.
        let header = div().absolute().inset_0();
        let Some(position) = index.checked_sub(1) else {
            let corner = header.border_r_1().border_b_1().border_color(palette(cx).border);
            if self.hidden() == 0 {
                return corner;
            }
            let grid = self.grid.clone();
            let button =
                icon_button(IconName::EyeOff, tr!("Show Hidden Columns"), true, cx).on_click(move |_, _, cx| {
                    let _ = grid.update(cx, |grid, cx| grid.arrange_columns(cx, Cells::show_all));
                });
            return corner.flex().items_center().justify_center().child(button);
        };
        match self.turned {
            Some(_) => header.child(self.row_header(position, cx)),
            None => header.child(self.name_cell(position, cx)),
        }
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
        line: usize,
        index: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(place) = index.checked_sub(1) else {
            return match self.turned {
                Some(_) => self.name_cell(line, cx).into_any_element(),
                None => self.gutter_cell(line, cx).into_any_element(),
            };
        };
        let (row, position) = self.turn((line, place));
        let colors = palette(cx);
        let (cell, column) = ((row, position), self.shown[position]);
        let background = match self.model.row_state(row) {
            _ if self.contains(cell) => Some(colors.selected),
            RowState::Inserted => Some(colors.inserted),
            RowState::Deleted => Some(colors.deleted),
            RowState::Unchanged if self.model.is_modified(row, column) => Some(colors.modified),
            RowState::Unchanged if self.model.is_found(row, column) => Some(colors.found()),
            RowState::Unchanged => {
                let stripe = (self.scale.display.stripes && line % 2 == 1).then_some(colors.stripe);
                let heat = self.heats.color(&self.model, row, column, &colors);
                match self.row_color(row).map(|color| colors.row(color)) {
                    Some(tone) => Some(heat.map_or(tone, |heat| tone.blend(heat))),
                    None => heat.or(stripe),
                }
            }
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

        let editor = self.editing.as_ref().filter(|editing| editing.cell == cell).map(|editing| &editing.editor);
        if let Some(Editor::Text | Editor::Sql) = editor {
            // The same padding as the text, so that it does not jump.
            let height = code_row_height(cx) - px(2.);
            let name = self.model.columns()[column].name.clone();
            let input =
                text_field(&self.editor).aria_label(name).appearance(false).px_0().h(height).text_size(code_text(cx));
            let element = element.bg(colors.surface);
            return match editor {
                Some(Editor::Sql) => element.child(self.sql_editor(input, frame, index, cx)),
                _ => element.child(frame).child(input),
            }
            .into_any_element();
        }
        let (text, is_value) = self.cell_text(row, column);
        let value = self.model.value(row, column);
        let is_sql = self.model.is_sql(row, column);
        let color = match value {
            _ if is_sql => colors.property,
            Value::Bytes(_) => colors.text_muted,
            _ if is_value => colors.text,
            _ => colors.text_faint,
        };
        let right = matches!(value, Value::Number(_));
        let text = match is_sql {
            true => colored(text, self.engine.dialect(), cx).into_any_element(),
            false => text.into_any_element(),
        };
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
        let below = match editor {
            Some(Editor::Below(view)) => Some(self.below_cell(view.clone(), index, cx)),
            _ => None,
        };
        let has_choices = current && self.model.has_choices(row, column);
        element
            .child(text)
            .when(current, |element| element.child(frame).child(self.menu_key.target()))
            .when(has_choices, |element| element.pr(CHOICES_WIDTH).child(self.choices_button(cx)))
            .children(below)
            .into_any_element()
    }

    fn cell_label(&self, line: usize, index: usize, _: &App) -> Option<SharedString> {
        let Some(place) = index.checked_sub(1) else {
            return Some(match self.turned {
                Some(_) => self.model.columns()[self.shown[line]].name.clone().into(),
                None => self.model.row_label(line).into(),
            });
        };
        let (row, position) = self.turn((line, place));
        let column = self.shown[position];
        let (text, _) = self.cell_text(row, column);
        Some(match self.model.replaced(row, column) {
            Some(old) => tr!("{value} instead of {old}", value = text, old = self.describe(old, column).0).into(),
            None => text,
        })
    }

    fn context_menu(
        &mut self,
        _: usize,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        // The table keeps an outline around the row, also after the menu is closed. The
        // selection already shows what the menu acts on.
        let table = cx.entity();
        cx.defer(move |cx| table.update(cx, |table, cx| table.set_right_clicked_row(None, cx)));
        self.cell_menu(tall_menu(menu, window), window, cx)
    }

    fn render_empty(&mut self, _: &mut Window, _: &mut Context<TableState<Self>>) -> impl IntoElement {
        // The pager already says "0 rows".
        div()
    }
}

fn one_line(text: &str) -> String {
    text.chars().take(MAX_CHARS).map(|c| if c == '\n' { '↵' } else { c }).filter(|c| !c.is_control()).collect()
}
