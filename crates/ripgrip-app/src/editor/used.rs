//! The conditions that the user has given for a table before, in a list below the field.

use std::ops::Range;

use gpui_kit::{
    Anchor, App, Context, FocusHandle, Focusable as _, ScrollStrategy, UniformListScrollHandle, Window, actions,
    assets::IconName,
    component::{popover::Popover, scroll::ScrollableElement as _, tooltip::Tooltip},
    div,
    prelude::{FluentBuilder as _, *},
    uniform_list,
};
use ripgrip_db::{DataSource, Store, UsedFilters, complete::Clause};

use super::{
    field::{ClauseField, FieldEvent},
    language::SqlLanguage,
};
use crate::{
    keys::{self, bind},
    language::{self, tr},
    pick_dialog::one_line,
    search_list::search_row,
    theme::{ROW_HEIGHT, TEXT, code_font, dp, palette},
    widgets::{small_button, tinted_icon_button},
};

const CONTEXT: &str = "UsedFilters";
/// Opens the list. This is also the key for a list that drops down on Windows.
const OPEN: &str = "alt-down";
/// The others can be reached by scrolling.
const LINES: usize = 12;
/// About as many letters fit on a line.
const LETTERS: usize = 60;

actions!(clause_field, [ShowUsed]);

#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = used_filters, no_json)]
enum Key {
    Previous,
    Next,
    Use,
    Remove,
}

pub(super) fn bind_keys(cx: &mut App) {
    bind(OPEN, ShowUsed, Some("ClauseField > Input"), cx);
    bind("up", Key::Previous, Some(CONTEXT), cx);
    bind("down", Key::Next, Some(CONTEXT), cx);
    bind("enter", Key::Use, Some(CONTEXT), cx);
    bind("delete", Key::Remove, Some(CONTEXT), cx);
    // The usual key for it on a Mac.
    bind("backspace", Key::Remove, Some(CONTEXT), cx);
}

pub(super) struct Used {
    /// As they were saved when this field has read or changed them last.
    filters: UsedFilters,
    /// The selected line while the list is open.
    selected: Option<usize>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
}

impl Used {
    pub fn new(cx: &App) -> Self {
        let (focus, scroll) = (cx.focus_handle(), UniformListScrollHandle::new());
        Self { filters: UsedFilters::default(), selected: None, focus, scroll }
    }
}

impl ClauseField {
    /// Puts a condition that has worked at the top of the list.
    pub fn remember(&mut self, filter: &str, cx: &mut Context<Self>) {
        let dialect = self.language.engine.get().dialect();
        self.change_used(|used| used.add(filter, dialect), cx);
    }

    /// Takes the conditions along to the new name of the table, unless another tab has done it.
    pub fn keep_used(&mut self, cx: &mut Context<Self>) {
        let filters = self.used.filters.clone();
        let take = |used: &mut UsedFilters| {
            if used.all().is_empty() {
                *used = filters;
            }
        };
        self.change_used(take, cx);
    }

    pub(super) fn read_used(&mut self, cx: &App) {
        let saved = self.place(cx).map(|(store, source, schema, table)| store.table_note(&source, &schema, &table));
        self.used.filters = saved.unwrap_or_default();
    }

    /// Another tab can show the same table, so this starts with what is saved now.
    fn change_used(&mut self, change: impl FnOnce(&mut UsedFilters), cx: &mut Context<Self>) {
        let Some((store, source, schema, table)) = self.place(cx) else { return };
        let mut filters = store.table_note(&source, &schema, &table);
        change(&mut filters);
        if let Err(error) = store.save_table_note(&source, &schema, &table, &filters) {
            cx.emit(FieldEvent::Failed(tr!(
                "The condition could not be saved: {error}",
                error = language::message(&error.message)
            )));
        }
        self.used.filters = filters;
        cx.notify();
    }

    /// The table that the conditions belong to. Those for the order are not kept, as most of them
    /// come from clicks on a header.
    fn place(&self, cx: &App) -> Option<(Store, DataSource, String, String)> {
        let SqlLanguage { workspace, source, part, .. } = &self.language;
        let part = part.as_ref().filter(|part| part.clause == Clause::Filter)?;
        let (schema, table) = part.table.borrow().clone();
        let workspace = workspace.read(cx);
        Some((workspace.store.clone(), workspace.source(source.get())?.clone(), schema, table))
    }

