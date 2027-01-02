//! The keys of a Redis database, and next to them what is in the selected one.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, SharedString, Subscription, Window,
    assets::IconName,
    component::{
        Sizable as _, Size, h_flex,
        input::{InputEvent, InputState},
        resizable::{h_resizable, resizable_panel},
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    px,
};
use ripgrip_db::{
    DataSource, Engine, ResultSet, Value,
    keys::{Browse, KeyFacts, KeyKind, is_pattern, typeable},
};

use crate::{
    action::{Action, CopiedResult, size_text, time_text},
    backend::{Command, Event, Rows, SessionHandle},
    data_view::{DataEvent, DataView, edit_buttons, notes, panel_toggles, picture_toggles, totals, view_options},
    files::choose_new_file,
    grid::{GridEvent, GridModel as _, KeyAction},
    groups_view::{GroupsView, entries},
    journal::Journal,
    key_dialogs::{DeleteForm, ExpiryForm, KeyNameForm, NewKeyForm},
    key_folders::{FolderChosen, KeyFolders},
    language::{self, counted, tr},
    pages::{PageMove, Pages, pager},
    results::{Target, copy_as, export_menus, exported},
    settings::{self, settings},
    table_data::TableData,
    table_tab::read_only_mark,
    theme::{dp, palette},
    widgets::{
        bottom_bar, choice, error_bar, icon_button, small_text, spinner, text_field, tinted_icon_button, toggle_button,
        toolbar, toolbar_separator,
    },
    workspace::Workspace,
};

pub struct RedisTab {
    pub source: DataSource,
    workspace: Entity<Workspace>,
    pattern: Entity<InputState>,
    kind: Option<KeyKind>,
    keys: Entity<Pane>,
    value: Entity<Pane>,
    folders: Entity<KeyFolders>,
    /// All its sessions write into the same one.
    journal: Entity<Journal>,
    /// The key that was selected last, with its type.
    selected: Option<(Value, Value)>,
    _subscriptions: [Subscription; 9],
}

impl EventEmitter<Action> for RedisTab {}

impl Focusable for RedisTab {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.keys.read(cx).data.focus_handle(cx)
    }
}

