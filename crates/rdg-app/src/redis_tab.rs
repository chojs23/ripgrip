//! The keys of a Redis database, and next to them what is in the selected one.

use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, SharedString, Subscription, Window,
    assets::IconName,
    component::{
        Sizable as _, Size, h_flex,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        resizable::{h_resizable, resizable_panel},
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    px, relative,
};
use rdg_db::{
    DataSource, ResultSet, Value, Window as RowWindow,
    document::pretty_json,
    keys::{Browse, KeyKind, is_pattern},
};

use crate::{
    action::Action,
    backend::{Command, Event, Rows, SessionHandle},
    data_view::{DataEvent, DataView, panel_toggles, totals},
    files::choose_new_file,
    grid::GridModel as _,
    results::{PageMove, Target, copy_as, export_menus, exported, page_label, pager},
    settings::settings,
    table_data::{Arrangement, TableData, next_sort},
    theme::{CODE_FONT, code_text, palette},
    widgets::{choice, error_bar, icon_button, small_text, spinner, tinted_icon_button, toolbar, toolbar_separator},
    workspace::Workspace,
};

pub struct RedisTab {
    pub source: DataSource,
    pattern: Entity<InputState>,
    kind: Option<KeyKind>,
    keys: Entity<Pane>,
    value: Entity<Pane>,
    /// The key in the value pane, with its type.
    selected: Option<(Value, Value)>,
    _subscriptions: [Subscription; 5],
}

impl EventEmitter<Action> for RedisTab {}

impl Focusable for RedisTab {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.keys.read(cx).data.focus_handle(cx)
    }
}

impl RedisTab {
    pub fn new(workspace: &Entity<Workspace>, source: DataSource, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let pattern = cx.new(|cx| InputState::new(window, cx).placeholder("All keys, or a pattern such as user:*"));
        // Each has a connection of its own. So a look at a value does not lose the place among
        // the keys, which the server only finds again by going through all of them.
        let [keys, value] = [(); 2].map(|()| cx.new(|cx| Pane::new(workspace, &source, window, cx)));
        let grid = keys.read(cx).data.read(cx).grid.clone();
        let subscriptions = [
            cx.subscribe(&pattern, |tab, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    tab.find(cx);
                }
            }),
            cx.observe(&grid, |tab, _, cx| tab.follow(cx)),
            cx.subscribe(&keys, |_, _, action: &Action, cx| cx.emit(action.clone())),
            cx.subscribe(&value, |_, _, action: &Action, cx| cx.emit(action.clone())),
            cx.observe_in(workspace, window, |tab, workspace, window, cx| {
                if let Some(source) = workspace.read(cx).source(tab.source.id).filter(|s| **s != tab.source).cloned() {
                    for pane in [&tab.keys, &tab.value] {
                        pane.update(cx, |pane, cx| pane.set_source(&source, &workspace, window, cx));
                    }
                    tab.source = source;
                    cx.notify();
                }
            }),
        ];
        let mut tab = Self { source, pattern, kind: None, keys, value, selected: None, _subscriptions: subscriptions };
        tab.find(cx);
        tab
    }

    /// Shows the keys that match.
    fn find(&mut self, cx: &mut Context<Self>) {
        let pattern = self.pattern.read(cx).value().trim().to_owned();
        let browse = Browse::Keys { pattern, kind: self.kind };
        let name = format!("db{}", self.source.database_number());
        self.keys.update(cx, |pane, cx| pane.show(name.into(), browse, cx));
    }

    /// Shows what is in the selected key.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let view = self.keys.read(cx).data.read(cx);
        let Some((row, _)) = view.grid.read(cx).current(cx) else { return };
        let data = view.data(cx);
        let selected = (data.value(row, 0).clone(), data.value(row, 1).clone());
        if self.selected.as_ref() == Some(&selected) {
            return;
        }
        let name = SharedString::from(selected.0.display().unwrap_or_default());
        let type_name = selected.1.display().unwrap_or_default();
        let key = match &selected.0 {
            Value::Bytes(bytes) => bytes.clone(),
            _ => name.as_bytes().to_vec(),
        };
        self.selected = Some(selected);
        self.value.update(cx, |pane, cx| match KeyKind::from_type_name(&type_name) {
            Some(kind) => pane.show(name, Browse::Value { key, kind }, cx),
            None => {
                let message = format!("There is no view for the type {type_name}. A console can still read it.");
                pane.show_message(name, message, cx);
            }
        });
        cx.notify();
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        for pane in [&self.keys, &self.value] {
            pane.update(cx, Pane::reload);
        }
    }

    fn filter_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let kinds = std::iter::once(None).chain(KeyKind::ALL.map(Some));
        let label = |kind: Option<KeyKind>| kind.map_or("All Types", KeyKind::label).into();
        let tab = cx.weak_entity();
        let kind = choice("Type", kinds, self.kind, label, move |kind, _, cx| {
            let _ = tab.update(cx, |tab, cx| {
                tab.kind = kind;
                tab.find(cx);
            });
        });
        let pattern = Input::new(&self.pattern).aria_label("Find keys").with_size(Size::Small);
        toolbar(cx).child(div().flex_1().min_w_0().child(pattern)).child(kind)
    }
}

