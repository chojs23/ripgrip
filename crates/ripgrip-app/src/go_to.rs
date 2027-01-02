//! Goes to anything that has a name: tables, columns, consoles, files, data sources, commands,
//! settings and the tabs that were open lately.

use std::{cmp::Reverse, collections::HashMap, ops::Range, rc::Rc};

use gpui_kit::{
    AnyElement, App, Context, Entity, FocusHandle, Focusable as _, Hsla, ModifiersChangedEvent, Role, ScrollStrategy,
    SharedString, Subscription, UniformListScrollHandle, Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        Icon, WindowExt as _, h_flex,
        input::{InputEvent, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    uniform_list,
};
use ripgrip_db::{ColumnInfo, DbObject, Engine, ObjectKind, OtherKind, TableKind, find::Search};
use uuid::Uuid;

use crate::{
    action::Action,
    explorer::{object_icon, open_object},
    keys::{self, bind},
    language::{self, tr},
    search_list::{self, search_row},
    settings,
    settings_dialog::ITEMS,
    source_dialog::kind_name,
    theme::{self, ROW_HEIGHT, SMALL_TEXT, TEXT, dp, palette},
    widgets::{plain, small_text, text_field},
    workspace::Workspace,
};

const ROWS: f32 = 14.;

/// What the list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    All,
    Objects,
    Columns,
    /// Consoles and files.
    Scripts,
    /// And the settings.
    Commands,
    Recent,
}

impl Scope {
    const ALL: [Scope; 6] =
        [Scope::All, Scope::Objects, Scope::Columns, Scope::Scripts, Scope::Commands, Scope::Recent];

    fn label(self) -> &'static str {
        match self {
            Scope::All => tr!("All"),
            Scope::Objects => tr!("Tables"),
            Scope::Columns => tr!("Columns"),
            Scope::Scripts => tr!("Scripts"),
            Scope::Commands => tr!("Commands"),
            Scope::Recent => tr!("Recent"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = go_to, no_json)]
enum Key {
    NextScope,
    PreviousScope,
    OpenBeside,
}

pub fn bind_keys(cx: &mut App) {
    const FIELD: Option<&str> = Some("GoTo > Input");
    bind("tab", Key::NextScope, FIELD, cx);
    bind("shift-tab", Key::PreviousScope, FIELD, cx);
    bind("shift-enter", Key::OpenBeside, FIELD, cx);
    // Goes on with the key that has opened the list of recent tabs.
    bind("ctrl-tab", search_list::Key::Next, FIELD, cx);
    bind("ctrl-shift-tab", search_list::Key::Previous, FIELD, cx);
}

/// Does what the chosen thing is for.
pub type OnChoose = Rc<dyn Fn(&Action, &mut Window, &mut App)>;

/// What the caller knows.
pub struct Start {
    pub scope: Scope,
    /// The list is only there while the user holds the Ctrl key, and going to the selected thing
    /// takes no other key.
    pub held: bool,
    /// Things in this data source come before others that fit as well.
    pub current: Option<Uuid>,
    /// The tabs of late, the last one first.
    pub recent: Vec<Thing>,
    pub on_choose: OnChoose,
}

pub struct GoTo {
    workspace: Entity<Workspace>,
    scope: Scope,
    current: Option<Uuid>,
    things: Vec<Thing>,
    /// There can be very many, so they are only collected when they are needed.
    columns: Option<Vec<Column>>,
    recent: Vec<Thing>,
    commands: Vec<Thing>,
    found: Vec<Found>,
    /// Position in `found`.
    selected: usize,
    search: Entity<InputState>,
    scroll: UniformListScrollHandle,
    on_choose: OnChoose,
    /// What had the focus before.
    from: Option<FocusHandle>,
    /// The key that opened the list is still down. The list is done when it goes up.
    is_held: bool,
    _subscriptions: [Subscription; 2],
}

/// Something with a name that the app can open or do.
pub struct Thing {
    pub icon: IconName,
    pub tint: Hsla,
    pub name: SharedString,
    /// The schema, if there is one.
    pub schema: String,
    /// The data source, or whatever else tells it from others with the same name.
    pub place: SharedString,
    pub source: Option<Uuid>,
    pub open: Action,
}

struct Column {
    name: SharedString,
    /// Position in `things`.
    table: usize,
}

/// One line of the list: a position in the list of its kind.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Found {
    Recent(usize),
    Thing(usize),
    Command(usize),
    Column(usize),
}

