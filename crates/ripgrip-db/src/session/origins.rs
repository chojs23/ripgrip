//! Which columns of tables a query shows, for servers that do not tell. A change of a cell relies on it, so in doubt there
//! is none.

use ripgrip_sql::outline::{self, Outline};

use crate::{
    Catalog, Engine, Origin, Table,
    code::names::{Field, Names},
};

/// The columns of a result, each with its name, if the query gives it one.
pub type Shown = Vec<(Option<String>, Option<Origin>)>;

/// A query that reads from tables and not only from others.
pub struct Reading<'a> {
    outline: Outline<'a>,
    engine: Engine,
    /// The schema, if it has one, and the name of each table.
    pub tables: Vec<(Option<String>, String)>,
}

impl<'a> Reading<'a> {
    pub fn new(sql: &'a str, engine: Engine) -> Option<Self> {
        let outline = Outline::new(sql, 0..sql.len(), engine.dialect())?;
        // A row of a `UNION` can come from either side.
        if outline.queries.iter().any(|query| query.set.is_some()) {
            return None;
        }
        let mut tables = Vec::new();
        for source in outline.queries.iter().flat_map(|query| &query.sources) {
            let outline::Origin::Table(path) = &source.origin else { continue };
            let name = |index: usize| path.get(index).map(|token| outline.name(*token));
            tables.push(match path.len() {
                1 => (None, name(0)?),
                2 => (name(0), name(1)?),
                // With the name of another database.
                _ => return None,
            });
        }
        (!tables.is_empty()).then_some(Self { outline, engine, tables })
    }

    /// `catalog` only needs these tables with the names of their columns.
    pub fn origins(&self, catalog: &Catalog) -> Option<Shown> {
        let main = self.outline.queries.iter().position(|query| query.parent.is_none())?;
        let fields = Names::new(&self.outline, self.engine, Some(catalog)).result(main)?;
        let origin = |field: &Field| {
            let info = field.info?;
            catalog.schemas.iter().find_map(|schema| {
                let has = |table: &&Table| table.columns.iter().any(|column| std::ptr::eq(column, info));
                let table = schema.tables.iter().find(has)?;
                Some(Origin { schema: schema.name.clone(), table: table.name.clone(), column: info.name.clone() })
            })
        };
        Some(fields.iter().map(|field| (field.name.clone(), origin(field))).collect())
    }
}

/// Puts together a catalog of columns that come in the order of their schemas and tables.
pub fn catalog_of(default_schema: Option<String>, columns: impl IntoIterator<Item = [String; 3]>) -> Catalog {
    let mut catalog = Catalog { default_schema, ..Catalog::default() };
    for [schema, table, column] in columns {
        if catalog.schemas.last().is_none_or(|last| last.name != schema) {
            catalog.schemas.push(crate::Schema { name: schema, ..crate::Schema::default() });
        }
        let Some(schema) = catalog.schemas.last_mut() else { continue };
        if schema.tables.last().is_none_or(|last| last.name != table) {
            schema.tables.push(Table::new(&table, crate::TableKind::Table));
        }
        let Some(table) = schema.tables.last_mut() else { continue };
        table.columns.push(crate::ColumnInfo { name: column, ..crate::ColumnInfo::default() });
    }
    catalog
}
