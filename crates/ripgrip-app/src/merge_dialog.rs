//! Brings two versions of a file together, with the result between them.

use std::{ops::Range, path::PathBuf};

use gpui_kit::{
    AnyElement, App, Context, Entity, FocusHandle, Hsla, Role, ScrollStrategy, SharedString, UniformListScrollHandle,
    Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        Disableable as _, Icon, Sizable as _, WindowExt as _, button::Button, h_flex, scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::*,
    uniform_list,
};
use ripgrip_db::{
    Caller, DbError, Versions,
    text_merge::{LEFT, Line, RIGHT, Row, TextMerge},
};
use ripgrip_sql::Dialect;

use crate::{
    diff_view::{CONTEXT, NextDifference, PreviousDifference, Runs, code_line},
    editor::runs,
    files::SqlFile,
    language::{counted, tr},
    theme::{TEXT, code_font, code_glyph, code_row_height, code_text, dp, palette},
    widgets::{dialog_footer, error_bar, icon_button, plain, small_text, spoken},
};

const HEIGHT: f32 = 560.;

/// What the terminal reads once the result is written.
pub const DONE: &str = "merged";

pub struct MergeDialog {
    names: [SharedString; 3],
    merge: TextMerge,
    runs: [Runs; 3],
    rows: Vec<Row>,
    /// The part that the user is at.
    current: usize,
    file: SqlFile,
    /// Waits until this dialog is gone.
    caller: Option<Caller>,
    error: Option<DbError>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
}

impl MergeDialog {
    /// Both versions are read here, and nothing opens if one of them cannot be.
    pub fn open(
        versions: Versions,
        dialect: Dialect,
        caller: Caller,
        window: &mut Window,
        cx: &mut App,
    ) -> ripgrip_db::Result<()> {
        let Versions { sides: [left, right], base, output } = versions;
        let read = |path: PathBuf| SqlFile::open(path);
        let ((mut file, left), (other, right)) = (read(left)?, read(right)?);
        let base = base.map(|base| read(base).map(|(_, text)| text)).transpose()?;
        let names = [file.name().into(), tr!("Result").into(), other.name().into()];
        // The result is written like the left version.
        file.path = output;
        let title = SharedString::from(tr!("Merge {name}", name = file.name()));

        let merge = TextMerge::new([left, right], base);
        let runs = [0, 1, 2].map(|text| runs(merge.text(text), dialect));
        let rows = merge.rows();
        let dialog = cx.new(|cx| {
            let (focus, scroll) = (cx.focus_handle(), UniformListScrollHandle::new());
            let caller = Some(caller);
            let mut dialog = Self { names, merge, runs, rows, current: 0, file, caller, error: None, focus, scroll };
            let first = (0..dialog.merge.parts.len()).find(|part| dialog.merge.is_open(*part));
            dialog.show(first.unwrap_or_default(), cx);
            dialog
        });
        let focus = dialog.read(cx).focus.clone();
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        window.open_dialog(cx, move |shell, _, cx| {
            let saved = dialog.clone();
            let is_ready = dialog.read(cx).merge.open() == 0;
            let footer = dialog_footer(tr!("Save"), is_ready, move |window, cx| Self::save(&saved, window, cx));
            plain(shell, dp(1240.), cx).title(title.clone()).child(dialog.clone()).footer(footer)
        });
        Ok(())
    }

    fn save(dialog: &Entity<Self>, window: &mut Window, cx: &mut App) {
        let is_done = dialog.update(cx, |dialog, cx| {
            if dialog.merge.open() > 0 {
                return false;
            }
            dialog.error = dialog.file.write(&dialog.merge.merged()).err();
            if let Some(caller) = dialog.caller.take_if(|_| dialog.error.is_none()) {
                caller.answer(DONE);
            }
            cx.notify();
            dialog.error.is_none()
        });
        if is_done {
            window.close_dialog(cx);
        }
    }

