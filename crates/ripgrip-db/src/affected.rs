//! Which schemas a statement has changed, so that only these have to be loaded again.

use std::collections::BTreeSet;

use ripgrip_sql::mongo;

use crate::{Catalog, DbObject, Engine, risks::TableName, words::Words};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Affected {
    Nothing,
    Schemas(BTreeSet<String>),
    /// Or nobody can tell.
    Everything,
}

/// What stands between `CREATE` and the kind of the object.
const BEFORE_KIND: [&str; 19] = [
    "OR REPLACE",
    "OR ALTER",
    "TEMP",
    "TEMPORARY",
    "GLOBAL",
    "LOCAL",
    "UNLOGGED",
    "EXTERNAL",
    "FOREIGN",
    "UNIQUE",
    "FULLTEXT",
    "SPATIAL",
    "CLUSTERED",
    "NONCLUSTERED",
    "COLUMNSTORE",
    "MATERIALIZED",
    "CONSTRAINT",
    "AGGREGATE",
    "VIRTUAL",
];

/// These have a schema of their own.
const IN_SCHEMAS: [&str; 13] = [
    "TABLE",
    "VIEW",
    "FUNCTION",
    "PROCEDURE",
    "PROC",
    "ROUTINE",
    "SEQUENCE",
    "TYPE",
    "DOMAIN",
    "SYNONYM",
    "EVENT",
    "PACKAGE BODY",
    "PACKAGE",
];

/// These belong to a table, which stands after `ON`. Some engines leave it out when they drop one.
const ON_TABLES: [&str; 3] = ["INDEX", "TRIGGER", "POLICY"];

impl Affected {
    /// `current` is where names without a schema belong, if that is not the default one.
    pub fn by(sql: &str, engine: Engine, catalog: Option<&Catalog>, current: Option<&str>) -> Self {
        if engine == Engine::MongoDb {
            let changes = |name: &str| ["create", "drop", "rename"].iter().any(|start| name.starts_with(start));
            let is_change = mongo::calls(sql).iter().any(|(name, _)| changes(name));
            return if is_change { Self::Everything } else { Self::Nothing };
        }
        let words = Words::new(engine, sql);
        if !engine.is_relational() || !["CREATE", "ALTER", "DROP", "RENAME"].iter().any(|verb| words.is_at(0, verb)) {
            return Self::Nothing;
        }
        let Some((catalog, names)) = catalog.zip(names(words)) else { return Self::Everything };
        let mut schemas = BTreeSet::new();
        for TableName(path) in &names {
            match &path[..] {
                [name] => {
                    let Some(current) = current.or(catalog.default_schema.as_deref()) else { return Self::Everything };
                    schemas.insert(current.to_owned());
                    // PostgreSQL also looks for it in other schemas.
                    schemas.extend(catalog.schemas_about(None, name));
                }
                [schema, name] => match catalog.known_name(schema) {
                    Some(schema) => {
                        schemas.insert(schema.to_owned());
                        schemas.extend(catalog.schemas_about(Some(schema), name));
                    }
                    None => return Self::Everything,
                },
                _ => return Self::Everything,
            }
        }
        // Loading one of these would also show it.
        schemas.retain(|schema| !catalog.hidden.contains(schema) && !catalog.left_out.contains(schema));
        if schemas.is_empty() { Self::Nothing } else { Self::Schemas(schemas) }
    }

    /// Without objects, this can be anything.
    pub fn of(objects: &[&DbObject], catalog: Option<&Catalog>) -> Self {
        let Some(catalog) = catalog.filter(|_| !objects.is_empty()) else { return Self::Everything };
        let about = |object: &&DbObject| {
            let others = catalog.schemas_about(Some(&object.schema), &object.name);
            std::iter::once(object.schema.clone()).chain(others).collect::<Vec<_>>()
        };
        Self::Schemas(objects.iter().flat_map(about).collect())
    }

    pub fn add(&mut self, other: Self) {
        *self = match (std::mem::replace(self, Self::Nothing), other) {
            (Self::Nothing, change) | (change, Self::Nothing) => change,
            (Self::Schemas(mut schemas), Self::Schemas(more)) => {
                schemas.extend(more);
                Self::Schemas(schemas)
            }
            _ => Self::Everything,
        };
    }
}

impl Catalog {
    /// As the catalog writes it. Only some servers tell upper and lower case apart.
    fn known_name(&self, schema: &str) -> Option<&str> {
        let all = || {
            let loaded = self.schemas.iter().map(|schema| &schema.name);
            loaded.chain(&self.hidden).chain(&self.left_out).map(String::as_str)
        };
        all().find(|name| *name == schema).or_else(|| all().find(|name| name.eq_ignore_ascii_case(schema)))
    }

    /// Those that have something of this name, or a foreign key to it.
    fn schemas_about(&self, schema: Option<&str>, name: &str) -> impl Iterator<Item = String> {
        let is_it = move |own: &str, other: &str| {
            schema.is_none_or(|schema| schema.eq_ignore_ascii_case(own)) && other.eq_ignore_ascii_case(name)
        };
        let is_about = move |own: &&crate::Schema| {
            let mut names = own.tables.iter().map(|table| &table.name);
            let mut keys = own.tables.iter().flat_map(|table| &table.foreign_keys);
            names.any(|name| is_it(&own.name, name))
                || own.routines.iter().any(|routine| is_it(&own.name, &routine.name))
                || own.others.iter().any(|other| is_it(&own.name, &other.name))
                || keys.any(|key| is_it(&key.target_schema, &key.target_table))
        };
        self.schemas.iter().filter(is_about).map(|schema| schema.name.clone())
    }
}

