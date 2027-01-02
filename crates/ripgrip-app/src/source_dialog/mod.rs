//! The window with all data sources and their settings, and the prompt for a missing password.
//!
//! What the user changes stays in the forms until OK or Apply. So several data sources can be
//! looked at and changed without closing anything in between.

mod form;
mod password;

use std::{ops::Range, rc::Rc};

use gpui_kit::{
    AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, Hsla, ScrollStrategy, SharedString, Subscription,
    UniformListScrollHandle, Window,
    assets::IconName,
    component::{
        ActiveTheme as _, Disableable as _, Icon, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    uniform_list,
};
use ripgrip_db::{
    Credentials, DataSource, Language, SourceColor,
    source_folders::{self, folder_name},
};
use uuid::Uuid;

use self::form::SourceForm;
pub use self::password::{PasswordPrompt, ask_about_key};
use crate::{
    action::Action,
    backend::Backend,
    explorer::{emit_from, new_source_menu},
    language::{self, tr},
    logos::logo,
    search_list::{Key, SOURCES_CONTEXT, search_row},
    theme::{self, Palette, ROW_HEIGHT, SMALL_TEXT, TEXT, dp, palette, pixels},
    widgets::{ask_to_discard, dialog_button, icon_button, opens_menu, plain, spoken},
    workspace::Workspace,
};

const WIDTH: f32 = 860.;
const HEIGHT: f32 = 520.;

/// The settings the user confirmed. Only holds the passwords that were typed.
pub struct Confirmed {
    pub source: DataSource,
    pub passwords: Credentials,
    /// The user was only asked for a password. Everything else can have changed since then.
    pub is_password: bool,
}

/// Receives the settings. This is not an event, because the dialog is gone before an
/// event could arrive.
pub type OnConfirm = Rc<dyn Fn(&Confirmed, &mut Window, &mut App)>;

pub struct SourcesDialog {
    workspace: Entity<Workspace>,
    on_confirm: OnConfirm,
    entries: Vec<Entry>,
    /// Nil if there is no data source.
    selected: Uuid,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    _workspace_changed: Subscription,
}

struct Entry {
    id: Uuid,
    /// It only exists here, until the user confirms it.
    is_new: bool,
    /// Made when the user comes to it, as dozens of data sources have hundreds of fields.
    form: Option<(Entity<SourceForm>, Subscription)>,
}

impl Entry {
    fn form(&self) -> Option<&Entity<SourceForm>> {
        self.form.as_ref().map(|(form, _)| form)
    }

    fn has_to_be_saved(&self, cx: &App) -> bool {
        self.is_new || self.form().is_some_and(|form| form.read(cx).is_changed(cx))
    }

    fn is_complete(&self, cx: &App) -> bool {
        self.form().is_none_or(|form| form.read(cx).is_complete(cx))
    }
}

enum Line {
    Folder { depth: usize, name: SharedString },
    Source { depth: usize, source: Box<DataSource> },
}

/// Asks the main window for what is not done in here, such as to remove a data source.
impl EventEmitter<Action> for SourcesDialog {}

impl SourcesDialog {
    /// Starts with the new ones, or else with the selected one.
    pub fn open(
        new: Vec<DataSource>,
        selected: Option<Uuid>,
        workspace: &Entity<Workspace>,
        on_confirm: OnConfirm,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let dialog = cx.new(|cx| {
            let mut dialog = Self {
                workspace: workspace.clone(),
                on_confirm,
                entries: Vec::new(),
                selected: selected.unwrap_or_default(),
                focus: cx.focus_handle(),
                scroll: UniformListScrollHandle::new(),
                _workspace_changed: cx
                    .observe_in(workspace, window, |dialog: &mut Self, _, window, cx| dialog.follow(window, cx)),
            };
            dialog.follow(window, cx);
            if new.is_empty() {
                dialog.select(dialog.selected, window, cx);
                dialog.focus_field(window, cx);
            } else {
                dialog.add(new, window, cx);
            }
            dialog
        });
        let opened = dialog.clone();
        window.open_dialog(cx, move |window_dialog, window, cx| {
            let (enter, escape) = (dialog.clone(), dialog.clone());
            let room = window.viewport_size().width - pixels(dp(40.), cx);
            plain(window_dialog, dp(WIDTH), cx)
                .max_w(room)
                .title(tr!("Data Sources"))
                .child(dialog.clone())
                .on_ok(move |_, window, cx| Self::save(&enter, window, cx))
                .on_cancel(move |_, window, cx| Self::may_close(&escape, window, cx))
                .footer(Self::buttons(&dialog, cx))
        });
        opened
    }

    /// Adds data sources that only exist in here at first, and goes to the first of them.
    pub fn add(&mut self, new: Vec<DataSource>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(first) = new.first().map(|source| source.id) else { return };
        for source in new {
            let (id, form) = (source.id, self.new_form(source, true, window, cx));
            self.entries.push(Entry { id, is_new: true, form: Some(form) });
        }
        self.select(first, window, cx);
        self.focus_field(window, cx);
    }

    /// Goes to the one for the same file, if the user opens it a second time.
    pub fn go_to_file(&mut self, wanted: &DataSource, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let settings = |entry: &Entry| Some(entry.form()?.read(cx).settings(cx));
        let is_it = |entry: &&Entry| settings(entry).is_some_and(|source| source.is_same_database(wanted));
        let Some(id) = self.entries.iter().find(is_it).map(|entry| entry.id) else { return false };
        self.select(id, window, cx);
        true
    }

    fn new_form(
        &self,
        source: DataSource,
        is_new: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<SourceForm>, Subscription) {
        let backend = self.workspace.read(cx).backend.clone();
        let form = cx.new(|cx| SourceForm::new(source, is_new, backend, window, cx));
        // The list shows the name, and the buttons depend on what is filled in.
        let changed = cx.observe(&form, |_, _, cx| cx.notify());
        (form, changed)
    }

    /// Data sources can come and go while this is open, as its buttons do that.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let place = self.order(cx).iter().position(|id| *id == self.selected).unwrap_or_default();
        let known: Vec<Uuid> = self.workspace.read(cx).sources().iter().map(|source| source.id).collect();
        self.entries.retain(|entry| entry.is_new || known.contains(&entry.id));
        for id in &known {
            if !self.entries.iter().any(|entry| entry.id == *id) {
                self.entries.push(Entry { id: *id, is_new: false, form: None });
            }
        }
        self.entries.sort_by_key(|entry| known.iter().position(|id| *id == entry.id).unwrap_or(known.len()));
        self.select_near(place, window, cx);
        cx.notify();
    }

    /// Selects what is at this place now, if the selected data source is gone.
    fn select_near(&mut self, place: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.current().is_none() {
            let order = self.order(cx);
            let id = order.get(place).or(order.last()).copied().unwrap_or_default();
            self.select(id, window, cx);
        }
    }

    fn select(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        // To compare the same settings of several data sources, the page stays.
        let page = self.current().and_then(Entry::form).map(|form| form.read(cx).page);
        self.selected = id;
        if self.current().is_some_and(|entry| entry.form.is_none())
            && let Some(source) = self.workspace.read(cx).source(id).cloned()
        {
            let form = self.new_form(source, false, window, cx);
            if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
                entry.form = Some(form);
            }
        }
        if let (Some(form), Some(page)) = (self.current().and_then(Entry::form), page) {
            form.update(cx, |form, _| form.page = page);
        }
        let is_it = |line: &Line| matches!(line, Line::Source { source, .. } if source.id == id);
        if let Some(line) = self.lines(cx).iter().position(is_it) {
            self.scroll.scroll_to_item(line, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    /// The dialog takes the focus when it is first drawn, so this has to wait.
    fn focus_field(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = self.current().and_then(Entry::form) {
            let first = form.read(cx).first_field(cx);
            window.defer(cx, move |window, cx| first.focus(window, cx));
        }
    }

    fn current(&self) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == self.selected)
    }

    /// The data sources as they would be saved now, in the folders of the explorer.
    fn lines(&self, cx: &App) -> Vec<Line> {
        type Place = source_folders::Line;
        fn collect(sources: &[DataSource], places: &[Place], folder: &str, depth: usize, lines: &mut Vec<Line>) {
            for entry in source_folders::entries(places, folder) {
                match entry {
                    source_folders::Entry::Source(id) => {
                        let source = sources.iter().find(|source| source.id == id).cloned();
                        lines.extend(source.map(|source| Line::Source { depth, source: Box::new(source) }));
                    }
                    source_folders::Entry::Folder(path) => {
                        lines.push(Line::Folder { depth, name: folder_name(path).to_owned().into() });
                        collect(sources, places, path, depth + 1, lines);
                    }
                }
            }
        }
        let workspace = self.workspace.read(cx);
        let settings = |entry: &Entry| match entry.form() {
            Some(form) => Some(form.read(cx).settings(cx)),
            None => workspace.source(entry.id).cloned(),
        };
        let sources: Vec<DataSource> = self.entries.iter().filter_map(settings).collect();
        let mut lines = Vec::new();
        collect(&sources, &source_folders::lines(&sources, &[]), "", 0, &mut lines);
        lines
    }

    fn order(&self, cx: &App) -> Vec<Uuid> {
        let id = |line: Line| match line {
            Line::Source { source, .. } => Some(source.id),
            Line::Folder { .. } => None,
        };
        self.lines(cx).into_iter().filter_map(id).collect()
    }

    fn on_key(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        let order = self.order(cx);
        let place = order.iter().position(|id| *id == self.selected).unwrap_or_default();
        if let Some(id) = order.get(key.step(place, order.len())) {
            self.select(*id, window, cx);
        }
    }

    fn duplicate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = self.current().and_then(Entry::form) {
            let copy = copy_of(&form.read(cx).settings(cx), &self.workspace.read(cx).backend);
            self.add(vec![copy], window, cx);
        }
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.current() {
            Some(entry) if entry.is_new => {
                let place = self.order(cx).iter().position(|id| *id == self.selected).unwrap_or_default();
                self.entries.retain(|entry| entry.id != self.selected);
                self.select_near(place, window, cx);
                cx.notify();
            }
            // Its tabs and passwords go too, so the main window asks first.
            Some(entry) => cx.emit(Action::RemoveSources(vec![entry.id])),
            None => {}
        }
    }

    // ------------------------------------------------------------------------
    // Saving
    // ------------------------------------------------------------------------

    fn changed<'a>(&'a self, cx: &'a App) -> impl Iterator<Item = &'a Entry> {
        self.entries.iter().filter(|entry| entry.has_to_be_saved(cx))
    }

    /// Hands over what has changed. Returns `false` if something is missing.
    fn save(dialog: &Entity<Self>, window: &mut Window, cx: &mut App) -> bool {
        let this = dialog.read(cx);
        if !this.changed(cx).all(|entry| entry.is_complete(cx)) {
            return false;
        }
        let mut confirmed: Vec<Confirmed> =
            this.changed(cx).filter_map(|entry| Some(entry.form()?.read(cx).confirmed(cx))).collect();
        // The explorer goes to those that connect, so the one that the user sees here is the last one.
        confirmed.sort_by_key(|confirmed| confirmed.source.id == this.selected);
        let on_confirm = this.on_confirm.clone();
        confirmed.iter().for_each(|confirmed| on_confirm(confirmed, window, cx));
        true
    }

    fn apply(dialog: &Entity<Self>, window: &mut Window, cx: &mut App) {
        if Self::save(dialog, window, cx) {
            dialog.update(cx, |dialog, cx| {
                let page = dialog.current().and_then(Entry::form).map(|form| form.read(cx).page);
                // They start again with what is saved now.
                for entry in &mut dialog.entries {
                    (entry.is_new, entry.form) = (false, None);
                }
                dialog.select(dialog.selected, window, cx);
                if let (Some(form), Some(page)) = (dialog.current().and_then(Entry::form), page) {
                    form.update(cx, |form, _| form.page = page);
                }
            });
        }
    }

    /// Escape also closes menus, so pressing it once more must not lose the work.
    fn may_close(dialog: &Entity<Self>, window: &mut Window, cx: &mut App) -> bool {
        let is_changed = |entry: &Entry| entry.form().is_some_and(|form| form.read(cx).is_changed(cx));
        if !dialog.read(cx).entries.iter().any(is_changed) {
            return true;
        }
        ask_to_discard(window, cx);
        false
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn buttons(dialog: &Entity<Self>, cx: &App) -> Div {
        let this = dialog.read(cx);
        let can_save = this.changed(cx).all(|entry| entry.is_complete(cx));
        let has_changes = this.changed(cx).next().is_some();
        let (click, apply) = (dialog.clone(), dialog.clone());
        let cancel = dialog_button(Button::new("cancel").label(tr!("Cancel")), |window, cx| window.close_dialog(cx));
        let apply = dialog_button(
            Button::new("apply").label(tr!("Apply")).disabled(!can_save || !has_changes),
            move |window, cx| Self::apply(&apply, window, cx),
        );
        let ok = Button::new("ok").label(tr!("OK")).primary().disabled(!can_save);
        let ok = dialog_button(ok, move |window, cx| {
            if Self::save(&click, window, cx) {
                window.close_dialog(cx);
            }
        });
        h_flex().justify_end().gap(dp(8.)).child(cancel).child(apply).child(ok)
    }

    fn line(&self, index: usize, line: &Line, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let (depth, source) = match line {
            Line::Folder { depth, name } => {
                let name = spoken(name.clone()).text_size(SMALL_TEXT).text_color(colors.text_muted);
                let row = h_flex().h(ROW_HEIGHT).pl(dp(8. + 12. * *depth as f32)).child(name);
                return row.into_any_element();
            }
            Line::Source { depth, source } => (*depth, source),
        };
        let (id, name) = (source.id, SharedString::from(&source.name));
        let (icon, tint) = source_icon(source, self.workspace.read(cx), cx.theme().is_dark(), &colors);
        let entry = self.entries.iter().find(|entry| entry.id == id);
        let has_to_be_saved = entry.is_some_and(|entry| entry.has_to_be_saved(cx));
        let is_complete = entry.is_none_or(|entry| entry.is_complete(cx));
        search_row(index, name.clone(), id == self.selected, cx)
            .pl(dp(8. + 12. * depth as f32))
            .gap(dp(6.))
            .on_click(cx.listener(move |dialog, _, window, cx| dialog.select(id, window, cx)))
            .child(icon.size(dp(15.)).flex_none().text_color(tint))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(has_to_be_saved, |text| text.text_color(colors.link))
                    .child(name),
            )
            .when(!is_complete, |row| {
                row.child(Icon::new(IconName::CircleAlert).size(dp(13.)).flex_none().text_color(colors.danger))
            })
            .children(
                source.color.map(|color| div().size(dp(8.)).flex_none().rounded_full().bg(theme::source_color(color))),
            )
            .into_any_element()
    }

    fn list(&self, cx: &mut Context<Self>) -> Div {
        let count = self.lines(cx).len();
        let lines = cx.processor(|dialog, range: Range<usize>, _, cx| {
            let lines = dialog.lines(cx);
            range.filter_map(|index| Some(dialog.line(index, lines.get(index)?, cx))).collect::<Vec<_>>()
        });
        let lines = uniform_list("sources", count, lines).track_scroll(&self.scroll).size_full();
        let emit = emit_from(cx.weak_entity());
        let add = opens_menu(icon_button(IconName::Plus, tr!("New Data Source"), true, cx), move |menu, _, cx| {
            new_source_menu(menu, emit.clone(), cx)
        });
        let has_one = self.current().is_some();
        let copy = icon_button(IconName::Copy, tr!("Duplicate"), has_one, cx)
            .on_click(cx.listener(|dialog, _, window, cx| dialog.duplicate(window, cx)));
        let remove = icon_button(IconName::Trash, tr!("Remove…"), has_one, cx)
            .on_click(cx.listener(|dialog, _, window, cx| dialog.remove(window, cx)));
        v_flex()
            .w(dp(250.))
            .min_w_0()
            .h_full()
            .gap(dp(4.))
            .child(h_flex().gap(dp(4.)).child(add).child(copy).child(remove))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .key_context(SOURCES_CONTEXT)
                    .track_focus(&self.focus)
                    .on_action(cx.listener(Self::on_key))
                    .child(lines)
                    .vertical_scrollbar(&self.scroll),
            )
    }
}

