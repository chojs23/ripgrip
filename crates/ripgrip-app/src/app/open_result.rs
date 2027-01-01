//! Takes a result of a query out of its console, into a tab of its own.

use gpui_kit::{Context, EntityId, Window, prelude::*};

use crate::{
    app::{
        MainWindow,
        commands::{CompareRuns, ResultInTab},
        compare_results::OpenResult,
        tab::Tab,
    },
    language::tr,
    result_tab::ResultTab,
    results::ResultView,
};

impl MainWindow {
    pub(super) fn on_result_in_tab(&mut self, _: &ResultInTab, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(result) = self.tabs.active().and_then(|tab| tab.result_in_use(window, cx)) {
            result.update(cx, ResultView::open_in_tab);
        }
    }

    pub(super) fn on_compare_runs(&mut self, _: &CompareRuns, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.tabs.active().and_then(|tab| match tab {
            Tab::Result(tab) => Some(tab.read(cx).result.clone()),
            tab => tab.result_in_use(window, cx),
        });
        if let Some(result) = result {
            result.update(cx, |result, cx| result.show_changes(window, cx));
        }
    }

    pub(super) fn open_result(&mut self, result: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.open_results(cx).into_iter().find(|open| open.view.entity_id() == result);
        let Some(OpenResult { view, source, name, owner, .. }) = open else { return };
        if !owner.give_away(&view, cx) {
            return self.note(tr!("{name} is still running.", name), cx);
        }
        let workspace = self.workspace.clone();
        let tab = cx.new(|cx| ResultTab::new(&workspace, source, name, view, window, cx));
        let tab = Tab::Result(self.follow(tab, window, cx));
        self.add_tab(tab, window, cx);
    }
}