/// The objects that a statement is about. `None` if it reaches further, or is about something else.
fn names(mut words: Words) -> Option<Vec<TableName>> {
    if words.take("RENAME") {
        // `RENAME TABLE a TO b, c.d TO e`
        let is_table = words.take("TABLE") || words.take("TABLES");
        let mut pairs = words.parts().into_iter().filter(|_| is_table).map(|mut pair| {
            let old = pair.table()?;
            pair.take("TO").then(|| pair.table())?.map(|new| [old, new])
        });
        let first = pairs.next()??;
        return pairs.try_fold(first.to_vec(), |mut names, pair| {
            names.extend(pair?);
            Some(names)
        });
    }
    let is_new = words.take("CREATE");
    let is_alter = !is_new && words.take("ALTER");
    if !is_new && !is_alter {
        words.take("DROP");
    }
    if !is_new && drops_more(&words) {
        return None;
    }
    if words.engine == Engine::Mysql && ["ALGORITHM", "DEFINER", "SQL"].iter().any(|word| words.is_at(words.at, word)) {
        words.take_until(&["VIEW", "FUNCTION", "PROCEDURE", "TRIGGER", "EVENT", "PACKAGE"]);
    }
    words.skip(&BEFORE_KIND);
    if ON_TABLES.iter().any(|kind| words.take(kind)) {
        let own = words.clone();
        words.take_until(&["ON"]);
        if words.take("ON") {
            words.take("ONLY");
        } else {
            words = own;
        }
    } else if !IN_SCHEMAS.iter().any(|kind| words.take(kind)) {
        return None;
    }
    words.skip(&["CONCURRENTLY", "IF NOT EXISTS", "IF EXISTS", "ONLY"]);
    let mut names = vec![words.table()?];
    if !is_new && !is_alter {
        // `DROP FUNCTION a(integer), b`
        while words.take_group().is_some() | words.take(",") {
            names.extend(words.table());
        }
    }
    if is_alter && words.has("RENAME") && words.has(".") {
        return None;
    }
    Some(names)
}

/// Whether other objects go along, or it moves to another schema.
fn drops_more(words: &Words) -> bool {
    let with = |index: usize| {
        words.is_at(index, "CASCADE") && !["DELETE", "UPDATE"].iter().any(|word| words.is_at(index - 1, word))
    };
    (1..words.tokens.len()).any(with) || words.has("SET SCHEMA") || words.has("PARTITION")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ForeignKey, Schema, Table, TableKind};

    #[test]
    fn a_statement_changes_the_schemas_of_what_it_names() {
        let table = |name: &str| Table::new(name, TableKind::Table);
        let key =
            ForeignKey { target_schema: "public".into(), target_table: "customers".into(), ..ForeignKey::default() };
        let schema = |name: &str, tables| Schema { name: name.into(), tables, ..Schema::default() };
        let catalog = Catalog {
            schemas: vec![
                schema("billing", vec![Table { foreign_keys: vec![key], ..table("invoices") }]),
                schema("public", vec![table("customers"), table("orders")]),
                schema("stock", vec![table("parts")]),
            ],
            default_schema: Some("public".into()),
            ..Catalog::default()
        };
        let affected = |sql: &str, engine, current| match Affected::by(sql, engine, Some(&catalog), current) {
            Affected::Nothing => "nothing".to_owned(),
            Affected::Schemas(schemas) => Vec::from_iter(schemas).join(", "),
            Affected::Everything => "everything".to_owned(),
        };
        for (sql, expected) in [
            ("SELECT * FROM orders", "nothing"),
            ("CREATE TABLE notes (order_id int REFERENCES orders ON DELETE CASCADE)", "public"),
            ("create unique index concurrently if not exists i on only stock.parts (id)", "stock"),
            ("ALTER TABLE customers RENAME COLUMN id TO number", "billing, public"),
            ("DROP FUNCTION IF EXISTS stock.f(numeric(4, 2)), g(int)", "public, stock"),
            ("CREATE OR REPLACE VIEW billing.v AS SELECT * FROM stock.parts", "billing"),
            ("CREATE TRIGGER t BEFORE INSERT ON stock.parts FOR EACH ROW EXECUTE FUNCTION f()", "stock"),
            ("DROP TABLE orders CASCADE", "everything"),
            ("ALTER TABLE orders SET SCHEMA stock", "everything"),
            ("CREATE SCHEMA sales", "everything"),
        ] {
            assert_eq!(affected(sql, Engine::Postgres, None), expected, "{sql}");
        }
        assert_eq!(affected("CREATE TABLE bolts (id int)", Engine::Postgres, Some("stock")), "stock");
        assert_eq!(affected("RENAME TABLE Stock.parts TO billing.parts", Engine::Mysql, None), "billing, stock");
        let view = "CREATE DEFINER=`root`@`%` SQL SECURITY INVOKER VIEW stock.v AS SELECT 1";
        assert_eq!(affected(view, Engine::Mysql, None), "stock");
        let body = "CREATE DEFINER=`root`@`%` PACKAGE BODY stock.tools PROCEDURE p() SELECT 1; END";
        assert_eq!(affected(body, Engine::Mysql, None), "stock");
    }
}
