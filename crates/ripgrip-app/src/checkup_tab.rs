//! Tables that lack an index or a key, and indexes that nobody needs.

use std::sync::Arc;

use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, Role, SharedString, Subscription, Window,
    assets::IconName,
    component::{Disableable as _, Sizable as _, button::Button, checkbox::Checkbox, h_flex, v_flex},
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::{
    Catalog, DataSource, Engine,
    checkup::{Check, CheckList, Checkup, Finding, create_indexes},
};

use crate::{
    action::{Action, grouped},
    backend::{Command, Event, SessionHandle},
    change_dialog::{ChangeDialog, ChangeForm, Look},
    grid::GridModel as _,
    journal::Journal,
    language::{self, tr},
    results::ResultView,
    table_tab::read_only_mark,
    theme::{dp, palette},
    widgets::{error_bar, help, icon_button, small_text, spinner, tab, tinted_icon_button, toolbar, with_help},
    workspace::Workspace,
};

pub struct CheckupTab {
    pub source: DataSource,
    workspace: Entity<Workspace>,
    session: SessionHandle,
    /// The structure that was checked last. A new one is checked again.
    checked: Option<Arc<Catalog>>,
    lists: Vec<List>,
    since: Option<String>,
    shown: usize,
    busy: bool,
    error: Option<String>,
    /// The user was asked for a password. The workspace tells when it is there.
    waits_for_password: bool,
    focus: FocusHandle,
    _workspace_changed: Subscription,
}

struct List {
    check: Check,
    findings: Vec<Finding>,
    /// Why nothing is known.
    problem: Option<String>,
    rows: Entity<ResultView>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<Action> for CheckupTab {}

impl Focusable for CheckupTab {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CheckupTab {
    pub fn new(workspace: &Entity<Workspace>, source: DataSource, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let backend = workspace.read(cx).backend.clone();
        let session = backend.session(&source, window, cx, Self::on_event);
        let follow = cx.observe_in(workspace, window, |tab, workspace, window, cx| {
            let workspace = workspace.read(cx);
            if let Some(source) = workspace.source(tab.source.id).filter(|source| **source != tab.source).cloned() {
                tab.session = workspace.backend.clone().session_in(tab.journal(), &source, window, cx, Self::on_event);
                (tab.source, tab.busy, tab.checked) = (source, false, None);
            } else if std::mem::take(&mut tab.waits_for_password) {
                tab.checked = None;
            }
            tab.check(cx);
            cx.notify();
        });
        let id = source.id;
        let mut tab = Self {
            source,
            workspace: workspace.clone(),
            session,
            checked: None,
            lists: Vec::new(),
            since: None,
            shown: 0,
            busy: false,
            error: None,
            waits_for_password: false,
            focus: cx.focus_handle(),
            _workspace_changed: follow,
        };
        workspace.update(cx, |workspace, cx| workspace.ensure_loaded(id, cx));
        tab.check(cx);
        tab
    }

    /// What its session has done.
    pub fn journal(&self) -> Entity<Journal> {
        self.session.journal.clone()
    }

    /// Reads the structure again. The check follows when it is there.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.workspace.update(cx, |workspace, cx| workspace.refresh(self.source.id, cx));
    }

    /// Checks the structure, unless that is already done.
    fn check(&mut self, cx: &mut Context<Self>) {
        let Some(catalog) = self.workspace.read(cx).shared_catalog(self.source.id).filter(|_| !self.busy) else {
            return;
        };
        if self.checked.as_ref().is_some_and(|checked| Arc::ptr_eq(checked, &catalog)) {
            return;
        }
        let workspace = self.workspace.read(cx);
        let brief = workspace.brief_tables(self.source.id, |_, _| true);
        let error = brief.iter().find_map(|(schema, table)| workspace.missing_details(self.source.id, schema, table));
        if let Some(error) = error {
            self.error = Some(error.to_owned());
            return cx.notify();
        }
        if !brief.is_empty() {
            return workspace.look_closer(self.source.id, brief);
        }
        (self.busy, self.error) = (true, None);
        self.checked = Some(catalog.clone());
        self.session.send(Command::CheckUp(catalog));
        cx.notify();
    }

    fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        let Event::CheckedUp(result) = event else { return };
        self.busy = false;
        match result {
            Ok(Checkup { lists, since }) => {
                self.since = since;
                self.show(lists, window, cx);
            }
            Err(error) => {
                if let Some(question) = Action::question(self.source.id, &error) {
                    self.waits_for_password = true;
                    cx.emit(question);
                }
                self.error = Some(error.message);
            }
        }
        // The structure can have changed meanwhile.
        self.check(cx);
        cx.notify();
    }

    fn show(&mut self, lists: Vec<CheckList>, window: &mut Window, cx: &mut Context<Self>) {
        for (index, CheckList { check, findings }) in lists.into_iter().enumerate() {
            if self.lists.len() == index {
                let rows = cx.new(|cx| ResultView::of_list(check.name(), self.source.engine, window, cx));
                let grid = rows.read(cx).data.read(cx).grid.clone();
                let subscriptions = [
                    cx.subscribe(&rows, |_, _, action: &Action, cx| cx.emit(action.clone())),
                    // The button depends on what is selected.
                    cx.observe(&grid, |_, _, cx| cx.notify()),
                ];
                let (findings, problem) = (Vec::new(), None);
                self.lists.push(List { check, findings, problem, rows, _subscriptions: subscriptions });
            }
            let list = &mut self.lists[index];
            (list.findings, list.problem) = match findings {
                Ok(findings) => (findings, None),
                Err(error) => (Vec::new(), Some(error.message)),
            };
            let table = check.table(&list.findings);
            list.rows.update(cx, |view, cx| view.renew(table, &[], cx));
        }
    }

    /// What is selected in the visible list. The user can sort and filter it.
    fn chosen(&self, cx: &App) -> Vec<Finding> {
        let Some(list) = self.lists.get(self.shown).filter(|list| !list.findings.is_empty()) else {
            return Vec::new();
        };
        let view = list.rows.read(cx).data.read(cx);
        let (data, rows) = (view.data(cx), view.grid.read(cx).selected_rows(cx));
        let text = |row, column| data.value(row, column).display().unwrap_or_default();
        let find = |row| {
            // The third column is the name of a key or an index, and a table has none of its own.
            let name = if list.check == Check::PrimaryKeys { String::new() } else { text(row, 2) };
            let name = [text(row, 0), text(row, 1), name];
            list.findings.iter().find(|finding| [&finding.schema, &finding.table, &finding.name] == name.each_ref())
        };
        rows.into_iter().flatten().filter_map(find).cloned().collect()
    }

    fn create_indexes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = IndexForm {
            engine: self.source.engine,
            catalog: self.workspace.read(cx).shared_catalog(self.source.id),
            findings: self.chosen(cx),
            concurrently: true,
        };
        let look = Look {
            title: tr!("Create Index").into(),
            button: tr!("Create"),
            width: dp(560.),
            preview_height: dp(120.),
        };
        let tab = cx.weak_entity();
        let done = move |_: &mut Window, cx: &mut App| {
            let _ = tab.update(cx, |tab, cx| tab.reload(cx));
        };
        ChangeDialog::open(look, cx.new(|_| form), self.source.clone(), &self.workspace, done, window, cx);
    }

    /// What can be done about the selected rows.
    fn remedy(&self, cx: &mut Context<Self>) -> Option<Button> {
        let check = self.lists.get(self.shown)?.check;
        let enabled = !self.source.read_only && !self.chosen(cx).is_empty();
        let button = |label| Button::new("remedy").label(label).small().disabled(!enabled);
        match check {
            Check::ForeignKeys => {
                let create = cx.listener(|tab, _, window, cx| tab.create_indexes(window, cx));
                Some(button(tr!("Create Index…")).on_click(create))
            }
            Check::UnusedIndexes | Check::DuplicateIndexes => {
                Some(button(tr!("Drop Index…")).on_click(cx.listener(|tab, _, _, cx| {
                    let items = tab.chosen(cx).iter().map(Finding::index).collect();
                    cx.emit(Action::Drop { source: tab.source.id, items });
                })))
            }
            // It takes a decision what tells the rows apart.
            Check::PrimaryKeys => None,
        }
    }
}

