//! Lists of places in the tab in front, each a click away: what the tab is made of, and what is
//! wrong with it.

use std::ops::Range;

use gpui_kit::{
    AnyElement, App, Context, EntityId, EventEmitter, FocusHandle, Focusable, Hsla, Role, ScrollStrategy, SharedString,
    Subscription, UniformListScrollHandle, Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        ActiveTheme as _,
        scroll::{ScrollableElement as _, ScrollbarAxis},
        tooltip::Tooltip,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    uniform_list,
};
use ripgrip_db::{Panel, Table};

use crate::{
    action::Action,
    app::tab::Tab,
    editor::Finding,
    explorer::{column_look, foreign_key_detail, foreign_key_icon, index_detail},
    keys::bind,
    language::tr,
    panel::{panel_bar, title},
    theme::{Palette, TEXT, dp, palette},
    widgets::{TreeRow, tree_list, tree_row},
};

const CONTEXT: &str = "Outline";

#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = outline, no_json)]
enum Key {
    Previous,
    Next,
    Open,
}

pub fn bind_keys(cx: &mut App) {
    bind("up", Key::Previous, Some(CONTEXT), cx);
    bind("down", Key::Next, Some(CONTEXT), cx);
    bind("enter", Key::Open, Some(CONTEXT), cx);
}

struct Line {
    icon: IconName,
    tint: Hsla,
    label: SharedString,
    detail: SharedString,
    place: Place,
}

enum Place {
    /// In the text of the tab.
    Text(usize),
    /// In its table.
    Column(String),
}

pub struct Outline {
    panel: Panel,
    tab: Option<Tab>,
    lines: Vec<Line>,
    /// What the lines were made from: the text with its version, and the theme.
    seen: Option<(EntityId, usize, bool)>,
    selected: usize,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    changes: Vec<Subscription>,
}

impl EventEmitter<Action> for Outline {}

impl Focusable for Outline {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Outline {
    /// `panel` is the structure or the problems.
    pub fn new(panel: Panel, cx: &mut Context<Self>) -> Self {
        Self {
            panel,
            tab: None,
            lines: Vec::new(),
            seen: None,
            selected: 0,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            changes: Vec::new(),
        }
    }

    /// Is about this tab from now on.
    pub fn follow(&mut self, tab: Option<&Tab>, cx: &mut Context<Self>) {
        if self.tab.as_ref().map(Tab::id) == tab.map(Tab::id) {
            return;
        }
        self.tab = tab.cloned();
        (self.selected, self.seen) = (0, None);
        self.changes = tab.map(|tab| tab.on_change(cx)).unwrap_or_default();
        cx.notify();
    }

    fn update(&mut self, cx: &App) {
        let colors = palette(cx);
        let Some(tab) = &self.tab else { return self.lines.clear() };
        if let (Panel::Structure, Tab::Table(table)) = (self.panel, tab) {
            self.lines = of_table(table.read(cx).info(), &colors);
            return;
        }
        let Some(editor) = tab.editor(cx) else { return self.lines.clear() };
        let (id, editor) = (editor.entity_id(), editor.read(cx));
        // Reading a long script again takes a while, and most changes only move the caret.
        let version = if self.panel == Panel::Problems { editor.problems_version() } else { editor.version() };
        let seen = Some((id, version, cx.theme().is_dark()));
        if self.seen != seen {
            self.seen = seen;
            if self.panel == Panel::Problems {
                self.lines = editor.findings(cx).into_iter().map(|finding| of_finding(finding, &colors)).collect();
                return;
            }
            let statements = editor.statements(cx).into_iter().map(|statement| Line {
                icon: IconName::Code,
                tint: colors.link,
                label: statement.title,
                detail: statement.line.to_string().into(),
                place: Place::Text(statement.start),
            });
            self.lines = statements.collect();
        }
    }

    /// The line of what the caret is in.
    fn at_caret(&self, cx: &App) -> Option<usize> {
        let caret = self.tab.as_ref()?.caret(cx).filter(|_| self.panel == Panel::Structure)?;
        let starts_before = |line: &Line| matches!(line.place, Place::Text(start) if start <= caret);
        self.lines.partition_point(starts_before).checked_sub(1)
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected = index;
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn open(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(line), Some(tab)) = (self.lines.get(index), &self.tab) else { return };
        match &line.place {
            Place::Text(offset) => {
                if let Some(editor) = tab.editor(cx) {
                    let offset = *offset;
                    editor.update(cx, |editor, cx| editor.jump(offset, cx));
                }
                tab.focus(window, cx);
            }
            Place::Column(name) => {
                if let Tab::Table(tab) = tab {
                    tab.update(cx, |tab, cx| tab.go_to_column(name, window, cx));
                }
            }
        }
    }