impl GoTo {
    pub fn open(workspace: &Entity<Workspace>, start: Start, window: &mut Window, cx: &mut App) {
        // The commands are for what has the focus now, so this has to come before the dialog.
        let commands = commands(window, cx);
        let from = window.focused(cx);
        let list = cx.new(|cx| {
            let hint = tr!("Table, column, console, file, command or setting");
            let search = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
            let subscriptions = [
                cx.subscribe(&search, |list: &mut Self, _, event, cx| {
                    if matches!(event, InputEvent::Change) {
                        list.find(cx);
                    }
                }),
                // A structure can arrive while this is open.
                cx.observe(workspace, |list, _, cx| list.collect(cx)),
            ];
            let Start { scope, held, current, recent, on_choose } = start;
            let mut list = Self {
                workspace: workspace.clone(),
                scope,
                current,
                things: Vec::new(),
                columns: None,
                recent,
                commands,
                found: Vec::new(),
                selected: 0,
                search,
                scroll: UniformListScrollHandle::new(),
                on_choose,
                from,
                is_held: held,
                _subscriptions: subscriptions,
            };
            list.collect(cx);
            list
        });
        let focus = list.read(cx).search.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        window.open_dialog(cx, move |dialog, _, cx| {
            let enter = list.clone();
            plain(dialog, dp(680.), cx)
                .title(tr!("Go to"))
                .overlay_closable(true)
                .child(list.clone())
                .on_ok(move |_, window, cx| Self::choose(&enter, false, window, cx))
        });
    }

    /// Opens the selected thing. `false` if there is none.
    fn choose(list: &Entity<Self>, beside: bool, window: &mut Window, cx: &mut App) -> bool {
        let this = list.read(cx);
        let Some(&found) = this.found.get(this.selected) else { return false };
        let open = this.action(found, cx);
        let open = if beside { Action::OpenBeside(Box::new(open)) } else { open };
        let (on_choose, from) = (this.on_choose.clone(), this.from.clone());
        // A command is for what had the focus. The dialog only gives it back after its exit.
        window.defer(cx, move |window, cx| {
            if let Some(from) = from {
                from.focus(window, cx);
            }
            on_choose(&open, window, cx);
        });
        true
    }

    /// Chooses and closes the dialog, where that does not happen by itself.
    fn finish(&mut self, beside: bool, window: &mut Window, cx: &mut Context<Self>) {
        let list = cx.entity();
        // `choose` reads this entity, which is not possible while it handles an event.
        window.defer(cx, move |window, cx| {
            window.close_dialog(cx);
            Self::choose(&list, beside, window, cx);
        });
    }

    fn action(&self, found: Found, cx: &App) -> Action {
        match found {
            Found::Recent(index) => self.recent[index].open.clone(),
            Found::Thing(index) => self.things[index].open.clone(),
            Found::Command(index) => self.commands[index].open.clone(),
            Found::Column(index) => {
                let Column { name, table } = &self.columns.as_ref().expect("found in them")[index];
                match &self.things[*table].open {
                    Action::OpenTable { source, schema, table, .. } => {
                        let found = self.workspace.read(cx).table(*source, schema, table);
                        let kind = ObjectKind::Table(found.map_or(TableKind::Table, |table| table.kind));
                        let object = DbObject { schema: schema.clone(), name: table.clone(), kind };
                        Action::ShowDdl { source: *source, object, column: Some(name.to_string()) }
                    }
                    other => other.clone(),
                }
            }
        }
    }

    // ------------------------------------------------------------------------
    // Finding
    // ------------------------------------------------------------------------

