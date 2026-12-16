//! The query history: finds an old statement and puts it into the console.

use std::{
    ops::Range,
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};

use gpui_kit::{
    AnyElement, App, Context, Entity, Focusable as _, Role, ScrollStrategy, SharedString, Subscription,
    UniformListScrollHandle, Window,
    base::TestSupportExt as _,
    component::{
        WindowExt as _, h_flex,
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    px, uniform_list,
};
use rdg_db::{DataSource, HistoryEntry};

use crate::{
    editor::SqlEditor,
    keys::bind,
    theme::{CODE_FONT, ROW_HEIGHT, SMALL_TEXT, TEXT, palette},
    widgets::{dialog_footer, plain},
    workspace::Workspace,
};

const CONTEXT: &str = "History";
const LIST_HEIGHT: f32 = 400.;

#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = history, no_json)]
enum Key {
    Previous,
    Next,
}

pub fn bind_keys(cx: &mut App) {
    // The search field keeps the focus, so these have to come before its own keys.
    bind("up", Key::Previous, Some("History > Input"), cx);
    bind("down", Key::Next, Some("History > Input"), cx);
}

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
            let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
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
        let title = SharedString::from(format!("Query History of {}", source.name));
        window.open_dialog(cx, move |dialog, _, cx| {
            let (enter, click) = (history.clone(), history.clone());
            let any = history.read(cx).chosen().is_some();
            plain(dialog, cx)
                .w(px(900.))
                .title(title.clone())
                .child(history.clone())
                .on_ok(move |_, window, cx| Self::choose(&enter, window, cx))
                .footer(dialog_footer("Insert", any, move |window, cx| {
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
        let index = match key {
            Key::Previous => self.selected.saturating_sub(1),
            Key::Next => (self.selected + 1).min(self.found.len().saturating_sub(1)),
        };
        self.select(index, window, cx);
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
        let selected = index == self.selected;
        h_flex()
            .id(("entry", index))
            .role(Role::ListItem)
            .aria_label(line.clone())
            .aria_selected(selected)
            .test_support()
            .w_full()
            .h(ROW_HEIGHT)
            .px(px(8.))
            .gap(px(10.))
            .rounded(px(5.))
            .map(|row| match selected {
                true => row.bg(colors.selected),
                false => row.hover(|style| style.bg(colors.hover)),
            })
            .on_click(press)
            .child(div().flex_1().min_w_0().truncate().font_family(CODE_FONT).child(line))
            .child(div().flex_none().text_size(SMALL_TEXT).text_color(colors.text_muted).child(ago(now, entry.at)))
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
        let empty = if self.entries.is_empty() { "Nothing was run yet" } else { "Nothing found" };
        let empty = div().p(px(8.)).text_color(colors.text_muted).child(empty);
        let list = div()
            .w(px(400.))
            .h_full()
            .flex_none()
            .map(|panel| if self.found.is_empty() { panel.child(empty) } else { panel.child(list) })
            .vertical_scrollbar(&self.scroll);
        let preview = div().flex_1().min_w_0().h_full().rounded(px(6.)).overflow_hidden().bg(colors.island);
        v_flex()
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::on_key))
            .text_size(TEXT)
            .gap(px(8.))
            .child(Input::new(&self.search).aria_label("Search"))
            .child(
                h_flex()
                    .items_stretch()
                    .h(px(LIST_HEIGHT))
                    .gap(px(8.))
                    .child(list)
                    .child(preview.child(self.preview.clone())),
            )
    }
}

/// How long ago something happened, in the largest unit that fits.
fn ago(now: u64, at: u64) -> String {
    let seconds = now.saturating_sub(at);
    let units = [(24 * 60 * 60, "d"), (60 * 60, "h"), (60, "min")];
    let unit = units.into_iter().find(|(length, _)| seconds >= *length);
    unit.map_or_else(|| "just now".into(), |(length, name)| format!("{} {name} ago", seconds / length))
}
