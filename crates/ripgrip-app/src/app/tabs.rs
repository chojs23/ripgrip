//! The open tabs: how they open, close, and come back after a restart.

use gpui_kit::{App, Axis, Context, Entity, EntityId, EventEmitter, Window, prelude::*};
use ripgrip_db::{
    Console, DataSource, DbError, DbObject, ObjectKind, Result, SavedLayout, SavedTab, SavedTabs, TabContent,
    VirtualView, change::Item, diagram::Scope,
};
use uuid::Uuid;

use crate::{
    action::Action,
    app::{
        MainWindow,
        groups::{Group, GroupId, OpenTab, Tabs, Which},
        tab::Tab,
        waiting::{TryAgain, WaitingTab},
        windows::{self, Windows},
    },
    channels_tab::ChannelsTab,
    checkup_tab::CheckupTab,
    console::{ConsoleTab, Document, Edited},
    console_view::ConsoleView,
    csv_tab::CsvTab,
    ddl_tab::DdlTab,
    diagram_tab::DiagramTab,
    files::SqlFile,
    language::tr,
    redis_tab::RedisTab,
    result_tab::ResultTab,
    settings::settings,
    status_tab::StatusTab,
    table_tab::{Page, TableTab},
    widgets::Question,
};

impl MainWindow {
    // ------------------------------------------------------------------------
    // Opening
    // ------------------------------------------------------------------------

    /// The tab that an action asks for.
    pub(super) fn wanted(&self, action: &Action, cx: &App) -> Option<SavedTab> {
        let (id, content) = match action.clone() {
            Action::OpenConsole(Console { source, name, .. }) => (source, TabContent::Console(name)),
            Action::OpenTable { source, schema, table, filter } => {
                let (filter, order) = (filter.unwrap_or_default(), String::new());
                (source, TabContent::Table { schema, table, filter, order })
            }
            Action::OpenVirtualView { source, schema, name } => (source, TabContent::VirtualView { schema, name }),
            Action::OpenKeys(source) => (source, TabContent::Keys),
            Action::ShowStatus(source) => (source, TabContent::Status),
            Action::CheckUp(source) => (source, TabContent::Checkup),
            Action::ShowChannels(source) => (source, TabContent::Channels),
            Action::ShowDdl { source, object, .. } => (source, TabContent::Ddl(object)),
            Action::ShowDiagram { source, schema, table: Some(table) } => {
                (source, TabContent::Diagram(Scope::Table { schema, table }))
            }
            Action::ShowDiagram { source, schema, table: None } => (source, TabContent::Diagram(Scope::Schema(schema))),
            _ => return None,
        };
        Some(SavedTab::new(self.workspace.read(cx).source(id)?, content))
    }

    /// Goes to the tab that shows this, or opens one. Returns whether there was one.
    pub(super) fn open(&mut self, wanted: SavedTab, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(open) = self.find_open(&wanted, cx) {
            if let TabContent::Table { filter, .. } = &wanted.content
                && !filter.is_empty()
            {
                match &open {
                    Tab::Table(tab) => tab.update(cx, |tab, cx| tab.follow_link(filter.clone(), window, cx)),
                    Tab::Waiting(tab) => tab.update(cx, |tab, _| tab.saved.content = wanted.content),
                    _ => {}
                }
            }
            if let Some(tab) = self.tabs.tab_mut(open.id()) {
                tab.preview &= wanted.preview;
            }
            self.show_tab(open.id(), !wanted.preview, window, cx);
            return true;
        }
        if self.open_elsewhere(&wanted, cx) {
            return true;
        }
        match self.build(&wanted, window, cx) {
            Ok(view) => {
                let id = view.id();
                let tab = OpenTab::again(view, &wanted);
                let group = self.tabs.current_mut();
                match group.list.iter().position(|open| open.preview && tab.preview) {
                    Some(index) => group.list[index] = tab,
                    None => group.insert(group.active + 1, tab),
                }
                self.show_tab(id, !wanted.preview, window, cx);
            }
            Err(error) => self.show(Err(error), cx),
        }
        false
    }

