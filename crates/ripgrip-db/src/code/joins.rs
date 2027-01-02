//! Finds the conditions that rows of two tables belong together under.

use super::Names;
use crate::{Catalog, ColumnInfo, Engine, ForeignKey, Schema, Table, complete::identifier};

/// A table in a statement, with the name that is used for it there.
pub(crate) struct Side<'a> {
    pub schema: &'a Schema,
    pub table: &'a Table,
    pub label: String,
    /// The columns of the table that a query in its place passes on, each with its name there. `None` if this is
    /// the table itself.
    passed_on: Option<Vec<(&'a str, String)>>,
}

impl<'a> Side<'a> {
    pub fn new(names: &Names<'a>, query: usize, source: usize) -> Option<Self> {
        let source = &names.outline.queries[query].sources[source];
        let (schema, table) = names.table(source)?;
        Some(Self::of_table(schema, table, names.outline.label(source)?))
    }

    pub fn of_table(schema: &'a Schema, table: &'a Table, label: String) -> Self {
        Self { schema, table, label, passed_on: None }
    }

    /// The same, or the tables that a query or a CTE takes its columns from.
    pub fn all(names: &Names<'a>, query: usize, position: usize) -> Vec<Self> {
        if let Some(side) = Self::new(names, query, position) {
            return vec![side];
        }
        let label = names.outline.label(&names.outline.queries[query].sources[position]);
        let (Some(label), Some(catalog)) = (label, names.catalog) else { return Vec::new() };
        let fields = names.fields(query, position);
        let mut sides: Vec<Self> = Vec::new();
        for field in fields.iter().flat_map(|fields| fields.iter()) {
            let (Some(name), Some(info)) = (&field.name, field.info) else { continue };
            let column = (info.name.as_str(), name.clone());
            let is_from = |table: &Table| table.columns.iter().any(|column| std::ptr::eq(column, info));
            if let Some(side) = sides.iter_mut().find(|side| is_from(side.table)) {
                side.passed_on.get_or_insert_default().push(column);
                continue;
            }
            let mut all =
                catalog.schemas.iter().flat_map(|schema| schema.tables.iter().map(move |table| (schema, table)));
            if let Some((schema, table)) =
                all.find(|(_, table)| table.columns.as_ptr_range().contains(&&raw const *info))
            {
                sides.push(Self { passed_on: Some(vec![column]), ..Self::of_table(schema, table, label.clone()) });
            }
        }
        sides
    }

    /// A column of the table as others have to write it. `None` if it does not get through.
    fn column(&self, engine: Engine, column: &str) -> Option<String> {
        let name = match &self.passed_on {
            Some(columns) => columns.iter().find(|(own, _)| own.eq_ignore_ascii_case(column))?.1.as_str(),
            None => column,
        };
        Some(format!("{}.{}", identifier(engine, &self.label), identifier(engine, name)))
    }
}

/// One condition for each foreign key between them, or for columns that are named like the
/// other table if there is no key. The columns of `joined` come first.
pub(crate) fn conditions(engine: Engine, joined: &Side, other: &Side) -> Vec<String> {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let mut found = Vec::new();
    let mut add = |from: &Side, to: &Side, is_turned: bool| {
        for key in from.table.relations() {
            if !same(&key.target_schema, &to.schema.name) || !same(&key.target_table, &to.table.name) {
                continue;
            }
            // SQLite does not say which columns `REFERENCES customers` means.
            let targets = match key.target_columns.is_empty() {
                true => to.table.columns.iter().filter(|c| c.primary_key).map(|c| c.name.clone()).collect(),
                false => key.target_columns.clone(),
            };
            let pair = |(column, target): (&String, &String)| {
                let (column, target) = (from.column(engine, column)?, to.column(engine, target)?);
                Some(if is_turned { format!("{target} = {column}") } else { format!("{column} = {target}") })
            };
            let condition: Option<Vec<_>> = key.columns.iter().zip(&targets).map(pair).collect();
            found.extend(condition.filter(|parts| !parts.is_empty()).map(|parts| parts.join(" AND ")));
        }
    };
    add(joined, other, false);
    add(other, joined, true);
    if found.is_empty() {
        let forward = by_name(joined.table, other.table);
        let back = by_name(other.table, joined.table).map(|(from, to)| (to, from));
        found.extend(forward.chain(back).filter_map(|(own, its)| {
            Some(format!("{} = {}", joined.column(engine, own)?, other.column(engine, its)?))
        }));
    }
    found
}

