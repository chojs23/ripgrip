//! Goes to a place by its name, back to where the user has been, and to the explorer.

use std::rc::Rc;

use gpui_kit::{App, Context, EntityId, Window, component::WindowExt as _};
use ripgrip_db::{DbObject, ObjectKind, Panel, SavedTab, TabContent, TableKind, diagram::Scope as DiagramScope};

use crate::{
    action::Action,
    app::{
        MainWindow,
        places::Place,
        tab::{self, Tab},
        windows::Windows,
    },
    explorer::Spot,
    go_to::{GoTo, Scope, Start, Thing},
    theme::{self, palette},
};

impl MainWindow {
    // ------------------------------------------------------------------------
    // By name
    // ------------------------------------------------------------------------

    pub(super) fn go_to(&mut self, scope: Scope, held: bool, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let on_choose = Rc::new(cx.listener(|app, action: &Action, window, cx| app.handle(action, window, cx)));
        let start = Start { scope, held, current: self.current_source(cx), recent: self.recent(cx), on_choose };
        GoTo::open(&self.workspace.clone(), start, window, cx);
    }

    /// What the user has opened lately, if it can still be opened.
    fn recent(&self, cx: &App) -> Vec<Thing> {
        let colors = palette(cx);
        let recent = Windows::recent(cx).iter().filter(|tab| self.is_there(tab, cx));
        let things = recent.filter_map(|saved| {
            let source = self.workspace.read(cx).source(saved.source)?;
            let source = saved.database.as_deref().map_or_else(|| source.clone(), |name| source.for_database(name));
            let [name, ..] = tab::names(&saved.content, &source);
            let schema = match &saved.content {
                TabContent::Table { schema, .. } | TabContent::VirtualView { schema, .. } => schema.clone(),
                TabContent::Ddl(object) => object.schema.clone(),
                TabContent::File(path) | TabContent::Csv { path, .. } => {
                    path.parent().map(|path| path.display().to_string()).unwrap_or_default()
                }
                _ => String::new(),
            };
            Some(Thing {
                icon: tab::icon(&saved.content),
                tint: source.color.map_or(colors.text_muted, theme::source_color),
                name: name.into(),
                schema,
                place: source.title().into(),
                source: Some(source.id),
                open: Action::OpenAgain(saved.clone()),
            })
        });
        things.collect()
    }

    /// Whether this can be opened, as far as that is known without a connection.
    fn is_there(&self, saved: &SavedTab, cx: &App) -> bool {
        let workspace = self.workspace.read(cx);
        let Some(source) = workspace.source(saved.source) else { return false };
        let id = saved.database.as_deref().map_or(source.id, |name| source.for_database(name).id);
        let is_table =
            |schema: &str, table: &str| workspace.catalog(id).is_none() || workspace.table(id, schema, table).is_some();
        match &saved.content {
            TabContent::Console(name) => workspace.console(saved.source, name).is_some(),
            TabContent::File(path) | TabContent::Csv { path, .. } => path.exists(),
            TabContent::Table { schema, table, .. } => is_table(schema, table),
            TabContent::VirtualView { schema, name } => {
                workspace.catalog(id).is_none() || workspace.virtual_view(id, schema, name).is_some()
            }
            TabContent::Ddl(DbObject { schema, name, kind: ObjectKind::Table(_) }) => is_table(schema, name),
            _ => true,
        }
    }

    // ------------------------------------------------------------------------
    // Back and forward
    // ------------------------------------------------------------------------

    /// Follows the user from tab to tab.
    pub(super) fn visit(&mut self, cx: &mut App) {
        let here = self.tabs.active().and_then(|tab| tab.saved(cx));
        if self.places.is_new(here.as_ref()) {
            if let Some(left) = self.places.here().cloned() {
                self.places.leave(self.place_in(left, cx));
            }
            if let Some(here) = &here {
                Windows::visited(here, cx);
            }
        }
        self.places.stay(here);
    }

    fn place_in(&self, tab: SavedTab, cx: &App) -> Place {
        let caret = self.find_open(&tab, cx).and_then(|open| open.caret(cx));
        Place { tab, caret }
    }

