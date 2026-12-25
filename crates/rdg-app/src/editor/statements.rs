//! Goes to a statement of the text, which is of help in a long script.

use std::ops::Range;

use gpui_kit::{
    AnyElement, App, Context, Entity, Focusable as _, ScrollStrategy, SharedString, Subscription,
    UniformListScrollHandle, WeakEntity, Window,
    component::{
        WindowExt as _,
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    uniform_list,
};
use rdg_sql::split;

use super::{ShowStatements, SqlEditor};
use crate::{
    language::tr,
    search_list::{self, Key, search_row},
    theme::{ROW_HEIGHT, SMALL_TEXT, TEXT, code_font, dp, palette},
    widgets::plain,
};

const ROWS: f32 = 14.;
/// More letters than this do not fit on a line of the list.
const TITLE: usize = 160;

struct Statements {
    editor: WeakEntity<SqlEditor>,
    all: Vec<Statement>,
    /// Positions in `all` of those that match the search.
    found: Vec<usize>,
    /// Position in `found`.
    selected: usize,
    search: Entity<InputState>,
    scroll: UniformListScrollHandle,
    _typed: Subscription,
}

/// One of the statements in the text.
pub struct Statement {
    /// Its start, on one line.
    pub title: SharedString,
    pub line: usize,
    pub start: usize,
}

impl SqlEditor {
    pub fn statements(&self, cx: &App) -> Vec<Statement> {
        let text = self.text(cx);
        let mut counted = (0, 1);
        let statement = |range: Range<usize>| {
            counted.1 += text[counted.0..range.start].matches('\n').count();
            counted.0 = range.start;
            let words = text[range.clone()].chars().take(TITLE * 4).collect::<String>();
            let title: String = words.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(TITLE).collect();
            Statement { title: title.into(), line: counted.1, start: range.start }
        };
        split(&text, self.dialect()).into_iter().map(|s| s.range).map(statement).collect()
    }

    pub(super) fn show_statements(&mut self, _: &ShowStatements, window: &mut Window, cx: &mut Context<Self>) {
        let (all, caret) = (self.statements(cx), self.caret(cx));
        let current = all.partition_point(|statement| statement.start <= caret).saturating_sub(1);
        let editor = cx.weak_entity();
        let list = cx.new(|cx| {
            let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("Words of the statement")));
            let typed = cx.subscribe(&search, |list: &mut Statements, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    list.find(cx);
                }
            });
            let scroll = UniformListScrollHandle::new();
            scroll.scroll_to_item(current, ScrollStrategy::Center);
            let found = (0..all.len()).collect();
            Statements { editor, all, found, selected: current, search, scroll, _typed: typed }
        });
        let focus = list.read(cx).search.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        window.open_dialog(cx, move |dialog, _, cx| {
            let enter = list.clone();
            plain(dialog, dp(720.), cx)
                .title(tr!("Go to Statement"))
                .overlay_closable(true)
                .child(list.clone())
                .on_ok(move |_, window, cx| Statements::choose(&enter, window, cx))
        });
    }
}

impl Statements {
    /// Goes to the selected statement. `false` if there is none.
    fn choose(list: &Entity<Self>, window: &mut Window, cx: &mut App) -> bool {
        let this = list.read(cx);
        let Some(&index) = this.found.get(this.selected) else { return false };
        let (start, editor) = (this.all[index].start, this.editor.clone());
        // The dialog gives the focus back when it closes, so that has to come first.
        window.defer(cx, move |_, cx| {
            let _ = editor.update(cx, |editor, cx| editor.jump(start, cx));
        });
        true
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        let typed = self.search.read(cx).value().to_lowercase();
        let fits = |index: &usize| {
            let title = self.all[*index].title.to_lowercase();
            typed.split_whitespace().all(|word| title.contains(word))
        };
        self.found = (0..self.all.len()).filter(fits).collect();
        self.select(0, cx);
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected = index;
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn on_key(&mut self, key: &Key, _: &mut Window, cx: &mut Context<Self>) {
        self.select(key.step(self.selected, self.found.len()), cx);
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let statement = &self.all[self.found[index]];
        let press = cx.listener(move |list, _, window, cx| {
            list.select(index, cx);
            let list = cx.entity();
            // `choose` reads this entity, which is not possible while it handles a click.
            window.defer(cx, move |window, cx| {
                window.close_dialog(cx);
                Self::choose(&list, window, cx);
            });
        });
        let line = div().text_size(SMALL_TEXT).text_color(palette(cx).text_muted).child(statement.line.to_string());
        search_row(index, statement.title.clone(), index == self.selected, cx)
            .on_click(press)
            .child(div().flex_1().min_w_0().truncate().font_family(code_font(cx)).child(statement.title.clone()))
            .child(line)
            .into_any_element()
    }
}

impl Render for Statements {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows =
            cx.processor(|list, range: Range<usize>, _, cx| range.map(|index| list.row(index, cx)).collect::<Vec<_>>());
        let list = uniform_list("statements", self.found.len(), rows).track_scroll(&self.scroll).size_full();
        let empty = div().h(ROW_HEIGHT).px(dp(8.)).text_color(palette(cx).text_muted).child(tr!("Nothing found"));
        let list = div()
            .h(ROW_HEIGHT * ROWS)
            .map(|panel| if self.found.is_empty() { panel.child(empty) } else { panel.child(list) })
            .vertical_scrollbar(&self.scroll);
        v_flex()
            .key_context(search_list::CONTEXT)
            .on_action(cx.listener(Self::on_key))
            .text_size(TEXT)
            .gap(dp(8.))
            .child(Input::new(&self.search).aria_label(tr!("Words of the statement")))
            .child(list)
    }
}