    /// The tab that shows this. If there are two, the user means the one in the group they are in.
    pub(super) fn find_open(&self, wanted: &SavedTab, cx: &App) -> Option<Tab> {
        self.find_in(self.tabs.current(), wanted, cx).or_else(|| {
            let mut groups = self.tabs.groups().into_iter();
            groups.find_map(|group| self.find_in(group, wanted, cx))
        })
    }

    fn find_in(&self, group: &Group, wanted: &SavedTab, cx: &App) -> Option<Tab> {
        let mut tabs = group.list.iter().map(|tab| &tab.view);
        tabs.find(|tab| tab.saved(cx).is_some_and(|open| open.is_same_as(wanted))).cloned()
    }

    /// Opens this in the group on the right. A tab for it in another group stays there.
    pub(super) fn open_beside(&mut self, wanted: SavedTab, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.tabs.current().id;
        let right = self.tabs.group_on_the_right();
        let right = right.unwrap_or_else(|| self.tabs.split(current, Axis::Horizontal, false));
        let there = self.tabs.group(right).and_then(|group| self.find_in(group, &wanted, cx));
        if there.is_none() && self.find_open(&wanted, cx).is_some() {
            return self.open_again(&wanted, (right, None), window, cx);
        }
        self.tabs.enter(right);
        self.open(wanted, window, cx);
        self.show_tabs(true, window, cx);
    }

