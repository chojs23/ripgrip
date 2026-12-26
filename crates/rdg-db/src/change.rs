//! The SQL that renames, drops and empties what is in a database.

use std::collections::HashSet;

use crate::{Catalog, DbObject, Engine, ObjectKind, RoutineKind, TableKind, complete::identifier};

/// Something in a database that can be changed by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Schema(String),
    Object(DbObject),
    Part { table: DbObject, name: String, kind: PartKind },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartKind {
    Column,
    Index,
    /// The index of a primary key or a unique constraint.
    Constraint,
    ForeignKey,
}

impl Item {
    pub fn name(&self) -> &str {
        match self {
            Item::Schema(name) | Item::Part { name, .. } => name,
            Item::Object(object) => &object.name,
        }
    }

    /// As in "Drop table".
    pub fn noun(&self) -> &'static str {
        match self {
            Item::Schema(_) => "Schema",
            Item::Object(DbObject { kind, .. }) => match kind {
                ObjectKind::Table(TableKind::Table | TableKind::ForeignTable) => "Table",
                ObjectKind::Table(TableKind::View | TableKind::MaterializedView) => "View",
                ObjectKind::Routine { kind: RoutineKind::Function, .. } => "Function",
                ObjectKind::Routine { kind: RoutineKind::Procedure, .. } => "Procedure",
            },
            Item::Part { kind, .. } => match kind {
                PartKind::Column => "Column",
                PartKind::Index => "Index",
                PartKind::Constraint => "Key",
                PartKind::ForeignKey => "Foreign Key",
            },
        }
    }
}

/// `schema.name`, with quotes only where they are needed.
pub(crate) fn path(engine: Engine, schema: &str, name: &str) -> String {
    format!("{}.{}", identifier(engine, schema), identifier(engine, name))
}

/// What SQL calls the object, such as `VIEW`.
fn keyword(engine: Engine, kind: &ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Table(TableKind::MaterializedView) => "MATERIALIZED VIEW",
        ObjectKind::Table(TableKind::ForeignTable) if engine == Engine::Postgres => "FOREIGN TABLE",
        ObjectKind::Table(TableKind::View) => "VIEW",
        ObjectKind::Table(_) => "TABLE",
        ObjectKind::Routine { kind: RoutineKind::Function, .. } => "FUNCTION",
        ObjectKind::Routine { kind: RoutineKind::Procedure, .. } => "PROCEDURE",
    }
}

/// The object with everything that tells it from others. In PostgreSQL, routines can
/// share a name.
pub(crate) fn signature(engine: Engine, object: &DbObject) -> String {
    let path = path(engine, &object.schema, &object.name);
    match &object.kind {
        ObjectKind::Routine { arguments, .. } if engine == Engine::Postgres => format!("{path}({arguments})"),
        _ => path,
    }
}

/// `None` if the engine has no statement for this.
pub fn rename(engine: Engine, item: &Item, name: &str) -> Option<String> {
    let to = identifier(engine, name);
    Some(match (engine, item) {
        (Engine::Redis | Engine::DynamoDb, _) => return None,
        (Engine::Postgres, Item::Schema(old)) => format!("ALTER SCHEMA {} RENAME TO {to}", identifier(engine, old)),
        (_, Item::Schema(_)) => return None,

        (Engine::Postgres, Item::Object(object)) => {
            format!("ALTER {} {} RENAME TO {to}", keyword(engine, &object.kind), signature(engine, object))
        }
        (_, Item::Object(DbObject { kind: ObjectKind::Routine { .. }, .. })) => return None,
        (Engine::Mysql, Item::Object(object)) => {
            format!("RENAME TABLE {} TO {}", signature(engine, object), path(engine, &object.schema, name))
        }
        (Engine::Sqlite, Item::Object(object)) => match object.kind {
            ObjectKind::Table(kind) if kind.is_view() => return None,
            _ => format!("ALTER TABLE {} RENAME TO {to}", signature(engine, object)),
        },

        (_, Item::Part { table, name: old, kind }) => {
            let (old_name, table_path) = (identifier(engine, old), signature(engine, table));
            match (engine, kind) {
                (_, PartKind::Column) => format!("ALTER TABLE {table_path} RENAME COLUMN {old_name} TO {to}"),
                (Engine::Postgres, PartKind::Index) => {
                    format!("ALTER INDEX {} RENAME TO {to}", path(engine, &table.schema, old))
                }
                (Engine::Postgres, PartKind::Constraint | PartKind::ForeignKey) => {
                    format!("ALTER TABLE {table_path} RENAME CONSTRAINT {old_name} TO {to}")
                }
                (Engine::Mysql, PartKind::Index) => {
                    format!("ALTER TABLE {table_path} RENAME INDEX {old_name} TO {to}")
                }
                _ => return None,
            }
        }
    })
}

