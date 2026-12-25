//! The open tabs: how they open, close, and come back after a restart.

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Entity, EntityId, EventEmitter, ScrollHandle, SharedString, WeakEntity,
    Window,
    assets::IconName,
    base::Side,
    component::{
        Icon, h_flex,
        menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem},
        tooltip::Tooltip,
    },
    div,
    prelude::*,
    px,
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
    theme::{TEXT, palette},
    widgets::{self, Question, closable_tab, icon_button, opens_menu, pinned_tab, toolbar},
};

/// Which tabs to close, as seen from one of them. Pinned ones are only closed one by one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    This,
    Others,
    Left,
    Right,
    /// Those that have nothing to lose.
    Unmodified,
    All,
}

impl Which {
    const ALL: [Which; 6] = [Which::This, Which::Others, Which::Left, Which::Right, Which::Unmodified, Which::All];

    fn label(self) -> &'static str {
        match self {
            Which::This => "Close",
            Which::Others => "Close Others",
            Which::Left => "Close Tabs to the Left",
            Which::Right => "Close Tabs to the Right",
            Which::Unmodified => "Close Unmodified",
            Which::All => "Close All",
        }
    }
}

/// How many closed tabs can be opened again.
const MAX_CLOSED: usize = 30;

pub struct OpenTab {
    view: Tab,
    pinned: bool,
    /// Only looked at. The next tab of this kind takes its place.
    preview: bool,
}

impl OpenTab {
    fn saved(&self, cx: &App) -> Option<SavedTab> {
        self.view.saved(cx).map(|saved| SavedTab { pinned: self.pinned, preview: self.preview, ..saved })
    }
}

/// The tabs in their order. One of them is in front, unless there is none.
#[derive(Default)]
pub struct Tabs {
    /// The pinned ones come first.
    list: Vec<OpenTab>,
    active: usize,
    scroll: ScrollHandle,
    /// The closed ones with the places they had. The last one opens again first.
    closed: Vec<(usize, SavedTab)>,
    /// What the file about them says.
    saved: SavedTabs,
}

impl Tabs {
    pub fn iter(&self) -> impl Iterator<Item = &Tab> {
        self.list.iter().map(|tab| &tab.view)
    }

    pub fn active(&self) -> Option<&Tab> {
        self.list.get(self.active).map(|tab| &tab.view)
    }

    pub fn active_index(&self) -> usize {
        self.active
    }

    fn find(&self, which: impl Fn(&Tab) -> bool) -> Option<usize> {
        self.iter().position(which)
    }

    fn position(&self, tab: EntityId) -> Option<usize> {
        self.find(|other| other.id() == tab)
    }

    /// Puts a tab at this place, or as close to it as the pinned ones let it.
    fn insert(&mut self, index: usize, tab: OpenTab) -> usize {
        let pinned = self.list.iter().filter(|tab| tab.pinned).count();
        let index = if tab.pinned { index.min(pinned) } else { index.clamp(pinned, self.list.len()) };
        self.list.insert(index, tab);
        index
    }

    fn remove(&mut self, index: usize) {
        self.list.remove(index);
        if self.active > index || self.active == self.list.len() {
            self.active = self.active.saturating_sub(1);
        }
    }

    /// Takes a tab to another place. The active one stays active.
    fn rearrange(&mut self, from: usize, to: usize, change: impl FnOnce(&mut OpenTab)) {
        let Some(active) = self.active().map(Tab::id) else { return };
        let mut tab = self.list.remove(from);
        change(&mut tab);
        self.insert(to, tab);
        self.active = self.position(active).unwrap_or_default();
    }