impl RedisTab {
    pub fn new(workspace: &Entity<Workspace>, source: DataSource, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let pattern = cx.new(|cx| InputState::new(window, cx));
        settings::hint(&pattern, || tr!("All keys, or a pattern such as user:*"), window, cx);
        // Each has a connection of its own. So a look at a value does not lose the place among
        // the keys, which the server only finds again by going through all of them.
        let journal = cx.new(Journal::new);
        let [keys, value] = [(); 2].map(|()| cx.new(|cx| Pane::new(workspace, &journal, &source, window, cx)));
        let backend = workspace.read(cx).backend.clone();
        let folders = cx.new(|cx| KeyFolders::new(&backend, journal.clone(), &source, window, cx));
        let grid = keys.read(cx).data.read(cx).grid.clone();
        let subscriptions = [
            cx.observe(&keys, |tab, _, cx| tab.read_folders(cx)),
            cx.subscribe(&folders, |_, _, action: &Action, cx| cx.emit(action.clone())),
            cx.subscribe_in(&folders, window, |tab, _, FolderChosen(pattern), window, cx| {
                tab.pattern.update(cx, |field, cx| field.set_value(pattern.clone(), window, cx));
                tab.find(cx);
            }),
            cx.subscribe(&pattern, |tab, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    tab.find(cx);
                }
            }),
            cx.observe_in(&grid, window, |tab, _, window, cx| tab.follow(window, cx)),
            cx.subscribe_in(&grid, window, |tab, _, event: &GridEvent, window, cx| {
                if let GridEvent::Keys(action) = event {
                    tab.change_keys(*action, window, cx);
                }
            }),
            cx.subscribe(&keys, |_, _, action: &Action, cx| cx.emit(action.clone())),
            cx.subscribe(&value, |_, _, action: &Action, cx| cx.emit(action.clone())),
            cx.observe_in(workspace, window, |tab, workspace, window, cx| {
                if let Some(source) = workspace.read(cx).source(tab.source.id).filter(|s| **s != tab.source).cloned() {
                    for pane in [&tab.keys, &tab.value] {
                        pane.update(cx, |pane, cx| pane.set_source(&source, &workspace, window, cx));
                    }
                    let backend = workspace.read(cx).backend.clone();
                    tab.folders.update(cx, |folders, cx| folders.set_source(&backend, &source, window, cx));
                    tab.source = source;
                    cx.notify();
                }
            }),
        ];
        let mut tab = Self {
            source,
            workspace: workspace.clone(),
            pattern,
            kind: None,
            keys,
            value,
            folders,
            journal,
            selected: None,
            _subscriptions: subscriptions,
        };
        tab.find(cx);
        tab
    }

    /// What its sessions have done.
    pub fn journal(&self) -> Entity<Journal> {
        self.journal.clone()
    }

    /// Shows these keys, as if the user had asked for them here.
    pub fn look_for(&mut self, pattern: &str, kind: Option<KeyKind>, window: &mut Window, cx: &mut Context<Self>) {
        self.pattern.update(cx, |field, cx| field.set_value(typeable(pattern), window, cx));
        self.kind = kind;
        self.find(cx);
    }

    /// Shows the keys that match.
    fn find(&mut self, cx: &mut Context<Self>) {
        let pattern = self.pattern.read(cx).value().trim().to_owned();
        self.folders.update(cx, |folders, cx| folders.show(&pattern, cx));
        let browse = Browse::Keys { pattern, kind: self.kind };
        let name = format!("db{}", self.source.database_number());
        self.keys.update(cx, |pane, cx| pane.show(name.into(), browse, cx));
    }

    /// Fills the folders once they are visible. The list comes first, also because it asks for a
    /// missing password.
    fn read_folders(&mut self, cx: &mut Context<Self>) {
        if settings(cx).key_folders && self.keys.read(cx).shown.is_some() {
            self.folders.update(cx, KeyFolders::start);
        }
    }

    fn toggle_folders(&mut self, cx: &mut Context<Self>) {
        let saved = settings::change(&self.workspace, cx, |settings| settings.key_folders = !settings.key_folders);
        if let Err(error) = saved {
            cx.emit(Action::error(tr!(
                "The settings could not be saved: {error}",
                error = language::message(&error.message)
            )));
        }
        self.read_folders(cx);
        cx.notify();
    }

    /// Shows what is in the selected key.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.keys.read(cx).data.read(cx);
        let Some((row, _)) = view.grid.read(cx).current(cx) else { return };
        let data = view.data(cx);
        let selected = (data.value(row, 0).clone(), data.value(row, 1).clone());
        if self.selected.as_ref() == Some(&selected) {
            return;
        }
        let name = SharedString::from(selected.0.display().unwrap_or_default());
        let type_name = selected.1.display().unwrap_or_default();
        let key = key_name(&selected.0);
        self.selected = Some(selected);
        let browse = KeyKind::from_type_name(&type_name).map(|kind| Browse::Value { key, kind });
        // The way back to a key with edits must not ask whether to throw them away.
        if browse.is_some() && self.value.read(cx).wanted().map(|page| &page.browse) == browse.as_ref() {
            return;
        }
        self.value.update(cx, |pane, cx| {
            pane.before_loading(window, cx, move |pane, cx| match &browse {
                Some(browse) => pane.show(name.clone(), browse.clone(), cx),
                None => {
                    let message = tr!("The type {type} cannot be shown", type = type_name);
                    pane.show_message(name.clone(), message, cx);
                }
            });
        });
        cx.notify();
    }

    /// Opens the dialog that does this, for the selected keys if it needs some.
    fn change_keys(&mut self, action: KeyAction, window: &mut Window, cx: &mut Context<Self>) {
        if self.source.read_only {
            return;
        }
        let view = self.keys.read(cx).data.read(cx);
        let (grid, data) = (view.grid.read(cx), view.data(cx));
        let rows: Vec<usize> = grid.selected_rows(cx).into_iter().flatten().collect();
        let keys: Vec<_> = rows.iter().map(|row| key_name(data.value(*row, 0))).collect();
        let (source, workspace, tab) = (self.source.clone(), self.workspace.clone(), cx.weak_entity());
        match action {
            KeyAction::New => self.before_leaving(window, cx, move |window, cx| {
                let tab = tab.clone();
                let on_done = move |name: String, kind, _: &mut Window, cx: &mut App| {
                    let message = tr!("{name} created", name);
                    let _ = tab.update(cx, |tab, cx| tab.made(name, Some(kind), None, message, cx));
                };
                NewKeyForm::open(source.clone(), &workspace, on_done, window, cx);
            }),
            KeyAction::Rename | KeyAction::Duplicate => {
                let Some((row, _)) = grid.current(cx) else { return };
                let key = data.value(row, 0);
                let (old, key) = (key.display().unwrap_or_default(), key_name(key));
                let kind = data.value(row, 1).display().and_then(|name| KeyKind::from_type_name(&name));
                let is_copy = action == KeyAction::Duplicate;
                self.before_leaving(window, cx, move |window, cx| {
                    let (tab, old) = (tab.clone(), old.clone());
                    let gone = (!is_copy).then(|| key.clone());
                    let on_done = move |name: String, _: &mut Window, cx: &mut App| {
                        let message = match is_copy {
                            true => tr!("{old} copied to {name}", old, name),
                            false => tr!("{old} renamed to {name}", old, name),
                        };
                        let _ = tab.update(cx, |tab, cx| tab.made(name, kind, gone.clone(), message, cx));
                    };
                    KeyNameForm::open(key.clone(), is_copy, source.clone(), &workspace, on_done, window, cx);
                });
            }
            _ if keys.is_empty() => {}
            KeyAction::Delete => {
                let deleted = keys.clone();
                let on_done = move |_: &mut Window, cx: &mut App| {
                    let _ = tab.update(cx, |tab, cx| tab.deleted(&deleted, cx));
                };
                DeleteForm::open(keys, source, &workspace, on_done, window, cx);
            }
            KeyAction::ChangeExpiry => {
                let first = data.value(rows[0], 2);
                let is_same = rows.iter().all(|row| data.value(*row, 2) == first);
                let seconds = first.display().filter(|_| is_same).and_then(|seconds| seconds.parse().ok());
                let message = tr!("Expiry of {keys} changed", keys = counted(keys.len(), "key"));
                let on_done = move |_: &mut Window, cx: &mut App| {
                    let _ = tab.update(cx, |tab, cx| {
                        cx.emit(Action::info(message.clone()));
                        cx.emit(Action::DataSaved);
                        tab.keys.update(cx, Pane::reload);
                        tab.value.read(cx).describe();
                    });
                };
                ExpiryForm::open(keys, seconds, source, &workspace, on_done, window, cx);
            }
        }
    }

    /// Opens a dialog that ends with another key in the value pane, after asking if that would
    /// throw away edits.
    fn before_leaving(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        open: impl Fn(&mut Window, &mut App) + 'static,
    ) {
        let data = self.value.read(cx).data.clone();
        let open = Rc::new(open);
        data.update(cx, |data, cx| {
            data.before_loading(window, cx, move |window, cx| {
                // The question has to be closed first, or it would close the dialog in its place.
                let open = open.clone();
                window.defer(cx, move |window, cx| open(window, cx));
            });
        });
    }

    /// Shows a key that was just made. If it is one with a new name, `gone` is the old one.
    fn made(
        &mut self,
        name: String,
        kind: Option<KeyKind>,
        gone: Option<Vec<u8>>,
        message: String,
        cx: &mut Context<Self>,
    ) {
        cx.emit(Action::info(message));
        let gone = gone.as_slice();
        self.folders.update(cx, |folders, cx| folders.changed(gone, Some(name.as_bytes()), cx));
        match kind {
            Some(kind) => {
                // As the grid will have it, so that a click there does not load it again.
                self.selected = Some((Value::Text(name.clone()), Value::Text(kind.type_name().into())));
                let browse = Browse::Value { key: name.clone().into_bytes(), kind };
                self.value.update(cx, |pane, cx| pane.show(name.into(), browse, cx));
            }
            None => {
                self.selected = None;
                self.value.update(cx, Pane::clear);
            }
        }
        self.keys_changed(cx);
    }

    /// Makes the tab forget keys that are gone.
    fn deleted(&mut self, keys: &[Vec<u8>], cx: &mut Context<Self>) {
        cx.emit(Action::info(tr!("{keys} deleted", keys = counted(keys.len(), "key"))));
        self.folders.update(cx, |folders, cx| folders.changed(keys, None, cx));
        // The pane can still show another key than the selected one, if that has edits.
        let shown = match self.value.read(cx).wanted().map(|page| &page.browse) {
            Some(Browse::Value { key, .. }) => Some(key.clone()),
            _ => self.selected.as_ref().map(|(key, _)| key_name(key)),
        };
        if shown.is_some_and(|key| keys.contains(&key)) {
            self.selected = None;
            self.value.update(cx, Pane::clear);
        }
        self.keys_changed(cx);
    }

    /// Loads the list of keys again, and how many there are.
    fn keys_changed(&mut self, cx: &mut Context<Self>) {
        self.keys.update(cx, |pane, cx| {
            // Otherwise another key can move into the selection, and the next press would delete it.
            pane.data.read(cx).grid.clone().update(cx, |grid, cx| grid.clear_selection(cx));
            pane.reload(cx);
        });
        let root = self.source.root();
        self.workspace.update(cx, |workspace, cx| workspace.refresh(root, cx));
        cx.emit(Action::DataSaved);
        cx.notify();
    }

    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for pane in [&self.keys, &self.value] {
            pane.update(cx, |pane, cx| pane.before_loading(window, cx, Pane::reload));
        }
        if settings(cx).key_folders {
            self.folders.update(cx, KeyFolders::reload);
        }
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.value.update(cx, |pane, cx| pane.data.update(cx, |data, cx| data.submit(window, cx)));
    }

    /// Why closing this tab would lose something.
    pub fn unsaved(&self, cx: &App) -> Option<String> {
        let pane = self.value.read(cx);
        let count = pane.data.read(cx).unsaved(cx);
        (count > 0)
            .then(|| tr!("{name}: {changes} not submitted.", name = pane.name, changes = counted(count, "change")))
    }

    fn filter_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let kinds = std::iter::once(None).chain(KeyKind::ALL.map(Some));
        let label = |kind: Option<KeyKind>| {
            kind.map_or(tr!("All Types").into(), |kind| language::message(kind.label())).into_owned().into()
        };
        let tab = cx.weak_entity();
        let kind = choice(tr!("Type"), kinds, self.kind, label, move |kind, _, cx| {
            let _ = tab.update(cx, |tab, cx| {
                tab.kind = kind;
                tab.find(cx);
            });
        });
        let pattern = text_field(&self.pattern).aria_label(tr!("Find keys")).with_size(Size::Small);
        let folders = toggle_button(IconName::FolderTree, tr!("Folders"), settings(cx).key_folders, cx);
        toolbar(cx)
            .child(folders.on_click(cx.listener(|tab, _, _, cx| tab.toggle_folders(cx))))
            .child(div().flex_1().min_w_0().child(pattern))
            .child(kind)
    }
}

