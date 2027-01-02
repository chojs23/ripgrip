//! The differences between two results of queries. They are shown as edits of the first one, which nobody can
//! submit, as the rows have no way back to their database.

use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, SharedString, Subscription, Window,
    assets::IconName,
    component::{Sizable as _, button::Button, menu::PopupMenuItem, v_flex},
    div,
    prelude::*,
};
use ripgrip_db::{Engine, compare_results::ResultComparison, compare_rows::RowDifferences};

use crate::{
    action::{Action, Status},
    compare_rows_tab::difference_parts,
    data_view::{DataEvent, DataView, notes, panel_toggles, totals, view_options},
    language::{counted, tr},
    table_data::{Arrangement, TableData},
    theme::{dp, palette},
    widgets::{bottom_bar, long_menu, opens_menu, small_text, toggle_button},
};

/// More names than this do not fit on a button.
const MAX_NAMES: usize = 3;

/// What the two results have to do with each other.
#[derive(Clone, Copy, PartialEq)]
pub enum Between {
    /// The user has picked them.
    Results,
    /// The second one is the same query, run again later.
    Runs,
}

pub struct ComparisonView {
    between: Between,
    comparison: ResultComparison,
    /// The key that the user has chosen, which the next run keeps.
    chosen_key: Option<Vec<usize>>,
    /// Without its rows, which the grid has.
    found: RowDifferences,
    /// Several rows have the same key.
    is_ambiguous: bool,
    shows_same: bool,
    pub data: Entity<DataView>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<Action> for ComparisonView {}

impl Focusable for ComparisonView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.data.focus_handle(cx)
    }
}

impl ComparisonView {
    /// The engine and the name are those of the first result.
    pub fn new(
        between: Between,
        comparison: ResultComparison,
        engine: Engine,
        name: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let data = cx.new(|cx| DataView::new(TableData::default(), engine, name, window, cx));
        let subscriptions = [
            cx.subscribe(&data, |view, _, event: &DataEvent, cx| match event {
                &DataEvent::Sort { column, adds } => view.data.update(cx, |data, cx| data.sort(column, adds, cx)),
                DataEvent::Tell(Status { text, is_error }) => {
                    cx.emit(Action::Status(Status { text: text.clone(), is_error: *is_error }))
                }
                _ => {}
            }),
            cx.observe(&data, |_, _, cx| cx.notify()),
        ];
        let mut view = Self {
            between,
            comparison,
            chosen_key: None,
            found: RowDifferences::default(),
            is_ambiguous: false,
            shows_same: false,
            data,
            _subscriptions: subscriptions,
        };
        view.compare(cx);
        view
    }

    pub fn comparison(&self) -> &ResultComparison {
        &self.comparison
    }

    /// Goes on with other results, in the way that the user has chosen for the ones before.
    pub fn renew(&mut self, comparison: ResultComparison, cx: &mut Context<Self>) {
        let names = |comparison: &ResultComparison| -> Vec<String> {
            comparison.columns().into_iter().map(|column| column.name).collect()
        };
        let mut arrangement = self.data.read(cx).data(cx).arrangement().clone();
        if names(&self.comparison) != names(&comparison) {
            self.chosen_key = None;
            arrangement = arrangement.without_columns();
        }
        self.comparison = comparison;
        if let Some(key) = &self.chosen_key {
            self.comparison.key = key.clone();
        }
        self.compare_as(arrangement, cx);
    }

    fn compare(&mut self, cx: &mut Context<Self>) {
        let arrangement = self.data.read(cx).data(cx).arrangement().clone();
        self.compare_as(arrangement, cx);
    }

