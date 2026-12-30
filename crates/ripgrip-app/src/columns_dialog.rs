//! Lists the columns of a grid, to find, hide and move them. This is quicker than the header if there are many.

use std::ops::Range;

use gpui_kit::{
    AnyElement, App, Context, Entity, Focusable as _, ScrollStrategy, SharedString, Subscription,
    UniformListScrollHandle, Window,
    assets::IconName,
    component::{
        Disableable as _, WindowExt as _,
        button::Button,
        checkbox::Checkbox,
        h_flex,
        input::{InputEvent, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::*,
    uniform_list,
};
use ripgrip_db::{Engine, complete::identifier};

use crate::{
    clips,
    grid::{Grid, GridModel as _},
    keys::bind,
    language::tr,
    search_list::{self, search_row},
    table_data::TableData,
    theme::{ROW_HEIGHT, SMALL_TEXT, TEXT, dp, palette},
    widgets::{dialog_button, icon_button, plain, spoken, text_field},
};

const CONTEXT: &str = "ColumnList";
/// More lines than this have to be scrolled.
const ROWS: usize = 14;

#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = columns, no_json)]
enum Key {
    /// Shows or hides the selected column. Few names have a space, so the search does without it.
    Tick,
    Up,
    Down,
    Top,
}

pub fn bind_keys(cx: &mut App) {
    let input = Some("ColumnList > Input");
    bind("space", Key::Tick, input, cx);
    bind("alt-up", Key::Up, input, cx);
    bind("alt-down", Key::Down, input, cx);
    bind("alt-home", Key::Top, input, cx);
}

#[derive(Clone)]
struct Line {
    /// The position in the model of the grid.
    column: usize,
    name: SharedString,
    type_name: SharedString,
    is_shown: bool,
}

/// The grid follows each change at once.
struct ColumnList {
    grid: Entity<Grid<TableData>>,
    engine: Engine,
    lines: Vec<Line>,
    /// Position in `lines`.
    selected: usize,
    search: Entity<InputState>,
    scroll: UniformListScrollHandle,
    _typed: Subscription,
}

/// Shows the dialog with this column selected.
pub fn manage_columns(grid: &Entity<Grid<TableData>>, column: Option<usize>, window: &mut Window, cx: &mut App) {
    let list = cx.new(|cx| {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("Search")));
        let typed = cx.subscribe(&search, |list: &mut ColumnList, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                let first = list.found(cx).first().copied();
                list.select(first.unwrap_or(list.selected), cx);
            }
        });
        let lines = {
            let grid = grid.read(cx);
            let columns = grid.model(cx).columns();
            let line = |(column, is_shown): (usize, bool)| Line {
                column,
                name: columns[column].name.clone().into(),
                type_name: columns[column].type_name.clone().into(),
                is_shown,
            };
            grid.all_columns(cx).into_iter().map(line).collect::<Vec<_>>()
        };
        let selected = lines.iter().position(|line| Some(line.column) == column).unwrap_or(0);
        let (scroll, engine) = (UniformListScrollHandle::new(), grid.read(cx).engine(cx));
        scroll.scroll_to_item(selected, ScrollStrategy::Center);
        ColumnList { grid: grid.clone(), engine, lines, selected, search, scroll, _typed: typed }
    });
    let focus = list.read(cx).search.focus_handle(cx);
    window.defer(cx, move |window, cx| focus.focus(window, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let close = dialog_button(Button::new("close").label(tr!("Close")), |window, cx| window.close_dialog(cx));
        plain(dialog, dp(520.), cx)
            .title(tr!("Columns"))
            .overlay_closable(true)
            .child(list.clone())
            .on_ok(|_, _, _| true)
            .footer(h_flex().justify_end().child(close))
    });
}