/// Only PostgreSQL drops what depends on an object along with it.
pub fn can_cascade(engine: Engine) -> bool {
    engine == Engine::Postgres
}

/// `None` if the engine has no statement for this.
pub fn drop(engine: Engine, item: &Item, cascade: bool) -> Option<String> {
    let sql = match item {
        Item::Schema(_) if engine == Engine::Sqlite => return None,
        Item::Schema(name) => format!("DROP SCHEMA {}", identifier(engine, name)),
        Item::Object(object) => format!("DROP {} {}", keyword(engine, &object.kind), signature(engine, object)),
        Item::Part { table, name, kind } => {
            let alter = format!("ALTER TABLE {} DROP", signature(engine, table));
            let quoted = identifier(engine, name);
            match (engine, kind) {
                (Engine::Redis | Engine::DynamoDb, _) => return None,
                (_, PartKind::Column) => format!("{alter} COLUMN {quoted}"),
                (Engine::Sqlite, PartKind::Constraint | PartKind::ForeignKey) => return None,
                (Engine::Mysql, PartKind::Index) => format!("{alter} INDEX {quoted}"),
                (Engine::Mysql, PartKind::Constraint) => format!("{alter} PRIMARY KEY"),
                (Engine::Mysql, PartKind::ForeignKey) => format!("{alter} FOREIGN KEY {quoted}"),
                (Engine::Postgres | Engine::Sqlite, PartKind::Index) => {
                    format!("DROP INDEX {}", path(engine, &table.schema, name))
                }
                (Engine::Postgres, PartKind::Constraint | PartKind::ForeignKey) => {
                    format!("{alter} CONSTRAINT {quoted}")
                }
            }
        }
    };
    Some(if cascade && can_cascade(engine) { sql + " CASCADE" } else { sql })
}

/// Drops each of them before what it depends on, as far as the structure tells. `None` if the
/// engine has no statement for one of them.
pub fn drop_all(engine: Engine, items: &[Item], catalog: Option<&Catalog>, cascade: bool) -> Option<Vec<String>> {
    let rank = |item: &Item| match item {
        Item::Part { .. } => 0,
        Item::Object(DbObject { kind: ObjectKind::Table(kind), .. }) if kind.is_view() => 1,
        Item::Object(DbObject { kind: ObjectKind::Table(_), .. }) => 2,
        Item::Object(_) => 3,
        Item::Schema(_) => 4,
    };
    let targets = |item: &Item| -> HashSet<(String, String)> {
        let Item::Object(DbObject { schema, name, kind: ObjectKind::Table(_) }) = item else { return HashSet::new() };
        let table = catalog.and_then(|catalog| catalog.table(Some(schema), name));
        let keys = table.into_iter().flat_map(|(_, table)| &table.foreign_keys);
        keys.map(|key| (key.target_schema.clone(), key.target_table.clone())).collect()
    };
    let mut left: Vec<_> = items.iter().map(|item| (item, targets(item))).collect();
    left.sort_by_key(|(item, _)| rank(item));
    let mut statements = Vec::new();
    while !left.is_empty() {
        let is_free = |(item, _): &(&Item, _)| {
            let Item::Object(object) = item else { return true };
            let place = (object.schema.clone(), object.name.clone());
            left.iter().all(|(other, targets)| other == item || !targets.contains(&place))
        };
        // Tables can refer to each other in a circle. The server then has the last word.
        let next = left.iter().position(is_free).unwrap_or(0);
        statements.push(drop(engine, left.remove(next).0, cascade)?);
    }
    Some(statements)
}

/// Deletes every row. `cascade` also empties the tables that refer to this one.
pub fn truncate(engine: Engine, table: &DbObject, cascade: bool) -> String {
    let path = signature(engine, table);
    match engine {
        Engine::Sqlite => format!("DELETE FROM {path}"),
        _ if cascade && can_cascade(engine) => format!("TRUNCATE TABLE {path} CASCADE"),
        _ => format!("TRUNCATE TABLE {path}"),
    }
}
