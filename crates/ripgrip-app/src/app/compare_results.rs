//! Compares a result of a query with another one that is open.

use gpui_kit::{App, Context, Entity, EntityId, SharedString, Window, prelude::*};
use ripgrip_db::{DataSource, compare_results::ResultComparison};

use crate::{
    app::{MainWindow, tab::Tab},
    compare_results_tab::{CompareResultsTab, ComparedResult},
    language::tr,
    pick_dialog::{PickRow, pick},
    results::{ResultView, rows_label},
};

pub(super) struct OpenResult {
    pub view: Entity<ResultView>,
    /// Of the rows, which can be another one than that of the console by now.
    pub source: DataSource,
    pub name: SharedString,
    /// The tab that has it.
    pub owner: Tab,
    /// The tab and the data source, which tell it from others with the same name.
    place: SharedString,
}

impl OpenResult {
    fn to_compared(&self, cx: &App) -> ComparedResult {
        let sql = self.view.read(cx).sql.clone().into();
        ComparedResult { name: self.name.clone(), place: self.place.clone(), sql }
    }
}

impl MainWindow {
    /// The results in all tabs, from left to right.
    pub(super) fn open_results(&self, cx: &App) -> Vec<OpenResult> {
        let workspace = self.workspace.read(cx);
        let mut results: Vec<OpenResult> = Vec::new();
        for tab in self.tabs.iter() {
            for (name, view) in tab.results(cx) {
                // Both sides of a split can show the same console.
                if results.iter().any(|other| other.view == view) {
                    continue;
                }
                let left = view.read(cx).left().and_then(|id| workspace.source(id));
                let (source, [short, ..]) = (left.unwrap_or(tab.source(cx)).clone(), tab.names(cx));
                let place = format!("{short} · {}", source.title()).into();
                results.push(OpenResult { view, source, name, owner: tab.clone(), place });
            }
        }
        results
    }

    /// Lets the user pick the other one, if there are several.
    pub(super) fn compare_result(&mut self, result: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let results = self.open_results(cx);
        let Some(own) = results.iter().position(|open| open.view.entity_id() == result) else { return };
        let others: Vec<usize> = (0..results.len()).filter(|index| *index != own).collect();
        match others[..] {
            [] => self.note(tr!("There is no other result").into(), cx),
            [other] => self.show_comparison(&results, [own, other], window, cx),
            _ => {
                let row = |index: &usize| {
                    let OpenResult { view, name, place, .. } = &results[*index];
                    let note = format!("{place} · {}", rows_label(view.read(cx).result(cx))).into();
                    PickRow { title: name.clone(), note }
                };
                let (rows, app) = (others.iter().map(row).collect(), cx.weak_entity());
                pick(tr!("Compare With"), tr!("Name of a result"), rows, 0, window, cx, move |index, window, cx| {
                    let _ = app.update(cx, |app, cx| app.show_comparison(&results, [own, others[index]], window, cx));
                });
            }
        }
    }

    /// The first of the two is always the one further left, which is the older one in a console.
    fn show_comparison(
        &mut self,
        results: &[OpenResult],
        mut chosen: [usize; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        chosen.sort_unstable();
        let chosen = chosen.map(|index| &results[index]);
        let Some(comparison) = ResultComparison::new(chosen.map(|open| open.view.read(cx).loaded(cx))) else {
            return self.note(tr!("The results have no column with the same name").into(), cx);
        };
        let (source, sides) = (chosen[0].source.clone(), chosen.map(|open| open.to_compared(cx)));
        let tab = cx.new(|cx| CompareResultsTab::new(source, sides, comparison, window, cx));
        let tab = Tab::CompareResults(self.follow(tab, window, cx));
        self.add_tab(tab, window, cx);
    }
}
