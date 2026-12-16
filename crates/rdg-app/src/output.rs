//! The panel below a console: its log and the results of its queries.

use gpui_kit::{
    AnyElement, ClipboardItem, Context, Entity, Hsla, ListHorizontalSizingBehavior, SharedString,
    UniformListScrollHandle, Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        menu::{ContextMenuExt as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::*,
    px, uniform_list,
};

use crate::{
    results::ResultView,
    theme::{CODE_FONT, TEXT, palette},
    widgets::{tab, toolbar},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    Statement,
    Info,
    Error,
}

#[derive(Default)]
pub struct Output {
    /// One entry per line on the screen, so that every entry is equally high.
    log: Vec<(LogKind, SharedString)>,
    results: Vec<Entity<ResultView>>,
    /// `None` shows the log.
    shown: Option<usize>,
    scroll: UniformListScrollHandle,
}

impl Output {
    pub fn is_empty(&self) -> bool {
        self.log.is_empty()
    }

    pub fn log(&mut self, kind: LogKind, text: &str, cx: &mut Context<Self>) {
        self.log.extend(text.lines().map(|line| (kind, SharedString::from(line.to_owned()))));
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    pub fn add(&mut self, result: Entity<ResultView>, cx: &mut Context<Self>) {
        self.results.push(result);
        self.show(Some(self.results.len() - 1), cx);
    }

    pub fn results(&self) -> &[Entity<ResultView>] {
        &self.results
    }

    pub fn shown_result(&self) -> Option<&Entity<ResultView>> {
        self.results.get(self.shown?)
    }

    pub fn clear_results(&mut self, cx: &mut Context<Self>) {
        self.results.clear();
        self.show(None, cx);
    }

    pub fn show_log(&mut self, cx: &mut Context<Self>) {
        self.show(None, cx);
    }

    fn show(&mut self, result: Option<usize>, cx: &mut Context<Self>) {
        self.shown = result;
        cx.notify();
    }

    fn render_log(&self, cx: &mut Context<Self>) -> AnyElement {
        let lines = cx.processor(|output, range: std::ops::Range<usize>, _, cx| {
            let colors = palette(cx);
            let line = |index| {
                let (kind, text): &(LogKind, SharedString) = &output.log[index];
                let color = match kind {
                    LogKind::Statement => colors.text,
                    LogKind::Info => colors.text_muted,
                    LogKind::Error => colors.danger,
                };
                log_line(index, text.clone(), color, cx)
            };
            range.map(line).collect::<Vec<_>>()
        });
        let list = uniform_list("log", self.log.len(), lines)
            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
            .with_width_from_item((0..self.log.len()).max_by_key(|&index| self.log[index].1.len()))
            .track_scroll(&self.scroll)
            .size_full();
        div()
            .flex_1()
            .min_h_0()
            .px(px(12.))
            .py(px(6.))
            .font_family(CODE_FONT)
            .text_size(TEXT)
            .child(list)
            .vertical_scrollbar(&self.scroll)
            .into_any_element()
    }
}

fn log_line(index: usize, text: SharedString, color: Hsla, cx: &mut Context<Output>) -> impl IntoElement + use<> {
    let output = cx.weak_entity();
    div()
        .id(("log", index))
        .aria_label(text.clone())
        .test_support()
        .h(px(20.))
        .whitespace_nowrap()
        .text_color(color)
        .child(text.clone())
        .context_menu(move |menu, _, _| {
            let (text, output) = (text.clone(), output.clone());
            menu.item(PopupMenuItem::new("Copy Line").on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
            }))
            .item(PopupMenuItem::new("Copy All").on_click(move |_, _, cx| {
                let Some(output) = output.upgrade() else { return };
                let lines: Vec<&str> = output.read(cx).log.iter().map(|(_, line)| line.as_ref()).collect();
                let text = lines.join("\n");
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }))
        })
}

impl Render for Output {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let log = tab("output".into(), IconName::List, colors.text_muted, "Output".into(), self.shown.is_none(), cx)
            .on_click(cx.listener(|output, _, _, cx| output.show(None, cx)));
        let results = self.results.iter().enumerate().map(|(index, result)| {
            let title = result.read(cx).title.clone().into();
            tab(("result", index).into(), IconName::Table, colors.link, title, self.shown == Some(index), cx)
                .on_click(cx.listener(move |output, _, _, cx| output.show(Some(index), cx)))
        });
        let tabs = toolbar(cx).id("results").overflow_x_scroll().child(log).children(results);
        let content = match self.shown_result() {
            Some(result) => div().flex_1().min_h_0().child(result.clone()).into_any_element(),
            None => self.render_log(cx),
        };
        v_flex().size_full().child(tabs).child(content)
    }
}