    fn show(&mut self, part: usize, cx: &mut Context<Self>) {
        self.current = part;
        if let Some(row) = self.rows.iter().position(|row| row.part == Some(part)) {
            self.scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
        cx.notify();
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let last = self.merge.parts.len().saturating_sub(1);
        self.show(if forward { (self.current + 1).min(last) } else { self.current.saturating_sub(1) }, cx);
    }

    fn change(&mut self, change: impl FnOnce(&mut TextMerge), cx: &mut Context<Self>) {
        change(&mut self.merge);
        self.rows = self.merge.rows();
        cx.notify();
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Row { cells, part } = &self.rows[index];
        let is_first = index == 0 || self.rows[index - 1].part != *part;
        let of_part = part.filter(|_| is_first);
        let [left, result, right] = [0, 1, 2].map(|column| self.cell(column, cells[column], *part, cx));
        let from_left = self.gap(LEFT, *part, of_part, cx);
        let from_right = self.gap(RIGHT, *part, of_part, cx);
        let line = h_flex().w_full().h(code_row_height(cx));
        line.child(left).child(from_left).child(result).child(from_right).child(right).into_any_element()
    }

    fn color(&self, column: usize, part: usize, cx: &App) -> Option<Hsla> {
        let colors = palette(cx);
        let changed = self.merge.parts[part].changed;
        match column {
            _ if self.merge.is_open(part) => Some(colors.danger.opacity(0.22)),
            1 => Some(colors.inserted),
            _ => changed[if column == 0 { LEFT } else { RIGHT }].then_some(colors.modified),
        }
    }

    fn cell(&self, column: usize, line: Option<Line>, part: Option<usize>, cx: &App) -> impl IntoElement + use<> {
        let color = part.and_then(|part| self.color(column, part, cx));
        let cell = h_flex().flex_1().min_w_0().h_full().overflow_hidden().px(code_glyph(cx));
        let cell = cell.when_some(color, |cell, color| cell.bg(color.opacity(if line.is_some() { 1. } else { 0.45 })));
        let text = line.map(|line| {
            let text = line.0;
            code_line(self.merge.text(text), self.merge.place(line), &self.runs[text], &[], Hsla::default(), cx)
        });
        cell.children(text)
    }

    /// The room between two texts, with the button that takes the lines of a side.
    fn gap(
        &self,
        side: usize,
        part: Option<usize>,
        button: Option<usize>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let button = button.filter(|part| self.merge.parts[*part].changed[side]).map(|part| {
            let is_taken = self.merge.has(part, side);
            let (icon, label) = match side {
                LEFT => (IconName::ChevronsRight, tr!("Take Left Lines")),
                _ => (IconName::ChevronsLeft, tr!("Take Right Lines")),
            };
            div()
                .id((label, part))
                .role(Role::Button)
                .aria_label(label)
                .aria_selected(is_taken)
                .test_support()
                .cursor_pointer()
                .on_click(cx.listener(move |dialog, _, _, cx| {
                    dialog.current = part;
                    dialog.change(|merge| merge.toggle(part, side), cx);
                }))
                .child(Icon::new(if is_taken { IconName::Check } else { icon }).size(dp(14.)).text_color(colors.text))
        });
        let is_current = part.is_some_and(|part| part == self.current);
        let gap = h_flex().w(dp(24.)).h_full().flex_none().justify_center();
        gap.when(is_current, |gap| gap.bg(colors.selected)).children(button)
    }

    fn bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (count, open) = (self.merge.parts.len(), self.merge.open());
        let button = |icon, label, enabled, forward| {
            let step = cx.listener(move |dialog: &mut Self, _, _, cx| dialog.step(forward, cx));
            icon_button(icon, label, enabled, cx).on_click(step)
        };
        let previous = button(IconName::ArrowUp, tr!("Previous Difference"), self.current > 0, false);
        let next = button(IconName::ArrowDown, tr!("Next Difference"), self.current + 1 < count, true);
        let state = small_text(counted(open, "open conflict"), palette(cx).text_muted);
        let accept = |label: &'static str, side| {
            let accept = cx.listener(move |dialog: &mut Self, _, _, cx| dialog.change(|merge| merge.accept(side), cx));
            Button::new(label).label(label).small().disabled(open == 0).on_click(accept)
        };
        let bar = h_flex().h(dp(34.)).gap(dp(4.)).child(previous).child(next).child(state).child(div().flex_1());
        bar.child(accept(tr!("Accept Left"), LEFT)).child(accept(tr!("Accept Right"), RIGHT))
    }

    fn names(&self, cx: &App) -> impl IntoElement + use<> {
        let [left, result, right] = self
            .names
            .clone()
            .map(|name| div().flex_1().min_w_0().truncate().px(dp(8.)).py(dp(4.)).child(spoken(name)));
        let colors = palette(cx);
        let gap = || div().w(dp(24.)).flex_none();
        let line = h_flex().w_full().text_color(colors.text_muted).border_b_1().border_color(colors.border);
        line.child(left).child(gap()).child(result).child(gap()).child(right)
    }
}

impl Render for MergeDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let rows = cx.processor(|dialog, range: Range<usize>, _, cx| {
            range.map(|index| dialog.row(index, cx)).collect::<Vec<_>>()
        });
        let list = uniform_list("merge", self.rows.len(), rows).track_scroll(&self.scroll).size_full();
        let list = div()
            .flex_1()
            .min_h_0()
            .font_family(code_font(cx))
            .text_size(code_text(cx))
            .text_color(colors.code)
            .whitespace_nowrap()
            .child(list)
            .vertical_scrollbar(&self.scroll);
        let texts = v_flex().flex_1().min_h_0().rounded(dp(6.)).overflow_hidden().bg(colors.surface);
        v_flex()
            .h(dp(HEIGHT))
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|dialog, _: &NextDifference, _, cx| dialog.step(true, cx)))
            .on_action(cx.listener(|dialog, _: &PreviousDifference, _, cx| dialog.step(false, cx)))
            .text_size(TEXT)
            .children(self.error.as_ref().map(|error| error_bar(error.message.clone(), cx)))
            .child(self.bar(cx))
            .child(texts.child(self.names(cx)).child(list))
    }
}