impl ColumnList {
    /// The positions in `lines` of those that match the search.
    fn found(&self, cx: &App) -> Vec<usize> {
        let typed = self.search.read(cx).value().trim().to_lowercase();
        let fits = |index: &usize| self.lines[*index].name.to_lowercase().contains(&typed);
        (0..self.lines.len()).filter(fits).collect()
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected = index;
        if let Some(row) = self.found(cx).iter().position(|found| *found == index) {
            self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn step(&mut self, key: search_list::Key, cx: &mut Context<Self>) {
        let found = self.found(cx);
        let row = found.iter().position(|index| *index == self.selected).unwrap_or(0);
        if let Some(index) = found.get(key.step(row, found.len())) {
            self.select(*index, cx);
        }
    }

    /// Shows these columns or hides them. A grid without any column would be of no use, so the last one stays.
    fn show(&mut self, indexes: &[usize], is_shown: bool, cx: &mut Context<Self>) {
        for index in indexes {
            self.lines[*index].is_shown = is_shown;
        }
        if self.lines.iter().all(|line| !line.is_shown)
            && let Some(first) = indexes.first()
        {
            self.lines[*first].is_shown = true;
        }
        self.apply(cx);
    }

    fn shift(&mut self, to: usize, cx: &mut Context<Self>) {
        if to < self.lines.len() {
            let line = self.lines.remove(self.selected);
            self.lines.insert(to, line);
            self.select(to, cx);
            self.apply(cx);
        }
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        let shown = self.lines.iter().filter(|line| line.is_shown).map(|line| line.column).collect();
        self.grid.update(cx, |grid, cx| grid.show_in_order(shown, cx));
        cx.notify();
    }

    fn on_key(&mut self, key: &Key, _: &mut Window, cx: &mut Context<Self>) {
        let index = self.selected;
        match key {
            // The selected one can be out of sight when nothing matches the search.
            _ if !self.found(cx).contains(&index) => {}
            Key::Tick => self.show(&[index], !self.lines[index].is_shown, cx),
            Key::Up => self.shift(index.saturating_sub(1), cx),
            Key::Down => self.shift(index + 1, cx),
            Key::Top => self.shift(0, cx),
        }
    }

    /// Puts the shown columns that match the search on the clipboard, so that they fit into a query.
    fn copy(&self, with_types: bool, cx: &mut Context<Self>) {
        let found = self.found(cx).into_iter().map(|index| &self.lines[index]);
        let texts = found.filter(|line| line.is_shown).map(|line| {
            let name = identifier(self.engine, &line.name);
            if with_types { format!("{name} {}", line.type_name).trim_end().to_owned() } else { name }
        });
        let separator = if with_types { ",\n" } else { ", " };
        let text = texts.collect::<Vec<_>>().join(separator);
        clips::copy(text, cx);
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Line { name, type_name, is_shown, .. } = self.lines[index].clone();
        let check = Checkbox::new(("column", index)).label(name.clone()).checked(is_shown).tab_stop(false).on_change(
            cx.listener(move |list, on: &bool, _, cx| {
                list.select(index, cx);
                list.show(&[index], *on, cx);
            }),
        );
        let type_name = spoken(type_name).flex_none().text_size(SMALL_TEXT).text_color(palette(cx).text_muted);
        search_row(index, name, index == self.selected, cx)
            .on_click(cx.listener(move |list, _, _, cx| list.select(index, cx)))
            .child(div().flex_1().min_w_0().child(check))
            .child(type_name)
            .into_any_element()
    }

    fn side(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (selected, last) = (self.selected, self.lines.len().saturating_sub(1));
        let shift = |icon, label, enabled, to: usize, cx: &mut Context<Self>| {
            icon_button(icon, label, enabled, cx).on_click(cx.listener(move |list, _, _, cx| list.shift(to, cx)))
        };
        let above = selected.saturating_sub(1);
        v_flex()
            .child(shift(IconName::ArrowUpToLine, tr!("To the Top"), selected > 0, 0, cx))
            .child(shift(IconName::ArrowUp, tr!("Up"), selected > 0, above, cx))
            .child(shift(IconName::ArrowDown, tr!("Down"), selected < last, selected + 1, cx))
    }
}

impl Render for ColumnList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let found = self.found(cx);
        let shown = found.iter().filter(|index| self.lines[**index].is_shown).count();
        let all = found.clone();
        let check_all = Checkbox::new("all-columns")
            .label(tr!("All Columns"))
            .checked(shown == found.len())
            .indeterminate(shown > 0 && shown < found.len())
            .on_change(cx.listener(move |list, _: &bool, _, cx| list.show(&all, shown < all.len(), cx)));
        let copy = |id: &'static str, label: &'static str, with_types, cx: &mut Context<Self>| {
            Button::new(id)
                .label(label)
                .disabled(shown == 0)
                .on_click(cx.listener(move |list, _, _, cx| list.copy(with_types, cx)))
        };
        let copies = h_flex().gap(dp(8.)).child(copy("copy-names", tr!("Copy Names"), false, cx)).child(copy(
            "copy-types",
            tr!("Copy Names and Types"),
            true,
            cx,
        ));
        let count = found.len();
        let rows = cx.processor(move |list, range: Range<usize>, _, cx| {
            let found = list.found(cx);
            let visible = found.get(range).unwrap_or_default().to_vec();
            visible.into_iter().map(|index| list.row(index, cx)).collect::<Vec<_>>()
        });
        let rows = uniform_list("columns", count, rows).track_scroll(&self.scroll).size_full();
        let empty = spoken(tr!("Nothing found")).px(dp(8.)).text_color(palette(cx).text_muted);
        let height = ROW_HEIGHT * self.lines.len().clamp(3, ROWS) as f32;
        let list = div().flex_1().min_w_0().h(height);
        let list = if count == 0 { list.child(empty) } else { list.child(rows) };
        v_flex()
            .key_context(format!("{} {CONTEXT}", search_list::CONTEXT).as_str())
            .on_action(cx.listener(|list, key: &search_list::Key, _, cx| list.step(*key, cx)))
            .on_action(cx.listener(Self::on_key))
            .text_size(TEXT)
            .gap(dp(8.))
            .child(text_field(&self.search).aria_label(tr!("Search")))
            .child(h_flex().px(dp(8.)).justify_between().child(check_all).child(copies))
            .child(h_flex().items_start().gap(dp(8.)).child(list.vertical_scrollbar(&self.scroll)).child(self.side(cx)))
    }
}
