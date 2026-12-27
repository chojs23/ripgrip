//! What a user should know before some SQL runs: what it does to the data, and whom it stops from working.

use gpui_kit::{
    App, Div,
    assets::IconName,
    component::{Icon, h_flex, v_flex},
    prelude::*,
};
use ripgrip_db::{
    Catalog, DataSource,
    risks::{self, Risk, RiskLine, Sizes, TableName},
};
use ripgrip_sql::inspect;

use crate::{
    action::grouped,
    language::{self, counted, tr},
    theme::{TEXT, dp, palette},
    widgets::{help, small_text, spoken},
};

const MOST_LINES: usize = 8;

#[derive(Debug, Clone)]
pub struct Concerns {
    /// Those of an `UPDATE` without `WHERE`, or of a command of Redis or MongoDB.
    pub commands: Vec<String>,
    pub risks: Vec<Risk>,
}

impl Concerns {
    pub fn new<'a>(
        statements: impl Iterator<Item = &'a str> + Clone,
        source: &DataSource,
        catalog: Option<&Catalog>,
    ) -> Self {
        let warnings = statements.clone().flat_map(|sql| inspect(sql, source.engine.dialect()));
        let commands = warnings.filter(|warning| warning.is_risky).map(|warning| warning.message).collect();
        // A query over several data sources changes none of them.
        let risks = if source.joins { Vec::new() } else { risks::risks(statements, source.engine, catalog) };
        Self { commands, risks }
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
    let more = lines.len().saturating_sub(MOST_LINES);
    let more = (more > 0).then(|| small_text(tr!("and {count} more", count = more), colors.text_muted));
    v_flex().text_size(TEXT).gap(dp(8.)).children(shown).children(more)
}
