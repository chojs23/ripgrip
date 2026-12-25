//! Goes to a table, a routine, a console or a data source by its name.

use std::{cmp::Reverse, ops::Range, rc::Rc};

use gpui_kit::{
    AnyElement, App, Context, Entity, Focusable as _, Hsla, ScrollStrategy, SharedString, Subscription,
    UniformListScrollHandle, Window,
    assets::IconName,
    component::{
        Icon, WindowExt as _,
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    px, uniform_list,
};
use rdg_db::{DbObject, ObjectKind, find::Search};
use uuid::Uuid;

use crate::{
    action::Action,
    explorer::{object_icon, open_object},
    search_list::{self, Key, search_row},
    theme::{self, ROW_HEIGHT, SMALL_TEXT, TEXT, palette},
    widgets::{plain, small_text},
    workspace::Workspace,
};

const ROWS: f32 = 14.;

/// Does what the chosen thing is for.
pub type OnChoose = Rc<dyn Fn(&Action, &mut Window, &mut App)>;

pub struct GoTo {
    workspace: Entity<Workspace>,
    /// Things in this data source come before others that fit as well.
    current: Option<Uuid>,
    things: Vec<Thing>,
    /// Positions in `things` of those that match the search, the best ones first.
    found: Vec<usize>,
    /// Position in `found`.
    selected: usize,
    search: Entity<InputState>,
    scroll: UniformListScrollHandle,
    on_choose: OnChoose,
    _subscriptions: [Subscription; 2],
}

/// Something with a name that the app can open.
struct Thing {
    icon: IconName,
    tint: Hsla,
    name: SharedString,
    /// The schema, if there is one, and the data source.
    schema: String,
    source: SharedString,
    source_id: Uuid,
    open: Action,
}

impl GoTo {
    pub fn open(
        workspace: &Entity<Workspace>,
        current: Option<Uuid>,
        on_choose: OnChoose,
        window: &mut Window,
        cx: &mut App,
    ) {
        let list = cx.new(|cx| {
            let search =
                cx.new(|cx| InputState::new(window, cx).placeholder("Name of a table, view, routine or console"));
            let subscriptions = [
                cx.subscribe(&search, |list: &mut Self, _, event, cx| {
                    if matches!(event, InputEvent::Change) {
                        list.find(cx);
                    }
                }),
                // A structure can arrive while this is open.
                cx.observe(workspace, |list, _, cx| list.collect(cx)),
            ];
            let mut list = Self {
                workspace: workspace.clone(),
                current,
                things: Vec::new(),
                found: Vec::new(),
                selected: 0,
                search,
                scroll: UniformListScrollHandle::new(),
                on_choose,
                _subscriptions: subscriptions,
            };
            list.collect(cx);
            list
        });
        let focus = list.read(cx).search.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        window.open_dialog(cx, move |dialog, _, cx| {
            let enter = list.clone();
            plain(dialog, cx)
                .w(px(640.))
                .title("Go to")
                .overlay_closable(true)
                .child(list.clone())
                .on_ok(move |_, window, cx| Self::choose(&enter, window, cx))
        });
    }

    /// Opens the selected thing. `false` if there is none.
    fn choose(list: &Entity<Self>, window: &mut Window, cx: &mut App) -> bool {
        let this = list.read(cx);
        let Some(&index) = this.found.get(this.selected) else { return false };
        let (open, on_choose) = (this.things[index].open.clone(), this.on_choose.clone());
        // The dialog gives the focus back when it closes, so that has to come first.
        window.defer(cx, move |window, cx| on_choose(&open, window, cx));
        true
    }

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
                source: root.name.clone().into(),
                source_id: root.id,
                open,
            };
            let source = thing(IconName::Database, tint, &root.name, Action::ShowSource(root.id));
            things.push(Thing { source: root.engine.label().into(), ..source });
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
            for database in workspace.with_databases(root.id) {
                let title = SharedString::from(database.title());
                for schema in workspace.shown_schemas(database.id) {
                    let tables = schema.tables.iter().map(|table| (&table.name, ObjectKind::Table(table.kind)));
                    let routines = schema.routines.iter().map(|routine| {
                        let arguments = routine.arguments.clone();
                        (&routine.name, ObjectKind::Routine { kind: routine.kind, arguments })
                    });
                    things.extend(tables.chain(routines).map(|(name, kind)| {
                        let (icon, tint) = object_icon(&kind, colors);
                        let object = DbObject { schema: schema.name.clone(), name: name.clone(), kind };
                        Thing {
                            icon,
                            tint,
                            name: name.clone().into(),
                            schema: schema.name.clone(),
                            source: title.clone(),
                            source_id: database.id,
                            open: open_object(database.id, &object),
                        }
                    }));
                }
            }
        }
        self.things = things;
        self.find(cx);
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        let search = Search::new(&self.search.read(cx).value());
        let ranked = self.things.iter().enumerate().filter_map(|(index, thing)| {
            let rank = search.rank(&thing.name, &[&thing.schema, &thing.source])?;
            // With the same rank, a shorter name is closer to what was typed.
            Some((rank, Reverse(Some(thing.source_id) == self.current), thing.name.len(), index))
        });
        let mut ranked = ranked.collect::<Vec<_>>();
        ranked.sort_unstable();
        self.found = ranked.into_iter().map(|(.., index)| index).collect();
        self.select(0, cx);
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected = index;
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn on_key(&mut self, key: &Key, _: &mut Window, cx: &mut Context<Self>) {
        self.select(key.step(self.selected, self.found.len()), cx);
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let thing = &self.things[self.found[index]];
        let press = cx.listener(move |list, _, window, cx| {
            list.select(index, cx);
            let list = cx.entity();
            // `choose` reads this entity, which is not possible while it handles a click.
            window.defer(cx, move |window, cx| {
                window.close_dialog(cx);
                Self::choose(&list, window, cx);
            });
        });
        let place = match &*thing.schema {
            "" => thing.source.clone(),
            schema => format!("{schema}  {}", thing.source).into(),
        };
        search_row(index, thing.name.clone(), index == self.selected, cx)
            .on_click(press)
            .child(Icon::new(thing.icon).size(px(15.)).flex_none().text_color(thing.tint))
            .child(div().flex_1().min_w_0().truncate().child(thing.name.clone()))
            .child(div().max_w(px(280.)).truncate().text_size(SMALL_TEXT).text_color(colors.text_muted).child(place))
            .into_any_element()
    }

    /// Tables that are not known yet look as if they did not exist.
    fn unknown(&self, cx: &App) -> Option<SharedString> {
        let workspace = self.workspace.read(cx);
        let unknown = workspace.sources().iter().filter(|source| workspace.catalog(source.id).is_none());
        let names = unknown.map(|source| source.name.as_str()).collect::<Vec<_>>().join(", ");
        (!names.is_empty()).then(|| format!("Not connected yet, so without tables: {names}").into())
    }
}

impl Render for GoTo {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let rows =
            cx.processor(|list, range: Range<usize>, _, cx| range.map(|index| list.row(index, cx)).collect::<Vec<_>>());
        let list = uniform_list("things", self.found.len(), rows).track_scroll(&self.scroll).size_full();
        let empty = div().h(ROW_HEIGHT).px(px(8.)).text_color(colors.text_muted).child("Nothing found");
        let list = div()
            .h(ROW_HEIGHT * ROWS)
            .map(|panel| if self.found.is_empty() { panel.child(empty) } else { panel.child(list) })
            .vertical_scrollbar(&self.scroll);
        let unknown = self.unknown(cx).map(|text| small_text(text, colors.text_muted).truncate());
        v_flex()
            .key_context(search_list::CONTEXT)
            .on_action(cx.listener(Self::on_key))
            .text_size(TEXT)
            .gap(px(8.))
            .child(Input::new(&self.search).aria_label("Name"))
            .child(list)
            .children(unknown)
    }
}
