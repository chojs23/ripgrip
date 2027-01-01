//! The SQL that renames, drops and empties what is in a database.

use std::collections::HashSet;

use ripgrip_sql::tsql;

use crate::{
    Catalog, DbObject, Engine, ObjectKind, OtherKind, RoutineKind, TableKind, Value,
    complete::identifier,
    document::Node,
    edit::{collection_path, literal, quote},
    others,
};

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
                ObjectKind::Other { kind, .. } => kind.label(),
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
pub(crate) fn keyword(engine: Engine, kind: &ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Table(TableKind::MaterializedView) => "MATERIALIZED VIEW",
        ObjectKind::Table(TableKind::ForeignTable) if matches!(engine, Engine::Postgres | Engine::Cockroach) => {
            "FOREIGN TABLE"
        }
        ObjectKind::Table(TableKind::View) => "VIEW",
        ObjectKind::Table(_) => "TABLE",
        ObjectKind::Routine { kind: RoutineKind::Function, .. } => "FUNCTION",
        ObjectKind::Routine { kind: RoutineKind::Procedure, .. } => "PROCEDURE",
        ObjectKind::Other { kind, .. } => kind.keyword(),
    }
}

/// The object with everything that tells it from others. In PostgreSQL, routines can
/// share a name.
pub(crate) fn signature(engine: Engine, object: &DbObject) -> String {
    let path = path(engine, &object.schema, &object.name);
    match &object.kind {
        ObjectKind::Routine { arguments, .. } if engine.is_postgres_like() => format!("{path}({arguments})"),
        _ => path,
    }
}

