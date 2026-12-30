//! Chooses a schema in one of the data sources, or a table or another object in it.

use std::rc::Rc;

use gpui_kit::{App, Div, Entity, SharedString, Window, component::h_flex, prelude::*};
use ripgrip_db::{DataSource, DbObject, ObjectKind, RoutineKind, Schema, Table, TableKind, edit::EditTarget};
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

/// The kind of object that can be chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectType {
    Table,
    TableOrView,
    View,
    Routine(RoutineKind),
}

impl ObjectType {
    /// What can be compared with this object. `None` for one that cannot be.
    pub fn of(object: &DbObject) -> Option<Self> {
        match &object.kind {
            ObjectKind::Table(TableKind::Table) => Some(Self::Table),
            ObjectKind::Table(kind) if kind.is_view() => Some(Self::View),
            ObjectKind::Routine { kind, .. } => Some(Self::Routine(*kind)),
            ObjectKind::Table(_) | ObjectKind::Other { .. } => None,
        }
    }

    /// Everything of this kind, by the names that the user chooses from.
    fn objects(self, schema: &Schema) -> Vec<(String, DbObject)> {
        let object = |name: &str, kind| DbObject { schema: schema.name.clone(), name: name.into(), kind };
        if let Self::Routine(kind) = self {
            let routines = schema.routines.iter().filter(|routine| routine.kind == kind);
            let objects = routines.map(|routine| {
                object(&routine.name, ObjectKind::Routine { kind, arguments: routine.arguments.clone() })
            });
            return objects.map(|object| (Self::name(&object), object)).collect();
        }
        let is_offered = |kind: TableKind| match self {
            Self::Table => kind == TableKind::Table,
            Self::View => kind.is_view(),
            Self::TableOrView | Self::Routine(_) => true,
        };
        let tables = schema.tables.iter().filter(|table| is_offered(table.kind));
        tables.map(|table| (table.name.clone(), object(&table.name, ObjectKind::Table(table.kind)))).collect()
    }

    /// Routines can share a name, so their arguments belong to it.
    pub fn name(object: &DbObject) -> String {
        match &object.kind {
            ObjectKind::Routine { arguments, .. } => format!("{}({arguments})", object.name),
            _ => object.name.clone(),
        }
    }
}

/// A table or another object, as far as the user has chosen it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ObjectPlace {
    pub place: Place,
    /// As in [`ObjectType::name`].
    pub name: Option<String>,
}

impl ObjectPlace {
    pub fn resolve<'a>(&self, workspace: &'a Workspace) -> Option<(DataSource, EditTarget, &'a Table)> {
        let (source, schema) = self.place.resolve(workspace)?;
        let table = workspace.table(source.id, &schema, self.name.as_ref()?)?;
        let name = EditTarget { engine: source.engine, schema, table: table.name.clone() };
        Some((source, name, table))
    }

    /// The object itself, if it is there.
    pub fn object(&self, subject: ObjectType, workspace: &Workspace) -> Option<DbObject> {
        let (source, schema) = self.place.resolve(workspace)?;
        let schema = workspace.catalog(source.id)?.schema(&schema)?;
        let objects = subject.objects(schema).into_iter();
        objects.into_iter().find(|(name, _)| Some(name) == self.name.as_ref()).map(|(_, object)| object)
    }

    /// Takes the object with the same name as on the other side, and forgets one that is gone.
    pub fn settle(&mut self, other: &Self, subject: ObjectType, workspace: &Workspace) {
        self.place.settle(&other.place, workspace);
        let Place { source: Some(source), schema: Some(schema) } = &self.place else { return };
        let Some(catalog) = workspace.catalog(*source) else { return };
        let objects = catalog.schema(schema).map(|schema| subject.objects(schema)).unwrap_or_default();
        let has = |name: &&String| objects.iter().any(|(known, _)| known == *name);
        let Some(wished) = other.name.as_ref().filter(|_| self.name.is_none() && self.place != other.place) else {
            self.name = self.name.take().filter(|name| has(&name));
            return;
        };
        // The arguments of a routine can be what differs.
        let bare = |name: &str| name.split('(').next().map(str::to_owned);
        let mut alike = objects.iter().filter(|(name, _)| bare(name) == bare(wished));
        let only = alike.next().filter(|_| alike.next().is_none() && matches!(subject, ObjectType::Routine(_)));
        self.name = Some(wished).filter(has).or(only.map(|(name, _)| name)).cloned();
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

/// The same with a third list, for the objects of one kind.
pub fn object_picker(
    names: [&'static str; 3],
    chosen: &ObjectPlace,
    workspace: &Entity<Workspace>,
    fits: impl Fn(&DataSource) -> bool,
    subject: ObjectType,
    on_choose: impl Fn(ObjectPlace, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let on_choose = Rc::new(on_choose);
    let choose = on_choose.clone();
    let on_place = move |place, window: &mut Window, cx: &mut App| {
        choose(ObjectPlace { place, name: None }, window, cx);
    };
    let place = place_picker([names[0], names[1]], &chosen.place, workspace, fits, on_place, cx);
    let known = workspace.read(cx);
    let schema = chosen.place.resolve(known).and_then(|(source, schema)| known.catalog(source.id)?.schema(&schema));
    let objects = schema.map(|schema| {
        let objects = subject.objects(schema).into_iter();
        let objects: Vec<SharedString> = objects.map(|(name, _)| name.into()).collect();
        let current = objects.iter().position(|name| Some(&**name) == chosen.name.as_deref());
        let (options, listed, place) = ((0..objects.len()).map(Some), objects.clone(), chosen.place.clone());
        let none = match subject {
            ObjectType::Table | ObjectType::TableOrView => tr!("Choose a table"),
            ObjectType::View | ObjectType::Routine(_) => tr!("Choose an object"),
        };
        let label = move |index: Option<usize>| index.map_or(none.into(), |at| objects[at].clone());
        choice(names[2], options, current, label, move |index, window, cx| {
            let name = index.map(|index| listed[index].to_string());
            on_choose(ObjectPlace { place: place.clone(), name }, window, cx);
        })
    });
    h_flex().gap(dp(4.)).child(place).children(objects)
}