/// As Redis has it.
fn key_name(cell: &Value) -> Vec<u8> {
    cell.clone().into_bytes()
}

impl Render for RedisTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let value = match self.selected {
            Some(_) => self.value.clone().into_any_element(),
            None => {
                let hint = small_text(tr!("Select a key to see its value"), colors.text_faint);
                h_flex().size_full().justify_center().child(hint).into_any_element()
            }
        };
        let keys =
            v_flex().size_full().child(self.filter_bar(cx)).child(div().flex_1().min_h_0().child(self.keys.clone()));
        let value = div().size_full().border_l_1().border_color(colors.border).child(value);
        // Each of them remembers the sizes of its panels.
        let has_folders = settings(cx).key_folders;
        h_resizable(if has_folders { "redis-split-folders" } else { "redis-split" })
            .when(has_folders, |split| {
                let folders = div().size_full().border_r_1().border_color(colors.border).child(self.folders.clone());
                split.child(resizable_panel().size(px(200.)).size_range(px(130.)..px(1000.)).child(folders))
            })
            .child(resizable_panel().size(px(360.)).size_range(px(220.)..px(2000.)).child(keys))
            .child(resizable_panel().size_range(px(220.)..px(4000.)).child(value))
    }
}

// ----------------------------------------------------------------------------
// One half of the tab
// ----------------------------------------------------------------------------

