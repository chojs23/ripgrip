//! What came of a statement, for the place right below it in the editor.

use gpui_kit::{
    App, Context, Entity, EventEmitter, Pixels, SharedString, Window,
    assets::IconName,
    component::{h_flex, v_flex},
    div,
    prelude::*,
    px,
};

use crate::{
    language::tr,
    log_lines::LogKind,
    results::ResultView,
    theme::{ROW_HEIGHT, SMALL_TEXT, TOOLBAR_HEIGHT, code_row_height, dp, palette, pixels},
    widgets::{icon_button, spoken, tab},
};

/// Rows of data that can be seen without scrolling. More would push the SQL out of view.
const MOST_ROWS: usize = 10;
/// Lines about the statement, such as an error or a notice of the server.
const MOST_NOTES: usize = 6;

pub enum OutputRequest {
    Close,
    /// Shows the result in the panel below the editor, where it can be larger.
    ToPanel(Entity<ResultView>),
}

pub struct StatementOutput {
    notes: Vec<(LogKind, SharedString)>,
    results: Vec<Entity<ResultView>>,
    shown: usize,
}

impl EventEmitter<OutputRequest> for StatementOutput {}

impl StatementOutput {
    pub fn new(mut notes: Vec<(LogKind, SharedString)>, results: Vec<Entity<ResultView>>) -> Self {
        // The last ones say how it ended.
        notes.drain(..notes.len().saturating_sub(MOST_NOTES));
        Self { notes, results, shown: 0 }
    }

    pub fn results(&self) -> &[Entity<ResultView>] {
        &self.results
    }

    pub fn unsaved(&self, cx: &App) -> usize {
        self.results.iter().map(|result| result.read(cx).data.read(cx).unsaved(cx)).sum()
    }

    /// Takes one of the results away. Without another one there is nothing left to show.
    pub fn remove(&mut self, result: &Entity<ResultView>, cx: &mut Context<Self>) {
        self.results.retain(|other| other != result);
        self.shown = 0;
        cx.notify();
    }

    /// How much room it needs.
    pub fn height(&self, cx: &App) -> Pixels {
        let row = pixels(ROW_HEIGHT, cx);
        let notes = row * self.notes.len().max(1) as f32 + pixels(dp(6.), cx);
        let Some(result) = self.results.get(self.shown) else { return notes };
        let result = result.read(cx);
        let tabs = if self.results.len() > 1 { pixels(TOOLBAR_HEIGHT, cx) } else { px(0.) };
        let error = if result.error().is_some() { row * 1.5 } else { px(0.) };
        let rows = result.data.read(cx).rows_to_show(cx).clamp(1, MOST_ROWS);
        // With the header, and room for a scrollbar.
        let grid = code_row_height(cx) * (rows + 1) as f32 + pixels(dp(18.), cx);
        let toolbar = result.toolbar_height().unwrap_or(pixels(TOOLBAR_HEIGHT, cx));
        notes + tabs + toolbar + error + grid
    }
}

impl Render for StatementOutput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let shown = self.results.get(self.shown).cloned();
        let lines = self.notes.iter().map(|(kind, text)| {
            let color = if *kind == LogKind::Error { colors.danger } else { colors.text_muted };
            spoken(text.clone())
                .h(ROW_HEIGHT)
                .line_height(ROW_HEIGHT)
                .truncate()
                .text_size(SMALL_TEXT)
                .text_color(color)
        });
        let to_panel = shown.clone().map(|result| {
            icon_button(IconName::PanelBottomOpen, tr!("Show in the Panel Below"), true, cx)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(OutputRequest::ToPanel(result.clone()))))
        });
        let to_tab = shown.clone().map(|result| {
            icon_button(IconName::SquareArrowOutUpRight, tr!("Open in New Tab"), true, cx)
                .on_click(move |_, _, cx| result.update(cx, ResultView::open_in_tab))
        });
        let close = icon_button(IconName::X, tr!("Close Result"), true, cx)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(OutputRequest::Close)));
        let head = h_flex()
            .items_start()
            .px(dp(8.))
            .py(dp(3.))
            .child(v_flex().flex_1().min_w_0().children(lines))
            .children(to_panel)
            .children(to_tab)
            .child(close);
        let tabs = (self.results.len() > 1).then(|| {
            let tabs = self.results.iter().enumerate().map(|(index, result)| {
                let title = result.read(cx).title.clone().into();
                let id = ("result", result.entity_id()).into();
                tab(id, IconName::Table, colors.link, title, index == self.shown, cx).on_click(cx.listener(
                    move |output, _, _, cx| {
                        output.shown = index;
                        cx.notify();
                    },
                ))
            });
            h_flex().h(TOOLBAR_HEIGHT).px(dp(8.)).gap(dp(4.)).children(tabs.collect::<Vec<_>>())
        });
        v_flex()
            .size_full()
            .overflow_hidden()
            .rounded(dp(6.))
            .border_1()
            .border_color(colors.control_edge)
            .bg(colors.surface)
            .child(head)
            .children(tabs)
            .children(
                shown.map(|result| div().flex_1().min_h_0().border_t_1().border_color(colors.border).child(result)),
            )
    }
}
