//! Two texts side by side, with what differs between them.

use std::{collections::BTreeSet, ops::Range, sync::Arc};

use gpui_kit::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, HighlightStyle, Hsla, Pixels, Role, ScrollEvent,
    ScrollStrategy, SharedString, StyledText, Task, UniformListScrollHandle, Window, actions,
    assets::IconName,
    base::TestSupportExt as _,
    combine_highlights,
    component::{ActiveTheme as _, Icon, h_flex, scroll::ScrollableElement as _, v_flex},
    div,
    prelude::{FluentBuilder as _, *},
    px, uniform_list,
};
use ripgrip_db::text_diff::TextDiff;
use ripgrip_sql::{Dialect, Edit};

use crate::{
    editor::runs,
    keys::bind,
    language::{counted, tr},
    theme::{TEXT, code_font, code_glyph, code_row_height, code_text, dp, palette},
    widgets::{icon_button, small_text, spinner, spoken},
};

/// Equal lines that are shown around a difference.
const AROUND: usize = 3;
/// Letters of a line that can be seen at most.
const WIDTH: usize = 1000;

const LEFT: usize = 0;
const RIGHT: usize = 1;

pub const CONTEXT: &str = "DiffView";

actions!(diff_view, [NextDifference, PreviousDifference]);

pub fn bind_keys(cx: &mut App) {
    bind("f7", NextDifference, Some(CONTEXT), cx);
    bind("shift-f7", PreviousDifference, Some(CONTEXT), cx);
}

/// The change to the right text that gives it some lines of the left one.
pub struct Take(pub Edit);

#[derive(Debug, Clone, PartialEq)]
enum Row {
    /// The positions of the lines, and of the part with a difference that they are in.
    Lines { sides: [Option<usize>; 2], part: Option<usize> },
    /// Equal lines that are left out. `place` tells them apart from others.
    Hidden { place: usize, count: usize },
}