/// Shows the keys or a value, page by page.
struct Pane {
    source: DataSource,
    session: SessionHandle,
    /// Names the pane and exported files.
    name: SharedString,
    /// What was asked for last. `None` if there is only a message to show.
    page: Option<Page>,
    /// What is on the screen.
    shown: Option<Page>,
    /// Waits until the session is done. The user can go through keys faster than they load.
    next: Option<Page>,
    busy: bool,
    data: Entity<DataView>,
    error: Option<String>,
    notice: Option<String>,
    /// What was last heard about a key. It may be about one that was here before.
    facts: Option<(Vec<u8>, KeyFacts)>,
    workspace: Entity<Workspace>,
    /// Look at the groups of streams, and not at their entries.
    show_groups: bool,
    pages: Pages,
    /// Those of the stream that was shown last.
    groups: Option<(Entity<GroupsView>, Subscription)>,
    _subscriptions: [Subscription; 2],
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Page {
    browse: Browse,
    offset: usize,
}

impl Page {
    fn is_text(&self) -> bool {
        matches!(&self.browse, Browse::Value { kind, .. } if kind.is_single())
    }

    fn is_value(&self) -> bool {
        matches!(self.browse, Browse::Value { .. })
    }
}

impl EventEmitter<Action> for Pane {}

impl Pane {
    fn new(
        workspace: &Entity<Workspace>,
        journal: &Entity<Journal>,
        source: &DataSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let backend = workspace.read(cx).backend.clone();
        let data =
            cx.new(|cx| DataView::new(TableData::default(), Engine::Redis, "keys", window, cx).refreshable(true));
        data.update(cx, |data, _| data.set_source(workspace, source.id));
        let subscriptions = [
            cx.subscribe(&data, |pane, _, event: &DataEvent, cx| match event {
                &DataEvent::Sort { column, adds } => pane.data.update(cx, |data, cx| data.sort(column, adds, cx)),
                DataEvent::Submit(_) if pane.busy => {}
                DataEvent::Submit(_) => {
                    if let Some(edit) = pane.data.read(cx).data(cx).key_edit() {
                        pane.send(Command::ChangeKey(edit), cx);
                    }
                }
                DataEvent::Refused(problem) => {
                    pane.error = Some(problem.clone());
                    cx.notify();
                }
                DataEvent::Reverted => pane.error = None,
                DataEvent::Refresh if pane.busy || pane.error.is_some() => {}
                DataEvent::Refresh => pane.reload(cx),
                DataEvent::Tell(status) => cx.emit(Action::Status(status.clone())),
                // Rows lead nowhere else, and the next key has other columns.
                DataEvent::Follow { .. }
                | DataEvent::ExportRelated(_)
                | DataEvent::Filter(_)
                | DataEvent::Summarize { .. }
                | DataEvent::Choose(_)
                | DataEvent::Arranged => {}
            }),
            cx.observe(&data, |_, _, cx| cx.notify()),
        ];
        Self {
            source: source.clone(),
            session: backend.session_in(journal.clone(), source, window, cx, Self::on_event),
            name: SharedString::default(),
            page: None,
            shown: None,
            next: None,
            busy: false,
            data,
            error: None,
            notice: None,
            facts: None,
            workspace: workspace.clone(),
            show_groups: false,
            pages: Pages::default(),
            groups: None,
            _subscriptions: subscriptions,
        }
    }