fn explanation(check: Check) -> &'static str {
    match check {
        Check::ForeignKeys => {
            tr!("Foreign keys without an index. Deleting a row in the other table has to read this whole table.")
        }
        Check::UnusedIndexes => tr!("They slow down writing. A replica counts its own use, so look there as well."),
        Check::DuplicateIndexes => tr!("Another index starts with the same columns and can do the same"),
        Check::PrimaryKeys => tr!("Tables in which nothing tells two rows apart"),
    }
}

impl Render for CheckupTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let state = self.workspace.read(cx).state(self.source.id);
        let is_loading = state.is_some_and(|state| state.is_loading());
        let error = self.error.clone().or_else(|| state.and_then(|state| state.error.clone()));
        let is_busy = self.busy || is_loading;

        let tabs = self.lists.iter().enumerate().map(|(index, list)| {
            let selected = index == self.shown;
            let tint = match selected {
                _ if !list.findings.is_empty() => colors.warning,
                true => colors.accent,
                false => colors.text_muted,
            };
            let icon = match list.check {
                Check::ForeignKeys => IconName::Link,
                Check::UnusedIndexes => IconName::CircleOff,
                Check::DuplicateIndexes => IconName::Copy,
                Check::PrimaryKeys => IconName::KeyRound,
            };
            let name = language::message(list.check.name());
            let title = match list.findings.len() {
                0 => name.into_owned(),
                count => format!("{name} {}", grouped(count as u64)),
            };
            tab(("list", index).into(), icon, tint, title.into(), selected, cx).on_click(cx.listener(
                move |tab, _, _, cx| {
                    tab.shown = index;
                    cx.notify();
                },
            ))
        });
        let tabs = h_flex().id("lists").role(Role::TabList).gap(dp(4.)).children(tabs);
        let shown = self.lists.get(self.shown);
        let since = self.since.clone().filter(|_| shown.is_some_and(|list| list.check == Check::UnusedIndexes));
        let reload = icon_button(IconName::RefreshCw, tr!("Reload"), !is_busy, cx);
        let cancel = tinted_icon_button(IconName::Square, tr!("Cancel"), true, colors.danger, cx);
        let remedy = self.remedy(cx);
        let bar = toolbar(cx)
            .child(reload.on_click(cx.listener(|tab, _, _, cx| tab.reload(cx))))
            .when(self.busy, |bar| bar.child(cancel.on_click(cx.listener(|tab, _, _, _| tab.session.cancel()))))
            .when(is_busy, |bar| bar.child(spinner(cx)))
            .child(tabs)
            .children(shown.map(|list| help(explanation(list.check), cx)))
            .child(div().flex_1())
            .children(since.map(|since| small_text(tr!("Since {day}", day = since), colors.text_muted)))
            .children(self.source.read_only.then(|| read_only_mark(cx)))
            .children(remedy);

        let list = shown.map(|list| match &list.problem {
            None if !list.findings.is_empty() => list.rows.clone().into_any_element(),
            problem => {
                let text = problem.clone().map_or_else(|| tr!("Nothing found").into(), SharedString::from);
                let text = div().max_w(dp(460.)).text_center().child(small_text(text, colors.text_muted));
                h_flex().size_full().justify_center().child(text).into_any_element()
            }
        });
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .child(bar)
            .children(error.map(|error| error_bar(error, cx)))
            .child(div().flex_1().min_h_0().w_full().children(list))
    }
}

// ----------------------------------------------------------------------------
// Creating indexes
// ----------------------------------------------------------------------------

struct IndexForm {
    engine: Engine,
    catalog: Option<Arc<Catalog>>,
    findings: Vec<Finding>,
    concurrently: bool,
}

impl ChangeForm for IndexForm {
    fn statements(&self, _: &App) -> Result<Vec<String>, SharedString> {
        let concurrently = self.concurrently && self.engine == Engine::Postgres;
        Ok(create_indexes(self.engine, self.catalog.as_deref(), &self.findings, concurrently))
    }
}

impl Render for IndexForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let concurrently = Checkbox::new("concurrently")
            .label(tr!("Do not block writing"))
            .checked(self.concurrently)
            .on_change(cx.listener(|form, on, _, cx| {
                form.concurrently = *on;
                cx.notify();
            }));
        let note = tr!("Takes longer. If it fails, an invalid index stays, which has to be dropped.");
        div().when(self.engine == Engine::Postgres, |form| form.child(with_help(concurrently, note, cx)))
    }
}