    fn to_close(&self, which: Which, index: usize, cx: &App) -> Vec<Tab> {
        let closes = |(other, tab): &(usize, &OpenTab)| match which {
            Which::This => *other == index,
            _ if tab.pinned => false,
            Which::Others => *other != index,
            Which::Left => *other < index,
            Which::Right => *other > index,
            Which::Unmodified => tab.view.unsaved(cx).is_none(),
            Which::All => true,
        };
        self.list.iter().enumerate().filter(closes).map(|(_, tab)| tab.view.clone()).collect()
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
        if let Some(index) = self.tabs.find(is_wanted) {
            if let TabContent::Table { filter, .. } = &wanted.content
                && !filter.is_empty()
            {
                match &self.tabs.list[index].view {
                    Tab::Table(tab) => tab.update(cx, |tab, cx| tab.filter(filter.clone(), window, cx)),
                    Tab::Waiting(tab) => tab.update(cx, |tab, _| tab.saved.content = wanted.content),
                    _ => {}
                }
            }
            self.tabs.list[index].preview &= wanted.preview;
            self.show_tab(index, !wanted.preview, window, cx);
            return true;
        }
        match self.build(&wanted, window, cx) {
            Ok(view) => {
                let tab = OpenTab { view, pinned: wanted.pinned, preview: wanted.preview };
                let index = match self.tabs.list.iter().position(|tab| tab.preview).filter(|_| tab.preview) {
                    Some(index) => {
                        self.tabs.list[index] = tab;
                        index
                    }
                    None => self.tabs.insert(self.tabs.active + 1, tab),
                };
                self.show_tab(index, !wanted.preview, window, cx);
            }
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
    pub(super) fn add_tab(&mut self, view: Tab, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.tabs.insert(self.tabs.active + 1, OpenTab { view, pinned: false, preview: false });
        self.activate(index, window, cx);
    }

    pub(super) fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.show_tab(index, true, window, cx);
    }

    fn show_tab(&mut self, index: usize, takes_focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.active = index;
        self.wake(window, cx);
        if takes_focus {
            self.focus_tab(window, cx);
        }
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
                self.tabs.list[self.tabs.active].view = tab;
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

    /// Closes tabs, after a question if that would lose something.
    pub(super) fn request_close(&mut self, which: Which, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let tabs = self.tabs.to_close(which, index, cx);
        let unsaved: Vec<String> = tabs.iter().filter_map(|tab| tab.unsaved(cx)).collect();
        if unsaved.is_empty() {
            return self.close(&tabs, window, cx);
        }
        let title = if tabs.len() == 1 { "Close Tab?" } else { "Close Tabs?" };
        let question = Question { title, message: unsaved.join("\n"), button: "Close" };
        self.confirm(question, window, cx, move |app, window, cx| app.close(&tabs, window, cx));
    }

    fn close(&mut self, tabs: &[Tab], window: &mut Window, cx: &mut Context<Self>) {
        for tab in tabs {
            if let Tab::Console(tab) = tab
                && let Err(error) = tab.update(cx, |tab, cx| tab.save_console(cx))
            {
                // The text is only in this tab, so a failed save has to keep it open.
                self.show(Err(error), cx);
                continue;
            }
            let Some(index) = self.tabs.position(tab.id()) else { continue };
            let saved = self.tabs.list[index].saved(cx);
            self.tabs.closed.extend(saved.map(|saved| (index, saved)));
            self.tabs.remove(index);
        }
        let too_many = self.tabs.closed.len().saturating_sub(MAX_CLOSED);
        self.tabs.closed.drain(..too_many);
        self.activate(self.tabs.active, window, cx);
    }

    /// Opens the tab that was closed last, at its old place.
    pub(super) fn reopen_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some((index, saved)) = self.tabs.closed.pop() {
            let is_open = self.tabs.iter().any(|tab| tab.saved(cx).is_some_and(|open| open.is_same_as(&saved)));
            // What it has shown can be gone by now.
            if let Some(view) = self.place_for(&saved, window, cx).filter(|_| !is_open) {
                let index = self.tabs.insert(index, OpenTab { view, pinned: saved.pinned, preview: false });
                return self.activate(index, window, cx);
            }
        }
    }

    // ------------------------------------------------------------------------
    // Order
    // ------------------------------------------------------------------------

    /// Goes to the tab next to this one. After the last one comes the first.
    pub(super) fn step_tab(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.tabs.list.len();
        if count > 0 {
            let step = if forward { 1 } else { count - 1 };
            self.activate((self.tabs.active + step) % count, window, cx);
        }
    }

    /// Pinned tabs are on the left, and stay when others are closed.
    pub(super) fn toggle_pin(&mut self, index: usize, cx: &mut Context<Self>) {
        let pinned = self.tabs.list.iter().enumerate().filter(|(other, tab)| tab.pinned && *other != index).count();
        if index < self.tabs.list.len() {
            self.tabs.rearrange(index, pinned, |tab| (tab.pinned, tab.preview) = (!tab.pinned, false));
            self.save_tabs(cx);
            cx.notify();
        }
    }

    fn move_tab(&mut self, tab: EntityId, to: usize, cx: &mut Context<Self>) {
        if let Some(from) = self.tabs.position(tab) {
            self.tabs.rearrange(from, to, |tab| tab.preview = false);
            self.save_tabs(cx);
            cx.notify();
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
        while let Some(index) = self.tabs.find(|tab| which(tab, cx)) {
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
            let (pinned, preview) = (saved.pinned, saved.preview);
            if let Some(view) = self.place_for(&saved, window, cx) {
                if index <= active {
                    self.tabs.active = self.tabs.list.len();
                }
                self.tabs.list.push(OpenTab { view, pinned, preview });
            }
        }
        if !self.tabs.list.is_empty() {
            self.activate(self.tabs.active, window, cx);
        }
    }

    /// A tab that opens when the user looks at it. `None` if its data source or console is gone.
    fn place_for(&mut self, saved: &SavedTab, window: &mut Window, cx: &mut Context<Self>) -> Option<Tab> {
        if let TabContent::Console(name) = &saved.content {
            self.workspace.read(cx).console(saved.source, name)?;
        }
        let source = self
            .workspace
            .update(cx, |workspace, _| workspace.database_source(saved.source, saved.database.as_deref()))?;
        let waiting = cx.new(|cx| WaitingTab::new(source, saved.clone(), &self.workspace, cx));
        cx.subscribe_in(&waiting, window, Self::try_again).detach();
        Some(Tab::Waiting(waiting))
    }

    /// Tabs are saved with every change, as an app can also end without a word.
    pub(super) fn save_tabs(&mut self, cx: &App) {
        // Who changes something in a tab wants to keep it.
        for tab in self.tabs.list.iter_mut().filter(|tab| tab.preview) {
            tab.preview = tab.view.unsaved(cx).is_none();
        }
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
        let views: Vec<&Tab> = self.tabs.iter().collect();
        let titles = titles(&views, cx);
        let tabs = self.tabs.list.iter().zip(&titles).enumerate();
        let tabs: Vec<AnyElement> = tabs.map(|(index, (tab, title))| self.tab(index, tab, title, cx)).collect();
        let count = tabs.len();
        let list = h_flex()
            .id("tabs")
            .flex_1()
            .min_w_0()
            .h_full()
            .gap(px(4.))
            .overflow_x_scroll()
            .track_scroll(&self.tabs.scroll)
            .on_drop(cx.listener(move |app, dragged: &DraggedTab, _, cx| app.move_tab(dragged.id, count, cx)))
            .children(tabs);
        toolbar(cx).h(TAB_BAR_HEIGHT).child(list).child(self.all_tabs(titles, cx))
    }

    fn tab(&self, index: usize, tab: &OpenTab, title: &SharedString, cx: &mut Context<Self>) -> AnyElement {
        let (view, colors) = (&tab.view, palette(cx));
        let selected = index == self.tabs.active;
        let shown = if view.is_unsaved_file(cx) { format!("{title} •").into() } else { title.clone() };
        let [.., full_name] = view.names(cx);
        let dragged = DraggedTab { id: view.id(), title: title.clone() };
        let drop_edge = colors.accent;
        let element = widgets::tab(("tab", index).into(), view.icon(cx), view.tint(colors, cx), shown, selected, cx)
            .when(tab.preview, |tab| tab.border_dashed().border_color(colors.tab_edge))
            .on_click(cx.listener(move |app, event: &ClickEvent, window, cx| {
                app.tabs.list[index].preview &= event.click_count() < 2;
                app.activate(index, window, cx);
            }))
            .tooltip(move |window, cx| Tooltip::new(full_name.clone()).build(window, cx))
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            .drag_over::<DraggedTab>(move |style, _, _, _| style.border_color(drop_edge))
            .on_drop(cx.listener(move |app, dragged: &DraggedTab, _, cx| app.move_tab(dragged.id, index, cx)));
        let app = cx.weak_entity();
        let element = match tab.pinned {
            true => pinned_tab(element, title, cx, cx.listener(move |app, _, _, cx| app.toggle_pin(index, cx))),
            false => closable_tab(element, title, selected, cx, move |window, cx| {
                let _ = app.update(cx, |app, cx| app.request_close(Which::This, index, window, cx));
            }),
        };
        let app = cx.weak_entity();
        element.context_menu(move |menu, _, cx| tab_menu(menu, index, &app, cx)).into_any_element()
    }

    /// A list of the tabs, for when they do not fit into the bar.
    fn all_tabs(&self, titles: Vec<SharedString>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let app = cx.weak_entity();
        let (active, icons) = (self.tabs.active, self.tabs.iter().map(|tab| tab.icon(cx)).collect::<Vec<_>>());
        let button = icon_button(IconName::ChevronDown, "All Tabs", true, cx);
        opens_menu(button, move |menu, _, _| {
            let menu = menu.scrollable(true).max_h(px(480.)).check_side(Side::Right);
            titles.iter().zip(&icons).enumerate().fold(menu, |menu, (index, (title, icon))| {
                let app = app.clone();
                let go = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let _ = app.update(cx, |app, cx| app.activate(index, window, cx));
                };
                let icon = Icon::new(*icon).size(px(15.));
                menu.item(PopupMenuItem::new(title.clone()).icon(icon).checked(index == active).on_click(go))
            })
        })
    }
}

/// A tab on its way to another place, which follows the pointer.
#[derive(Clone)]
struct DraggedTab {
    id: EntityId,
    title: SharedString,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        div()
            .px(px(10.))
            .py(px(4.))
            .rounded(px(6.))
            .bg(colors.tab_selected)
            .border_1()
            .border_color(colors.tab_edge)
            .text_size(TEXT)
            .text_color(colors.text)
            .child(self.title.clone())
    }
}