    /// The stream that is asked for, if it is one.
    fn stream(&self) -> Option<&Vec<u8>> {
        match &self.wanted()?.browse {
            Browse::Value { key, kind: KeyKind::Stream } => Some(key),
            _ => None,
        }
    }

    /// The groups of this stream, if they should be on the screen.
    fn groups(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<GroupsView>> {
        let key = self.stream().filter(|_| self.show_groups)?.clone();
        if let Some((groups, _)) = self.groups.as_ref().filter(|(groups, _)| groups.read(cx).key == key) {
            return Some(groups.clone());
        }
        let groups =
            cx.new(|cx| GroupsView::new(key, self.session.journal.clone(), &self.source, &self.workspace, window, cx));
        let actions = cx.subscribe(&groups, |_, _, action: &Action, cx| cx.emit(action.clone()));
        self.groups = Some((groups.clone(), actions));
        Some(groups)
    }

    /// Goes on with changed settings.
    fn set_source(
        &mut self,
        source: &DataSource,
        workspace: &Entity<Workspace>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let backend = workspace.read(cx).backend.clone();
        self.session = backend.session_in(self.session.journal.clone(), source, window, cx, Self::on_event);
        let old = std::mem::replace(&mut self.source, source.clone());
        self.data.update(cx, |data, cx| data.follow_source(&old, source, cx));
        (self.busy, self.groups) = (false, None);
        if self.data.read(cx).unsaved(cx) == 0 {
            return self.reload(cx);
        }
        // Edits are worth more than a fresh look. They stay, as long as they may be saved.
        if source.read_only {
            self.data.update(cx, |view, cx| view.change(cx, |data| data.target = None));
        }
        cx.notify();
    }

    /// Loads something else, after asking if that would throw away edits.
    fn before_loading(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        load: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) {
        let pane = cx.weak_entity();
        self.data.update(cx, |data, cx| {
            data.before_loading(window, cx, move |_, cx| {
                let _ = pane.update(cx, |pane, cx| load(pane, cx));
            });
        });
    }

    /// What the user asked for last.
    fn wanted(&self) -> Option<&Page> {
        self.next.as_ref().or(self.page.as_ref())
    }

    /// What may be on the screen. The value of one key must not stand below the name of another,
    /// not even while that one loads.
    fn visible(&self) -> Option<&Page> {
        let wanted = &self.wanted()?.browse;
        self.shown.as_ref().filter(|shown| shown.browse == *wanted || matches!(wanted, Browse::Keys { .. }))
    }

    fn show(&mut self, name: SharedString, browse: Browse, cx: &mut Context<Self>) {
        self.name = name;
        self.load(Page { browse, offset: 0 }, cx);
    }

    fn show_message(&mut self, name: SharedString, message: String, cx: &mut Context<Self>) {
        (self.name, self.page, self.shown, self.next) = (name, None, None, None);
        (self.notice, self.error) = (Some(message), None);
        cx.notify();
    }

    /// Forgets the key, and also what was changed in it.
    fn clear(&mut self, cx: &mut Context<Self>) {
        (self.name, self.page, self.shown, self.next) = (SharedString::default(), None, None, None);
        (self.notice, self.error) = (None, None);
        self.data.update(cx, |data, cx| data.replace(TableData::default(), false, cx));
        cx.notify();
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(page) = self.next.take().or_else(|| self.page.clone()) {
            self.load(page, cx);
        }
    }

    fn load(&mut self, page: Page, cx: &mut Context<Self>) {
        cx.notify();
        if self.busy {
            self.next = Some(page);
            return;
        }
        let window = self.pages.window(page.offset, cx);
        let browse = page.browse.clone();
        self.page = Some(page);
        self.send(Command::Browse { browse, window }, cx);
    }

    fn send(&mut self, command: Command, cx: &mut Context<Self>) {
        (self.busy, self.error, self.notice) = (true, None, None);
        if matches!(command, Command::Browse { .. } | Command::ChangeKey(_)) {
            self.data.update(cx, |view, cx| view.lock(true, cx));
        }
        self.session.send(command);
        cx.notify();
    }

    fn done(&mut self, cx: &mut Context<Self>) {
        self.busy = false;
        self.data.update(cx, |view, cx| view.lock(false, cx));
    }

    fn on_event(&mut self, event: Event, _: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Browsed { result, notices } => {
                self.done(cx);
                // The user is already somewhere else.
                if let Some(next) = self.next.take() {
                    return self.load(next, cx);
                }
                match result {
                    Ok(result) if self.page.is_some() => self.loaded(result, notices, cx),
                    Ok(_) => {}
                    Err(error) => {
                        if let Some(question) = Action::question(self.source.id, &error) {
                            cx.emit(question);
                        }
                        self.error = Some(error.message);
                    }
                }
            }
            Event::Exported(result) => {
                self.done(cx);
                cx.emit(exported(result));
                if let Some(next) = self.next.take() {
                    self.load(next, cx);
                }
            }
            Event::Applied(result) => {
                self.done(cx);
                let problem = result.err().map(|error| error.message);
                if problem.is_none() {
                    cx.emit(Action::info(tr!("Changes to {name} submitted", name = self.saved_name(cx))));
                    cx.emit(Action::DataSaved);
                    self.data.update(cx, |view, cx| view.change(cx, TableData::accept));
                }
                match (self.next.take(), problem) {
                    (Some(next), problem) => {
                        // The user is already somewhere else, where the message would make no sense.
                        problem.into_iter().for_each(|problem| cx.emit(Action::error(problem)));
                        self.load(next, cx);
                    }
                    (None, None) => self.reload(cx),
                    (None, problem) => self.error = problem,
                }
            }
            Event::KeyDescribed { key, facts } => self.facts = Some((key, facts)),
            // This session does nothing else.
            _ => {}
        }
        cx.notify();
    }

