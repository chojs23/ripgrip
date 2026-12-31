//! Compares two results of queries, as they were when the user asked for it. The differences are shown as
//! edits of the first one, which nobody can submit.

use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, SharedString, Subscription, Window,
    assets::IconName,
    component::{Sizable as _, button::Button, h_flex, menu::PopupMenuItem, tooltip::Tooltip, v_flex},
    div,
    prelude::*,
};
use ripgrip_db::{DataSource, compare_results::ResultComparison, compare_rows::RowDifferences};

use crate::{
    action::Action,
    compare_rows_tab::difference_parts,
    data_view::{DataEvent, DataView, notes, panel_toggles, totals, view_options},
    language::{counted, tr},
    results::rows_label,
    table_data::TableData,
    theme::{TEXT, dp, palette},
    widgets::{bottom_bar, long_menu, opens_menu, small_text, spoken, toggle_button, toolbar, toolbar_separator},
};

/// More names than this do not fit on a button.
const MAX_NAMES: usize = 3;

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
    comparison: ResultComparison,
    /// Without its rows, which the grid has.
    found: RowDifferences,
    /// Several rows have the same key.
    is_ambiguous: bool,
    shows_same: bool,
    data: Entity<DataView>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<Action> for CompareResultsTab {}

impl Focusable for CompareResultsTab {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.data.focus_handle(cx)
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
        let data = cx.new(|cx| DataView::new(TableData::default(), source.engine, name, window, cx));
        let subscriptions = [
            cx.subscribe(&data, |tab, _, event: &DataEvent, cx| match event {
                &DataEvent::Sort { column, adds } => tab.data.update(cx, |data, cx| data.sort(column, adds, cx)),
                DataEvent::Tell(status) => cx.emit(Action::Status(status.clone())),
                // The rows have no way back to their database.
                _ => {}
            }),
            cx.observe(&data, |_, _, cx| cx.notify()),
        ];
        let mut tab = Self {
            source,
            sides,
            comparison,
            found: RowDifferences::default(),
            is_ambiguous: false,
            shows_same: false,
            data,
            _subscriptions: subscriptions,
        };
        tab.compare(cx);
        tab
    }

    pub fn title(&self) -> String {
        tr!("{name} Data Compare", name = self.sides[0].name)
    }

    fn compare(&mut self, cx: &mut Context<Self>) {
        let found = self.comparison.compare(self.shows_same);
        let mut data = TableData::of_differences(&found, self.comparison.columns(), None);
        data.arrange(self.data.read(cx).data(cx).arrangement().clone());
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
                    let _ = this.update(cx, |tab, cx| {
                        tab.comparison.key = key.clone();
                        tab.compare(cx);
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

    fn sides(&self, cx: &App) -> Div {
        let muted = palette(cx).text_muted;
        let side = |label: &'static str, index: usize| {
            let ComparedResult { name, place, sql } = &self.sides[index];
            let note = format!("{place} · {}", rows_label(self.comparison.results()[index]));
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

    /// What the rows in the grid do not tell.
    fn warnings(&self, cx: &App) -> Option<Div> {
        let is_part = self.comparison.results().iter().any(|result| result.is_part());
        let left_out = self.comparison.left_out();
        let warnings = [
            is_part.then(|| tr!("Loaded rows only").to_owned()),
            self.is_ambiguous.then(|| tr!("Several rows with the same {columns}", columns = self.key_names())),
            (!left_out.is_empty()).then(|| tr!("Not compared: {names}", names = left_out.join(", "))),
        ];
        let text = warnings.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let line = |text| div().px(dp(12.)).py(dp(6.)).child(small_text(text, palette(cx).warning).truncate());
        (!text.is_empty()).then(|| line(text))
    }

    fn summary(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let (colors, found) = (palette(cx), &self.found);
        let counts = difference_parts([
            (found.changed, tr!("{count} changed", count = found.changed), colors.link),
            (found.extra, tr!("{count} only in the first", count = found.extra), colors.danger),
            (found.missing, tr!("{count} only in the second", count = found.missing), colors.success),
        ]);
        let same = match found.count() {
            0 => tr!("Both have the same {rows}", rows = counted(found.same, "row")),
            _ => tr!("{count} the same", count = found.same),
        };
        let toggle = toggle_button(IconName::Equal, tr!("Show Same Rows"), self.shows_same, cx);
        let toggle = toggle.on_click(cx.listener(|tab, _, _, cx| {
            tab.shows_same = !tab.shows_same;
            tab.compare(cx);
        }));
        bottom_bar(cx)
            .child(counts.child(small_text(same, colors.text_muted)))
            .child(toggle)
            .child(self.key_menu(cx))
            .child(totals(&self.data, cx))
            .children(notes(&self.data, window, cx))
            .child(view_options(&self.data, cx))
            .child(panel_toggles(&self.data, window, cx))
    }
}

impl Render for CompareResultsTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .child(self.sides(cx))
            .children(self.warnings(cx))
            .child(div().flex_1().min_h_0().w_full().child(self.data.clone()))
            .child(self.summary(window, cx))
    }
}