pub type Runs = Vec<(Range<usize>, Option<&'static str>)>;

/// The first letters of a line, with the colours of the SQL and a mark on some of its words.
pub fn code_line(
    text: &str,
    whole: Range<usize>,
    runs: &Runs,
    words: &[Range<usize>],
    mark: Hsla,
    cx: &App,
) -> StyledText {
    let all = &text[whole.clone()];
    let end = whole.start + all.char_indices().nth(WIDTH).map_or(all.len(), |(end, _)| end);
    let place = whole.start..end;
    // Both lists are sorted, and only what is in this line matters.
    let inside = move |range: &Range<usize>| {
        let (start, end) = (range.start.max(place.start), range.end.min(place.end));
        (start < end).then(|| start - place.start..end - place.start)
    };
    let theme = &cx.theme().highlight_theme;
    let first = runs.partition_point(|(run, _)| run.end <= whole.start);
    let runs = runs[first..].iter().take_while(|(run, _)| run.start < end);
    let runs = runs.filter_map(|(run, name)| Some((inside(run)?, theme.style((*name)?)?)));
    let first = words.partition_point(|word| word.end <= whole.start);
    let words = words[first..].iter().take_while(|word| word.start < end).filter_map(&inside);
    let words = words.map(|word| (word, HighlightStyle { background_color: Some(mark), ..Default::default() }));
    let styles: Vec<_> = combine_highlights(runs, words).collect();
    StyledText::new(text[whole.start..end].to_owned()).with_highlights(styles)
}

/// All that takes time to find out.
#[derive(Default)]
struct Compared {
    texts: [String; 2],
    diff: TextDiff,
    runs: [Runs; 2],
    /// The letters of the longest line.
    width: usize,
}

pub struct DiffView {
    names: [SharedString; 2],
    /// Whether the right text can change.
    pub can_take: bool,
    compared: Option<Arc<Compared>>,
    rows: Vec<Row>,
    /// Equal lines that the user wants to see.
    opened: BTreeSet<usize>,
    current: usize,
    scroll: UniformListScrollHandle,
    /// How far both texts are moved to the left.
    shift: Pixels,
    focus: FocusHandle,
    comparing: Task<()>,
}

impl EventEmitter<Take> for DiffView {}

impl Focusable for DiffView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl DiffView {
    pub fn new(names: [SharedString; 2], cx: &mut Context<Self>) -> Self {
        Self {
            names,
            can_take: false,
            compared: None,
            rows: Vec::new(),
            opened: BTreeSet::new(),
            current: 0,
            scroll: UniformListScrollHandle::new(),
            shift: px(0.),
            focus: cx.focus_handle(),
            comparing: Task::ready(()),
        }
    }

    pub fn set_names(&mut self, names: [SharedString; 2]) {
        self.names = names;
    }

    /// Goes to the first difference, or stays where the user has just taken one.
    /// Without a dialect, the texts are no SQL.
    pub fn compare(&mut self, texts: [String; 2], dialect: Option<Dialect>, stays: bool, cx: &mut Context<Self>) {
        let work = cx.background_spawn(async move {
            let diff = TextDiff::new(texts.each_ref().map(String::as_str));
            let runs = texts.each_ref().map(|text| dialect.map(|dialect| runs(text, dialect)).unwrap_or_default());
            let lines = texts.iter().zip(&diff.lines);
            let width = lines.flat_map(|(text, lines)| lines.iter().map(|line| text[line.clone()].chars().count()));
            let width = width.max().unwrap_or(0);
            Compared { diff, runs, width, texts }
        });
        self.comparing = cx.spawn(async move |view, cx| {
            let compared = work.await;
            let _ = view.update(cx, |view, cx| {
                view.compared = Some(Arc::new(compared));
                if !stays {
                    (view.current, view.shift) = (0, px(0.));
                }
                view.opened.clear();
                view.rebuild();
                view.show_part(view.current.min(view.count().saturating_sub(1)), cx);
            });
        });
    }

    fn count(&self) -> usize {
        self.compared.as_ref().map_or(0, |compared| compared.diff.parts.len())
    }

    fn rebuild(&mut self) {
        let Some(compared) = self.compared.clone() else { return };
        let TextDiff { lines, parts, .. } = &compared.diff;
        let ends = [lines[LEFT].len(), lines[RIGHT].len()];
        let (mut rows, mut at) = (Vec::new(), [0, 0]);
        for part in 0..=parts.len() {
            let [left, right] = parts.get(part).cloned().unwrap_or(ends.map(|end| end..end));
            let equal = left.start - at[LEFT];
            // The first lines have nothing above them, and the last ones nothing below.
            let above = if part == 0 { 0 } else { AROUND };
            let below = if part == parts.len() { 0 } else { AROUND };
            let hidden = equal.saturating_sub(above + below);
            // One line takes no more room than the note on it.
            let hides = hidden > 1 && !parts.is_empty() && !self.opened.contains(&part);
            for line in 0..equal {
                match hides && (above..above + hidden).contains(&line) {
                    true if line == above => rows.push(Row::Hidden { place: part, count: hidden }),
                    true => {}
                    false => rows.push(Row::Lines { sides: at.map(|start| Some(start + line)), part: None }),
                }
            }
            for line in 0..left.len().max(right.len()) {
                let sides = [&left, &right].map(|side| (line < side.len()).then(|| side.start + line));
                rows.push(Row::Lines { sides, part: Some(part) });
            }
            at = [left.end, right.end];
        }
        self.rows = rows;
    }

    fn show_part(&mut self, part: usize, cx: &mut Context<Self>) {
        self.current = part;
        let is_part = |row: &Row| matches!(row, Row::Lines { part: Some(one), .. } if *one == part);
        if let Some(row) = self.rows.iter().position(is_part) {
            self.scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
        cx.notify();
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let last = self.count().saturating_sub(1);
        self.show_part(if forward { (self.current + 1).min(last) } else { self.current.saturating_sub(1) }, cx);
    }

    fn take(&mut self, part: usize, cx: &mut Context<Self>) {
        if let Some(compared) = &self.compared {
            self.current = part;
            cx.emit(Take(compared.diff.take(part, compared.texts.each_ref().map(String::as_str))));
        }
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let across = event.delta.pixel_delta(code_row_height(cx)).x;
        let width = self.compared.as_ref().map_or(0, |compared| compared.width.min(WIDTH));
        let shift = (self.shift - across).clamp(px(0.), code_glyph(cx) * width.saturating_sub(10) as f32);
        if shift != self.shift {
            self.shift = shift;
            cx.notify();
        }
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn row(&self, index: usize, compared: &Compared, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let line = h_flex().w_full().h(code_row_height(cx));
        match &self.rows[index] {
            Row::Hidden { place, count } => {
                let (place, label) = (*place, SharedString::from(counted(*count, "equal line")));
                let open = cx.listener(move |view, _, _, cx| {
                    view.opened.insert(place);
                    view.rebuild();
                    cx.notify();
                });
                line.id(("hidden", place))
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .test_support()
                    .justify_center()
                    .bg(colors.hover)
                    .text_color(colors.text_muted)
                    .cursor_pointer()
                    .on_click(open)
                    .child(label)
                    .into_any_element()
            }
            Row::Lines { sides, part } => {
                let is_first =
                    index == 0 || !matches!(&self.rows[index - 1], Row::Lines { part: before, .. } if before == part);
                let taken = part.filter(|_| is_first && self.can_take);
                let [left, right] = [LEFT, RIGHT].map(|side| self.side(side, *sides, part.is_some(), compared, cx));
                let is_current = part.is_some_and(|part| part == self.current);
                let middle = div()
                    .w(dp(24.))
                    .h_full()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(is_current, |middle| middle.bg(colors.selected))
                    .children(taken.map(|part| {
                        div()
                            .id(("take", part))
                            .role(Role::Button)
                            .aria_label(tr!("Take Left Lines"))
                            .test_support()
                            .cursor_pointer()
                            .on_click(cx.listener(move |view, _, _, cx| view.take(part, cx)))
                            .child(Icon::new(IconName::ChevronsRight).size(dp(14.)).text_color(colors.text))
                    }));
                line.child(left).child(middle).child(right).into_any_element()
            }
        }
    }

    fn side(
        &self,
        side: usize,
        sides: [Option<usize>; 2],
        differs: bool,
        compared: &Compared,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let color = match (differs, sides) {
            (false, _) => None,
            (true, [Some(_), Some(_)]) => Some(colors.modified),
            (true, [Some(_), None]) => Some(colors.deleted),
            (true, _) => Some(colors.inserted),
        };
        let digits = compared.diff.lines[side].len().to_string().len().max(2);
        let cell = h_flex().flex_1().min_w_0().h_full().overflow_hidden();
        let Some(line) = sides[side] else { return cell.bg(colors.hover) };
        let number = div()
            .w(code_glyph(cx) * (digits + 2) as f32)
            .flex_none()
            .pr(code_glyph(cx))
            .text_right()
            .text_color(colors.line_number)
            .child((line + 1).to_string());
        // Words stand out from a line that differs less than they do.
        let base = color.map(|color| if sides.iter().all(Option::is_some) { color.opacity(0.45) } else { color });
        let (place, words) = (compared.diff.lines[side][line].clone(), &compared.diff.words[side]);
        let mark = color.unwrap_or_default();
        let text = code_line(&compared.texts[side], place, &compared.runs[side], words, mark, cx);
        let text = div().flex_1().min_w_0().h_full().overflow_hidden().child(div().ml(-self.shift).child(text));
        cell.when_some(base, |cell, color| cell.bg(color)).child(number).child(text)
    }

    fn bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let count = self.count();
        let state = match &self.compared {
            None => spinner(cx).into_any_element(),
            Some(_) if count == 0 => small_text(tr!("Both texts are the same"), colors.text_muted).into_any_element(),
            Some(_) => small_text(counted(count, "difference"), colors.text_muted).into_any_element(),
        };
        let button = |icon, label, enabled, forward| {
            let step = cx.listener(move |view: &mut Self, _, _, cx| view.step(forward, cx));
            icon_button(icon, label, enabled, cx).on_click(step)
        };
        let previous = button(IconName::ArrowUp, tr!("Previous Difference"), self.current > 0, false);
        let next = button(IconName::ArrowDown, tr!("Next Difference"), self.current + 1 < count, true);
        h_flex().h(dp(30.)).gap(dp(4.)).child(previous).child(next).child(state)
    }

    fn names(&self, cx: &App) -> impl IntoElement + use<> {
        let [left, right] = self
            .names
            .clone()
            .map(|name| div().flex_1().min_w_0().truncate().px(dp(8.)).py(dp(4.)).child(spoken(name)));
        let colors = palette(cx);
        let line = h_flex().w_full().text_color(colors.text_muted).border_b_1().border_color(colors.border);
        line.child(left).child(div().w(dp(24.)).flex_none()).child(right)
    }
}

impl Render for DiffView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let rows = cx.processor(|view, range: Range<usize>, _, cx| {
            let Some(compared) = view.compared.clone() else { return Vec::new() };
            range.map(|index| view.row(index, &compared, cx)).collect::<Vec<_>>()
        });
        let list = uniform_list("differences", self.rows.len(), rows).track_scroll(&self.scroll).size_full();
        let list = div()
            .flex_1()
            .min_h_0()
            .font_family(code_font(cx))
            .text_size(code_text(cx))
            .text_color(colors.code)
            .whitespace_nowrap()
            .on_scroll(cx.listener(Self::on_scroll))
            .child(list)
            .vertical_scrollbar(&self.scroll);
        let texts = v_flex()
            .flex_1()
            .min_h_0()
            .rounded(dp(6.))
            .overflow_hidden()
            .bg(colors.surface)
            .child(self.names(cx))
            .child(list);
        v_flex()
            .size_full()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|view, _: &NextDifference, _, cx| view.step(true, cx)))
            .on_action(cx.listener(|view, _: &PreviousDifference, _, cx| view.step(false, cx)))
            .text_size(TEXT)
            .child(self.bar(cx))
            .child(texts)
    }
}