    /// The key whose changes were sent.
    fn saved_name(&self, cx: &App) -> String {
        let edit = self.data.read(cx).data(cx).key_edit();
        edit.map(|edit| String::from_utf8_lossy(&edit.key).into_owned()).unwrap_or_default()
    }

    fn loaded(&mut self, result: ResultSet, notices: Vec<String>, cx: &mut Context<Self>) {
        self.notice = Some(notices.join(" ")).filter(|text| !text.is_empty());
        if let Some(Page { browse: Browse::Keys { pattern, .. }, .. }) = &self.page
            && result.rows.is_empty()
            && !is_pattern(pattern)
        {
            self.notice = Some(tr!("No key found. * stands for any text").into());
        }
        let reloaded = self.shown == self.page;
        let same_columns = self.data.read(cx).data(cx).result.columns == result.columns;
        let old = self.data.read(cx).data(cx).arrangement().clone();
        let arrangement = if same_columns { old } else { old.without_columns() };
        let is_text = self.page.as_ref().is_some_and(Page::is_text);
        let data = match &self.page {
            Some(Page { browse: Browse::Value { key, kind }, .. }) => {
                // To save the start of a text would throw away the rest.
                let is_whole = !(is_text && result.has_more);
                let can_edit = !self.source.read_only && is_whole;
                TableData::of_key(result, arrangement, key, *kind, can_edit)
            }
            _ => TableData::of_keys(result, arrangement, !self.source.read_only),
        };
        self.data.update(cx, |view, cx| {
            view.show_alone(is_text, cx);
            view.replace(data, reloaded, cx);
        });
        self.shown = self.page.clone();
        self.describe();
    }

