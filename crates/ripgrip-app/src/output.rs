//! The panel below a console: its log, the results of its queries, and their plans.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Context, Entity, EntityId, Hsla, ListHorizontalSizingBehavior, SharedString,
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
use ripgrip_db::DataSource;

use crate::{
    clips,
    language::{self, counted, tr},
    line_dialog::ask_for_text,
    plan_view::PlanView,
    results::ResultView,
    theme::{code_font, code_text, dp, palette},
    widgets::{Question, ask, closable_tab, pinned_tab, speaks, tab, toolbar},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    Statement,
    Info,
    Error,
}

/// What a tab next to the log shows.
#[derive(Clone)]
pub enum Pane {
    Result(Entity<ResultView>),
    Plan(Entity<PlanView>),
}

impl Pane {
    fn id(&self) -> EntityId {
        match self {
            Self::Result(result) => result.entity_id(),
            Self::Plan(plan) => plan.entity_id(),
        }
    }
}

/// What an item of the menu of a tab does.
type Run = Rc<dyn Fn(&mut Output, &mut Window, &mut Context<Output>)>;

struct PaneTab {
    pane: Pane,
    /// From the comment above the statement, or from the user.
    name: Option<SharedString>,
    /// Stays when others take the place of the results.
    is_pinned: bool,
}

impl PaneTab {
    fn title(&self, cx: &App) -> SharedString {
        self.name.clone().unwrap_or_else(|| match &self.pane {
            Pane::Result(result) => result.read(cx).title.clone().into(),
            Pane::Plan(_) => tr!("Plan").into(),
        })
    }

    fn unsaved(&self, cx: &App) -> usize {
        match &self.pane {
            Pane::Result(result) => result.read(cx).data.read(cx).unsaved(cx),
            Pane::Plan(_) => 0,
        }
    }
}

#[derive(Default)]
pub struct Output {
    /// One entry per line on the screen, so that every entry is equally high.
    log: Vec<(LogKind, SharedString)>,
    tabs: Vec<PaneTab>,
    /// `None` shows the log.
    shown: Option<usize>,
    scroll: UniformListScrollHandle,
}

impl Output {
    pub fn is_empty(&self) -> bool {
        self.log.is_empty()
    }

    /// Whether there is more than the log.
    pub fn has_tabs(&self) -> bool {
        !self.tabs.is_empty()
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

    pub fn add(&mut self, pane: Pane, name: Option<String>, cx: &mut Context<Self>) {
        self.tabs.push(PaneTab { pane, name: name.map(Into::into), is_pinned: false });
        self.show(Some(self.tabs.len() - 1), cx);
    }

    pub fn results(&self) -> impl Iterator<Item = &Entity<ResultView>> {
        self.tabs.iter().filter_map(|tab| match &tab.pane {
            Pane::Result(result) => Some(result),
            Pane::Plan(_) => None,
        })
    }

    pub fn shown_result(&self) -> Option<&Entity<ResultView>> {
        match &self.tabs.get(self.shown?)?.pane {
            Pane::Result(result) => Some(result),
            Pane::Plan(_) => None,
        }
    }

    /// How many edits [`Self::clear`] would lose.
    pub fn unsaved_to_clear(&self, cx: &App) -> usize {
        self.tabs.iter().filter(|tab| !tab.is_pinned).map(|tab| tab.unsaved(cx)).sum()
    }

    /// Makes room for new results.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.retain(|tab| tab.is_pinned, cx);
        self.show(None, cx);
    }

    /// Makes room for new plans. The results stay.
    pub fn clear_plans(&mut self, cx: &mut Context<Self>) {
        self.retain(|tab| tab.is_pinned || matches!(tab.pane, Pane::Result(_)), cx);
        self.show(None, cx);
    }

    /// The console goes on with another data source. What the user has pinned stays, but only to
    /// look at it.
    pub fn leave(&mut self, source: &DataSource, cx: &mut Context<Self>) {
        self.clear(cx);
        for tab in &mut self.tabs {
            tab.name = Some(format!("{} [{}]", tab.title(cx), source.title()).into());
            if let Pane::Result(result) = &tab.pane {
                result.update(cx, |result, cx| result.freeze(source.id, cx));
            }
        }
    }

    fn retain(&mut self, keep: impl Fn(&PaneTab) -> bool, cx: &mut Context<Self>) {
        let shown = self.shown.map(|index| self.tabs[index].pane.id());
        self.tabs.retain(keep);
        self.shown = shown.and_then(|id| self.position(id)).or(self.tabs.len().checked_sub(1));
        cx.notify();
    }

