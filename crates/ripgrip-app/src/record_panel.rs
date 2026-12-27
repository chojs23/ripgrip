//! Shows one row of the grid from top to bottom, which helps with tables that have many
//! columns.

use std::ops::Range;

use gpui_kit::{
    AnyElement, App, Context, Entity, Role, ScrollStrategy, UniformListScrollHandle, Window,
    base::TestSupportExt as _,
    component::{h_flex, v_flex},
    div,
    prelude::*,
    uniform_list,
};

use crate::{
    editor::colored,
    grid::{Grid, GridModel as _},
    language::tr,
    table_data::TableData,
    theme::{SMALL_TEXT, TEXT, code_font, code_row_height, code_text, dp, palette},
    widgets::small_text,
};

pub struct RecordPanel {
    grid: Entity<Grid<TableData>>,
    scroll: UniformListScrollHandle,
}

impl RecordPanel {
    pub fn new(grid: Entity<Grid<TableData>>) -> Self {
        Self { grid, scroll: UniformListScrollHandle::new() }
    }

    /// Keeps the cell that is selected in the grid in sight.
    pub fn follow(&mut self, cx: &mut Context<Self>) {
        let grid = self.grid.read(cx);
        let position =
            grid.current(cx).and_then(|(_, column)| grid.shown_columns(cx).iter().position(|shown| *shown == column));
        if let Some(position) = position {
            self.scroll.scroll_to_item(position, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn fields(&mut self, positions: Range<usize>, _: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let grid = self.grid.read(cx);
        let Some((row, current)) = grid.current(cx) else { return Vec::new() };
        let columns = grid.shown_columns(cx).get(positions).unwrap_or_default();
        columns.iter().map(|column| self.field(row, *column, *column == current, cx)).collect()
    }

    fn field(&self, row: usize, column: usize, is_current: bool, cx: &App) -> AnyElement {
        let colors = palette(cx);
        let grid = self.grid.read(cx);
        let data = grid.model(cx);
        let name = data.columns()[column].name.clone();
        let (text, is_value) = grid.text(row, column, cx);
        let (color, shown) = match data.is_sql(row, column) {
            true => (colors.property, colored(text.clone(), grid.engine(cx).dialect(), cx).into_any_element()),
            false => (if is_value { colors.text } else { colors.text_faint }, text.clone().into_any_element()),
        };
        let target = self.grid.clone();
        h_flex()
            .id(("field", column))
            .role(Role::ListItem)
            .aria_label(format!("{name}: {text}"))
            .test_support()
            .w_full()
            .h(code_row_height(cx))
            .px(dp(8.))
            .gap(dp(8.))
            .map(|field| match is_current {
                true => field.bg(colors.selected),
                false if data.is_modified(row, column) => field.bg(colors.modified),
                false => field.hover(|style| style.bg(colors.hover)),
            })
            .child(div().w(dp(110.)).flex_none().truncate().text_color(colors.text_muted).child(name))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(code_font(cx))
                    .text_size(code_text(cx))
                    .text_color(color)
                    .child(shown),
            )
            // The grid gets the focus, so the arrow keys go on from here.
            .on_click(move |_, window, cx| target.update(cx, |grid, cx| grid.select(row, column, window, cx)))
            .into_any_element()
    }
}

impl Render for RecordPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let grid = self.grid.read(cx);
        let panel = v_flex().size_full().border_l_1().border_color(colors.border).text_size(TEXT);
        let Some((row, _)) = grid.current(cx) else {
            return panel.p(dp(8.)).child(small_text(tr!("Select a cell to see its row"), colors.text_faint));
        };
        let title = tr!("Row {number}", number = grid.model(cx).row_label(row));
        let count = grid.shown_columns(cx).len();
        let fields = uniform_list("record", count, cx.processor(Self::fields)).track_scroll(&self.scroll).size_full();
        panel
            .child(div().p(dp(8.)).text_size(SMALL_TEXT).text_color(colors.text_muted).child(title))
            .child(div().flex_1().min_h_0().child(fields))
    }
}
