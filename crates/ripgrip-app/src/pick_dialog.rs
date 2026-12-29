//! A dialog with a list to pick from, and a field that searches it.

use std::{ops::Range, rc::Rc};

use gpui_kit::{
    AnyElement, App, Context, Entity, Focusable as _, ScrollStrategy, SharedString, Subscription,
    UniformListScrollHandle, Window,
    component::{
        WindowExt as _,
        input::{InputEvent, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    uniform_list,
};

use crate::{
    language::tr,
    search_list::{self, Key, search_row},
    theme::{ROW_HEIGHT, SMALL_TEXT, TEXT, code_font, dp, palette},
    widgets::{plain, spoken, text_field},
};

const ROWS: f32 = 14.;
/// More letters than this do not fit on a line of the list.
const TITLE: usize = 160;

pub struct PickRow {
    /// Some SQL.
    pub title: SharedString,
    /// Stands at the end of the line.
    pub note: SharedString,
}

/// Gets the position of the picked row.
type Choose = Rc<dyn Fn(usize, &mut Window, &mut App)>;

struct PickList {
    hint: &'static str,
    all: Vec<PickRow>,
    /// Positions in `all` of those that match the search.
    found: Vec<usize>,
    /// Position in `found`.
    selected: usize,
    search: Entity<InputState>,
    scroll: UniformListScrollHandle,
    choose: Choose,
    _typed: Subscription,
}

/// The start of a text on one line.
pub fn one_line(text: &str) -> SharedString {
    let words: String = text.chars().take(TITLE * 4).collect();
    let line = words.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(TITLE).collect::<String>().into()
}

/// Shows the dialog with the row at `current` selected. `choose` runs when it has closed.
pub fn pick(
    title: &'static str,
    hint: &'static str,
    all: Vec<PickRow>,
    current: usize,
    window: &mut Window,
    cx: &mut App,
    choose: impl Fn(usize, &mut Window, &mut App) + 'static,
) {
    let list = cx.new(|cx| {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let typed = cx.subscribe(&search, |list: &mut PickList, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                list.find(cx);
            }
        });
        let scroll = UniformListScrollHandle::new();
        scroll.scroll_to_item(current, ScrollStrategy::Center);
        let found = (0..all.len()).collect();
        PickList { hint, all, found, selected: current, search, scroll, choose: Rc::new(choose), _typed: typed }
    });
    let focus = list.read(cx).search.focus_handle(cx);
    window.defer(cx, move |window, cx| focus.focus(window, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let enter = list.clone();
        plain(dialog, dp(720.), cx)
            .title(title)
            .overlay_closable(true)
            .child(list.clone())
            .on_ok(move |_, window, cx| PickList::choose(&enter, window, cx))
    });
}

impl PickList {
    /// `false` if there is nothing to pick.
    fn choose(list: &Entity<Self>, window: &mut Window, cx: &mut App) -> bool {
        let this = list.read(cx);
        let Some(&index) = this.found.get(this.selected) else { return false };
        let choose = this.choose.clone();
        // The dialog gives the focus back when it closes, so that has to come first.
        window.defer(cx, move |window, cx| choose(index, window, cx));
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
        let PickRow { title, note } = &self.all[self.found[index]];
        let press = cx.listener(move |list, _, window, cx| {
            list.select(index, cx);
            let list = cx.entity();
            // `choose` reads this entity, which is not possible while it handles a click.
            window.defer(cx, move |window, cx| {
                window.close_dialog(cx);
                Self::choose(&list, window, cx);
            });
        });
        let note = spoken(note.clone()).flex_none().text_size(SMALL_TEXT).text_color(palette(cx).text_muted);
        search_row(index, title.clone(), index == self.selected, cx)
            .on_click(press)
            .child(div().flex_1().min_w_0().truncate().font_family(code_font(cx)).child(title.clone()))
            .child(note)
            .into_any_element()
    }
}

impl Render for PickList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows =
            cx.processor(|list, range: Range<usize>, _, cx| range.map(|index| list.row(index, cx)).collect::<Vec<_>>());
        let list = uniform_list("rows", self.found.len(), rows).track_scroll(&self.scroll).size_full();
        let empty = spoken(tr!("Nothing found")).h(ROW_HEIGHT).px(dp(8.)).text_color(palette(cx).text_muted);
        let list = div()
            .h(ROW_HEIGHT * ROWS)
            .map(|panel| if self.found.is_empty() { panel.child(empty) } else { panel.child(list) })
            .vertical_scrollbar(&self.scroll);
        v_flex()
            .key_context(search_list::CONTEXT)
            .on_action(cx.listener(Self::on_key))
            .text_size(TEXT)
            .gap(dp(8.))
            .child(text_field(&self.search).aria_label(self.hint))
            .child(list)
    }
}
