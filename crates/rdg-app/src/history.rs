//! The query history: finds an old statement and puts it into the console.

use std::{
    ops::Range,
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};

use gpui_kit::{
    AnyElement, App, Context, Entity, Focusable as _, ScrollStrategy, SharedString, Subscription,
    UniformListScrollHandle, Window,
    component::{
        WindowExt as _, h_flex,
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    uniform_list,
};
use rdg_db::{DataSource, HistoryEntry};

use crate::{
    editor::SqlEditor,
    language::tr,
    search_list::{self, Key, search_row},
    theme::{SMALL_TEXT, TEXT, code_font, dp, palette},
    widgets::{dialog_footer, plain},
    workspace::Workspace,
};

const LIST_HEIGHT: f32 = 400.;

/// Receives the chosen statement.
pub type OnChoose = Rc<dyn Fn(&str, &mut Window, &mut App)>;

pub struct History {
    entries: Vec<HistoryEntry>,
    /// Positions in `entries` of those that match the search.
    found: Vec<usize>,
    /// Position in `found`.
    selected: usize,
    search: Entity<InputState>,
    preview: Entity<SqlEditor>,
    scroll: UniformListScrollHandle,
    on_choose: OnChoose,
    _subscription: Subscription,
}

impl History {
    pub fn open(
        entries: Vec<HistoryEntry>,
        source: &DataSource,
        workspace: &Entity<Workspace>,
        on_choose: OnChoose,
        window: &mut Window,
        cx: &mut App,
    ) {
        let history = cx.new(|cx| {
            let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("Search")));
            let subscription = cx.subscribe_in(&search, window, |history: &mut Self, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    history.find(window, cx);
                }
            });
            let preview =
                cx.new(|cx| SqlEditor::viewer(source.id, source.engine, workspace, window, cx).wrap_lines(window, cx));
            let mut history = Self {
                entries,
                found: Vec::new(),
                selected: 0,
                search,
                preview,
                scroll: UniformListScrollHandle::new(),
                on_choose,
                _subscription: subscription,
            };
            history.find(window, cx);
            history
        });
        let focus = history.read(cx).search.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        let title = SharedString::from(tr!("Query History of {source}", source = source.name));
        window.open_dialog(cx, move |dialog, _, cx| {
            let (enter, click) = (history.clone(), history.clone());
            let any = history.read(cx).chosen().is_some();
            plain(dialog, dp(900.), cx)
                .title(title.clone())
                .child(history.clone())
                .on_ok(move |_, window, cx| Self::choose(&enter, window, cx))
                .footer(dialog_footer(tr!("Insert"), any, move |window, cx| {
                    if Self::choose(&click, window, cx) {
                        window.close_dialog(cx);
                    }
                }))
        });
    }

    fn chosen(&self) -> Option<&HistoryEntry> {
        self.found.get(self.selected).map(|&index| &self.entries[index])
    }

    /// Hands over the selected statement. `false` if there is none.
    fn choose(history: &Entity<Self>, window: &mut Window, cx: &mut App) -> bool {
        let this = history.read(cx);
        let Some(sql) = this.chosen().map(|entry| entry.sql.clone()) else { return false };
        let on_choose = this.on_choose.clone();
        on_choose(&sql, window, cx);
        true
    }

    /// Keeps the statements that have all the words.
    fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let search = self.search.read(cx).value().to_lowercase();
        let matches = |entry: &HistoryEntry| {
            let sql = entry.sql.to_lowercase();
            search.split_whitespace().all(|word| sql.contains(word))
        };
        self.found = (0..self.entries.len()).filter(|&index| matches(&self.entries[index])).collect();
        self.select(0, window, cx);
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = index;
        let sql = self.chosen().map(|entry| entry.sql.clone()).unwrap_or_default();
        self.preview.update(cx, |preview, cx| preview.set_text(sql, window, cx));
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn on_key(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        self.select(key.step(self.selected, self.found.len()), window, cx);
    }

    fn row(&self, index: usize, now: u64, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let entry = &self.entries[self.found[index]];
        let line = SharedString::from(entry.sql.split_whitespace().take(30).collect::<Vec<_>>().join(" "));
        let press = cx.listener(move |history, event: &gpui_kit::ClickEvent, window, cx| {
            history.select(index, window, cx);
            if event.click_count() == 2 {
                let history = cx.entity();
                // `choose` reads this entity, which is not possible while it handles a click.
                window.defer(cx, move |window, cx| {
                    Self::choose(&history, window, cx);
                    window.close_dialog(cx);
                });
            }
        });
        search_row(index, line.clone(), index == self.selected, cx)
            .on_click(press)
            .child(div().flex_1().min_w_0().truncate().font_family(code_font(cx)).child(line))
            .child(
                div()
                    .flex_none()
                    .text_size(SMALL_TEXT)
                    .text_color(colors.text_muted)
                    .child(ago(now.saturating_sub(entry.at))),
            )
            .into_any_element()
    }
}

impl Render for History {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let rows = cx.processor(|history, range: Range<usize>, _, cx| {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
            range.map(|index| history.row(index, now, cx)).collect::<Vec<_>>()
        });
        let list = uniform_list("history", self.found.len(), rows).track_scroll(&self.scroll).size_full();
        let empty = if self.entries.is_empty() { tr!("Nothing was run yet") } else { tr!("Nothing found") };
        let empty = div().p(dp(8.)).text_color(colors.text_muted).child(empty);
        let list = div()
            .w(dp(400.))
            .h_full()
            .flex_none()
            .map(|panel| if self.found.is_empty() { panel.child(empty) } else { panel.child(list) })
            .vertical_scrollbar(&self.scroll);
        let preview = div().flex_1().min_w_0().h_full().rounded(dp(6.)).overflow_hidden().bg(colors.island);
        v_flex()
            .key_context(search_list::CONTEXT)
            .on_action(cx.listener(Self::on_key))
            .text_size(TEXT)
            .gap(dp(8.))
            .child(Input::new(&self.search).aria_label(tr!("Search")))
            .child(
                h_flex()
                    .items_stretch()
                    .h(dp(LIST_HEIGHT))
                    .gap(dp(8.))
                    .child(list)
                    .child(preview.child(self.preview.clone())),
            )
    }
}

/// How long ago something happened, in the largest unit that fits.
pub fn ago(seconds: u64) -> String {
    match seconds / 60 {
        0 => tr!("just now").into(),
        minutes @ 1..60 => tr!("{minutes} min ago", minutes),
        minutes @ 60..1440 => tr!("{hours} h ago", hours = minutes / 60),
        minutes => tr!("{days} d ago", days = minutes / 1440),
    }
}
