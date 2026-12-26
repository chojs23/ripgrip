//! What a session has done, line by line: when it was, the SQL in its colours, and what came of it.

use std::{ops::Range, time::SystemTime};

use gpui_kit::{
    Context, HighlightStyle, ListHorizontalSizingBehavior, Render, SharedString, StyledText, UniformListScrollHandle,
    Window,
    base::TestSupportExt as _,
    component::{
        ActiveTheme as _,
        menu::{ContextMenuExt as _, PopupMenuItem},
        scroll::{ScrollableElement as _, ScrollbarAxis},
    },
    div,
    prelude::*,
    px, uniform_list,
};
use ripgrip_db::{Engine, exact_time};
use unicode_width::UnicodeWidthStr as _;

use crate::{
    clips,
    editor::runs,
    language::{self, tr},
    theme::{code_font, code_text, dp, palette},
    widgets::speaks,
};

/// The oldest lines go away. A tab can refresh its rows every few seconds for days.
const KEPT: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    Statement,
    Info,
    Error,
}

/// The parts of a text with a colour of their own, by the name of their style.
type Styles = Vec<(Range<usize>, &'static str)>;

/// All lines are equally high, so an entry can have several.
struct Line {
    kind: LogKind,
    /// Spaces below the first line of an entry.
    time: String,
    text: SharedString,
    styles: Styles,
}

#[derive(Default)]
pub struct LogLines {
    lines: Vec<Line>,
    scroll: UniformListScrollHandle,
}

impl LogLines {
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn add(&mut self, at: SystemTime, kind: LogKind, text: &str, cx: &mut Context<Self>) {
        let text = language::message(text);
        let lines = text.lines().map(|line| (line.to_owned(), Vec::new())).collect();
        self.push(at, kind, lines, cx);
    }

    /// Adds a statement behind the name of where it runs.
    pub fn add_statement(&mut self, at: SystemTime, place: &str, sql: &str, engine: Engine, cx: &mut Context<Self>) {
        let runs = runs(sql, engine.dialect());
        let prompt = format!("{place}> ");
        let below = " ".repeat(prompt.width());
        let mut start = 0;
        let lines = sql.split('\n').enumerate().map(|(index, line)| {
            let place = start..start + line.len();
            start = place.end + 1;
            let before = if index == 0 { &prompt } else { &below };
            let styles = runs.iter().filter_map(|(run, style)| {
                let (from, to) = (run.start.max(place.start), run.end.min(place.end));
                let shift = |at: usize| at - place.start + before.len();
                let style = style.filter(|_| from < to)?;
                Some((shift(from)..shift(to), style))
            });
            (format!("{before}{}", line.trim_end_matches('\r')), styles.collect())
        });
        self.push(at, LogKind::Statement, lines.collect(), cx);
    }

    fn push(&mut self, at: SystemTime, kind: LogKind, lines: Vec<(String, Styles)>, cx: &mut Context<Self>) {
        let follows = self.is_at_end();
        let time = format!("[{}] ", exact_time(at));
        let below = " ".repeat(time.len());
        let lines = lines.into_iter().enumerate().map(|(index, (text, styles))| Line {
            kind,
            time: if index == 0 { time.clone() } else { below.clone() },
            text: text.into(),
            styles,
        });
        self.lines.extend(lines);
        self.lines.drain(..self.lines.len().saturating_sub(KEPT));
        if follows {
            self.scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    /// Whoever reads something further up must not lose the place.
    fn is_at_end(&self) -> bool {
        let handle = self.scroll.0.borrow().base_handle.clone();
        handle.offset().y - px(1.) <= -handle.max_offset().y
    }

    pub fn scroll_to_end(&mut self, cx: &mut Context<Self>) {
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.lines.clear();
        cx.notify();
    }

    fn line(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let Line { kind, time, text, styles } = &self.lines[index];
        let color = match kind {
            LogKind::Statement => colors.text,
            LogKind::Info => colors.text_muted,
            LogKind::Error => colors.danger,
        };
        let theme = &cx.theme().highlight_theme;
        let styles = styles
            .iter()
            .filter_map(|(range, name)| Some((range.start + time.len()..range.end + time.len(), theme.style(name)?)));
        let faint = HighlightStyle { color: Some(colors.text_faint), ..Default::default() };
        let styles: Vec<_> = std::iter::once((0..time.len(), faint)).chain(styles).collect();
        let shown = StyledText::new(format!("{time}{text}")).with_highlights(styles);
        let (text, log) = (text.clone(), cx.weak_entity());
        speaks(div().id(("log", index)), text.clone())
            .test_support()
            .h(dp(20.))
            .whitespace_nowrap()
            .text_color(color)
            .child(shown)
            .context_menu(move |menu, _, _| {
                let (text, log) = (text.clone(), log.clone());
                menu.item(PopupMenuItem::new(tr!("Copy Line")).on_click(move |_, _, cx| {
                    clips::copy(text.trim_start().to_owned(), cx);
                }))
                .item(PopupMenuItem::new(tr!("Copy All")).on_click(move |_, _, cx| {
                    let Some(log) = log.upgrade() else { return };
                    let lines = log.read(cx).lines.iter().map(|line| format!("{}{}", line.time, line.text));
                    let text = lines.collect::<Vec<_>>().join("\n");
                    clips::copy(text, cx);
                }))
            })
    }
}

impl Render for LogLines {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lines =
            cx.processor(|log, range: Range<usize>, _, cx| range.map(|index| log.line(index, cx)).collect::<Vec<_>>());
        let list = uniform_list("log", self.lines.len(), lines)
            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
            .with_width_from_item((0..self.lines.len()).max_by_key(|&index| self.lines[index].text.width()))
            .track_scroll(&self.scroll)
            .size_full();
        div()
            .size_full()
            .px(dp(12.))
            .py(dp(6.))
            .font_family(code_font(cx))
            .text_size(code_text(cx))
            .child(list)
            .scrollbar(&self.scroll, ScrollbarAxis::Both)
    }
}
