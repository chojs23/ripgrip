//! Compares two results of queries, as they were when the user asked for it.

use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, SharedString, Subscription, Window,
    component::{h_flex, tooltip::Tooltip, v_flex},
    div,
    prelude::*,
};
use ripgrip_db::{DataSource, compare_results::ResultComparison};

use crate::{
    action::Action,
    comparison_view::{Between, ComparisonView, comparison_bar},
    language::tr,
    results::rows_label,
    theme::{TEXT, dp, palette},
    widgets::{small_text, spoken, toolbar, toolbar_separator},
};

/// Tells the user which result it is.
pub struct ComparedResult {
    pub name: SharedString,
    /// Its tab and data source.
    pub place: SharedString,
    pub sql: SharedString,
}

pub struct CompareResultsTab {
    /// The data source of the first result.
    pub source: DataSource,
    sides: [ComparedResult; 2],
    view: Entity<ComparisonView>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<Action> for CompareResultsTab {}

impl Focusable for CompareResultsTab {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.view.focus_handle(cx)
    }
}

impl CompareResultsTab {
    pub fn new(
        source: DataSource,
        sides: [ComparedResult; 2],
        comparison: ResultComparison,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = sides[0].name.clone();
        let view = cx.new(|cx| ComparisonView::new(Between::Results, comparison, source.engine, name, window, cx));
        let subscriptions = [
            cx.subscribe(&view, |_, _, action: &Action, cx| cx.emit(action.clone())),
            cx.observe(&view, |_, _, cx| cx.notify()),
        ];
        Self { source, sides, view, _subscriptions: subscriptions }
    }

    pub fn title(&self) -> String {
        tr!("{name} Data Compare", name = self.sides[0].name)
    }

    fn sides(&self, cx: &App) -> Div {
        let muted = palette(cx).text_muted;
        let results = self.view.read(cx).comparison().results();
        let side = |label: &'static str, index: usize| {
            let ComparedResult { name, place, sql } = &self.sides[index];
            let note = format!("{place} · {}", rows_label(results[index]));
            let sql = sql.clone();
            let name = spoken(name.clone())
                .text_size(TEXT)
                .whitespace_nowrap()
                .tooltip(move |window, cx| Tooltip::new(sql.clone()).max_w(dp(480.)).build(window, cx));
            h_flex().gap(dp(8.)).child(small_text(label, muted)).child(name).child(small_text(note, muted))
        };
        let (first, second) = (side(tr!("First"), 0), side(tr!("Second"), 1));
        toolbar(cx).px(dp(12.)).gap(dp(8.)).child(first).child(toolbar_separator(cx)).child(second)
    }
}

impl Render for CompareResultsTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .child(self.sides(cx))
            .child(div().flex_1().min_h_0().w_full().child(self.view.clone()))
            .child(comparison_bar(&self.view, [], window, cx))
    }
}