    fn position(&self, id: EntityId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.pane.id() == id)
    }

    fn change_tab(&mut self, id: EntityId, change: impl FnOnce(&mut PaneTab), cx: &mut Context<Self>) {
        if let Some(index) = self.position(id) {
            change(&mut self.tabs[index]);
            cx.notify();
        }
    }

    /// Closes some tabs, after a question if that would lose edits.
    fn close(&mut self, which: Vec<EntityId>, window: &mut Window, cx: &mut Context<Self>) {
        let count: usize =
            self.tabs.iter().filter(|tab| which.contains(&tab.pane.id())).map(|tab| tab.unsaved(cx)).sum();
        if count == 0 {
            return self.retain(|tab| !which.contains(&tab.pane.id()), cx);
        }
        let question = Question {
            title: tr!("Discard Changes?"),
            message: tr!("{changes} not submitted. Closing loses them.", changes = counted(count, "change")),
            button: tr!("Discard"),
        };
        let output = cx.weak_entity();
        ask(question, window, cx, move |_, cx| {
            let _ = output.update(cx, |output, cx| output.retain(|tab| !which.contains(&tab.pane.id()), cx));
        });
    }

    fn rename(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.position(id) else { return };
        let now = self.tabs[index].title(cx).to_string();
        let output = cx.weak_entity();
        ask_for_text(tr!("Rename Tab"), tr!("Name"), now, window, cx, move |name, _, cx| {
            let name = Some(name.trim().to_owned()).filter(|name| !name.is_empty());
            let _ = output.update(cx, |output, cx| {
                output.change_tab(id, |tab| tab.name = name.map(Into::into), cx);
            });
        });
    }

    fn render_tab(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let PaneTab { pane, is_pinned, .. } = &self.tabs[index];
        let (id, is_pinned, title) = (pane.id(), *is_pinned, self.tabs[index].title(cx));
        let icon = if let Pane::Plan(_) = pane { IconName::ListTree } else { IconName::Table };
        let is_shown = self.shown == Some(index);
        let element = tab(("pane", id).into(), icon, palette(cx).link, title.clone(), is_shown, cx)
            .on_click(cx.listener(move |output, _, _, cx| output.show(output.position(id), cx)));
        let output = cx.weak_entity();
        let element = if is_pinned {
            let unpin = cx.listener(move |output, _, _, cx| output.change_tab(id, |tab| tab.is_pinned = false, cx));
            pinned_tab(element, &title, cx, unpin)
        } else {
            let output = output.clone();
            closable_tab(element, &title, is_shown, cx, move |window, cx| {
                let _ = output.update(cx, |output, cx| output.close(vec![id], window, cx));
            })
        };
        // As in the window itself, pinned tabs only close by themselves.
        let loose = self.tabs.iter().filter(|tab| !tab.is_pinned).map(|tab| tab.pane.id()).collect::<Vec<_>>();
        element.context_menu(move |menu, _, _| {
            let item = |label: &'static str, run: Run| {
                let output = output.clone();
                PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = output.update(cx, |output, cx| run(output, window, cx));
                })
            };
            let others: Vec<_> = loose.iter().copied().filter(|other| *other != id).collect();
            let (has_others, all) = (!others.is_empty(), loose.clone());
            let pin = if is_pinned { tr!("Unpin Tab") } else { tr!("Pin Tab") };
            let set_pin = move |output: &mut Output, _: &mut Window, cx: &mut Context<Output>| {
                output.change_tab(id, |tab| tab.is_pinned = !is_pinned, cx);
            };
            menu.item(item(pin, Rc::new(set_pin)))
                .item(item(tr!("Rename…"), Rc::new(move |output, window, cx| output.rename(id, window, cx))))
                .separator()
                .item(item(tr!("Close"), Rc::new(move |output, window, cx| output.close(vec![id], window, cx))))
                .item(
                    item(
                        tr!("Close Others"),
                        Rc::new(move |output, window, cx| output.close(others.clone(), window, cx)),
                    )
                    .disabled(!has_others),
                )
                .item(
                    item(tr!("Close All"), Rc::new(move |output, window, cx| output.close(all.clone(), window, cx)))
                        .disabled(loose.is_empty()),
                )
        })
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
    speaks(div().id(("log", index)), text.clone())
        .test_support()
        .h(dp(20.))
        .whitespace_nowrap()
        .text_color(color)
        .child(text.clone())
        .context_menu(move |menu, _, _| {
            let (text, output) = (text.clone(), output.clone());
            menu.item(PopupMenuItem::new(tr!("Copy Line")).on_click(move |_, _, cx| {
                clips::copy(text.to_string(), cx);
            }))
            .item(PopupMenuItem::new(tr!("Copy All")).on_click(move |_, _, cx| {
                let Some(output) = output.upgrade() else { return };
                let lines: Vec<&str> = output.read(cx).log.iter().map(|(_, line)| line.as_ref()).collect();
                let text = lines.join("\n");
                clips::copy(text, cx);
            }))
        })
}

impl Render for Output {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let log =
            tab("output".into(), IconName::List, colors.text_muted, tr!("Output").into(), self.shown.is_none(), cx)
                .on_click(cx.listener(|output, _, _, cx| output.show(None, cx)));
        let panes: Vec<_> = (0..self.tabs.len()).map(|index| self.render_tab(index, cx)).collect();
        let tabs = toolbar(cx).id("results").overflow_x_scroll().child(log).children(panes);
        let frame = div().flex_1().min_h_0();
        let content = match self.shown.and_then(|index| self.tabs.get(index)).map(|tab| &tab.pane) {
            Some(Pane::Result(result)) => frame.child(result.clone()).into_any_element(),
            Some(Pane::Plan(plan)) => frame.child(plan.clone()).into_any_element(),
            None => self.render_log(cx),
        };
        v_flex().size_full().child(tabs).child(content)
    }
}
