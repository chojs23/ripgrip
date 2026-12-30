//! Chooses a schema in one of the data sources.

use std::rc::Rc;

use gpui_kit::{App, Div, Entity, SharedString, Window, component::h_flex, prelude::*};
use ripgrip_db::DataSource;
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
