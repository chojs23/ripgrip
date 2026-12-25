//! The open tabs: how they open, close, and come back after a restart.

use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, ScrollHandle, Window,
    component::{h_flex, tooltip::Tooltip},
    prelude::*,
};
use rdg_db::{
    Console, DataSource, DbError, DbObject, ObjectKind, Result, SavedTab, SavedTabs, TabContent, change::Item,
    diagram::Scope,
};
use uuid::Uuid;

use crate::{
    action::Action,
    app::{
        MainWindow, TAB_BAR_HEIGHT,
        tab::{Tab, titles},
        waiting::{TryAgain, WaitingTab},
    },
    console::{ConsoleTab, Document},
    ddl_tab::DdlTab,
    diagram_tab::DiagramTab,
    files::SqlFile,
    redis_tab::RedisTab,
    status_tab::StatusTab,
    table_tab::{Page, TableTab},
    theme::palette,
    widgets::{Question, closable_tab, tab, toolbar},
};

/// The tabs in their order. One of them is in front, unless there is none.
#[derive(Default)]
pub struct Tabs {
    list: Vec<Tab>,
    active: usize,
    scroll: ScrollHandle,
    /// What the file about them says.
    saved: SavedTabs,
}

impl Tabs {
    pub fn iter(&self) -> std::slice::Iter<'_, Tab> {
        self.list.iter()
    }

    pub fn active(&self) -> Option<&Tab> {
        self.list.get(self.active)
    }

    pub fn active_index(&self) -> usize {
        self.active
    }

    fn position(&self, tab: &Tab) -> Option<usize> {
        self.list.iter().position(|other| other.id() == tab.id())
    }

    fn remove(&mut self, index: usize) {
        self.list.remove(index);
        if self.active > index || self.active == self.list.len() {
            self.active = self.active.saturating_sub(1);
        }
    }

    fn to_save(&self, cx: &App) -> SavedTabs {
        let mut saved = SavedTabs::default();
        for (index, tab) in self.list.iter().enumerate() {
            if let Some(tab) = tab.saved(cx) {
                if index <= self.active {
                    saved.active = saved.tabs.len();
                }
                saved.tabs.push(tab);
            }
        }
        saved
    }
}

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
            Action::OpenKeys(source) => (source, TabContent::Keys),
            Action::ShowStatus(source) => (source, TabContent::Status),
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
        let is_wanted = |tab: &Tab| tab.saved(cx).is_some_and(|open| open.is_same_as(&wanted));
        if let Some(index) = self.tabs.iter().position(is_wanted) {
            if let TabContent::Table { filter, .. } = &wanted.content
                && !filter.is_empty()
            {
                match &self.tabs.list[index] {
                    Tab::Table(tab) => tab.update(cx, |tab, cx| tab.filter(filter.clone(), window, cx)),
                    Tab::Waiting(tab) => tab.update(cx, |tab, _| tab.saved = wanted),
                    _ => {}
                }
            }
            self.activate(index, window, cx);
            return true;
        }
        match self.build(&wanted, window, cx) {
            Ok(tab) => self.add_tab(tab, window, cx),
            Err(error) => self.show(Err(error), cx),
        }
        false
    }

    /// Opens what is saved. It waits if its table is not known yet.
    fn build(&mut self, saved: &SavedTab, window: &mut Window, cx: &mut Context<Self>) -> Result<Tab> {
        let mut database = saved.database.as_deref();
        let workspace = self.workspace.clone();
        let store = workspace.read(cx).store.clone();
        // The file about consoles knows best where they run. A statement must not go to
        // another database than the one that the user has chosen for it.
        let console = match &saved.content {
            TabContent::Console(name) => {
                let console = workspace.read(cx).console(saved.source, name).cloned();
                Some(console.ok_or_else(|| DbError::query(format!("The console {name} is gone")))?)
            }
            _ => None,
        };
        if let Some(console) = &console {
            database = console.database.as_deref();
        }
        let source = workspace.update(cx, |workspace, _| workspace.database_source(saved.source, database));
        let source = source.ok_or_else(|| DbError::query("Its data source is gone"))?;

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
            TabContent::Table { schema, table, filter, order } => {
                let Some(info) = workspace.read(cx).table(source.id, schema, table).cloned() else {
                    self.find_table(&source, schema, table, cx)?;
                    let waiting = cx.new(|cx| WaitingTab::new(source, saved.clone(), &self.workspace, cx));
                    cx.subscribe_in(&waiting, window, Self::try_again).detach();
                    return Ok(Tab::Waiting(waiting));
                };
                let page = Page { filter: filter.clone(), order: order.clone(), ..Page::default() };
                let tab = cx.new(|cx| TableTab::new(&workspace, source, schema.clone(), info, page, window, cx));
                Tab::Table(self.follow(tab, window, cx))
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
            TabContent::Status => {
                let tab = cx.new(|cx| StatusTab::new(&workspace, source, window, cx));
                Tab::Status(self.follow(tab, window, cx))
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
        cx.subscribe_in(&tab, window, |app, _, action: &Action, window, cx| app.handle(action, window, cx)).detach();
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
        // The island for results appears with the first output.
        cx.observe(&tab, |_, _, cx| cx.notify()).detach();
        // Completion needs the structure, so load it along with the text.
        workspace.update(cx, |workspace, cx| workspace.ensure_loaded(id, cx));
        Tab::Console(self.follow(tab, window, cx))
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
        if state.is_some_and(|state| state.catalog.is_some()) {
            return Err(DbError::query(format!("There is no table {schema}.{table} in {}", source.title())));
        }
        self.workspace.update(cx, |workspace, cx| workspace.ensure_loaded(source.id, cx));
        Ok(())
    }

    /// New tabs open next to the active one, as in IntelliJ.
    pub(super) fn add_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        let index = (self.tabs.active + 1).min(self.tabs.list.len());
        self.tabs.list.insert(index, tab);
        self.activate(index, window, cx);
    }

    pub(super) fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.active = index;
        self.wake(window, cx);
        self.focus_tab(window, cx);
        self.tabs.scroll.scroll_to_item(index);
        self.save_tabs(cx);
        cx.notify();
    }

    pub(super) fn focus_tab(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self.tabs.active() {
            Some(tab) => tab.focus(window, cx),
            None => self.focus.focus(window, cx),
        }
    }

    /// Opens what the active tab stands for, if it is only a place for it.
    pub(super) fn wake(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Tab::Waiting(waiting)) = self.tabs.active().cloned() else { return };
        let saved = waiting.read(cx).saved.clone();
        match self.build(&saved, window, cx) {
            Ok(Tab::Waiting(_)) => waiting.update(cx, |tab, _| tab.error = None),
            Ok(tab) => {
                let has_focus = Tab::Waiting(waiting).has_focus(window, cx);
                self.tabs.list[self.tabs.active] = tab;
                if has_focus {
                    self.focus_tab(window, cx);
                }
            }
            Err(error) => waiting.update(cx, |tab, _| tab.error = Some(error.message)),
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

    pub(super) fn request_close(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.list.get(index).cloned() else { return };
        let Some(message) = tab.unsaved(cx) else { return self.close(&tab, window, cx) };
        self.confirm(Question { title: "Close Tab?", message, button: "Close" }, window, cx, move |app, window, cx| {
            app.close(&tab, window, cx);
        });
    }

    fn close(&mut self, tab: &Tab, window: &mut Window, cx: &mut Context<Self>) {
        if let Tab::Console(tab) = tab
            && let Err(error) = tab.update(cx, |tab, cx| tab.save_console(cx))
        {
            // The text is only in this tab, so a failed save has to keep it open.
            return self.show(Err(error), cx);
        }
        if let Some(index) = self.tabs.position(tab) {
            self.tabs.remove(index);
            self.activate(self.tabs.active, window, cx);
        }
    }

    pub(super) fn tabs_of(&self, source: Uuid, cx: &App) -> Vec<Tab> {
        self.tabs.iter().filter(|tab| tab.source(cx).id == source).cloned().collect()
    }

    /// Closes the tabs of something that is gone. Nothing of them is saved.
    pub(super) fn drop_tabs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        which: impl Fn(&Tab, &App) -> bool,
    ) {
        while let Some(index) = self.tabs.iter().position(|tab| which(tab, cx)) {
            self.tabs.remove(index);
        }
        self.activate(self.tabs.active, window, cx);
    }

    // ------------------------------------------------------------------------
    // Objects with another name, and those that are gone
    // ------------------------------------------------------------------------

    pub(super) fn follow_rename(&self, source: Uuid, item: &Item, name: &str, cx: &mut Context<Self>) {
        // Where an object is now, if this has moved it.
        let moved = |schema: &str, object: &str, is_routine: bool| match item {
            Item::Schema(old) if old == schema => Some((name.to_owned(), object.to_owned())),
            Item::Object(old) if (&*old.schema, &*old.name) == (schema, object) => {
                let same_kind = matches!(old.kind, ObjectKind::Routine { .. }) == is_routine;
                same_kind.then(|| (schema.to_owned(), name.to_owned()))
            }
            _ => None,
        };
        let move_object = |object: &mut DbObject| {
            let is_routine = matches!(object.kind, ObjectKind::Routine { .. });
            if let Some(moved) = moved(&object.schema, &object.name, is_routine) {
                (object.schema, object.name) = moved;
            }
        };
        for tab in self.tabs_of(source, cx) {
            match tab {
                Tab::Table(tab) => tab.update(cx, |tab, cx| {
                    if let Some((schema, table)) = moved(&tab.schema, &tab.table, false) {
                        tab.move_to(schema, table, cx);
                    }
                }),
                Tab::Ddl(tab) => tab.update(cx, |tab, _| move_object(&mut tab.object)),
                Tab::Waiting(tab) => tab.update(cx, |tab, _| match &mut tab.saved.content {
                    TabContent::Table { schema, table, .. } => {
                        if let Some(moved) = moved(schema, table, false) {
                            (*schema, *table) = moved;
                        }
                    }
                    TabContent::Ddl(object) => move_object(object),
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
                (Item::Schema(gone), TabContent::Table { schema, .. }) => gone == schema,
                (Item::Schema(gone), TabContent::Ddl(object)) => *gone == object.schema,
                (Item::Object(gone), TabContent::Table { schema, table, .. }) => {
                    let is_table = matches!(gone.kind, ObjectKind::Table(_));
                    is_table && (&gone.schema, &gone.name) == (schema, table)
                }
                (Item::Object(gone), TabContent::Ddl(object)) => gone == object,
                _ => false,
            };
            is_gone && tab.source(cx).id == source
        });
    }

    // ------------------------------------------------------------------------
    // After a restart
    // ------------------------------------------------------------------------

    /// Brings back the tabs of the last run. Only the one in front connects to its database.
    /// The others do so when the user goes to them.
    pub(super) fn restore_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let SavedTabs { tabs, active } = self.workspace.read(cx).store.load_tabs();
        for (index, saved) in tabs.into_iter().enumerate() {
            let source = self
                .workspace
                .update(cx, |workspace, _| workspace.database_source(saved.source, saved.database.as_deref()));
            // A data source or a console can be gone, if its file was changed by hand.
            let is_gone = match &saved.content {
                TabContent::Console(name) => self.workspace.read(cx).console(saved.source, name).is_none(),
                _ => false,
            };
            let Some(source) = source.filter(|_| !is_gone) else { continue };
            if index <= active {
                self.tabs.active = self.tabs.list.len();
            }
            let waiting = cx.new(|cx| WaitingTab::new(source, saved, &self.workspace, cx));
            cx.subscribe_in(&waiting, window, Self::try_again).detach();
            self.tabs.list.push(Tab::Waiting(waiting));
        }
        if !self.tabs.list.is_empty() {
            self.activate(self.tabs.active, window, cx);
        }
    }

    /// Tabs are saved with every change, as an app can also end without a word.
    pub(super) fn save_tabs(&mut self, cx: &App) {
        let tabs = self.tabs.to_save(cx);
        if tabs != self.tabs.saved {
            // Losing the tabs is not worth a message.
            let _ = self.workspace.read(cx).store.save_tabs(&tabs);
            self.tabs.saved = tabs;
        }
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    pub(super) fn tab_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let titles = titles(&self.tabs.list, cx);
        let tabs = self.tabs.iter().zip(titles).enumerate().map(|(index, (item, title))| {
            let selected = index == self.tabs.active;
            let shown = if item.is_unsaved_file(cx) { format!("{title} •").into() } else { title.clone() };
            let app = cx.weak_entity();
            let select = cx.listener(move |app, _, window, cx| app.activate(index, window, cx));
            let [.., full_name] = item.names(cx);
            let tab = tab(("tab", index).into(), item.icon(cx), item.tint(palette(cx), cx), shown, selected, cx)
                .on_click(select)
                .tooltip(move |window, cx| Tooltip::new(full_name.clone()).build(window, cx));
            let close = move |window: &mut Window, cx: &mut App| {
                let _ = app.update(cx, |app, cx| app.request_close(index, window, cx));
            };
            closable_tab(tab, &title, selected, cx, close).into_any_element()
        });
        let tabs: Vec<AnyElement> = tabs.collect();
        let list = h_flex().id("tabs").flex_1().min_w_0().gap_1().overflow_x_scroll().track_scroll(&self.tabs.scroll);
        toolbar(cx).h(TAB_BAR_HEIGHT).child(list.children(tabs))
    }
}
