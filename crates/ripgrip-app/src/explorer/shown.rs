//! The list below the number next to a data source, where the user ticks what the tree shows.

use std::ops::Range;

use gpui_kit::{
    AnyElement, App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, ScrollStrategy, SharedString,
    Subscription, UniformListScrollHandle, Window,
    component::{
        Sizable as _, Size,
        checkbox::Checkbox,
        input::{InputEvent, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    prelude::*,
    uniform_list,
};
use uuid::Uuid;

use crate::{
    action::Action,
    keys::bind,
    language::tr,
    search_list::{self, search_row},
    theme::{ROW_HEIGHT, TEXT, dp, palette},
    widgets::{spoken, text_field},
    workspace::{Part, Workspace},
};

const CONTEXT: &str = "ShownList";
/// More lines than this have to be scrolled.
const LINES: usize = 14;

/// Ticks the selected line. No letter of a search is lost, as few names have a space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = explorer, no_json)]
struct Tick;

pub(super) fn bind_keys(cx: &mut App) {
    bind("space", Tick, Some("ShownList > Input"), cx);
}

/// The changes are there at once, and Enter only closes the list.
pub(super) struct ShownList {
    workspace: Entity<Workspace>,
    pub(super) source: Uuid,
    pub(super) part: Part,
    search: Entity<InputState>,
    selected: usize,
    scroll: UniformListScrollHandle,
    _typed: Subscription,
}

struct Line {
    /// `None` stands for all of them.
    name: Option<String>,
    shown: usize,
    all: usize,
}

impl EventEmitter<Action> for ShownList {}
impl EventEmitter<DismissEvent> for ShownList {}

impl Focusable for ShownList {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.focus_handle(cx)
    }
}

impl ShownList {
    pub(super) fn new(
        workspace: Entity<Workspace>,
        source: Uuid,
        part: Part,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("Search")));
        let typed = cx.subscribe(&search, |list: &mut Self, _, event, cx| match event {
            InputEvent::Change => list.select(0, cx),
            InputEvent::PressEnter { .. } => cx.emit(DismissEvent),
            _ => {}
        });
        Self { workspace, source, part, search, selected: 0, scroll: UniformListScrollHandle::new(), _typed: typed }
    }

    fn lines(&self, cx: &App) -> Vec<Line> {
        let choices = self.workspace.read(cx).choices(self.source, self.part);
        let typed = self.search.read(cx).value().trim().to_lowercase();
        let all = Line { name: None, shown: choices.iter().filter(|(_, shown)| *shown).count(), all: choices.len() };
        let found = choices.into_iter().filter(|(name, _)| name.to_lowercase().contains(&typed));
        let found = found.map(|(name, shown)| Line { name: Some(name.to_owned()), shown: shown.into(), all: 1 });
        typed.is_empty().then_some(all).into_iter().chain(found).collect()
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected = index;
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn tick(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(line) = self.lines(cx).into_iter().nth(index) else { return };
        self.select(index, cx);
        let (source, part, show) = (self.source, self.part, line.shown < line.all);
        let saved = self.workspace.update(cx, |workspace, cx| {
            let names: Vec<String> = match line.name {
                Some(name) => vec![name],
                None => workspace.choices(source, part).into_iter().map(|(name, _)| name.to_owned()).collect(),
            };
            workspace.show(source, part, names, show, cx)
        });
        if let Err(error) = saved {
            cx.emit(Action::error(error.message));
        }
    }

    fn row(&self, index: usize, line: &Line, cx: &mut Context<Self>) -> AnyElement {
        let label = SharedString::from(match (&line.name, self.part) {
            (Some(name), _) => name.clone(),
            (None, Part::Databases) => tr!("All Databases").to_owned(),
            (None, Part::Schemas) => tr!("All Schemas").to_owned(),
        });
        let check = Checkbox::new(("shown", index))
            .label(label.clone())
            .checked(line.shown == line.all)
            .indeterminate(line.shown > 0 && line.shown < line.all)
            .tab_stop(false)
            .on_change(cx.listener(move |list, _: &bool, _, cx| list.tick(index, cx)));
        search_row(index, label, index == self.selected, cx).child(check.w_full()).into_any_element()
    }
}

impl Render for ShownList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.lines(cx).len();
        let rows = cx.processor(|list, range: Range<usize>, _, cx| {
            let lines = list.lines(cx);
            let lines = lines.iter().enumerate().skip(range.start).take(range.len());
            lines.map(|(index, line)| list.row(index, line, cx)).collect::<Vec<_>>()
        });
        let rows = uniform_list("shown", count, rows).track_scroll(&self.scroll).size_full();
        let empty = spoken(tr!("Nothing found")).px(dp(8.)).text_color(palette(cx).text_muted);
        let height = ROW_HEIGHT * count.clamp(1, LINES) as f32;
        let list = gpui_kit::div().h(height);
        let list = if count == 0 { list.child(empty) } else { list.child(rows) };
        v_flex()
            .key_context(format!("{} {CONTEXT}", search_list::CONTEXT).as_str())
            .on_action(cx.listener(|list, key: &search_list::Key, _, cx| {
                let count = list.lines(cx).len();
                list.select(key.step(list.selected, count), cx);
            }))
            .on_action(cx.listener(|list, _: &Tick, _, cx| list.tick(list.selected, cx)))
            .w(dp(280.))
            .gap(dp(6.))
            .text_size(TEXT)
            .child(text_field(&self.search).aria_label(tr!("Search")).with_size(Size::Small))
            .child(list.vertical_scrollbar(&self.scroll))
    }
}