/// `None` if the engine has no statement for this.
pub fn rename(engine: Engine, item: &Item, name: &str) -> Option<String> {
    if engine == Engine::MongoDb {
        return mongodb_rename(item, name);
    }
    let to = identifier(engine, name);
    Some(match (engine, item) {
        (Engine::Redis | Engine::DynamoDb | Engine::MongoDb, _) => return None,
        (Engine::Postgres | Engine::Cockroach | Engine::Redshift, Item::Schema(old)) => {
            format!("ALTER SCHEMA {} RENAME TO {to}", identifier(engine, old))
        }
        (Engine::ClickHouse, Item::Schema(old)) => format!("RENAME DATABASE {} TO {to}", identifier(engine, old)),
        (_, Item::Schema(_)) => return None,
        (_, Item::Object(object @ DbObject { kind: ObjectKind::Other { kind, table }, .. })) => {
            return others::rename(engine, object, *kind, table, name);
        }
        (Engine::SqlServer, item) => return mssql_rename(item, name),

        (Engine::Postgres | Engine::Cockroach, Item::Object(object)) => {
            format!("ALTER {} {} RENAME TO {to}", keyword(engine, &object.kind), signature(engine, object))
        }
        (Engine::Redshift, Item::Object(object)) => match object.kind {
            ObjectKind::Table(TableKind::MaterializedView | TableKind::ForeignTable) => return None,
            // This is for views too.
            ObjectKind::Table(_) => format!("ALTER TABLE {} RENAME TO {to}", signature(engine, object)),
            _ => {
                format!("ALTER {} {} RENAME TO {to}", keyword(engine, &object.kind), signature(engine, object))
            }
        },
        (_, Item::Object(DbObject { kind: ObjectKind::Routine { .. }, .. })) => return None,
        (Engine::Mysql | Engine::ClickHouse, Item::Object(object)) => {
            format!("RENAME TABLE {} TO {}", signature(engine, object), path(engine, &object.schema, name))
        }
        (Engine::DuckDb, Item::Object(object)) => {
            format!("ALTER {} {} RENAME TO {to}", keyword(engine, &object.kind), signature(engine, object))
        }
        // Only the owner can rename a view, with a statement that has no place for a schema.
        (Engine::Oracle | Engine::Sqlite, Item::Object(object)) => match object.kind {
            ObjectKind::Table(kind) if kind.is_view() => return None,
            _ => format!("ALTER TABLE {} RENAME TO {to}", signature(engine, object)),
        },

        (_, Item::Part { table, name: old, kind }) => {
            let (old_name, table_path) = (identifier(engine, old), signature(engine, table));
            match (engine, kind) {
                (_, PartKind::Column) => format!("ALTER TABLE {table_path} RENAME COLUMN {old_name} TO {to}"),
                (Engine::Cockroach, PartKind::Index) => format!("ALTER INDEX {table_path}@{old_name} RENAME TO {to}"),
                (Engine::Postgres | Engine::Oracle, PartKind::Index) => {
                    format!("ALTER INDEX {} RENAME TO {to}", path(engine, &table.schema, old))
                }
                (
                    Engine::Postgres | Engine::Cockroach | Engine::Oracle,
                    PartKind::Constraint | PartKind::ForeignKey,
                ) => {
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

/// Whether a new name is possible. For some, that takes [`rename_with_text`].
pub fn can_rename(engine: Engine, item: &Item) -> bool {
    keeps_name_in_text(engine, item).is_some() || rename(engine, item, "name").is_some()
}

/// The view or the routine whose text has to change along with its name.
pub fn keeps_name_in_text(engine: Engine, item: &Item) -> Option<&DbObject> {
    match item {
        Item::Object(object) if engine == Engine::SqlServer => match object.kind {
            ObjectKind::Table(kind) => kind.is_view().then_some(object),
            ObjectKind::Routine { .. } => Some(object),
            ObjectKind::Other { .. } => None,
        },
        _ => None,
    }
}

/// What SQL Server keeps about a view or a routine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleText {
    pub(crate) sql: String,
    /// Those of a view go away when it changes.
    pub(crate) indexes: Vec<String>,
}

/// Its rights and triggers stay with it this way, which a new one would not have. What names it in its
/// own text still has the old name.
pub fn rename_with_text(object: &DbObject, name: &str, text: &ModuleText) -> Vec<String> {
    let engine = Engine::SqlServer;
    let old = format!("{}.{}", quote(engine, &object.schema), quote(engine, &object.name));
    let [old_path, new_path] = [&object.name, name].map(|name| path(engine, &object.schema, name));
    let place = |path: &str| format!(" ON {path} ");
    let indexes = text.indexes.iter().map(|sql| sql.replacen(&place(&old_path), &place(&new_path), 1));
    let renamed = tsql::with_name(&text.sql, &new_path, None);
    [sp_rename(&old, name, "OBJECT"), tsql::as_alter(&renamed)].into_iter().chain(indexes).collect()
}

pub(crate) fn sp_rename(old: &str, new: &str, what: &str) -> String {
    let [old, new, what] = [old, new, what].map(mssql_text);
    format!("EXEC sp_rename {old}, {new}, {what}")
}

/// There is a procedure for this in place of a statement.
fn mssql_rename(item: &Item, name: &str) -> Option<String> {
    let engine = Engine::SqlServer;
    let of_table = |table: &DbObject, part: &str| {
        format!("{}.{}.{}", quote(engine, &table.schema), quote(engine, &table.name), quote(engine, part))
    };
    let (old, what) = match item {
        Item::Object(DbObject { schema, name, kind: ObjectKind::Table(kind) }) if !kind.is_view() => {
            (format!("{}.{}", quote(engine, schema), quote(engine, name)), "OBJECT")
        }
        Item::Part { table, name, kind: PartKind::Column } => (of_table(table, name), "COLUMN"),
        Item::Part { table, name, kind: PartKind::Index } => (of_table(table, name), "INDEX"),
        Item::Part { table, name, .. } => {
            (format!("{}.{}", quote(engine, &table.schema), quote(engine, name)), "OBJECT")
        }
        _ => return None,
    };
    Some(sp_rename(&old, name, what))
}

pub(crate) fn mssql_text(text: &str) -> String {
    literal(Engine::SqlServer, &Value::Text(text.to_owned()))
}

/// Views cannot get another name, and neither can databases and indexes.
fn mongodb_rename(item: &Item, name: &str) -> Option<String> {
    let Item::Object(DbObject { schema, name: old, kind: ObjectKind::Table(TableKind::Table) }) = item else {
        return None;
    };
    Some(format!("{}.renameCollection({})", collection_path(schema, old), Node::String(name.into()).to_shell()))
}

/// A field belongs to each document by itself, so it cannot be dropped here.
fn mongodb_drop(item: &Item) -> Option<String> {
    let text = |text: &str| Node::String(text.into()).to_shell();
    Some(match item {
        Item::Schema(name) => format!("db.getSiblingDB({}).dropDatabase()", text(name)),
        Item::Object(object) => format!("{}.drop()", collection_path(&object.schema, &object.name)),
        Item::Part { table, name, kind: PartKind::Index } => {
            format!("{}.dropIndex({})", collection_path(&table.schema, &table.name), text(name))
        }
        Item::Part { .. } => return None,
    })
}

/// Sets the comment of an object, such as `("VIEW", "orders")`, or of one of its columns. It is a property with a name that
/// all tools agree on. `None` if there is nothing to change.
pub(crate) fn mssql_comment(
    schema: &str,
    (kind, name): (&str, &str),
    column: Option<&str>,
    before: &str,
    after: &str,
) -> Option<String> {
    let procedure = match (before.is_empty(), after.is_empty()) {
        _ if before == after => return None,
        (true, _) => "sp_addextendedproperty",
        (_, true) => "sp_dropextendedproperty",
        _ => "sp_updateextendedproperty",
    };
    let value = if after.is_empty() { String::new() } else { format!("{}, ", mssql_text(after)) };
    let column = column.map(|column| format!(", N'COLUMN', {}", mssql_text(column))).unwrap_or_default();
    Some(format!(
        "EXEC sys.{procedure} N'MS_Description', {value}N'SCHEMA', {}, N'{kind}', {}{column}",
        mssql_text(schema),
        mssql_text(name)
    ))
}

/// Whether it drops what depends on an object along with it.
pub fn can_cascade(engine: Engine) -> bool {
    engine.is_postgres_like() || engine == Engine::Oracle
}

/// Whether [`truncate`] can empty the tables that refer to this one.
pub fn can_empty_others(engine: Engine) -> bool {
    can_cascade(engine) && !matches!(engine, Engine::Redshift | Engine::Oracle)
}

/// Whether each of these counts at once, so that an error leaves the ones before it.
pub fn commits_each(engine: Engine, statements: &[String]) -> bool {
    let is_alone = |sql: &String| engine == Engine::Postgres && sql.starts_with("CREATE INDEX CONCURRENTLY ");
    // A foreign key of DuckDB still sees the rows that were deleted in the same transaction.
    let empties =
        |sql: &String| engine == Engine::DuckDb && sql.starts_with("DELETE FROM ") && !sql.contains(" WHERE ");
    engine.commits_changes_of_structure()
        || statements.iter().any(is_alone)
        || statements.len() > 1 && statements.iter().all(empties)
}

/// `None` if the engine has no statement for this.
pub fn drop(engine: Engine, item: &Item, cascade: bool) -> Option<String> {
    if engine == Engine::MongoDb {
        return mongodb_drop(item);
    }
    let sql = match item {
        Item::Schema(_) if engine == Engine::Sqlite => return None,
        Item::Schema(name) if engine == Engine::ClickHouse => format!("DROP DATABASE {}", identifier(engine, name)),
        Item::Schema(name) if engine == Engine::Oracle => format!("DROP USER {}", identifier(engine, name)),
        Item::Schema(name) => format!("DROP SCHEMA {}", identifier(engine, name)),
        Item::Object(DbObject { kind: ObjectKind::Other { kind: OtherKind::Check, .. }, .. })
            if engine == Engine::DuckDb =>
        {
            return None;
        }
        Item::Object(object @ DbObject { kind: ObjectKind::Other { kind, table }, .. }) => {
            others::drop(engine, object, *kind, table)
        }
        // A materialized view goes with the same word as any other view there.
        Item::Object(object @ DbObject { kind: ObjectKind::Table(kind), .. })
            if engine == Engine::ClickHouse && kind.is_view() =>
        {
            format!("DROP VIEW {}", signature(engine, object))
        }
        Item::Object(object) => format!("DROP {} {}", keyword(engine, &object.kind), signature(engine, object)),
        Item::Part { table, name, kind } => {
            let alter = format!("ALTER TABLE {} DROP", signature(engine, table));
            let quoted = identifier(engine, name);
            match (engine, kind) {
                (Engine::Redis | Engine::DynamoDb | Engine::MongoDb, _) => return None,
                (Engine::Redshift, PartKind::Index) => return None,
                (_, PartKind::Column) => format!("{alter} COLUMN {quoted}"),
                (Engine::ClickHouse, _) => return None,
                (Engine::Sqlite | Engine::DuckDb, PartKind::Constraint | PartKind::ForeignKey) => return None,
                // Two tables can have indexes with the same name. A constraint is an index with the promise that
                // its values are unique, and only goes with `CASCADE`.
                (Engine::Cockroach, PartKind::Index | PartKind::Constraint) => {
                    format!("DROP INDEX {}@{quoted}", signature(engine, table))
                }
                (Engine::Mysql, PartKind::Index) => format!("{alter} INDEX {quoted}"),
                (Engine::Mysql, PartKind::Constraint) => format!("{alter} PRIMARY KEY"),
                (Engine::Mysql, PartKind::ForeignKey) => format!("{alter} FOREIGN KEY {quoted}"),
                (Engine::Postgres | Engine::Oracle | Engine::Sqlite | Engine::DuckDb, PartKind::Index) => {
                    format!("DROP INDEX {}", path(engine, &table.schema, name))
                }
                (
                    Engine::Postgres | Engine::Cockroach | Engine::Redshift | Engine::SqlServer | Engine::Oracle,
                    PartKind::Constraint | PartKind::ForeignKey,
                ) => {
                    format!("{alter} CONSTRAINT {quoted}")
                }
                (Engine::SqlServer, PartKind::Index) => {
                    format!("DROP INDEX {quoted} ON {}", signature(engine, table))
                }
            }
        }
    };
    let is_procedure =
        matches!(item, Item::Object(DbObject { kind: ObjectKind::Routine { kind: RoutineKind::Procedure, .. }, .. }));
    if engine == Engine::Oracle {
        return Some(if cascade { sql + oracle_cascade(item) } else { sql });
    }
    let can_cascade = can_cascade(engine) && !(engine == Engine::Redshift && is_procedure);
    Some(if cascade && can_cascade { sql + " CASCADE" } else { sql })
}

/// Each kind has its own words for it there. What only reads another object stays, and no longer works.
fn oracle_cascade(item: &Item) -> &'static str {
    match item {
        Item::Schema(_) | Item::Part { kind: PartKind::Constraint, .. } => " CASCADE",
        Item::Object(DbObject { kind: ObjectKind::Table(TableKind::Table), .. })
        | Item::Part { kind: PartKind::Column, .. } => " CASCADE CONSTRAINTS",
        Item::Object(DbObject { kind: ObjectKind::Other { kind: OtherKind::Type, .. }, .. }) => " FORCE",
        _ => "",
    }
}

/// Drops each of them before what it depends on, as far as the structure tells. PostgreSQL finds the order
/// by itself if one statement names them all. `None` if the engine has no statement for one of them.
pub fn drop_all(engine: Engine, items: &[Item], catalog: Option<&Catalog>, cascade: bool) -> Option<Vec<String>> {
    let rank = |item: &Item| match item {
        Item::Part { .. } => 0,
        Item::Object(DbObject { kind: ObjectKind::Other { kind, .. }, .. }) if kind.belongs_to_table() => 0,
        Item::Object(DbObject { kind: ObjectKind::Table(TableKind::View), .. }) => 1,
        Item::Object(DbObject { kind: ObjectKind::Table(TableKind::MaterializedView), .. }) => 2,
        Item::Object(DbObject { kind: ObjectKind::Table(_), .. }) => 3,
        Item::Object(_) => 4,
        Item::Schema(_) => 5,
    };
    let mut items: Vec<&Item> = items.iter().collect();
    items.sort_by_key(|item| rank(item));
    let object = |item: &&Item| match item {
        Item::Object(object) => Some(object.clone()),
        _ => None,
    };
    let mut statements: Vec<String> = Vec::new();
    for item in referring_first(items, object, catalog) {
        let mut sql = drop(engine, item, cascade)?;
        // Redshift drops one routine at a time, and has no `IF EXISTS` for them.
        let is_alone = match item {
            Item::Object(DbObject { kind: ObjectKind::Other { kind, .. }, .. }) => kind.belongs_to_table(),
            Item::Object(DbObject { kind: ObjectKind::Routine { .. }, .. }) => engine == Engine::Redshift,
            _ => false,
        };
        let takes_several = engine.is_postgres_like() && !is_alone;
        if let (true, Item::Object(object), Some(last)) = (takes_several, item, statements.last_mut()) {
            let start = format!("DROP {} ", keyword(engine, &object.kind));
            if let (true, Some(name)) = (last.starts_with(&start), sql.strip_prefix(&start)) {
                *last = format!("{}, {name}", last.trim_end_matches(" CASCADE"));
                continue;
            }
            // It can be gone together with the ones before.
            if cascade {
                sql = sql.replacen(&start, &format!("{start}IF EXISTS "), 1);
            }
        }
        statements.push(sql);
        // The default is an object of its own there, and holds on to the column.
        if let (Engine::SqlServer, Item::Part { table, name, kind: PartKind::Column }) = (engine, item)
            && let Some((_, known)) = catalog.and_then(|catalog| catalog.table(Some(&table.schema), &table.name))
            && let Some(default) = known.columns.iter().find(|c| c.name == *name).and_then(|c| c.default_name.as_ref())
        {
            let both = format!("DROP CONSTRAINT {}, COLUMN", identifier(engine, default));
            let last = statements.last_mut().expect("just pushed");
            *last = last.replacen("DROP COLUMN", &both, 1);
        }
    }
    Some(statements)
}

/// Puts each table before those that its foreign keys refer to. Otherwise the order stays.
fn referring_first<T>(
    items: Vec<T>,
    object: impl Fn(&T) -> Option<DbObject>,
    catalog: Option<&Catalog>,
) -> impl Iterator<Item = T> {
    let with_keys = |item: T| {
        let object = object(&item);
        let targets = object.as_ref().map(|object| targets(object, catalog)).unwrap_or_default();
        (item, object, targets)
    };
    let mut left: Vec<_> = items.into_iter().map(with_keys).collect();
    std::iter::from_fn(move || {
        let is_free = |(_, object, _): &(T, Option<DbObject>, HashSet<_>)| {
            let Some(object) = object else { return true };
            let place = (object.schema.clone(), object.name.clone());
            left.iter().all(|(_, other, targets)| other.as_ref() == Some(object) || !targets.contains(&place))
        };
        // Tables can refer to each other in a circle. The server then has the last word.
        let next = left.iter().position(is_free).unwrap_or(0);
        (!left.is_empty()).then(|| left.remove(next).0)
    })
}

/// The tables that the foreign keys of one refer to.
fn targets(table: &DbObject, catalog: Option<&Catalog>) -> HashSet<(String, String)> {
    if !matches!(table.kind, ObjectKind::Table(_)) {
        return HashSet::new();
    }
    let known = catalog.and_then(|catalog| catalog.table(Some(&table.schema), &table.name));
    let keys = known.into_iter().flat_map(|(_, table)| &table.foreign_keys);
    keys.map(|key| (key.target_schema.clone(), key.target_table.clone())).collect()
}

/// The same tables, each after those that its foreign keys refer to. Rows can be added to them in this order.
pub fn targets_first(mut tables: Vec<DbObject>, catalog: Option<&Catalog>) -> Vec<DbObject> {
    tables.reverse();
    let mut tables: Vec<_> = referring_first(tables, |table| Some(table.clone()), catalog).collect();
    tables.reverse();
    tables
}

/// Deletes every row of these tables. `cascade` also empties the tables that refer to them.
pub fn truncate(engine: Engine, tables: &[DbObject], catalog: Option<&Catalog>, cascade: bool) -> Vec<String> {
    let paths = |tables: &[DbObject]| tables.iter().map(|table| signature(engine, table)).collect::<Vec<_>>();
    // One statement for all of them does not mind that they refer to each other.
    if engine.is_postgres_like() && engine != Engine::Redshift {
        let end = if cascade { " CASCADE" } else { "" };
        return vec![format!("TRUNCATE TABLE {}{end}", paths(tables).join(", "))];
    }
    let places: HashSet<_> = tables.iter().map(|table| (table.schema.clone(), table.name.clone())).collect();
    // MySQL, SQL Server and Oracle refuse to truncate a table that another one refers to, even if that one is empty.
    // A `DELETE` does the same then. It could take rows of other tables along, so all of those have to be here.
    let is_deleted = |table: &DbObject| {
        let place = (table.schema.clone(), table.name.clone());
        let known = catalog.into_iter().flat_map(|catalog| &catalog.schemas);
        let known = known.flat_map(|schema| schema.tables.iter().map(move |table| (schema, table)));
        let referring = known.filter(|(_, table)| {
            table.foreign_keys.iter().any(|key| (&key.target_schema, &key.target_table) == (&place.0, &place.1))
        });
        let others = referring.map(|(schema, table)| (schema.name.clone(), table.name.clone()));
        let others: Vec<_> = others.filter(|other| *other != place).collect();
        !others.is_empty() && others.iter().all(|other| places.contains(other))
    };
    let statement = |table: DbObject| {
        let path = signature(engine, &table);
        match engine {
            Engine::MongoDb => format!("{}.deleteMany({{}})", collection_path(&table.schema, &table.name)),
            // `TRUNCATE` of DuckDB also stops at a table that others refer to.
            Engine::Sqlite | Engine::DuckDb => format!("DELETE FROM {path}"),
            Engine::Mysql | Engine::SqlServer | Engine::Oracle if is_deleted(&table) => format!("DELETE FROM {path}"),
            _ => format!("TRUNCATE TABLE {path}"),
        }
    };
    referring_first(tables.to_vec(), |table| Some(table.clone()), catalog).map(statement).collect()
}
