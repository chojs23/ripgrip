//! Tables and columns on their way out of the tree: as names into an editor, or as a copy to
//! another place.

use gpui_kit::{App, Context, IntoElement, Render, SharedString, WeakEntity, Window};
use ripgrip_db::{
    DbObject, ObjectKind,
    change::{Item, PartKind},
    complete::{identifier, object_name},
};
use uuid::Uuid;

use super::{
    Explorer,
    tree::{Node, Target},
};
use crate::{place::Place, widgets::dragged_label, workspace::Workspace};

/// The line that the user holds. The other selected ones come along.
#[derive(Clone)]
pub struct DraggedNames {
    explorer: WeakEntity<Explorer>,
    node: Node,
}

impl DraggedNames {
    pub(super) fn new(node: &Node, cx: &Context<Explorer>) -> Option<Self> {
        has_name(node).then(|| Self { explorer: cx.weak_entity(), node: node.clone() })
    }

    pub(super) fn source(&self) -> Uuid {
        self.node.source
    }

    fn nodes(&self, cx: &App) -> Vec<Node> {
        let chosen = self.explorer.upgrade().map(|explorer| explorer.read(cx).chosen()).unwrap_or_default();
        if !chosen.iter().any(|node| node.id == self.node.id) {
            return vec![self.node.clone()];
        }
        chosen.into_iter().filter(|node| node.source == self.node.source && has_name(node)).collect()
    }

    /// As a list for a statement that runs in this data source, and in this schema of it.
    pub fn list_for(&self, source: Uuid, schema: Option<&str>, cx: &App) -> String {
        let Some(explorer) = self.explorer.upgrade() else { return String::new() };
        let workspace = explorer.read(cx).workspace.read(cx);
        let Some(engine) = workspace.source(source).map(|source| source.engine) else { return String::new() };
        let names = self.nodes(cx).into_iter().map(|node| match &node.target {
            Target::Object(object) => workspace.name_in(source, schema, node.source, object),
            _ => identifier(engine, &node.label),
        });
        names.collect::<Vec<_>>().join(", ")
    }

    /// Where a copy goes that is dropped on this line. `None` if it cannot go there.
    pub(super) fn place(&self, to: &Node, cx: &App) -> Option<Place> {
        let explorer = self.explorer.upgrade()?;
        let workspace = explorer.read(cx).workspace.read(cx);
        let tables = self.tables(cx)?;
        let is_fit = |id: Uuid| {
            let source = workspace.source(id);
            source.is_some_and(|source| source.engine.is_relational() && !source.joins && !source.is_written())
        };
        if !is_fit(self.node.source) || !is_fit(to.source) || workspace.source(to.source)?.read_only {
            return None;
        }
        let schema = match &to.target {
            Target::Source | Target::Database => {
                workspace.catalog(to.source).and_then(|catalog| catalog.default_schema.clone())
            }
            Target::Schema(schema) | Target::Tables(schema) => Some(schema.clone()),
            Target::Object(object) => Some(object.schema.clone()),
            _ => return None,
        };
        let place = Place { source: Some(to.source), schema };
        let is_here = |table: &DbObject| place == Place::new(self.node.source, table.schema.clone());
        (!tables.iter().any(is_here)).then_some(place)
    }

    /// The dragged tables, if there is nothing else.
    pub(super) fn tables(&self, cx: &App) -> Option<Vec<DbObject>> {
        tables(&self.nodes(cx))
    }
}

/// These lines as tables or views of one data source. `None` if one of them is something else.
pub(super) fn tables(nodes: &[Node]) -> Option<Vec<DbObject>> {
    let source = nodes.first()?.source;
    let tables = nodes.iter().map(|node| match &node.target {
        Target::Object(object) if matches!(object.kind, ObjectKind::Table(_)) && node.source == source => {
            Some(object.clone())
        }
        _ => None,
    });
    tables.collect()
}

/// The names of these with that of their schema, one per line. `None` if one of them has no such name.
pub(super) fn full_names(nodes: &[Node], workspace: &Workspace) -> Option<String> {
    let names = nodes.iter().map(|node| {
        let engine = workspace.source(node.source)?.engine;
        match &node.target {
            Target::Object(object) if has_name(node) => Some(object_name(None, engine, &object.schema, &object.name)),
            Target::Part(Item::Part { table, name, kind: PartKind::Column }) if engine.is_relational() => {
                let table = object_name(None, engine, &table.schema, &table.name);
                Some(format!("{table}.{}", identifier(engine, name)))
            }
            _ => None,
        }
    });
    Some(names.collect::<Option<Vec<_>>>()?.join("\n")).filter(|names| !names.is_empty())
}

/// Whether a statement can name it.
fn has_name(node: &Node) -> bool {
    if let Target::Object(DbObject { kind: ObjectKind::Other { kind, .. }, .. }) = &node.target {
        return !kind.belongs_to_table();
    }
    matches!(node.target, Target::Object(_) | Target::Part(Item::Part { kind: PartKind::Column, .. }))
}

impl Render for DraggedNames {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        const SHOWN: usize = 3;
        let nodes = self.nodes(cx);
        let mut names = nodes.iter().take(SHOWN).map(|node| &*node.label).collect::<Vec<_>>().join(", ");
        if nodes.len() > SHOWN {
            names += ", …";
        }
        dragged_label(SharedString::from(names), cx)
    }
}