    fn compare_as(&mut self, arrangement: Arrangement, cx: &mut Context<Self>) {
        let found = self.comparison.compare(self.shows_same);
        let mut data = TableData::of_differences(&found, self.comparison.columns(), None);
        data.arrange(arrangement);
        self.data.update(cx, |view, cx| view.replace(data, false, cx));
        self.found = RowDifferences { rows: Vec::new(), ..found };
        self.is_ambiguous = self.comparison.is_ambiguous();
        cx.notify();
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn key_names(&self) -> String {
        let columns = self.comparison.columns();
        let names: Vec<&str> = self.comparison.key.iter().map(|index| columns[*index].name.as_str()).collect();
        match names.len() {
            0 => tr!("Row number").into(),
            1..=MAX_NAMES => names.join(", "),
            count => tr!("{count} of {all} columns", count, all = columns.len()),
        }
    }

    /// The columns with a mark at those that tell which rows belong together.
    fn key_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let names: Vec<String> = self.comparison.columns().into_iter().map(|column| column.name).collect();
        let (key, this) = (self.comparison.key.clone(), cx.weak_entity());
        let label = tr!("Key: {columns}", columns = self.key_names());
        let button = Button::new("key").label(label.clone()).accessibility_label(label).small().dropdown_caret(true);
        opens_menu(button, move |menu, _, cx| {
            let item = |label: SharedString, is_on: bool, key: Vec<usize>| {
                let this = this.clone();
                PopupMenuItem::new(label).checked(is_on).on_click(move |_, _, cx| {
                    let _ = this.update(cx, |view, cx| {
                        view.comparison.key = key.clone();
                        view.chosen_key = Some(key.clone());
                        view.compare(cx);
                    });
                })
            };
            let position = item(tr!("Row number").into(), key.is_empty(), Vec::new());
            let menu = long_menu(menu, names.len() + 1, cx).item(position).separator();
            names.iter().enumerate().fold(menu, |menu, (index, name)| {
                let is_on = key.contains(&index);
                let mut others: Vec<usize> = key.iter().copied().filter(|other| *other != index).collect();
                others.extend((!is_on).then_some(index));
                menu.item(item(name.clone().into(), is_on, others))
            })
        })
    }

    /// What the rows in the grid do not tell.
    pub fn warning(&self) -> Option<String> {
        let is_part = self.comparison.results().iter().any(|result| result.is_part());
        let left_out = self.comparison.left_out();
        let warnings = [
            is_part.then(|| tr!("Loaded rows only").to_owned()),
            self.is_ambiguous.then(|| tr!("Several rows with the same {columns}", columns = self.key_names())),
            (!left_out.is_empty()).then(|| tr!("Not compared: {names}", names = left_out.join(", "))),
        ];
        let text = warnings.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        (!text.is_empty()).then_some(text)
    }

    fn counts(&self, cx: &App) -> Div {
        let (colors, found) = (palette(cx), &self.found);
        let [extra, missing] = match self.between {
            Between::Results => [
                tr!("{count} only in the first", count = found.extra),
                tr!("{count} only in the second", count = found.missing),
            ],
            Between::Runs => [tr!("{count} deleted", count = found.extra), tr!("{count} new", count = found.missing)],
        };
        let counts = difference_parts([
            (found.changed, tr!("{count} changed", count = found.changed), colors.link),
            (found.extra, extra, colors.danger),
            (found.missing, missing, colors.success),
        ]);
        let rows = || counted(found.same, "row");
        let same = match (found.count(), self.between) {
            (0, Between::Results) => tr!("Both have the same {rows}", rows = rows()),
            (0, Between::Runs) => tr!("No changes in {rows}", rows = rows()),
            _ => tr!("{count} the same", count = found.same),
        };
        counts.child(small_text(same, colors.text_muted))
    }
}

/// The bar below the rows, which starts with the buttons of the owner.
pub fn comparison_bar(
    view: &Entity<ComparisonView>,
    buttons: impl IntoIterator<Item = Button>,
    window: &Window,
    cx: &mut App,
) -> Div {
    let (key, toggle) = view.update(cx, |view, cx| {
        let toggle = toggle_button(IconName::Equal, tr!("Show Same Rows"), view.shows_same, cx);
        let toggle = toggle.on_click(cx.listener(|view, _, _, cx| {
            view.shows_same = !view.shows_same;
            view.compare(cx);
        }));
        (view.key_menu(cx), toggle)
    });
    let state = view.read(cx);
    bottom_bar(cx)
        .children(buttons)
        .child(state.counts(cx))
        .child(toggle)
        .child(key)
        .child(totals(&state.data, cx))
        .children(notes(&state.data, window, cx))
        .child(view_options(&state.data, cx))
        .child(panel_toggles(&state.data, window, cx))
}

impl Render for ComparisonView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let warning = |text| div().px(dp(12.)).py(dp(6.)).child(small_text(text, palette(cx).warning).truncate());
        v_flex()
            .size_full()
            .children(self.warning().map(warning))
            .child(div().flex_1().min_h_0().w_full().child(self.data.clone()))
    }
}