    /// Opens one more tab for something that is open already.
    fn open_again(
        &mut self,
        saved: &SavedTab,
        (group, index): (GroupId, Option<usize>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.build(saved, window, cx) {
            Ok(view) => {
                let id = view.id();
                if let Some(group) = self.tabs.group_mut(group) {
                    group.insert(index.unwrap_or(group.active + 1), OpenTab::new(view));
                }
                self.activate(id, window, cx);
            }
            Err(error) => {
                self.show(Err(error), cx);
                self.show_tabs(true, window, cx);
            }
        }
    }

    /// Opens what is saved. It waits if its table is not known yet.
    pub(super) fn build(&mut self, saved: &SavedTab, window: &mut Window, cx: &mut Context<Self>) -> Result<Tab> {
        // Two texts for the same file would overwrite each other.
        let mut consoles = self.tabs.consoles(cx).into_iter();
        if let Some(open) = consoles.find(|console| console.read(cx).to_save().is_same_as(saved)) {
            let tab = Tab::Console(cx.new(|cx| ConsoleView::again(open, window, cx)));
            Self::mark_lines_in(&tab, cx);
            return Ok(tab);
        }
        let workspace = self.workspace.clone();
        let store = workspace.read(cx).store.clone();
        // The file about consoles knows best where they run. A statement must not go to
        // another database than the one that the user has chosen for it.
        let console = match &saved.content {
            TabContent::Console(name) => {
                let console = workspace.read(cx).console(saved.source, name).cloned();
                Some(console.ok_or_else(|| DbError::query(tr!("The console {name} is gone", name)))?)
            }
            _ => None,
        };
        let source = workspace.update(cx, |workspace, _| match &console {
            Some(console) => workspace.database_source(saved.source, console.database.as_deref()),
            None => workspace.source_of(saved),
        });
        let source = source.ok_or_else(|| DbError::query(tr!("Its data source is gone")))?;

        let tab = match &saved.content {
            TabContent::Console(_) => {
                let console = console.expect("looked up above");
                let text = store.load_console(&console)?;
                self.new_document(source, Document::Console(console), text, window, cx)
            }
            TabContent::File(path) => {
                let (file, text) = SqlFile::open(path.clone())?;
                self.new_document(source, Document::File(file), text, window, cx)
            }
            TabContent::Csv { path, style } => {
                let (path, style) = (path.clone(), style.clone());
                let tab = cx.new(|cx| CsvTab::new(&workspace, source, path, style, window, cx));
                Tab::Csv(self.follow(tab, window, cx))
            }
            TabContent::Table { schema, table, filter, order } => {
                let known = workspace.read(cx).table(source.id, schema, table).filter(|table| !table.is_brief);
                let Some(info) = known.cloned() else {
                    self.find_table(&source, schema, table, cx)?;
                    let waiting = cx.new(|cx| WaitingTab::new(source, saved.clone(), &self.workspace, cx));
                    cx.subscribe_in(&waiting, window, Self::try_again).detach();
                    return Ok(Tab::Waiting(waiting));
                };
                let page = Page { filter: filter.clone(), order: order.clone(), ..Page::default() };
                let tab = cx.new(|cx| TableTab::new(&workspace, source, schema.clone(), info, page, window, cx));
                Tab::Table(self.follow(tab, window, cx))
            }
            TabContent::VirtualView { schema, name } => {
                let VirtualView(sql) = store.table_note(&source, schema, name);
                if sql.is_empty() {
                    return Err(DbError::query(tr!("There is no table or view {name}.", name)));
                }
                let view = (schema.clone(), name.clone());
                let tab = cx.new(|cx| ResultTab::of_view(&workspace, source, view, sql, window, cx));
                Tab::Result(self.follow(tab, window, cx))
            }
            TabContent::Ddl(object) => {
                let tab = cx.new(|cx| DdlTab::new(&workspace, source, object.clone(), window, cx));
                Tab::Ddl(self.follow(tab, window, cx))
            }
            TabContent::Diagram(scope) => {
                let tab = cx.new(|cx| DiagramTab::new(&workspace, source, scope.clone(), cx));
                Tab::Diagram(self.follow(tab, window, cx))
            }
            TabContent::Keys => {
                let tab = cx.new(|cx| RedisTab::new(&workspace, source, window, cx));
                Tab::Redis(self.follow(tab, window, cx))
            }
            TabContent::Channels => {
                let tab = cx.new(|cx| ChannelsTab::new(&workspace, source, window, cx));
                Tab::Channels(self.follow(tab, window, cx))
            }
            TabContent::Status => {
                let tab = cx.new(|cx| StatusTab::new(&workspace, source, window, cx));
                Tab::Status(self.follow(tab, window, cx))
            }
            TabContent::Checkup => {
                let tab = cx.new(|cx| CheckupTab::new(&workspace, source, window, cx));
                Tab::Checkup(self.follow(tab, window, cx))
            }
        };
        Ok(tab)
    }

    /// Does what the tab asks for, and remembers what it shows.
    pub(super) fn follow<T: EventEmitter<Action>>(
        &self,
        tab: Entity<T>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<T> {
        cx.subscribe_in(&tab, window, |app, tab, action: &Action, window, cx| match action {
            Action::DataSaved => app.data_saved(tab.entity_id(), window, cx),
            action => app.handle(action, window, cx),
        })
        .detach();
        cx.observe(&tab, |app, _, cx| app.save_tabs(cx)).detach();
        tab
    }

    fn new_document(
        &mut self,
        source: DataSource,
        document: Document,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Tab {
        let (workspace, id) = (self.workspace.clone(), source.id);
        let tab = cx.new(|cx| ConsoleTab::new(&workspace, source, document, text, window, cx));
        // The panel for results appears with the first output.
        cx.observe(&tab, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&tab, |app, tab, _: &Edited, cx| {
            app.edited(tab.entity_id(), cx);
            app.follow_lines(&tab, cx);
        })
        .detach();
        // Completion needs the structure, so load it along with the text.
        workspace.update(cx, |workspace, cx| workspace.ensure_loaded(id, cx));
        let tab = self.follow(tab, window, cx);
        let tab = Tab::Console(cx.new(|cx| ConsoleView::new(tab, cx)));
        Self::mark_lines_in(&tab, cx);
        tab
    }

    /// Reads the structure if a table that is not in it can still turn up, and says why not
    /// otherwise.
    fn find_table(&self, source: &DataSource, schema: &str, table: &str, cx: &mut Context<Self>) -> Result<()> {
        let state = self.workspace.read(cx).state(source.id);
        if state.is_some_and(|state| state.is_loading()) {
            return Ok(());
        }
        if let Some(error) = state.and_then(|state| state.error.clone()) {
            return Err(DbError::query(error));
        }
        if self.workspace.read(cx).table(source.id, schema, table).is_some() {
            // Only its name is there so far.
            let error = self.workspace.read(cx).missing_details(source.id, schema, table);
            return error.map_or(Ok(()), |error| Err(DbError::query(error)));
        }
        if state.is_some_and(|state| state.catalog.is_some()) {
            let table = format!("{schema}.{table}");
            return Err(DbError::query(tr!("There is no table {table} in {source}", table, source = source.title())));
        }
        self.workspace.update(cx, |workspace, cx| workspace.ensure_loaded(source.id, cx));
        Ok(())
    }

    /// New tabs open next to the active one.
    pub(super) fn add_tab(&mut self, view: Tab, window: &mut Window, cx: &mut Context<Self>) {
        let id = view.id();
        let group = self.tabs.current_mut();
        group.insert(group.active + 1, OpenTab::new(view));
        self.activate(id, window, cx);
    }

    pub(super) fn activate(&mut self, tab: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        self.show_tab(tab, true, window, cx);
    }

    pub(super) fn show_tab(&mut self, tab: EntityId, takes_focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(group) = self.tabs.group_of(tab).map(|group| group.id) {
            self.tabs.enter(group);
            self.tabs.current_mut().show(tab);
        }
        self.show_tabs(takes_focus, window, cx);
    }

    /// Shows what is in front after tabs have come, gone or moved.
    pub(super) fn show_tabs(&mut self, takes_focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.settle();
        self.close_doubles(cx);
        if let Some(limit) = settings(cx).tab_limit {
            let too_many = self.tabs.current().too_many(limit, cx);
            self.remove_tabs(&too_many, cx);
        }
        if !self.is_main {
            match self.tabs.active() {
                Some(tab) => window.set_window_title(&tab.names(cx)[3]),
                // Only the main window has something to show without tabs.
                None => {
                    self.about_to_close(cx);
                    window.remove_window();
                    return;
                }
            }
        }
        self.wake(window, cx);
        if takes_focus {
            self.focus_tab(window, cx);
        }
        self.save_tabs(cx);
        cx.notify();
    }

    pub(super) fn focus_tab(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self.tabs.active() {
            Some(tab) => tab.focus(window, cx),
            None => self.focus.focus(window, cx),
        }
    }

    /// Opens what the tabs in front stand for, if they are only places for it.
    pub(super) fn wake(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let in_front: Vec<Tab> = self.tabs.groups().iter().filter_map(|group| group.active().cloned()).collect();
        for tab in in_front {
            let Tab::Waiting(waiting) = &tab else { continue };
            let saved = waiting.read(cx).saved.clone();
            match self.build(&saved, window, cx) {
                Ok(Tab::Waiting(_)) => waiting.update(cx, |tab, _| tab.error = None),
                Ok(view) => {
                    if tab.has_focus(window, cx) {
                        view.focus(window, cx);
                    }
                    if let Some(place) = self.tabs.tab_mut(tab.id()) {
                        place.view = view;
                    }
                }
                Err(error) => waiting.update(cx, |tab, _| tab.error = Some(error.message)),
            }
        }
        cx.notify();
    }

    fn try_again(&mut self, tab: &Entity<WaitingTab>, _: &TryAgain, window: &mut Window, cx: &mut Context<Self>) {
        let source = tab.read(cx).source().id;
        self.workspace.update(cx, |workspace, cx| workspace.refresh(source, cx));
        self.wake(window, cx);
    }

    // ------------------------------------------------------------------------
    // Closing
    // ------------------------------------------------------------------------

    /// Closes tabs, after a question if that would lose something.
    pub(super) fn request_close(&mut self, which: Which, tab: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.tabs.group_of(tab) else { return };
        let tabs = group.to_close(which, tab, cx);
        let mut lost = self.lost_by_closing(&tabs, cx);
        let consoles = tabs.iter().filter(|tab| !self.stays_open(tab, &tabs, cx)).filter_map(|tab| tab.console(cx));
        let changing = consoles.filter(|console| console.read(cx).is_changing());
        lost.extend(changing.map(|console| tr!("{name} is still running.", name = console.read(cx).name())));
        let exporting = tabs.iter().filter(|tab| matches!(tab, Tab::Table(tab) if tab.read(cx).is_exporting()));
        lost.extend(exporting.map(|tab| {
            let [name, ..] = tab.names(cx);
            tr!("{name} is still running.", name)
        }));
        if lost.is_empty() {
            return self.close(&tabs, window, cx);
        }
        let title = if tabs.len() == 1 { tr!("Close Tab?") } else { tr!("Close Tabs?") };
        let question = Question { title, message: lost.join("\n"), button: tr!("Close") };
        self.confirm(question, window, cx, move |app, window, cx| app.close(&tabs, window, cx));
    }

    /// What the user would lose with these tabs. A console stays while another tab shows it.
    pub(super) fn lost_by_closing(&self, tabs: &[Tab], cx: &App) -> Vec<String> {
        let mut lost = Vec::new();
        let stays = |console: Entity<ConsoleTab>| !tabs.iter().any(|tab| tab.console(cx) == Some(console.clone()));
        for tab in tabs {
            let message = match tab {
                Tab::Console(view) if self.stays_open(tab, tabs, cx) => view.read(cx).unsaved_below(cx),
                Tab::Console(view) if view.read(cx).console.read(cx).users_of_session(cx).into_iter().any(stays) => {
                    view.read(cx).console.read(cx).unsaved_without_session(cx)
                }
                _ => tab.unsaved(cx),
            };
            lost.extend(message.filter(|message| !lost.contains(message)));
        }
        lost
    }

    /// Whether a tab besides these shows the console of this one.
    fn stays_open(&self, tab: &Tab, tabs: &[Tab], cx: &App) -> bool {
        let is_double =
            |other: &Tab| !tabs.iter().any(|tab| tab.id() == other.id()) && other.console(cx) == tab.console(cx);
        tab.console(cx).is_some() && self.tabs.iter().any(is_double)
    }

    /// Two tabs for the same thing are of use in two groups, but not in one. What is pinned stays,
    /// or else what is in front.
    fn close_doubles(&mut self, cx: &mut Context<Self>) {
        let group = self.tabs.current();
        let in_front = group.active().map(Tab::id);
        let mut tabs: Vec<&OpenTab> = group.list.iter().collect();
        tabs.sort_by_key(|tab| (!tab.pinned, Some(tab.view.id()) != in_front));
        let mut kept: Vec<(SavedTab, EntityId)> = Vec::new();
        let mut doubles = Vec::new();
        for tab in tabs {
            let Some(saved) = tab.saved(cx) else { continue };
            let id = tab.view.id();
            match kept.iter().find(|(other, _)| other.is_same_as(&saved)) {
                Some((_, stays)) if self.lost_by_closing(std::slice::from_ref(&tab.view), cx).is_empty() => {
                    doubles.push((id, *stays));
                }
                _ => kept.push((saved, id)),
            }
        }
        for (double, stays) in doubles {
            self.tabs.take(double);
            if Some(double) == in_front {
                self.tabs.current_mut().show(stays);
            }
        }
    }

    fn close(&mut self, tabs: &[Tab], window: &mut Window, cx: &mut Context<Self>) {
        self.remove_tabs(tabs, cx);
        self.show_tabs(true, window, cx);
    }

    fn remove_tabs(&mut self, tabs: &[Tab], cx: &mut Context<Self>) {
        for tab in tabs {
            if let Some(console) = tab.console(cx)
                && let Err(error) = console.update(cx, |console, cx| console.save_console(cx))
            {
                // The text is only in this tab, so a failed save has to keep it open.
                self.show(Err(error), cx);
                continue;
            }
            self.tabs.close(tab.id(), cx);
        }
    }

    /// Opens the tab that was closed last, at its old place.
    pub(super) fn reopen_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some((group, index, saved)) = self.tabs.last_closed() {
            // What it has shown can be gone by now, or be open again.
            let place = self.tabs.group(group).unwrap_or_else(|| self.tabs.current());
            let is_open = self.find_in(place, &saved, cx).is_some();
            let Some(view) = self.place_for(&saved, window, cx).filter(|_| !is_open) else { continue };
            let id = view.id();
            if self.tabs.group(group).is_some() {
                self.tabs.enter(group);
            }
            self.tabs.current_mut().insert(index, OpenTab { preview: false, ..OpenTab::again(view, &saved) });
            return self.activate(id, window, cx);
        }
    }

    // ------------------------------------------------------------------------
    // Order
    // ------------------------------------------------------------------------

    /// Goes to the tab next to this one. After the last one comes the first.
    pub(super) fn step_tab(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let group = self.tabs.current();
        let count = group.list.len();
        if count > 0 {
            let step = if forward { 1 } else { count - 1 };
            self.activate(group.list[(group.active + step) % count].view.id(), window, cx);
        }
    }

    /// Pinned tabs are on the left, and stay when others are closed.
    pub(super) fn toggle_pin(&mut self, tab: EntityId, cx: &mut Context<Self>) {
        let Some(group) = self.tabs.group_of(tab).map(|group| group.id) else { return };
        let Some(group) = self.tabs.group_mut(group) else { return };
        let (Some(index), Some(active)) = (group.position(tab), group.active().map(Tab::id)) else { return };
        let open = group.remove(index);
        group.insert(group.pinned(), OpenTab { pinned: !open.pinned, preview: false, ..open });
        group.show(active);
        self.save_tabs(cx);
        cx.notify();
    }

    /// Takes a tab to a place in this group or in another one.
    pub(super) fn move_tab(
        &mut self,
        tab: EntityId,
        group: GroupId,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tabs.group(group).is_some()
            && let Some(open) = self.tabs.take(tab)
            && let Some(group) = self.tabs.group_mut(group)
        {
            group.insert(index, OpenTab { preview: false, ..open });
        }
        self.activate(tab, window, cx);
    }

    // ------------------------------------------------------------------------
    // Splits
    // ------------------------------------------------------------------------

    /// Opens a tab a second time in a new group next to this one.
    pub(super) fn split_same(
        &mut self,
        tab: EntityId,
        beside: GroupId,
        axis: Axis,
        before: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(saved) = self.saved_to_stay(tab, cx) {
            let new = self.tabs.split(beside, axis, before);
            self.open_again(&saved, (new, None), window, cx);
        }
    }

    /// Opens a tab a second time in another group, or goes to it if that one has it already.
    pub(super) fn copy_tab(
        &mut self,
        tab: EntityId,
        to: GroupId,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(saved) = self.saved_to_stay(tab, cx) else { return };
        match self.tabs.group(to).and_then(|group| self.find_in(group, &saved, cx)) {
            Some(open) => self.activate(open.id(), window, cx),
            None => self.open_again(&saved, (to, Some(index)), window, cx),
        }
    }

    /// What a second tab needs to show the same. The first one is no preview any more.
    fn saved_to_stay(&mut self, tab: EntityId, cx: &App) -> Option<SavedTab> {
        let open = self.tabs.tab_mut(tab)?;
        let saved = open.view.clone().saved(cx)?;
        open.preview = false;
        Some(saved)
    }

    /// Takes a tab to a new group next to this one. It has to leave another tab behind, or the
    /// new group would only take the place of the old one.
    pub(super) fn split_off(
        &mut self,
        tab: EntityId,
        beside: GroupId,
        axis: Axis,
        before: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(group) = self.tabs.group(beside) else { return };
        if group.list.len() > 1 || group.position(tab).is_none() {
            let new = self.tabs.split(beside, axis, before);
            self.move_tab(tab, new, 0, window, cx);
        }
    }

    pub(super) fn move_to_next_group(&mut self, tab: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(group) = self.tabs.group_of(tab).map(|group| group.id) {
            self.tabs.enter(group);
        }
        if let Some(next) = self.tabs.next_group(true) {
            self.move_tab(tab, next, usize::MAX, window, cx);
        }
    }

    pub(super) fn step_group(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(next) = self.tabs.next_group(forward) {
            self.tabs.enter(next);
            self.show_tabs(true, window, cx);
        }
    }

    pub(super) fn join_groups(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.join(all);
        self.show_tabs(true, window, cx);
    }

    // ------------------------------------------------------------------------
    // Data sources and objects that change
    // ------------------------------------------------------------------------

    pub(super) fn tabs_of(&self, source: Uuid, cx: &App) -> Vec<Tab> {
        self.tabs.iter().filter(|tab| tab.source(cx).id == source).cloned().collect()
    }

    /// Closes the tabs of something that is gone. Nothing of them is saved. Who works in the explorer
    /// stays there, as the next key is not meant for a tab.
    pub(super) fn drop_tabs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        which: impl Fn(&Tab, &App) -> bool,
    ) {
        while let Some(tab) = self.tabs.find(|tab| which(tab, cx)) {
            self.tabs.take(tab);
        }
        let is_in_explorer = self.explorer.read(cx).contains_focus(window, cx);
        self.show_tabs(!is_in_explorer, window, cx);
    }

    pub(super) fn follow_rename(&self, source: Uuid, item: &Item, name: &str, cx: &mut Context<Self>) {
        let not_a_table = |kind: &ObjectKind| (!matches!(kind, ObjectKind::Table(_))).then(|| kind.clone());
        // Where an object is now, if this has moved it.
        let moved = |schema: &str, object: &str, kind: Option<ObjectKind>| match item {
            Item::Schema(old) if old == schema => Some((name.to_owned(), object.to_owned())),
            Item::Object(old) if (&*old.schema, &*old.name) == (schema, object) => {
                // Others with the same name keep it.
                (not_a_table(&old.kind) == kind).then(|| (schema.to_owned(), name.to_owned()))
            }
            _ => None,
        };
        let move_object = |object: &mut DbObject| {
            if let Some(moved) = moved(&object.schema, &object.name, not_a_table(&object.kind)) {
                (object.schema, object.name) = moved;
            } else if let ObjectKind::Other { table, .. } = &mut object.kind
                && let Some((_, moved)) = moved(&object.schema, table, None)
            {
                *table = moved;
            }
        };
        for tab in self.tabs_of(source, cx) {
            match tab {
                Tab::Table(tab) => tab.update(cx, |tab, cx| {
                    if let Some((schema, table)) = moved(&tab.schema, &tab.table, None) {
                        tab.move_to(schema, table, cx);
                    }
                }),
                Tab::Ddl(tab) => tab.update(cx, |tab, _| move_object(&mut tab.object)),
                Tab::Result(tab) => tab.update(cx, |tab, cx| {
                    if let (Item::Schema(old), Some((schema, view))) = (item, tab.view.clone())
                        && *old == schema
                    {
                        tab.move_view(name.to_owned(), view, cx);
                    }
                }),
                Tab::Waiting(tab) => tab.update(cx, |tab, _| match &mut tab.saved.content {
                    TabContent::Table { schema, table, .. } => {
                        if let Some(moved) = moved(schema, table, None) {
                            (*schema, *table) = moved;
                        }
                    }
                    TabContent::Ddl(object) => move_object(object),
                    TabContent::VirtualView { schema, .. } if *item == Item::Schema(schema.clone()) => {
                        *schema = name.to_owned();
                    }
                    _ => {}
                }),
                _ => {}
            }
        }
    }

    pub(super) fn close_dropped(&mut self, source: Uuid, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_tabs(window, cx, |tab, cx| {
            let Some(content) = tab.saved(cx).map(|saved| saved.content) else { return false };
            let is_gone = match (item, &content) {
                (Item::Schema(gone), TabContent::Table { schema, .. } | TabContent::VirtualView { schema, .. }) => {
                    gone == schema
                }
                (Item::Schema(gone), TabContent::Ddl(object)) => *gone == object.schema,
                (Item::Object(gone), TabContent::Table { schema, table, .. }) => {
                    let is_table = matches!(gone.kind, ObjectKind::Table(_));
                    is_table && (&gone.schema, &gone.name) == (schema, table)
                }
                (Item::Object(gone), TabContent::Ddl(object)) => {
                    let table = match &object.kind {
                        ObjectKind::Other { table, .. } if matches!(gone.kind, ObjectKind::Table(_)) => Some(table),
                        _ => None,
                    };
                    gone == object || table.is_some_and(|table| (&gone.schema, &gone.name) == (&object.schema, table))
                }
                _ => false,
            };
            is_gone && tab.source(cx).id == source
        });
    }

    // ------------------------------------------------------------------------
    // After a restart
    // ------------------------------------------------------------------------

    /// Brings back the tabs and the other windows of the last run.
    pub(super) fn restore_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let SavedTabs { layout, others, recent } = self.workspace.read(cx).store.load_tabs();
        Windows::remember(recent, cx);
        self.restore_layout(layout, window, cx);
        for saved in others {
            windows::open_beside(saved.bounds, self.shared(), cx, |app, window, cx| {
                app.restore_layout(saved.layout, window, cx);
            });
        }
    }