    fn collect(&mut self, cx: &mut Context<Self>) {
        let colors = palette(cx);
        let workspace = self.workspace.read(cx);
        let mut things = Vec::new();
        for root in workspace.sources() {
            let tint = root.color.map_or(colors.link, theme::source_color);
            let thing = |icon, tint, name: &str, open| Thing {
                icon,
                tint,
                name: name.to_owned().into(),
                schema: String::new(),
                place: root.name.clone().into(),
                source: Some(root.id),
                open,
            };
            let source = thing(IconName::Database, tint, &root.name, Action::ShowSource(root.id));
            things.push(Thing { place: kind_name(root).into(), ..source });
            let consoles = workspace.state(root.id).map(|state| state.consoles.as_slice()).unwrap_or_default();
            things.extend(consoles.iter().map(|console| {
                let open = Action::OpenConsole(console.clone());
                thing(IconName::SquareTerminal, colors.text_muted, &console.name, open)
            }));
            if !root.engine.has_tables() {
                things.extend(workspace.with_databases(root.id).map(|database| {
                    let name = format!("db{}", database.database_number());
                    thing(IconName::Database, colors.text_muted, &name, Action::OpenKeys(database.id))
                }));
                continue;
            }
            let shown = |database: &&ripgrip_db::DataSource| workspace.shows_database(root.id, &database.database);
            for database in workspace.with_databases(root.id).filter(shown) {
                let title = SharedString::from(database.title());
                for schema in workspace.shown_schemas(database.id) {
                    let tables = schema.tables.iter().map(|table| (&table.name, ObjectKind::Table(table.kind)));
                    let routines = schema.routines.iter().map(|routine| {
                        let arguments = routine.arguments.clone();
                        (&routine.name, ObjectKind::Routine { kind: routine.kind, arguments })
                    });
                    // Conditions are parts of their table, like its columns.
                    let others = schema.others.iter().filter(|other| other.kind != OtherKind::Check);
                    let others = others.map(|other| (&other.name, other.object(&schema.name).kind));
                    things.extend(tables.chain(routines).chain(others).map(|(name, kind)| {
                        let (icon, tint) = object_icon(&kind, &colors);
                        let object = DbObject { schema: schema.name.clone(), name: name.clone(), kind };
                        Thing {
                            icon,
                            tint,
                            name: name.clone().into(),
                            schema: schema.name.clone(),
                            place: title.clone(),
                            source: Some(database.id),
                            open: open_object(database.id, &object),
                        }
                    }));
                }
            }
        }
        self.things = things;
        self.columns = None;
        self.find(cx);
    }

    fn collect_columns(&self, cx: &App) -> Vec<Column> {
        let workspace = self.workspace.read(cx);
        // There can be tens of thousands, so nothing may look for each table in a list.
        let mut things: HashMap<Uuid, HashMap<(&str, &str), usize>> = HashMap::new();
        for (index, thing) in self.things.iter().enumerate() {
            if let Action::OpenTable { source, schema, table, .. } = &thing.open {
                things.entry(*source).or_default().insert((schema, table), index);
            }
        }
        let mut columns = Vec::new();
        for (source, things) in &things {
            let schemas = workspace.catalog(*source).into_iter().flat_map(|catalog| &catalog.schemas);
            let tables = schemas.flat_map(|schema| schema.tables.iter().map(move |table| (schema, table)));
            for (schema, table) in tables {
                let Some(index) = things.get(&(&*schema.name, &*table.name)) else { continue };
                let name = |column: &ColumnInfo| Column { name: column.name.clone().into(), table: *index };
                columns.extend(table.columns.iter().map(name));
            }
            // Only for somebody who looks for columns, it is worth to load those of a large schema.
            if self.scope == Scope::Columns {
                workspace.look_closer(*source, workspace.brief_tables(*source, |_, _| true));
            }
        }
        columns.sort_by_key(|column| column.table);
        columns
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        let typed = self.search.read(cx).value();
        let search = Search::new(&typed);
        let (scope, is_empty) = (self.scope, typed.trim().is_empty());
        let shows = |one: Scope| scope == one || scope == Scope::All;
        if self.columns.is_none() && shows(Scope::Columns) && !is_empty {
            self.columns = Some(self.collect_columns(cx));
        }

        // How well something fits, what kind it is, whether it is in another data source, and
        // the length of its name. A shorter one is closer to what was typed.
        let mut ranked = Vec::new();
        let mut add = |found: Found, thing: &Thing, name: &SharedString, places: &[&str], penalty: usize| {
            if let Some(rank) = search.rank(name, places) {
                let is_current = thing.source.is_some() && thing.source == self.current;
                ranked.push((rank + penalty, Reverse(is_current), name.len(), found));
            }
        };
        for (index, thing) in self.things.iter().enumerate() {
            let is_shown = match &thing.open {
                Action::OpenConsole(_) => shows(Scope::Scripts),
                _ => shows(Scope::Objects),
            };
            if is_shown {
                add(Found::Thing(index), thing, &thing.name, &[&thing.schema, &thing.place], 0);
            }
        }
        // Without a word to look for, only the page of the commands lists all of them.
        if scope == Scope::Commands || scope == Scope::All && !is_empty {
            for (index, thing) in self.commands.iter().enumerate() {
                add(Found::Command(index), thing, &thing.name, &[&thing.place], 1);
            }
        }
        if let Some(columns) = self.columns.as_ref().filter(|_| shows(Scope::Columns) && !is_empty) {
            // Many tables have the same columns, which must not push everything else away.
            for (index, column) in columns.iter().enumerate() {
                let table = &self.things[column.table];
                add(Found::Column(index), table, &column.name, &[&table.name, &table.schema, &table.place], 100);
            }
        }
        ranked.sort_unstable();

        let recent = self.recent.iter().enumerate().filter(|(_, thing)| match scope {
            Scope::All => is_empty,
            Scope::Recent => search.rank(&thing.name, &[&thing.place]).is_some(),
            Scope::Scripts => is_file(thing) && search.rank(&thing.name, &[&thing.place]).is_some(),
            _ => false,
        });
        let recent = recent.map(|(index, _)| Found::Recent(index));
        self.found = recent.chain(ranked.into_iter().map(|(.., found)| found)).collect();
        // The first of the recent tabs is the one that the user is in.
        let first = usize::from(scope == Scope::Recent && is_empty && self.found.len() > 1);
        self.select(first, cx);
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected = index;
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn show_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        self.scope = scope;
        self.is_held = false;
        if scope == Scope::Columns {
            self.columns = None;
        }
        self.find(cx);
    }

