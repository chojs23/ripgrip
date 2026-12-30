//! Queries over the tables of several data sources.
//!
//! No server can reach the tables of another one. So a session of a
//! [joining](DataSource::joins) data source first reads what a query needs from each of them, and
//! then runs the query here, in a temporary database of SQLite.
//!
//! In such a query, each table has the name of its data source in front: `shop.orders` is the table
//! `orders` in the default schema of `shop`, `shop.audit.log` is in another schema, and
//! `shop.archive.public.orders` is in another database on that server of PostgreSQL.

mod connection;
mod plan;

use std::{cmp::Reverse, pin::Pin};

use ripgrip_sql::{Dialect, TokenKind, tokenize, unquote};

pub(crate) use connection::{Canceller, Connection};

use crate::{Catalog, DataSource, Result, Schema, Session};

pub type Connecting<'a> = Pin<Box<dyn Future<Output = Result<Session>> + Send + 'a>>;

/// What a joined query needs of the app around it.
pub trait Reach: Send + Sync {
    fn sources(&self) -> Vec<DataSource>;
    fn connect(&self, source: DataSource) -> Connecting<'_>;
    /// So many rows of a table are here.
    fn loading(&self, table: &str, rows: usize);
}

/// Where the part in front of the name of a table leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Place {
    source: DataSource,
    /// `None` for the default one.
    schema: Option<String>,
}

fn can_join(source: &DataSource) -> bool {
    source.engine.is_relational() && !source.joins && !source.is_written()
}

/// `name` is without quotes, with a dot between its parts.
fn place(sources: &[DataSource], name: &str) -> Option<Place> {
    let named = sources.iter().filter(|source| can_join(source)).filter_map(|source| {
        let (own, rest) = name.split_at_checked(source.name.len())?;
        let rest = if rest.is_empty() { None } else { Some(rest.strip_prefix('.')?) };
        (own.to_lowercase() == source.name.to_lowercase()).then_some((source, rest))
    });
    // `shop.eu` can be a data source next to one that is called `shop`.
    let (source, rest) = named.min_by_key(|(source, _)| Reverse(source.name.len()))?;
    Some(match rest.map(|rest| (rest, rest.split_once('.'))) {
        Some((_, Some((database, schema)))) if source.engine.has_databases() => {
            Place { source: source.for_database(database), schema: Some(schema.to_owned()) }
        }
        rest => Place { source: source.clone(), schema: rest.map(|(schema, _)| schema.to_owned()) },
    })
}

/// The name of a schema in a joined query, the other way round.
fn name_of(source: &DataSource, catalog: &Catalog, schema: &str) -> String {
    match source.parent {
        Some(_) => format!("{}.{}.{schema}", source.name, source.database),
        None if catalog.default_schema.as_deref() == Some(schema) => source.name.clone(),
        None => format!("{}.{schema}", source.name),
    }
}

/// All tables that a joined query can use, as far as they are known. A data source whose structure
/// is not loaded yet has a schema without tables.
pub fn catalog<'a>(known: impl Iterator<Item = (&'a DataSource, Option<&'a Catalog>)>) -> Catalog {
    let mut schemas = Vec::new();
    for (source, catalog) in known.filter(|(source, _)| can_join(source)) {
        let Some(catalog) = catalog else {
            schemas.extend(source.parent.is_none().then(|| Schema { name: source.name.clone(), ..Schema::default() }));
            continue;
        };
        schemas.extend(catalog.schemas.iter().map(|schema| {
            let mut tables = schema.tables.clone();
            let keys = tables.iter_mut().flat_map(|table| table.foreign_keys.iter_mut().chain(&mut table.virtual_keys));
            for key in keys {
                key.target_schema = name_of(source, catalog, &key.target_schema);
            }
            Schema { name: name_of(source, catalog, &schema.name), tables, ..Schema::default() }
        }));
    }
    Catalog { schemas, ..Catalog::default() }
}

/// The data source of a schema of [`catalog`], and what the schema is called there.
pub fn origin<'a>(
    known: impl Iterator<Item = (&'a DataSource, Option<&'a Catalog>)>,
    name: &str,
) -> Option<(&'a DataSource, String)> {
    known.filter(|(source, _)| can_join(source)).find_map(|(source, catalog)| {
        let catalog = catalog?;
        let schema = catalog.schemas.iter().find(|schema| name_of(source, catalog, &schema.name) == name)?;
        Some((source, schema.name.clone()))
    })
}

/// The data sources that a text names in front of a dot.
pub fn named(sources: &[DataSource], text: &str) -> Vec<DataSource> {
    let mut found: Vec<DataSource> = Vec::new();
    let mut name = String::new();
    for token in tokenize(text, Dialect::Sqlite) {
        let word = &text[token.range()];
        match token.kind {
            TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::Keyword => name += &unquote(word),
            TokenKind::Punct if word == "." => {
                let source = place(sources, &name).map(|place| place.source);
                found.extend(source.filter(|source| !found.contains(source)));
                name.push('.');
            }
            _ => name.clear(),
        }
        if token.is_trivia() {
            name.clear();
        }
    }
    found
}