impl Render for RedisTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let value = match self.selected {
            Some(_) => self.value.clone().into_any_element(),
            None => {
                let hint = small_text("Select a key to see its value", colors.text_faint);
                h_flex().size_full().justify_center().child(hint).into_any_element()
            }
        };
        let keys =
            v_flex().size_full().child(self.filter_bar(cx)).child(div().flex_1().min_h_0().child(self.keys.clone()));
        let value = div().size_full().border_l_1().border_color(colors.border).child(value);
        h_resizable("redis-split")
            .child(resizable_panel().size(px(460.)).size_range(px(300.)..px(2000.)).child(keys))
            .child(resizable_panel().size_range(px(260.)..px(4000.)).child(value))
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
    /// In place of the rows, if the value is a single text.
    text: Entity<TextareaState>,
    error: Option<String>,
    notice: Option<String>,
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
}

impl EventEmitter<Action> for Pane {}

impl Pane {
    fn new(workspace: &Entity<Workspace>, source: &DataSource, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let backend = workspace.read(cx).backend.clone();
        let data = cx.new(|cx| DataView::new(TableData::default(), window, cx));
        let subscriptions = [
            cx.subscribe(&data, |pane, _, event: &DataEvent, cx| {
                // Nothing here can be edited, and leads nowhere else.
                if let &DataEvent::Sort { column } = event {
                    pane.data.update(cx, |data, cx| data.arrange(cx, move |rows| next_sort(rows, column)));
                }
            }),
            cx.observe(&data, |_, _, cx| cx.notify()),
        ];
        let text = cx.new(|cx| {
            let mut text = TextareaState::new(window, cx);
            text.set_readonly(true, cx);
            text
        });
        Self {
            source: source.clone(),
            session: backend.session(source, window, cx, Self::on_event),
            name: SharedString::default(),
            page: None,
            shown: None,
            next: None,
            busy: false,
            data,
            text,
            error: None,
            notice: None,
            _subscriptions: subscriptions,
        }
    }

    /// Goes on with changed settings. Nothing can get lost by that.
    fn set_source(
        &mut self,
        source: &DataSource,
        workspace: &Entity<Workspace>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let backend = workspace.read(cx).backend.clone();
        self.session = backend.session(source, window, cx, Self::on_event);
        self.source = source.clone();
        self.busy = false;
        self.reload(cx);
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
        let window = RowWindow { offset: page.offset, limit: Some(settings(cx).page_size) };
        let browse = page.browse.clone();
        self.page = Some(page);
        self.send(Command::Browse { browse, window }, cx);
    }

    fn send(&mut self, command: Command, cx: &mut Context<Self>) {
        (self.busy, self.error, self.notice) = (true, None, None);
        self.session.send(command);
        cx.notify();
    }

    fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Browsed { result, notices } => {
                self.busy = false;
                // The user is already somewhere else.
                if let Some(next) = self.next.take() {
                    return self.load(next, cx);
                }
                match result {
                    Ok(result) if self.page.is_some() => self.loaded(result, notices, window, cx),
                    Ok(_) => {}
                    Err(error) => {
                        if let Some(secret) = error.missing_secret() {
                            cx.emit(Action::AskPassword(self.source.id, secret));
                        }
                        self.error = Some(error.message);
                    }
                }
            }
            Event::Exported(result) => {
                self.busy = false;
                cx.emit(exported(result));
                if let Some(next) = self.next.take() {
                    self.load(next, cx);
                }
            }
            // This session does nothing else.
            _ => {}
        }
        cx.notify();
    }

    fn loaded(&mut self, result: ResultSet, notices: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = Some(notices.join(" ")).filter(|text| !text.is_empty());
        if let Some(Page { browse: Browse::Keys { pattern, .. }, .. }) = &self.page
            && result.rows.is_empty()
            && !is_pattern(pattern)
        {
            self.notice = Some("No key has this name. A * stands for any text, as in user:*".into());
        }
        if self.page.as_ref().is_some_and(Page::is_text) {
            let cell = result.rows.first().and_then(|row| row.first()).and_then(Value::display).unwrap_or_default();
            let text = if cell.starts_with(['{', '[']) { pretty_json(&cell).unwrap_or(cell) } else { cell };
            self.text.update(cx, |state, cx| state.set_value(text, window, cx));
        }
        let reloaded = self.shown == self.page;
        let same_columns = self.data.read(cx).data(cx).result.columns == result.columns;
        let sort = self.data.read(cx).data(cx).arrangement().sort.filter(|_| same_columns);
        let data = TableData::of_query(result, Arrangement { sort, ..Arrangement::default() });
        self.data.update(cx, |view, cx| view.replace(data, reloaded, cx));
        self.shown = self.page.clone();
    }

    fn export(&mut self, target: Target, window: &Window, cx: &mut Context<Self>) {
        let Some(Page { browse, .. }) = self.visible().cloned() else { return };
        // Names of keys often have colons, which Windows does not allow in those of files.
        let name = self.name.replace([':', '/', '\\', '*', '?', '"', '<', '>', '|'], "_");
        match target {
            Target::Clipboard(format) => {
                for action in copy_as(&self.data.read(cx).data(cx).result, format, self.source.engine, &name) {
                    cx.emit(action);
                }
            }
            Target::File(format) => choose_new_file(&format.file_name(&name), window, cx, move |pane, path, _, cx| {
                if !pane.busy {
                    let (rows, table) = (Rows::OfRedis(browse.clone()), name.clone());
                    pane.send(Command::Export { rows, table, format, path }, cx);
                }
            }),
        }
    }

    fn controls(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let is_value = matches!(self.wanted(), Some(Page { browse: Browse::Value { .. }, .. }));
        let is_text = self.wanted().is_some_and(Page::is_text);
        let result = &self.data.read(cx).data(cx).result;
        let pager = if is_text {
            // It is a single value, so there is nowhere to go.
            let reload = icon_button(IconName::RefreshCw, "Reload", !self.busy, cx);
            reload.on_click(cx.listener(|pane, _, _, cx| pane.reload(cx))).into_any_element()
        } else {
            let label = self.visible().map(|_| page_label(result, None)).unwrap_or_default();
            let pane = cx.weak_entity();
            let on_move = move |movement: PageMove, _: &mut Window, cx: &mut App| {
                let _ = pane.update(cx, |pane, cx| {
                    let offset = movement.from(&pane.data.read(cx).data(cx).result, cx);
                    if let Some(Page { browse, .. }) = pane.page.clone() {
                        pane.load(Page { browse, offset }, cx);
                    }
                });
            };
            pager(small_text(label, colors.text), result, !self.busy, cx, on_move).into_any_element()
        };
        let pane = cx.weak_entity();
        let exports = export_menus(self.source.engine, cx, move |target, window, cx| {
            let _ = pane.update(cx, |pane, cx| pane.export(target, window, cx));
        });
        let cancel = tinted_icon_button(IconName::Square, "Cancel", true, colors.danger, cx);
        toolbar(cx)
            .child(pager)
            .child(toolbar_separator(cx))
            .child(exports)
            .when(self.busy, |bar| {
                bar.child(spinner(cx)).child(cancel.on_click(cx.listener(|pane, _, _, _| pane.session.cancel())))
            })
            .child(totals(&self.data, cx))
            .when(is_value && !is_text, |bar| bar.child(panel_toggles(&self.data, window, cx)))
    }

    fn content(&self, cx: &App) -> AnyElement {
        match self.visible() {
            Some(page) if page.is_text() => {
                let text = Textarea::new(&self.text).aria_label("Value of the key").appearance(false);
                let text = text.h(relative(1.)).text_size(code_text(cx));
                div().size_full().font_family(CODE_FONT).child(text).into_any_element()
            }
            Some(_) => self.data.clone().into_any_element(),
            None => div().into_any_element(),
        }
    }
}

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let title = match self.wanted() {
            Some(Page { browse: Browse::Value { kind, .. }, .. }) => Some(kind.label()),
            Some(_) => None,
            None => Some(""),
        };
        let title = title.map(|kind| {
            toolbar(cx)
                .child(div().min_w_0().truncate().child(self.name.clone()))
                .child(small_text(kind, colors.text_muted))
        });
        let notice = self
            .notice
            .clone()
            .map(|text| div().px(px(10.)).py(px(6.)).child(small_text(text, colors.text_muted).whitespace_normal()));
        v_flex()
            .size_full()
            .children(title)
            .when(self.wanted().is_some(), |pane| pane.child(self.controls(window, cx)))
            .children(self.error.clone().map(|error| error_bar(error, cx)))
            .children(notice)
            .child(div().flex_1().min_h_0().w_full().child(self.content(cx)))
    }
}