    fn on_step(&mut self, key: &search_list::Key, _: &mut Window, cx: &mut Context<Self>) {
        self.select(key.step(self.selected, self.found.len()), cx);
    }

    fn on_key(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        let step = match key {
            Key::NextScope => 1,
            Key::PreviousScope => Scope::ALL.len() - 1,
            Key::OpenBeside => return self.finish(true, window, cx),
        };
        let current = Scope::ALL.iter().position(|scope| *scope == self.scope).unwrap_or_default();
        self.show_scope(Scope::ALL[(current + step) % Scope::ALL.len()], cx);
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let found = self.found[index];
        let (thing, name) = match found {
            Found::Recent(index) => (&self.recent[index], None),
            Found::Thing(index) => (&self.things[index], None),
            Found::Command(index) => (&self.commands[index], None),
            Found::Column(index) => {
                let column = &self.columns.as_ref().expect("found in them")[index];
                (&self.things[column.table], Some(&column.name))
            }
        };
        let (icon, tint) = match name {
            Some(_) => (IconName::Columns3, colors.text_muted),
            None => (thing.icon, thing.tint),
        };
        let place = match (name, &*thing.schema) {
            (Some(_), "") => format!("{}  {}", thing.name, thing.place).into(),
            (Some(_), schema) => format!("{schema}.{}  {}", thing.name, thing.place).into(),
            (None, "") => thing.place.clone(),
            (None, schema) => format!("{schema}  {}", thing.place).into(),
        };
        let name = name.unwrap_or(&thing.name).clone();
        let press = cx.listener(move |list, _, window, cx| {
            list.select(index, cx);
            list.finish(false, window, cx);
        });
        search_row(index, name.clone(), index == self.selected, cx)
            .on_click(press)
            .child(Icon::new(icon).size(dp(15.)).flex_none().text_color(tint))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .child(div().max_w(dp(320.)).truncate().text_size(SMALL_TEXT).text_color(colors.text_muted).child(place))
            .into_any_element()
    }

    fn scopes(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let scopes = Scope::ALL.map(|scope| {
            let is_shown = scope == self.scope;
            div()
                .id(scope.label())
                .role(Role::Tab)
                .aria_label(scope.label())
                .aria_selected(is_shown)
                .test_support()
                .px(dp(9.))
                .py(dp(3.))
                .rounded(dp(5.))
                .map(|tab| match is_shown {
                    true => tab.bg(colors.selected).text_color(colors.text),
                    false => tab.text_color(colors.text_muted).hover(|style| style.bg(colors.hover)),
                })
                .on_click(cx.listener(move |list, _, _, cx| list.show_scope(scope, cx)))
                .child(scope.label())
        });
        h_flex().gap(dp(2.)).children(scopes)
    }