    /// Asks about the key, now that its value is here. This may take a moment without a sign of it.
    fn describe(&self) {
        if let Some(Page { browse: Browse::Value { key, kind }, .. }) = &self.page {
            self.session.send(Command::DescribeKey { key: key.clone(), kind: *kind });
        }
    }

    fn export(&mut self, target: Target, window: &Window, cx: &mut Context<Self>) {
        let Some(Page { browse, .. }) = self.visible().cloned() else { return };
        // Names of keys often have colons, which Windows does not allow in those of files.
        let name = self.name.replace([':', '/', '\\', '*', '?', '"', '<', '>', '|'], "_");
        match target {
            Target::Clipboard(format) => {
                let data = self.data.read(cx).data(cx);
                let table = data.exported(&name, &data.columns_for(false), settings(cx).export);
                for action in copy_as(&data.result, format, self.source.engine, table) {
                    cx.emit(action);
                }
            }
            Target::Options(options) => cx.emit(Action::ChangeExport(options)),
            Target::Table => {
                let loaded = &self.data.read(cx).data(cx).result;
                let result = CopiedResult::new(name, loaded, None, self.source.engine);
                cx.emit(Action::CopyResult { source: self.source.id, result });
            }
            Target::File(format) => choose_new_file(&format.file_name(&name), window, cx, move |pane, path, _, cx| {
                if !pane.busy {
                    let data = pane.data.read(cx).data(cx);
                    let table = data.exported(&name, &data.columns_for(false), settings(cx).export);
                    let rows = Rows::OfRedis(browse.clone());
                    pane.send(Command::Export { rows, table, format, path }, cx);
                }
            }),
        }
    }

    fn controls(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let is_text = self.wanted().is_some_and(Page::is_text);
        let can_edit = self.visible().is_some() && self.data.read(cx).is_editable(cx);
        let result = &self.data.read(cx).data(cx).result;
        let pager = if is_text {
            // It is a single value, so there is nowhere to go.
            let reload = icon_button(IconName::RefreshCw, tr!("Reload"), !self.busy, cx);
            let on_click = cx.listener(|pane, _, window, cx| pane.before_loading(window, cx, Pane::reload));
            reload.on_click(on_click).into_any_element()
        } else {
            let pane = cx.weak_entity();
            let on_move = move |movement: PageMove, window: &mut Window, cx: &mut App| {
                let _ = pane.update(cx, |pane, cx| {
                    let shown = &pane.data.read(cx).data(cx).result;
                    let offset = pane.pages.follow(movement, shown, cx);
                    if let Some((offset, Page { browse, .. })) = offset.zip(pane.page.clone()) {
                        let page = Page { browse, offset };
                        pane.before_loading(window, cx, move |pane, cx| pane.load(page.clone(), cx));
                    }
                });
            };
            pager(&self.pages, result, !self.busy, false, cx, on_move)
        };
        let pane = cx.weak_entity();
        let exports =
            export_menus(self.source.engine, self.data.read(cx).data(cx), true, cx, move |target, window, cx| {
                let _ = pane.update(cx, |pane, cx| pane.export(target, window, cx));
            });
        let cancel = tinted_icon_button(IconName::Square, tr!("Cancel"), true, colors.danger, cx);
        bottom_bar(cx)
            .child(pager)
            .child(toolbar_separator(cx))
            .when(can_edit, |bar| bar.child(edit_buttons(&self.data, !self.busy, window, cx)))
            .when(self.data.read(cx).data(cx).has_keys(), |bar| bar.children(self.key_buttons(cx)))
            // They take turns. With both, the bar of a narrow pane gets a second row, and the buttons jump at each load.
            .when(!self.busy, |bar| bar.child(exports))
            .when(self.busy, |bar| {
                bar.child(spinner(cx)).child(cancel.on_click(cx.listener(|pane, _, _, _| pane.session.cancel())))
            })
            .child(totals(&self.data, cx))
            .children(notes(&self.data, window, cx))
    }

