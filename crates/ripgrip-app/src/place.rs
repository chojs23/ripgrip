//! Chooses a schema in one of the data sources, or a table in it.

use std::rc::Rc;

use gpui_kit::{App, Div, Entity, SharedString, Window, component::h_flex, prelude::*};
use ripgrip_db::{DataSource, Table, edit::EditTarget};
use uuid::Uuid;

use crate::{language::tr, theme::dp, widgets::choice, workspace::Workspace};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Place {
    pub source: Option<Uuid>,
    pub schema: Option<String>,
}

impl Place {
    pub fn new(source: Uuid, schema: impl Into<String>) -> Self {
        Self { source: Some(source), schema: Some(schema.into()) }
    }

    /// The data source and the schema, if both are chosen and still there.
    pub fn resolve(&self, workspace: &Workspace) -> Option<(DataSource, String)> {
        workspace.source(self.source?).cloned().zip(self.schema.clone())
    }

    /// Spares the user a choice that is clear, once the schemas are known: the only one,
    /// or the one with the same name as on the other side.
    pub fn settle(&mut self, other: &Place, workspace: &Workspace) {
        let Some(source) = self.source.filter(|_| self.schema.is_none()) else { return };
        let Some(catalog) = workspace.catalog(source) else { return };
        let found = match catalog.schemas.as_slice() {
            [only] => Some(only),
            _ if other.source == self.source => None,
            schemas => schemas.iter().find(|schema| Some(&schema.name) == other.schema.as_ref()),
        };
        self.schema = found.map(|schema| schema.name.clone());
    }
}

/// A table, as far as the user has chosen it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TablePlace {
    pub place: Place,
    pub table: Option<String>,
}

impl TablePlace {
    pub fn resolve<'a>(&self, workspace: &'a Workspace) -> Option<(DataSource, EditTarget, &'a Table)> {
        let (source, schema) = self.place.resolve(workspace)?;
        let table = workspace.table(source.id, &schema, self.table.as_ref()?)?;
        let name = EditTarget { engine: source.engine, schema, table: table.name.clone() };
        Some((source, name, table))
    }

    /// Takes the table with the same name as on the other side, and forgets one that is gone.
    pub fn settle(&mut self, other: &Self, workspace: &Workspace) {
        self.place.settle(&other.place, workspace);
        let Place { source: Some(source), schema: Some(schema) } = &self.place else { return };
        if workspace.catalog(*source).is_none() {
            return;
        }
        let name = self.table.as_ref().or(other.table.as_ref().filter(|_| self.place != other.place));
        self.table = name.filter(|name| workspace.table(*source, schema, name).is_some()).cloned();
    }
}

/// Two lists next to each other. `names` are what a screen reader says: first for the data
/// source, then for the schema. Only sources with tables are offered, if `fits` accepts them.
pub fn place_picker(
    names: [&'static str; 2],
    place: &Place,
    workspace: &Entity<Workspace>,
    fits: impl Fn(&DataSource) -> bool,
    on_choose: impl Fn(Place, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let on_choose = Rc::new(on_choose);
    let known = workspace.read(cx);
    let roots = known.sources().iter().flat_map(|source| known.with_databases(source.id));
    let sources: Vec<(Uuid, SharedString)> = roots
        .filter(|source| source.engine.is_relational() && !source.joins && fits(source))
        .map(|source| (source.id, source.title().into()))
        .collect();
    let ids: Vec<Option<Uuid>> = sources.iter().map(|(id, _)| Some(*id)).collect();
    let title = move |id: Option<Uuid>| {
        let found = sources.iter().find(|(known, _)| Some(*known) == id);
        found.map_or(tr!("Choose a data source").into(), |(_, title)| title.clone())
    };
    let choose = on_choose.clone();
    let source = choice(names[0], ids, place.source, title, move |source, window, cx| {
        choose(Place { source, schema: None }, window, cx);
    });

    let catalog = place.source.and_then(|id| known.catalog(id));
    let schema = catalog.map(|catalog| {
        let loaded = catalog.schemas.iter().map(|schema| &schema.name);
        let schemas: Vec<String> = loaded.chain(&catalog.hidden).cloned().collect();
        let current = schemas.iter().position(|name| Some(name) == place.schema.as_ref());
        let (listed, id, workspace) = (schemas.clone(), place.source, workspace.clone());
        let label = move |index: Option<usize>| match index {
            Some(index) => schemas[index].clone().into(),
            None => SharedString::new_static(tr!("Choose a schema")),
        };
        choice(names[1], (0..listed.len()).map(Some), current, label, move |index, window, cx| {
            let schema = index.map(|index| listed[index].clone());
            if let (Some(id), Some(schema)) = (id, &schema) {
                workspace.update(cx, |workspace, cx| workspace.need_schema(id, schema, cx));
            }
            on_choose(Place { source: id, schema }, window, cx);
        })
    });
    h_flex().gap(dp(4.)).child(source).children(schema)
}

/// The same with a third list, for the tables that `is_offered`.
pub fn table_picker(
    names: [&'static str; 3],
    chosen: &TablePlace,
    workspace: &Entity<Workspace>,
    fits: impl Fn(&DataSource) -> bool,
    is_offered: impl Fn(&Table) -> bool,
    on_choose: impl Fn(TablePlace, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let on_choose = Rc::new(on_choose);
    let choose = on_choose.clone();
    let on_place = move |place, window: &mut Window, cx: &mut App| {
        choose(TablePlace { place, table: None }, window, cx);
    };
    let place = place_picker([names[0], names[1]], &chosen.place, workspace, fits, on_place, cx);
    let known = workspace.read(cx);
    let schema = chosen.place.resolve(known).and_then(|(source, schema)| {
        let catalog = known.catalog(source.id)?;
        catalog.schemas.iter().find(|known| known.name == schema)
    });
    let tables = schema.map(|schema| {
        let tables = schema.tables.iter().filter(|table| is_offered(table));
        let tables: Vec<SharedString> = tables.map(|table| table.name.clone().into()).collect();
        let current = tables.iter().position(|name| Some(&**name) == chosen.table.as_deref());
        let (options, listed, place) = ((0..tables.len()).map(Some), tables.clone(), chosen.place.clone());
        let label = move |index: Option<usize>| index.map_or(tr!("Choose a table").into(), |at| tables[at].clone());
        choice(names[2], options, current, label, move |index, window, cx| {
            let table = index.map(|index| listed[index].to_string());
            on_choose(TablePlace { place: place.clone(), table }, window, cx);
        })
    });
    h_flex().gap(dp(4.)).child(place).children(tables)
}