    fn place(&self, cx: &App) -> Option<Place> {
        let tab = self.tabs.active()?;
        Some(Place { tab: tab.saved(cx)?, caret: tab.caret(cx) })
    }

    /// The caret has gone far from here in the text of the tab in front.
    pub(super) fn jumped(&mut self, from: usize, cx: &App) {
        if let Some(place) = self.place(cx) {
            self.places.leave(Place { caret: Some(from), ..place });
        }
    }

    pub(super) fn edited(&mut self, tab: EntityId, cx: &App) {
        // Others change by themselves, such as a file that another app has written.
        if self.tabs.active().is_some_and(|open| open.is_about(tab, cx)) {
            self.places.last_edit = self.place(cx);
        }
    }

    pub(super) fn step_place(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(place) = self.places.next(back) {
            if self.is_there(&place.tab, cx) {
                if let Some(now) = self.place(cx) {
                    self.places.add(!back, now);
                }
                return self.go_to_place(place, window, cx);
            }
        }
    }

    pub(super) fn go_to_last_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(place) = self.places.last_edit.clone().filter(|place| self.is_there(&place.tab, cx)) else { return };
        if let Some(now) = self.place(cx) {
            self.places.leave(now);
        }
        self.go_to_place(place, window, cx);
    }

    fn go_to_place(&mut self, Place { tab, caret }: Place, window: &mut Window, cx: &mut Context<Self>) {
        // The way there is known already, so arriving must not add to it.
        self.places.stay(Some(tab.clone()));
        self.open(tab.clone(), window, cx);
        let here = self.tabs.active().cloned();
        let saved = here.as_ref().and_then(|here| here.saved(cx));
        if let (Some(here), Some(caret)) = (here, caret)
            && saved.as_ref().is_some_and(|saved| saved.is_same_as(&tab))
        {
            here.set_caret(caret, cx);
        }
        self.places.stay(saved);
    }

    // ------------------------------------------------------------------------
    // The explorer
    // ------------------------------------------------------------------------

    /// Shows in the explorer what a tab is about, or the table at the caret of its SQL.
    pub(super) fn select_in_explorer(&self, tab: &Tab, at_caret: bool, cx: &mut Context<Self>) {
        if let Some(TabContent::File(path) | TabContent::Csv { path, .. }) =
            tab.saved(cx).filter(|_| !at_caret).map(|saved| saved.content)
            && self.files.update(cx, |files, cx| files.reveal(&path, cx))
        {
            return self.go_to_panel(Panel::Files, None, cx);
        }
        let source = tab.source(cx).clone();
        let table = |schema: &str, name: &str| {
            let table = self.workspace.read(cx).table(source.id, schema, name);
            let kind = ObjectKind::Table(table.map_or(TableKind::Table, |table| table.kind));
            Spot::Object(DbObject { schema: schema.to_owned(), name: name.to_owned(), kind })
        };
        let named = match tab {
            Tab::Console(tab) if at_caret => tab.read(cx).editor.read(cx).object_at_caret(cx).map(Spot::Object),
            _ => None,
        };
        let spot = named.unwrap_or_else(|| match tab.saved(cx).map(|saved| saved.content) {
            Some(TabContent::Console(name)) => Spot::Console(name),
            Some(TabContent::Table { schema, table: name, .. }) => table(&schema, &name),
            Some(TabContent::VirtualView { schema, name }) => Spot::VirtualView { schema, name },
            Some(TabContent::Ddl(object)) => Spot::Object(object),
            Some(TabContent::Diagram(DiagramScope::Table { schema, table: name })) => table(&schema, &name),
            Some(TabContent::Diagram(DiagramScope::Schema(schema))) => Spot::Schema(schema),
            Some(
                TabContent::File(_)
                | TabContent::Csv { .. }
                | TabContent::Keys
                | TabContent::Channels
                | TabContent::Status
                | TabContent::Checkup,
            )
            | None => Spot::Source,
        });
        self.go_to_panel(Panel::Explorer, Some((source, spot)), cx);
    }
}