    /// Only the tabs in front connect to their databases. The others do so when the user goes to
    /// them.
    pub(super) fn restore_layout(&mut self, saved: SavedLayout, window: &mut Window, cx: &mut Context<Self>) {
        let mut tabs = Tabs::default();
        tabs.restore(saved, &mut |tab| self.place_for(tab, window, cx));
        self.tabs = tabs;
        if self.tabs.active().is_some() || !self.is_main {
            self.show_tabs(true, window, cx);
        }
    }

    /// A tab that opens when the user looks at it. `None` if its data source or console is gone.
    fn place_for(&mut self, saved: &SavedTab, window: &mut Window, cx: &mut Context<Self>) -> Option<Tab> {
        if let TabContent::Console(name) = &saved.content {
            self.workspace.read(cx).console(saved.source, name)?;
        }
        let source = self.workspace.update(cx, |workspace, _| workspace.source_of(saved))?;
        let waiting = cx.new(|cx| WaitingTab::new(source, saved.clone(), &self.workspace, cx));
        cx.subscribe_in(&waiting, window, Self::try_again).detach();
        Some(Tab::Waiting(waiting))
    }

    /// Tabs are saved with every change, as an app can also end without a word.
    pub(super) fn save_tabs(&mut self, cx: &mut App) {
        // Who changes something in a tab wants to keep it.
        for tab in self.tabs.list_mut().filter(|tab| tab.preview) {
            tab.preview = tab.view.unsaved(cx).is_none();
        }
        self.visit(cx);
        self.save_layout(cx);
    }
}