/// The tables that belong together with this one: first those with a foreign key.
pub(crate) fn related<'a>(catalog: &'a Catalog, other: &Side) -> Vec<(&'a Schema, &'a Table)> {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let has_key = |from: (&Schema, &Table), to: (&Schema, &Table)| {
        let fits = |key: &ForeignKey| same(&key.target_schema, &to.0.name) && same(&key.target_table, &to.1.name);
        from.1.relations().any(fits)
    };
    let own = (other.schema, other.table);
    let all = catalog.schemas.iter().flat_map(|schema| schema.tables.iter().map(move |table| (schema, table)));
    let mut found: Vec<_> = all
        .filter_map(|table| {
            let is_named = || {
                let is_near = same(&table.0.name, &own.0.name);
                is_near && (by_name(table.1, own.1).next().is_some() || by_name(own.1, table.1).next().is_some())
            };
            let rank = if has_key(table, own) || has_key(own, table) {
                0
            } else if is_named() {
                1 + usize::from(table.1.kind.is_view())
            } else {
                return None;
            };
            Some((rank, table))
        })
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, table)| table).collect()
}

/// Many databases have no foreign keys, but still columns such as `customer_id`. These are such
/// columns, each with the key of the table that it is named after.
fn by_name<'a>(from: &'a Table, to: &'a Table) -> impl Iterator<Item = (&'a str, &'a str)> {
    let mut keys = to.columns.iter().filter(|column| column.primary_key);
    let key = keys.next().filter(|_| keys.next().is_none());
    let fits = |column: &'a ColumnInfo| {
        let name = column.name.as_str();
        let stem = ["_id", "_ID", "Id", "ID"].iter().find_map(|end| name.strip_suffix(end))?;
        is_called_after(&to.name, stem).then_some(name)
    };
    let columns = key
        .into_iter()
        .flat_map(move |key| from.columns.iter().filter_map(fits).map(move |column| (column, key.name.as_str())));
    // In a table of its own the column is the key itself.
    columns.filter(move |_| !std::ptr::eq(from, to))
}

/// The table that a column is named after, such as `customers` for `customer_id`. One in the same schema comes first.
pub fn named_after<'a>(
    catalog: &'a Catalog,
    schema: &str,
    table: &'a Table,
    column: &str,
) -> Option<(&'a Schema, &'a Table)> {
    let (own, others): (Vec<_>, Vec<_>) = catalog.schemas.iter().partition(|other| other.name == schema);
    let schemas = own.into_iter().chain(others);
    let mut all = schemas.flat_map(|schema| schema.tables.iter().map(move |table| (schema, table)));
    all.find(|(_, other)| by_name(table, other).any(|(name, _)| name == column))
}

/// Whether a table is called `thing` or `things`.
fn is_called_after(table: &str, thing: &str) -> bool {
    let Some((start, end)) = table.split_at_checked(thing.len()) else { return false };
    let is_many = |end: &str| ["", "s", "es"].iter().any(|many| end.eq_ignore_ascii_case(many));
    !thing.is_empty() && start.eq_ignore_ascii_case(thing) && is_many(end)
        || thing.len() > 1
            && thing.ends_with(['y', 'Y'])
            && table.len() == thing.len() + 2
            && table.get(..thing.len() - 1).is_some_and(|t| t.eq_ignore_ascii_case(&thing[..thing.len() - 1]))
            && table.get(thing.len() - 1..).is_some_and(|end| end.eq_ignore_ascii_case("ies"))
}
