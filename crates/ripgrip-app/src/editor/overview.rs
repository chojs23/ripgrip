//! What the editor tells about the whole text at its right edge: how many problems there are, and where.

use gpui_kit::{
    AnyElement, Context, Hsla, Pixels, Role,
    assets::IconName,
    base::TestSupportExt as _,
    component::{Icon, h_flex, tooltip::Tooltip},
    div,
    prelude::*,
    px,
};

use super::{SqlEditor, problems::Level};
use crate::{
    app::ShowProblems,
    language::tr,
    theme::{SMALL_TEXT, dp, palette},
    widgets::small_button,
};

/// Lines that are closer together than this share a mark.
const CLOSE: Pixels = px(3.);
/// How high the part of a mark is that takes clicks.
const HIGH: Pixels = px(8.);
/// What the library leaves free above the first line.
const PADDING: Pixels = px(8.);

impl SqlEditor {
    /// The number of problems of each kind, with buttons that go from one to the next.
    pub(super) fn problem_counts(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.is_small || self.problems.lines.is_empty() {
            return None;
        }
        let colors = palette(cx);
        let counts = Level::ALL.into_iter().zip(self.problems.counts).filter(|(_, count)| *count > 0);
        let counts = counts.map(|(level, count)| {
            let (icon, tint) = level.look(&colors);
            h_flex().gap(dp(3.)).child(Icon::new(icon).size(dp(13.)).text_color(tint)).child(count.to_string())
        });
        let step = |icon, label: &str, forward| {
            small_button(
                icon,
                label.to_owned(),
                cx,
                cx.listener(move |editor, _, _, cx| editor.go_to_problem(forward, cx)),
            )
        };
        let all = h_flex()
            .id("problems")
            .role(Role::Button)
            .aria_label(tr!("Problems"))
            .test_support()
            .gap(dp(8.))
            .cursor_pointer()
            .tooltip(|window, cx| Tooltip::new(tr!("Problems")).build(window, cx))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(ShowProblems), cx))
            .children(counts);
        let bar = h_flex()
            .absolute()
            .top(dp(4.))
            .right(dp(20.))
            .px(dp(6.))
            .h(dp(20.))
            .gap(dp(4.))
            .rounded(dp(5.))
            .occlude()
            // The text goes on below it.
            .bg(colors.surface.opacity(0.9))
            .text_size(SMALL_TEXT)
            .text_color(colors.text_muted)
            .child(all)
            .child(div().id("previous").child(step(IconName::ChevronUp, tr!("Previous Problem"), false)))
            .child(div().id("next").child(step(IconName::ChevronDown, tr!("Next Problem"), true)));
        Some(bar.into_any_element())
    }

    /// Marks beside the scrollbar, where the problems and the usages of the name at the caret are.
    pub(super) fn overview(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let state = self.state.read(cx);
        let Some(line_height) = state.line_height().filter(|_| !self.is_small) else { return Vec::new() };
        let (map, area) = (state.display_map(), state.input_bounds());
        let rows = map.display_row_count().max(1);
        // Without anything to scroll, each mark is beside its line.
        let row_height = line_height.min((area.size.height - PADDING * 2.) / rows as f32);
        let colors = palette(cx);
        let usages = self.used_lines.iter().map(|(line, start)| (*line, *start, None));
        let problems = self.problems.lines.iter().map(|(line, start, level)| (*line, *start, Some(*level)));
        let mut marks: Vec<(Pixels, usize, Option<Level>, Hsla)> = problems
            .chain(usages)
            .map(|(line, start, level)| {
                let row = map.buffer_line_to_display_row(line) as f32;
                let color = level.map_or(colors.text_muted.opacity(0.6), |level| level.look(&colors).1);
                (row_height * (row + 0.5), start, level, color)
            })
            .collect();
        // The worst one comes first, and those too close to it have no room.
        marks.sort_by(|one, other| {
            let rank = |level: Option<Level>| level.map_or(Level::ALL.len(), |level| level as usize);
            (one.0 / CLOSE).floor().total_cmp(&(other.0 / CLOSE).floor()).then(rank(one.2).cmp(&rank(other.2)))
        });
        marks.dedup_by_key(|mark| (mark.0 / CLOSE).floor() as usize);
        let mark = |(index, (y, start, _, color)): (usize, (Pixels, usize, Option<Level>, Hsla))| {
            h_flex()
                .id(("mark", index))
                .absolute()
                .right_0()
                .top(PADDING + y - HIGH / 2.)
                .w(dp(10.))
                .h(HIGH)
                .cursor_pointer()
                .on_click(cx.listener(move |editor, _, _, cx| editor.jump(start, cx)))
                .child(div().w_full().h(px(2.)).bg(color))
                .into_any_element()
        };
        marks.into_iter().enumerate().map(mark).collect()
    }
}
