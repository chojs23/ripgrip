//! The panel below a console: its log, the results of its queries, and their plans.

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
    uniform_list,
};

use crate::{
    language::{self, tr},
    plan_view::PlanView,
    results::ResultView,
    theme::{code_font, code_text, dp, palette},
    widgets::{tab, toolbar},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    Statement,
    Info,
    Error,
}

/// A tab next to the log.
pub enum Pane {
    Result(Entity<ResultView>),
    Plan(Entity<PlanView>),
}

#[derive(Default)]
pub struct Output {
    /// One entry per line on the screen, so that every entry is equally high.
    log: Vec<(LogKind, SharedString)>,
    panes: Vec<Pane>,
    /// `None` shows the log.
    shown: Option<usize>,
    scroll: UniformListScrollHandle,
}

impl Output {
    pub fn is_empty(&self) -> bool {
        self.log.is_empty()
    }

    pub fn log(&mut self, kind: LogKind, text: &str, cx: &mut Context<Self>) {
        let text = match kind {
            LogKind::Statement => text.into(),
            _ => language::message(text),
        };
        self.log.extend(text.lines().map(|line| (kind, SharedString::from(line.to_owned()))));
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    pub fn add(&mut self, pane: Pane, cx: &mut Context<Self>) {
        self.panes.push(pane);
        self.show(Some(self.panes.len() - 1), cx);
    }

    pub fn results(&self) -> impl Iterator<Item = &Entity<ResultView>> {
        self.panes.iter().filter_map(|pane| match pane {
            Pane::Result(result) => Some(result),
            Pane::Plan(_) => None,
        })
    }

    pub fn shown_result(&self) -> Option<&Entity<ResultView>> {
        match self.panes.get(self.shown?)? {
            Pane::Result(result) => Some(result),
            Pane::Plan(_) => None,
        }
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.panes.clear();
        self.show(None, cx);
    }

    /// Makes room for new plans. The results stay.
    pub fn clear_plans(&mut self, cx: &mut Context<Self>) {
        self.panes.retain(|pane| matches!(pane, Pane::Result(_)));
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
            .px(dp(12.))
            .py(dp(6.))
            .font_family(code_font(cx))
            .text_size(code_text(cx))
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
        .h(dp(20.))
        .whitespace_nowrap()
        .text_color(color)
        .child(text.clone())
        .context_menu(move |menu, _, _| {
            let (text, output) = (text.clone(), output.clone());
            menu.item(PopupMenuItem::new(tr!("Copy Line")).on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
            }))
            .item(PopupMenuItem::new(tr!("Copy All")).on_click(move |_, _, cx| {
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
        let log =
            tab("output".into(), IconName::List, colors.text_muted, tr!("Output").into(), self.shown.is_none(), cx)
                .on_click(cx.listener(|output, _, _, cx| output.show(None, cx)));
        let panes = self.panes.iter().enumerate().map(|(index, pane)| {
            let (icon, title) = match pane {
                Pane::Result(result) => (IconName::Table, result.read(cx).title.clone().into()),
                Pane::Plan(_) => (IconName::ListTree, tr!("Plan").into()),
            };
            tab(("pane", index).into(), icon, colors.link, title, self.shown == Some(index), cx)
                .on_click(cx.listener(move |output, _, _, cx| output.show(Some(index), cx)))
        });
        let tabs = toolbar(cx).id("results").overflow_x_scroll().child(log).children(panes);
        let frame = div().flex_1().min_h_0();
        let content = match self.shown.and_then(|index| self.panes.get(index)) {
            Some(Pane::Result(result)) => frame.child(result.clone()).into_any_element(),
            Some(Pane::Plan(plan)) => frame.child(plan.clone()).into_any_element(),
            None => self.render_log(cx),
        };
        v_flex().size_full().child(tabs).child(content)
    }
}
