//! Shows how the database runs a statement: its steps as a tree, with the expensive
//! ones marked.

use gpui_kit::{
    AnyElement, App, Context, Div, Hsla, Length, Role, SharedString, UniformListScrollHandle, Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{h_flex, scroll::ScrollableElement as _, tooltip::Tooltip, v_flex},
    div,
    prelude::{FluentBuilder as _, *},
    relative, uniform_list,
};
use ripgrip_db::{Plan, Step};

use crate::{
    clips,
    language::tr,
    theme::{ROW_HEIGHT, SMALL_TEXT, code_font, code_row_height, code_text, dp, palette},
    widgets::{icon_button, small_text, toolbar, with_help},
};

const INDENT: f32 = 18.;
const NUMBER_WIDTH: f32 = 84.;
/// A step with this much of the whole work is worth a look.
const EXPENSIVE: f64 = 0.3;

/// A number that a server may know about each step.
type Number = (&'static str, fn(&Step) -> Option<f64>);

fn numbers() -> [Number; 5] {
    [
        (tr!("Rows"), |step| step.rows),
        (tr!("Cost"), |step| step.cost),
        (tr!("Actual rows"), |step| step.actual.and_then(|actual| actual.rows)),
        (tr!("Loops"), |step| step.actual.and_then(|actual| actual.loops)),
        (tr!("Time, ms"), |step| step.actual.map(|actual| actual.milliseconds)),
    ]
}

pub struct PlanView {
    plan: Plan,
    /// Those that this server knows. SQLite has none.
    numbers: Vec<Number>,
    /// Empty without a cost or time to compare.
    shares: Vec<f64>,
    scroll: UniformListScrollHandle,
}

impl PlanView {
    pub fn new(plan: Plan) -> Self {
        let known = |(_, number): &Number| plan.steps.iter().any(|step| number(step).is_some());
        let shares = Some(plan.shares()).filter(|shares| shares.iter().any(|share| *share > 0.));
        Self {
            numbers: numbers().into_iter().filter(known).collect(),
            shares: shares.unwrap_or_default(),
            plan,
            scroll: UniformListScrollHandle::new(),
        }
    }

    fn header(&self, cx: &App) -> Div {
        let colors = palette(cx);
        row(ROW_HEIGHT.into(), tr!("Operation"), self.numbers.iter().map(|(name, _)| (*name).into()))
            .when(!self.shares.is_empty(), |row| row.child(share_column().child(tr!("Share"))))
            .border_b_1()
            .border_color(colors.border)
            .text_size(SMALL_TEXT)
            .text_color(colors.text_muted)
    }

    fn step(&self, index: usize, cx: &App) -> AnyElement {
        let colors = palette(cx);
        let step = &self.plan.steps[index];
        let share = self.shares.get(index).map(|&share| {
            let tint = if share >= EXPENSIVE { colors.warning } else { colors.link };
            let percent = format!("{:.0}%", share * 100.);
            share_column().when(share > 0., |column| column.child(bar(share, tint, colors.hover)).child(percent))
        });
        let details = SharedString::from(step.details.clone());
        let operation = h_flex()
            .size_full()
            .children((0..step.depth).map(|_| indent_guide(colors.border)))
            .child(div().flex_none().child(step.operation.clone()))
            .child(div().min_w_0().truncate().pl(dp(10.)).text_color(colors.text_muted).child(details.clone()));
        let numbers = self.numbers.iter().map(|(_, number)| number(step).map(short).unwrap_or_default().into());
        row(code_row_height(cx).into(), operation, numbers)
            .children(share)
            .id(("step", index))
            .role(Role::ListItem)
            .aria_label(format!("{} {}", step.operation, step.details))
            .test_support()
            .hover(|style| style.bg(colors.hover))
            .when(!details.is_empty(), |row| {
                row.tooltip(move |window, cx| Tooltip::new(details.clone()).build(window, cx))
            })
            .into_any_element()
    }
}

/// One line of the table. The numbers keep their width, the operation gets the rest.
fn row(height: Length, operation: impl IntoElement, numbers: impl Iterator<Item = SharedString>) -> Div {
    let number = |number| div().w(dp(NUMBER_WIDTH)).flex_none().text_right().child(number);
    h_flex()
        .w_full()
        .h(height)
        .flex_none()
        .px(dp(12.))
        .gap(dp(12.))
        .child(div().flex_1().min_w_0().h_full().flex().items_center().overflow_hidden().child(operation))
        .children(numbers.map(number))
}

/// A thin line for each level, so that the eye finds the parent of a step.
fn indent_guide(color: Hsla) -> Div {
    div().w(dp(INDENT)).h_full().flex_none().child(div().ml(dp(5.)).w(dp(1.)).h_full().bg(color))
}

fn share_column() -> Div {
    h_flex().w(dp(110.)).flex_none().gap(dp(8.)).text_size(SMALL_TEXT)
}

fn bar(share: f64, color: Hsla, track: Hsla) -> Div {
    let filled = div().h_full().w(relative(share as f32)).rounded(dp(2.)).bg(color);
    div().w(dp(64.)).h(dp(6.)).flex_none().rounded(dp(2.)).bg(track).child(filled)
}

/// At most two decimals, and none for large numbers.
fn short(number: f64) -> String {
    let text = if number.abs() >= 1000. { format!("{number:.0}") } else { format!("{number:.2}") };
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_owned() } else { text }
}

impl Render for PlanView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let summary = match self.plan.steps.first().and_then(|step| step.actual) {
            Some(actual) => tr!("Measured: {time} ms", time = short(actual.milliseconds)),
            None => tr!("Estimated").into(),
        };
        let copy = icon_button(IconName::Copy, tr!("Copy Plan"), true, cx).on_click(cx.listener(|view, _, _, cx| {
            clips::copy(view.plan.text.clone(), cx);
        }));
        let summary = small_text(summary, colors.text_muted);
        let summary = match self.plan.steps.first().is_some_and(|step| step.actual.is_some()) {
            true => with_help(summary, tr!("Changes were rolled back"), cx),
            false => div().child(summary),
        };
        let bar = toolbar(cx).pl(dp(12.)).child(summary).child(div().flex_1()).child(copy);
        let steps = cx.processor(|view, range: std::ops::Range<usize>, _, cx| {
            range.map(|index| view.step(index, cx)).collect::<Vec<_>>()
        });
        let list = uniform_list("plan", self.plan.steps.len(), steps).track_scroll(&self.scroll).size_full();
        let list = div().flex_1().min_h_0().font_family(code_font(cx)).text_size(code_text(cx)).child(list);
        v_flex().size_full().child(bar).child(self.header(cx)).child(list.vertical_scrollbar(&self.scroll))
    }
}