    pub(super) fn show_used(&mut self, _: &ShowUsed, _: &mut Window, cx: &mut Context<Self>) {
        self.open_used(true, cx);
    }

    fn open_used(&mut self, open: bool, cx: &mut Context<Self>) {
        if open {
            self.read_used(cx);
        }
        self.select(open.then_some(0), cx);
    }

    /// Selects a line, or the last one if there are fewer. `None` closes the list.
    fn select(&mut self, line: Option<usize>, cx: &mut Context<Self>) {
        let last = self.used.filters.all().len().checked_sub(1);
        self.used.selected = line.and_then(|line| Some(line.min(last?)));
        if let Some(line) = self.used.selected {
            self.used.scroll.scroll_to_item(line, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn on_used(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = self.used.selected else { return };
        match key {
            Key::Previous => self.select(Some(line.saturating_sub(1)), cx),
            Key::Next => self.select(Some(line + 1), cx),
            Key::Use => self.use_again(line, window, cx),
            Key::Remove => self.remove(line, window, cx),
        }
    }

    fn use_again(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(filter) = self.used.filters.all().get(line).cloned() else { return };
        self.select(None, cx);
        self.focus_handle(cx).focus(window, cx);
        let end = filter.len();
        self.set_text(filter, window, cx);
        self.state.update(cx, |state, cx| state.set_selected_range(end..end, cx));
        cx.emit(FieldEvent::Applied);
    }

    fn remove(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(filter) = self.used.filters.all().get(line).cloned() else { return };
        self.change_used(|used| used.remove(&filter), cx);
        self.select(Some(line), cx);
        if self.used.selected.is_none() {
            self.focus_handle(cx).focus(window, cx);
        }
    }

    /// The button at the end of the field, with its list. Missing as long as there is nothing to pick.
    pub(super) fn used_button(&self, cx: &mut Context<Self>) -> Option<Popover> {
        if self.used.filters.all().is_empty() {
            return None;
        }
        let label = tr!("Recent Conditions");
        // Tab goes on to the next field, as this has a key of its own.
        let button = tinted_icon_button(IconName::Clock, label, true, palette(cx).text_muted, cx)
            .tooltip(format!("{label} ({})", keys::label(OPEN, cx)))
            .tab_stop(false);
        let field = cx.entity();
        let list = Popover::new("used")
            .anchor(Anchor::TopRight)
            .p(dp(4.))
            .trigger(button)
            .track_focus(&self.used.focus)
            .open(self.used.selected.is_some())
            .on_open_change(cx.listener(|field, open: &bool, _, cx| field.open_used(*open, cx)))
            .content(move |_, _, cx| field.update(cx, |field, cx| field.used_list(cx)));
        Some(list)
    }

    fn used_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let count = self.used.filters.all().len();
        let rows = cx.processor(|field, range: Range<usize>, _, cx| {
            range.filter_map(|line| field.used_row(line, cx)).collect::<Vec<_>>()
        });
        div()
            .key_context(CONTEXT)
            .track_focus(&self.used.focus)
            .on_action(cx.listener(Self::on_used))
            .w(dp(520.))
            .h(ROW_HEIGHT * count.min(LINES) as f32)
            .text_size(TEXT)
            .child(uniform_list("rows", count, rows).track_scroll(&self.used.scroll).size_full())
            .vertical_scrollbar(&self.used.scroll)
    }

    fn used_row(&self, line: usize, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let text = one_line(self.used.filters.all().get(line)?);
        let selected = self.used.selected == Some(line);
        let remove = cx.listener(move |field, _, window, cx| field.remove(line, window, cx));
        let remove = small_button(IconName::X, tr!("Remove").to_owned(), cx, remove)
            .when(!selected, |button| button.invisible().group_hover("used", |style| style.visible()));
        let row = search_row(line, text.clone(), selected, cx)
            .group("used")
            .on_click(cx.listener(move |field, _, window, cx| field.use_again(line, window, cx)))
            .child(div().flex_1().min_w_0().truncate().font_family(code_font(cx)).child(text.clone()))
            .child(remove);
        // Long ones often differ only at the end.
        Some(row.when(text.chars().count() > LETTERS, |row| {
            row.tooltip(move |window, cx| Tooltip::new(text.clone()).max_w(dp(520.)).build(window, cx))
        }))
    }
}
