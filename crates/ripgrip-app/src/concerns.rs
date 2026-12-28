//! What a user should know before some SQL runs: what it does to the data, and whom it stops from working.

use gpui_kit::{
    App, Context, Div, SharedString, Window,
    assets::IconName,
    component::{Icon, h_flex, v_flex},
    prelude::*,
};
use ripgrip_db::{
    Catalog, DataSource, may_change,
    risks::{self, Risk, RiskLine, Sizes, TableName},
};
use ripgrip_sql::inspect;

use crate::{
    action::grouped,
    language::{self, counted, tr},
    pick_dialog::one_line,
    theme::{TEXT, code_font, dp, palette},
    widgets::{ask_showing, help, small_text, spoken},
};

const MOST_LINES: usize = 8;

#[derive(Debug, Clone)]
pub struct Concerns {
    /// Those of an `UPDATE` without `WHERE`, or of a command of Redis or MongoDB.
    pub commands: Vec<String>,
    pub risks: Vec<Risk>,
    /// The start of each statement that the user has to agree to, as the data source asks before changes.
    pub changes: Vec<SharedString>,
}

impl Concerns {
    pub fn new<'a>(
        statements: impl Iterator<Item = &'a str> + Clone,
        source: &DataSource,
        catalog: Option<&Catalog>,
    ) -> Self {
        let changes = changing(statements.clone(), source);
        let warnings = statements.clone().flat_map(|sql| inspect(sql, source.engine.dialect()));
        let commands = warnings.filter(|warning| warning.is_risky).map(|warning| warning.message).collect();
        // A query over several data sources changes none of them.
        let risks = if source.joins { Vec::new() } else { risks::risks(statements, source.engine, catalog) };
        Self { commands, risks, changes }
    }

    /// The tables whose sizes make a difference.
    pub fn tables(&self) -> Vec<TableName> {
        let mut tables: Vec<TableName> = Vec::new();
        for table in self.risks.iter().filter_map(|risk| risk.table.as_ref()) {
            if !tables.contains(table) {
                tables.push(table.clone());
            }
        }
        tables
    }

    pub fn lines(&self, sizes: &Sizes) -> Vec<RiskLine> {
        let line = |message: &String| RiskLine { message: message.clone(), rows: None, is_loss: true, help: None };
        self.commands.iter().map(line).chain(risks::lines(&self.risks, sizes)).collect()
    }
}

/// The start of each of these statements that the user has to agree to, as the data source asks before changes.
pub fn changing<'a>(statements: impl IntoIterator<Item = &'a str>, source: &DataSource) -> Vec<SharedString> {
    let changes = statements.into_iter().filter(|sql| source.asks_first() && may_change(sql, source.engine));
    changes.map(one_line).collect()
}

/// Goes on with what runs these statements, after a question if the user has to agree to one of them.
pub fn agree<T: 'static>(
    view: &mut T,
    statements: &[String],
    source: &DataSource,
    window: &mut Window,
    cx: &mut Context<T>,
    then: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
) {
    let found = changing(statements.iter().map(String::as_str), source);
    if found.is_empty() {
        return then(view, window, cx);
    }
    let (title, view) = (tr!("Run This on {source}?", source = source.title()), cx.weak_entity());
    let content = move |cx: &App| changes(&found, &[], cx);
    ask_showing(title, tr!("Run"), dp(560.), content, window, cx, move |window, cx| {
        let _ = view.update(cx, |view, cx| then(view, window, cx));
    });
}

/// What changes something, and below it what else to know about that.
pub fn changes(statements: &[SharedString], lines: &[RiskLine], cx: &App) -> Div {
    let shown = statements.iter().take(MOST_LINES).map(|sql| spoken(sql.clone()).truncate());
    let shown = v_flex().gap(dp(6.)).font_family(code_font(cx)).children(shown);
    let shown = v_flex().gap(dp(8.)).child(shown).children(more(statements.len(), cx));
    let shown = v_flex().text_size(TEXT).gap(dp(12.)).child(shown);
    shown.when(!lines.is_empty(), |body| body.child(list(lines, cx)))
}

/// How many lines there was no room for.
fn more(count: usize, cx: &App) -> Option<impl IntoElement + use<>> {
    let more = count.saturating_sub(MOST_LINES);
    (more > 0).then(|| small_text(tr!("and {count} more", count = more), palette(cx).text_muted))
}

/// The lines below each other, each with the size of the table and what may help.
pub fn list(lines: &[RiskLine], cx: &App) -> Div {
    let colors = palette(cx);
    let shown = lines.iter().take(MOST_LINES).map(|line| {
        let color = if line.is_loss { colors.danger } else { colors.warning };
        let rows = line.rows.map(|rows| tr!("{rows} (estimated)", rows = counted(grouped(rows), "row")));
        let text = v_flex()
            .flex_1()
            .min_w_0()
            .child(spoken(language::message(&line.message).into_owned()))
            .children(rows.map(|rows| small_text(rows, colors.text_muted)));
        h_flex()
            .items_start()
            .gap(dp(8.))
            .child(Icon::new(IconName::TriangleAlert).size(dp(15.)).text_color(color).mt(dp(2.)))
            .child(text)
            .children(line.help.map(|text| help(language::message(text).into_owned(), cx).mt(dp(2.))))
    });
    v_flex().text_size(TEXT).gap(dp(8.)).children(shown).children(more(lines.len(), cx))
}