impl Render for SourcesDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let height = pixels(dp(HEIGHT), cx).min(window.viewport_size().height - pixels(dp(170.), cx));
        let form = self.current().and_then(Entry::form).cloned();
        let none = form.is_none().then(|| spoken(tr!("No data sources yet")).text_color(palette(cx).text_muted));
        // In a small window, the list gives way to the fields.
        let right = v_flex().flex_1().min_w(dp(390.)).h_full().children(form).children(none);
        let list = self.list(cx);
        h_flex().text_size(TEXT).items_stretch().h(height).gap(dp(16.)).child(list).child(right)
    }
}

/// A new data source with the settings and passwords of another one.
pub fn copy_of(source: &DataSource, backend: &Backend) -> DataSource {
    let name = format!("{} [2]", source.name);
    let copy = DataSource { id: DataSource::new(source.engine).id, name, ..source.clone() };
    backend.share_passwords(source.id, copy.id);
    copy
}

/// The logo of the database, if there is one behind it.
pub fn source_icon(source: &DataSource, workspace: &Workspace, is_dark: bool, colors: &Palette) -> (Icon, Hsla) {
    let (logo, tint) = logo(source.engine, workspace.is_mariadb(source.id), is_dark);
    match source {
        source if source.joins => (Icon::new(IconName::Combine), colors.link),
        source if source.is_written() => (Icon::new(IconName::FolderCode), tint),
        _ => (logo, tint),
    }
}

/// What kind of database it is.
pub fn kind_name(source: &DataSource) -> &'static str {
    match source.engine {
        _ if source.joins => tr!("several data sources"),
        _ if source.is_written() => tr!("DDL data source"),
        engine => engine.label(),
    }
}

pub fn color_name(color: Option<SourceColor>) -> &'static str {
    match color {
        None => tr!("No color"),
        Some(SourceColor::Red) => tr!("Red"),
        Some(SourceColor::Orange) => tr!("Orange"),
        Some(SourceColor::Green) => tr!("Green"),
        Some(SourceColor::Blue) => tr!("Blue"),
        Some(SourceColor::Violet) => tr!("Violet"),
    }
}

/// A field with its name in front of it.
pub fn row(label: &'static str, field: impl IntoElement) -> Div {
    let has_long_words = matches!(language::current(), Language::German | Language::Spanish | Language::French);
    let width = dp(if has_long_words { 144. } else { 112. });
    h_flex().gap(dp(12.)).child(div().w(width).flex_none().child(label)).child(div().flex_1().min_w_0().child(field))
}