    fn on_key(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        match key {
            Key::Previous => self.select(self.selected.saturating_sub(1), cx),
            Key::Next => self.select((self.selected + 1).min(self.lines.len().saturating_sub(1)), cx),
            Key::Open => self.open(self.selected, window, cx),
        }
    }

    fn row(&self, index: usize, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let line = &self.lines[index];
        let row = TreeRow {
            index,
            depth: 0,
            open: None,
            icon: line.icon.into(),
            mark: None,
            tint: line.tint,
            label: line.label.clone(),
            found: None,
            badge: None,
            detail: line.detail.clone(),
            is_message: false,
            selected: index == self.selected,
            focused,
        };
        let label = line.label.clone();
        let row = tree_row(row, Box::new(|_, _, _| {}), cx)
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            .on_click(cx.listener(move |outline, _, window, cx| {
                outline.select(index, cx);
                outline.open(index, window, cx);
            }));
        div().w_full().px(dp(6.)).child(row).into_any_element()
    }
}

fn of_table(table: &Table, colors: &Palette) -> Vec<Line> {
    let line = |icon, tint, name: &str, detail: String, column: &str| Line {
        icon,
        tint,
        label: name.to_owned().into(),
        detail: detail.into(),
        place: Place::Column(column.to_owned()),
    };
    let first = |columns: &[String]| columns.first().cloned().unwrap_or_default();
    let columns = table.columns.iter().map(|column| {
        let (icon, tint, detail) = column_look(column, colors);
        line(icon, tint, &column.name, detail, &column.name)
    });
    let keys = table.relations().map(|key| {
        let icon = foreign_key_icon(table, key);
        line(icon, colors.link, &key.name, foreign_key_detail(key), &first(&key.columns))
    });
    let indexes = table
        .indexes
        .iter()
        .map(|index| line(IconName::List, colors.text_muted, &index.name, index_detail(index), &first(&index.columns)));
    columns.chain(keys).chain(indexes).collect()
}

fn of_finding(finding: Finding, colors: &Palette) -> Line {
    let (icon, tint) = match finding.is_hint {
        None => (IconName::CircleX, colors.danger),
        Some(false) => (IconName::TriangleAlert, colors.warning),
        Some(true) => (IconName::Lightbulb, colors.text_muted),
    };
    let (line, column) = finding.at;
    Line {
        icon,
        tint,
        label: finding.message.into(),
        detail: format!("{line}:{column}").into(),
        place: Place::Text(finding.start),
    }
}

impl Render for Outline {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.update(cx);
        let focused = self.focus.is_focused(window);
        // While the user works in the tab, the list goes along.
        if let Some(index) = self.at_caret(cx).filter(|index| !focused && *index != self.selected) {
            self.selected = index;
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        }
        self.selected = self.selected.min(self.lines.len().saturating_sub(1));
        let rows = cx.processor(|outline, range: Range<usize>, window, cx| {
            let focused = outline.focus.is_focused(window);
            range.map(|index| outline.row(index, focused, cx)).collect::<Vec<_>>()
        });
        let has_text = self.tab.as_ref().is_some_and(|tab| tab.editor(cx).is_some());
        let empty = match self.panel {
            Panel::Problems if has_text => tr!("No problems found"),
            _ => tr!("Nothing to show for this tab"),
        };
        let empty = div().p(dp(12.)).text_color(palette(cx).text_faint).child(empty);
        let list = uniform_list("lines", self.lines.len(), rows);
        let lines = self.lines.iter().map(|line| (0, &line.label, &line.detail));
        let list = tree_list(list, lines, &self.scroll, window, cx);
        let list = div()
            .id("outline")
            .role(Role::Tree)
            .aria_label(title(self.panel))
            .test_support()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::on_key))
            .flex_1()
            .min_h_0()
            .pt(dp(4.))
            .map(|area| if self.lines.is_empty() { area.child(empty) } else { area.child(list) })
            .scrollbar(&self.scroll, ScrollbarAxis::Both);
        v_flex().size_full().text_size(TEXT).child(panel_bar(self.panel, [], cx)).child(list)
    }
}