fn tab_menu(menu: PopupMenu, index: usize, app: &WeakEntity<MainWindow>, cx: &App) -> PopupMenu {
    let Some(entity) = app.upgrade() else { return menu };
    let tabs = &entity.read(cx).tabs;
    let Some(tab) = tabs.list.get(index) else { return menu };
    let item =
        |label: &'static str, enabled: bool, run: fn(&mut MainWindow, usize, &mut Window, &mut Context<MainWindow>)| {
            let app = app.clone();
            PopupMenuItem::new(label).disabled(!enabled).on_click(move |_, window, cx| {
                let _ = app.update(cx, |app, cx| run(app, index, window, cx));
            })
        };
    let menu = Which::ALL.into_iter().fold(menu, |menu, which| {
        let app = app.clone();
        let close = PopupMenuItem::new(which.label()).disabled(tabs.to_close(which, index, cx).is_empty());
        menu.item(close.on_click(move |_, window, cx| {
            let _ = app.update(cx, |app, cx| app.request_close(which, index, window, cx));
        }))
    });
    let pin = if tab.pinned { "Unpin Tab" } else { "Pin Tab" };
    menu.separator().item(item(pin, true, |app, index, _, cx| app.toggle_pin(index, cx))).separator().item(item(
        "Reopen Closed Tab",
        !tabs.closed.is_empty(),
        |app, _, window, cx| app.reopen_tab(window, cx),
    ))
}
