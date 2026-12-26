//! A line for each name, with its bars. Columns with different values are next to each other.

use std::{ops::Range, rc::Rc};

use gpui_kit::{
    AnyElement, App, Div, Rems, Role, SharedString, UniformListScrollHandle,
    base::TestSupportExt as _,
    component::{h_flex, tooltip::Tooltip, v_flex},
    div,
    prelude::*,
    relative, uniform_list,
};
use ripgrip_db::chart::{Chart, Panel, number_label};
use unicode_width::UnicodeWidthStr as _;

use super::color_of;
use crate::{
    language::tr,
    theme::{SMALL_TEXT, dp, palette},
    widgets::small_text,
};

pub const BAR_HEIGHT: f32 = 16.;
pub const BAR_GAP: f32 = 2.;
const LINE_GAP: f32 = 10.;
/// The width of an average letter of [`SMALL_TEXT`].
const LETTER: Rems = dp(7.);
/// Longer names are cut.
const MAX_LETTERS: usize = 32;
/// The place for the value after the longest bar.
const VALUE_WIDTH: Rems = dp(84.);

/// The height of a name with all of its bars.
pub fn line_height(chart: &Chart) -> f32 {
    let bars = chart.panels.iter().map(|panel| panel.series.len()).max().unwrap_or(1) as f32;
    BAR_HEIGHT * bars + BAR_GAP * (bars - 1.) + LINE_GAP
}

pub fn list(chart: &Rc<Chart>, legend: Option<Div>, scroll: &UniformListScrollHandle, cx: &App) -> Div {
    let colors = palette(cx);
    let letters = chart.places.iter().map(|place| place.label.width()).max().unwrap_or(0).clamp(4, MAX_LETTERS);
    let name_width = LETTER * letters as f32;
    let titles = chart.panels.iter().map(|panel| {
        let title = small_text(panel.title.clone(), colors.text);
        div().flex_1().min_w_0().truncate().child(title)
    });
    let indented = |row: Div| row.flex_none().px(dp(12.)).gap(dp(12.)).child(div().w(name_width).flex_none());
    let titles = indented(h_flex()).pt(dp(8.)).pb(dp(4.)).children(titles);
    let legend = legend.map(|legend| indented(h_flex()).pb(dp(4.)).child(legend.flex_1().min_w_0()));
    let rows = chart.clone();
    let rows = uniform_list("bars", chart.places.len(), move |places: Range<usize>, _, cx| {
        places.map(|place| line(&rows, place, name_width, cx)).collect()
    });
    v_flex()
        .flex_1()
        .min_h_0()
        .w_full()
        .text_size(SMALL_TEXT)
        .child(titles)
        .children(legend)
        .child(rows.track_scroll(scroll).flex_1().min_h_0().w_full())
}

fn line(chart: &Chart, place: usize, name_width: Rems, cx: &App) -> AnyElement {
    let colors = palette(cx);
    let name = SharedString::from(&chart.places[place].label);
    let values = chart.panels.iter().flat_map(|panel| &panel.series).map(|series| series.values[place]);
    let values: Vec<String> = values.map(|value| value.map_or_else(|| tr!("none").into(), number_label)).collect();
    let is_cut = name.width() > MAX_LETTERS;
    let full_name = name.clone();
    let label = div().id("name").w(name_width).flex_none().text_right().truncate().text_color(colors.text_muted);
    let label =
        label.when(is_cut, |label| label.tooltip(move |window, cx| Tooltip::new(full_name.clone()).build(window, cx)));
    h_flex()
        .id(("bars", place))
        .role(Role::ListItem)
        .aria_label(format!("{name}: {}", values.join(", ")))
        .test_support()
        .w_full()
        .h(dp(line_height(chart)))
        .px(dp(12.))
        .gap(dp(12.))
        .hover(|style| style.bg(colors.hover))
        .child(label.child(name))
        .children(chart.panels.iter().map(|panel| bars(panel, place, cx)))
        .into_any_element()
}

/// The bars of all series at one place. They start at zero, which is not at the left if there
/// are negative values.
fn bars(panel: &Panel, place: usize, cx: &App) -> Div {
    let colors = palette(cx);
    let (low, high) = panel.range();
    let (low, high) = (low.min(0.), high.max(0.));
    let share = |part: f64, whole: f64| if whole > 0. { (part / whole) as f32 } else { 0. };
    let side = |is_negative: bool| {
        let longest = if is_negative { -low } else { high };
        let bars = panel.series.iter().map(|series| {
            let bar = h_flex().h(dp(BAR_HEIGHT)).gap(dp(6.)).when(is_negative, |bar| bar.flex_row_reverse());
            let Some(value) = series.values[place].filter(|value| (*value < 0.) == is_negative) else { return bar };
            let length = relative(share(value.abs(), longest));
            let shape = div().flex_none().h_full().w(length).min_w(dp(1.)).bg(color_of(series, &colors));
            let shape = if is_negative { shape.rounded_l(dp(4.)) } else { shape.rounded_r(dp(4.)) };
            bar.child(shape).child(div().flex_none().text_color(colors.text).child(number_label(value)))
        });
        v_flex().h_full().justify_center().gap(dp(BAR_GAP)).children(bars)
    };
    h_flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .pr(VALUE_WIDTH)
        .when(low < 0., |area| area.pl(VALUE_WIDTH).child(side(true).flex_none().w(relative(share(-low, high - low)))))
        .child(side(false).flex_1().border_l_1().border_color(colors.control_edge))
}