    /// Tables that are not known yet look as if they did not exist.
    fn unknown(&self, cx: &App) -> Option<SharedString> {
        let workspace = self.workspace.read(cx);
        let sources = workspace.sources().iter();
        let unknown = sources.filter(|source| workspace.catalog(source.id).is_none());
        let names = unknown.map(|source| source.name.as_str()).collect::<Vec<_>>().join(", ");
        (!names.is_empty()).then(|| tr!("Not connected: {names}", names).into())
    }
}

fn is_file(thing: &Thing) -> bool {
    matches!(&thing.open, Action::OpenAgain(tab) if matches!(tab.content, ripgrip_db::TabContent::File(_)))
}

/// The name in the language of the user, and the English one, which some know from elsewhere.
fn both_names(label: &'static str) -> String {
    match language::text(label) {
        name if name == label => label.to_owned(),
        name => format!("{name} ({label})"),
    }
}

/// What the app can do where the focus is, what it takes to add a data source, and the settings.
fn commands(window: &Window, cx: &App) -> Vec<Thing> {
    let colors = palette(cx);
    let thing = |icon, name: String, place: String, open| Thing {
        icon,
        tint: colors.text_muted,
        name: name.into(),
        schema: String::new(),
        place: place.into(),
        source: None,
        open,
    };
    let available = keys::commands(cx).iter().filter(|command| window.is_action_available(command.action(), cx));
    let commands = available.map(|command| {
        let key = settings::shortcut(command.id, cx).unwrap_or_default();
        thing(IconName::Play, both_names(command.label), key, Action::Command(command.id))
    });
    let sources = Engine::ALL.into_iter().map(|engine| {
        let name = tr!("New {engine} Data Source", engine = engine.label());
        thing(IconName::Plus, name, String::new(), Action::NewSource(engine))
    });
    let joining = tr!("New Data Source That Joins Others").to_owned();
    let joining = thing(IconName::Plus, joining, String::new(), Action::NewJoiningSource);
    let cloud = tr!("Find Data Sources in an AWS Account").to_owned();
    let cloud = thing(IconName::Search, cloud, String::new(), Action::FindInCloud(None));
    let import = tr!("Import Connections").to_owned();
    let import = thing(IconName::Import, import, String::new(), Action::ImportConnections);
    let settings = ITEMS.iter().map(|item| {
        let place = tr!("Settings: {page}", page = item.page.title());
        thing(IconName::Settings, both_names(item.label), place, Action::ShowSetting(item.id))
    });
    commands.chain(sources).chain([joining, cloud, import]).chain(settings).collect()
}

impl Render for GoTo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The key can go up before this is on the screen.
        if self.is_held && !window.modifiers().control {
            self.is_held = false;
            self.finish(false, window, cx);
        }
        let colors = palette(cx);
        let rows =
            cx.processor(|list, range: Range<usize>, _, cx| range.map(|index| list.row(index, cx)).collect::<Vec<_>>());
        let list = uniform_list("things", self.found.len(), rows).track_scroll(&self.scroll).size_full();
        let needs_word = self.scope == Scope::Columns && self.search.read(cx).value().trim().is_empty();
        let empty = if needs_word { tr!("Type a part of the name") } else { tr!("Nothing found") };
        let empty = div().h(ROW_HEIGHT).px(dp(8.)).text_color(colors.text_muted).child(empty);
        let list = div()
            .h(ROW_HEIGHT * ROWS)
            .map(|panel| if self.found.is_empty() { panel.child(empty) } else { panel.child(list) })
            .vertical_scrollbar(&self.scroll);
        let is_about_tables = !matches!(self.scope, Scope::Commands | Scope::Recent | Scope::Scripts);
        let unknown = self.unknown(cx).filter(|_| is_about_tables);
        let unknown = unknown.map(|text| small_text(text, colors.text_muted).truncate());
        v_flex()
            .key_context("GoTo SearchList")
            .on_action(cx.listener(Self::on_step))
            .on_action(cx.listener(Self::on_key))
            .on_modifiers_changed(cx.listener(|list, event: &ModifiersChangedEvent, window, cx| {
                if list.is_held && !event.modifiers.control {
                    list.is_held = false;
                    list.finish(false, window, cx);
                }
            }))
            .text_size(TEXT)
            .gap(dp(8.))
            .child(text_field(&self.search).aria_label(tr!("Name")))
            .child(self.scopes(cx))
            .child(list)
            .children(unknown)
    }
}