    fn key_buttons(&self, cx: &App) -> [impl IntoElement + use<>; 3] {
        let grid = &self.data.read(cx).grid;
        let selected = grid.read(cx).current(cx).is_some();
        let new = (IconName::Plus, tr!("New Key"), true, KeyAction::New);
        let expiry = (IconName::Timer, tr!("Change Expiry"), selected, KeyAction::ChangeExpiry);
        let delete = (IconName::Trash, tr!("Delete Keys"), selected, KeyAction::Delete);
        [new, expiry, delete].map(|(icon, label, enabled, action)| {
            let grid = grid.clone();
            icon_button(icon, label, enabled, cx)
                .on_click(move |_, _, cx| grid.update(cx, |_, cx| cx.emit(GridEvent::Keys(action))))
        })
    }

    fn content(&self) -> AnyElement {
        match self.visible() {
            Some(_) => self.data.clone().into_any_element(),
            None => div().into_any_element(),
        }
    }
}

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let (title, facts) = match self.wanted() {
            Some(Page { browse: Browse::Value { key, kind }, .. }) => {
                let facts = self.facts.iter().filter(|(about, _)| about == key);
                let facts = facts.flat_map(|(_, facts)| facts_text(*kind, facts));
                (
                    Some(language::message(kind.label()).into_owned()),
                    facts.map(|fact| small_text(fact, colors.text_faint)).collect(),
                )
            }
            Some(_) => (None, Vec::new()),
            None => (Some(String::new()), Vec::new()),
        };
        let is_value = self.wanted().is_some_and(Page::is_value);
        let groups = self.groups(window, cx);
        let toggle = self.stream().is_some().then(|| {
            let toggle = toggle_button(IconName::Users, tr!("Groups of Consumers"), self.show_groups, cx);
            toggle.on_click(cx.listener(|pane, _, _, cx| {
                pane.show_groups = !pane.show_groups;
                cx.notify();
            }))
        });
        let has_rows = is_value && groups.is_none() && !self.wanted().is_some_and(Page::is_text);
        // The buttons below fill the width of the pane, so these have their place next to the name.
        let title = title.map(|kind| {
            toolbar(cx)
                .child(div().min_w_0().truncate().child(self.name.clone()))
                .child(small_text(kind, colors.text_muted))
                .child(h_flex().flex_1().min_w_0().overflow_hidden().gap(dp(10.)).children(facts))
                .when(is_value && self.source.read_only, |bar| bar.child(read_only_mark(cx)))
                .children(toggle)
                .when(has_rows, |bar| {
                    bar.child(view_options(&self.data, cx))
                        .child(picture_toggles(&self.data, window, cx))
                        .child(panel_toggles(&self.data, window, cx))
                })
        });
        let notice = self
            .notice
            .clone()
            .map(|text| div().px(dp(10.)).py(dp(6.)).child(small_text(text, colors.text_muted).whitespace_normal()));
        if let Some(groups) = groups {
            return v_flex().size_full().children(title).child(div().flex_1().min_h_0().w_full().child(groups));
        }
        v_flex()
            .size_full()
            .children(title)
            .children(self.error.clone().map(|error| error_bar(error, cx)))
            .children(notice)
            .child(div().flex_1().min_h_0().w_full().child(self.content()))
            .when(self.wanted().is_some(), |pane| pane.child(self.controls(window, cx)))
    }
}

/// Such as `2 fields`, `72 B in memory` and `expires in 1h`.
fn facts_text(kind: KeyKind, facts: &KeyFacts) -> impl Iterator<Item = String> + use<> {
    let length = facts.length.map(|length| match kind {
        KeyKind::String | KeyKind::Json => counted(length, "byte"),
        KeyKind::Hash => counted(length, "field"),
        KeyKind::List => counted(length, "item"),
        KeyKind::Set | KeyKind::SortedSet => counted(length, "member"),
        KeyKind::Stream => entries(length),
    });
    let memory = facts.memory.map(|bytes| tr!("{size} in memory", size = size_text(bytes)));
    let expiry =
        facts.expiry.map_or(tr!("never expires").into(), |rest| tr!("expires in {time}", time = time_text(rest)));
    [length, memory, Some(expiry)].into_iter().flatten()
}
