//! Marks the lines that have a bookmark. The marks move with their lines while the user edits.

use std::ops::Range;

use gpui_kit::{
    App, Context, SharedString,
    component::input::{GutterDecoration, RopeExt as _},
};
use ripgrip_db::MarkedLine;

use super::SqlEditor;
use crate::theme::palette;

impl SqlEditor {
    pub fn marked_lines(&self, cx: &App) -> Vec<MarkedLine> {
        let text = self.state.read(cx).text();
        let lines = self.marks.get_ranges(cx).into_iter().map(|range| text.offset_to_point(range.start).row);
        lines.map(|line| self.line(line, cx)).collect()
    }

    pub fn line_at_caret(&self, cx: &App) -> MarkedLine {
        let text = self.state.read(cx).text();
        self.line(text.offset_to_point(self.caret(cx)).row, cx)
    }

    fn line(&self, number: usize, cx: &App) -> MarkedLine {
        let text = self.state.read(cx).text();
        MarkedLine::new(number, &text.slice(self.line_range(number, cx)).to_string())
    }

    pub(super) fn line_range(&self, number: usize, cx: &App) -> Range<usize> {
        let text = self.state.read(cx).text();
        text.line_start_offset(number)..text.line_end_offset(number)
    }

    /// Marks these lines and no others.
    pub fn mark_lines(&mut self, lines: &[MarkedLine], cx: &mut Context<Self>) {
        if self.marked_lines(cx) == lines {
            return;
        }
        let text = SharedString::from(self.text(cx));
        self.mark(lines.iter().map(|line| line.find_in(&text)).collect(), cx);
    }

    fn mark(&self, lines: Vec<usize>, cx: &mut Context<Self>) {
        let color = palette(cx).accent;
        let mark = |line| GutterDecoration::new(self.line_range(line, cx)).with_color(color);
        let marks = lines.into_iter().map(mark).collect();
        self.marks.set(marks, cx);
    }

    /// A line that was split has two marked parts now, and only the first keeps its mark.
    pub(super) fn follow_marks(&self, cx: &mut Context<Self>) {
        let lines = self.marked_lines(cx);
        if !lines.is_empty() {
            self.mark(lines.into_iter().map(|line| line.number).collect(), cx);
        }
    }

    pub fn go_to_line(&mut self, line: &MarkedLine, cx: &mut Context<Self>) {
        let start = self.line_range(line.find_in(&self.text(cx)), cx).start;
        self.jump(start, cx);
    }
}
