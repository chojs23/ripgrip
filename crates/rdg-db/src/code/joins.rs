//! Finds the conditions that rows of two tables belong together under.

use super::Names;
use crate::{Engine, Schema, Table, complete::identifier};

/// A table in a statement, with the name that is used for it there.
pub(crate) struct Side<'a> {
    pub schema: &'a Schema,
    pub table: &'a Table,
    pub label: String,
}

impl<'a> Side<'a> {
    pub fn new(names: &Names<'a>, query: usize, source: usize) -> Option<Self> {
        let source = &names.outline.queries[query].sources[source];
        let (schema, table) = names.table(source)?;
        Some(Self { schema, table, label: names.outline.label(source)? })
    }
}

/// One condition for each foreign key between them. The columns of `joined` come first.
pub(crate) fn conditions(engine: Engine, joined: &Side, other: &Side) -> Vec<String> {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let mut found = Vec::new();
    let mut add = |from: &Side, to: &Side, is_turned: bool| {
        for key in &from.table.foreign_keys {
            if !same(&key.target_schema, &to.schema.name) || !same(&key.target_table, &to.table.name) {
                continue;
            }
            // SQLite does not say which columns `REFERENCES customers` means.
            let targets = match key.target_columns.is_empty() {
                true => to.table.columns.iter().filter(|c| c.primary_key).map(|c| c.name.clone()).collect(),
                false => key.target_columns.clone(),
            };
            let name = |side: &Side, column: &str| {
                format!("{}.{}", identifier(engine, &side.label), identifier(engine, column))
            };
            let pair = |(column, target): (&String, &String)| {
                let (column, target) = (name(from, column), name(to, target));
                if is_turned { format!("{target} = {column}") } else { format!("{column} = {target}") }
            };
            let condition: Vec<_> = key.columns.iter().zip(&targets).map(pair).collect();
            if !condition.is_empty() {
                found.push(condition.join(" AND "));
            }
        }
    };
    add(joined, other, false);
    add(other, joined, true);
    found
}
