//! Finds the column that each value of an `INSERT` is for.

use rdg_sql::{
    outline::{Outline, Query, Span},
    split,
};

use super::Names;
use crate::{Catalog, Engine};

/// More of them slow the editor down, and nobody reads that far.
const MOST: usize = 5_000;

/// A text that is shown in front of a place, without being there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    pub offset: usize,
    pub text: String,
}

pub fn hints(catalog: Option<&Catalog>, engine: Engine, text: &str) -> Vec<Hint> {
    let mut hints = Vec::new();
    for statement in split(text, engine.dialect()) {
        let sql = text[statement.range.clone()].to_ascii_lowercase();
        if !sql.contains("insert") && !sql.contains("replace") {
            continue;
        }
        let Some(outline) = Outline::new(text, statement.range, engine.dialect()) else { continue };
        let names = Names::new(&outline, engine, catalog);
        for (index, query) in outline.queries.iter().enumerate() {
            let columns = columns(&names, index, query);
            // There is nothing to mix up with only one.
            if columns.len() < 2 {
                continue;
            }
            for row in &query.rows {
                add(&outline, &columns, row.iter().cloned(), &mut hints);
            }
            if let Some(select) = query.select {
                // Nobody has written down what comes from a star, nor how much it is.
                let items = outline.queries[select].items.iter().take_while(|item| !item.is_star);
                add(&outline, &columns, items.map(|item| item.value.clone()), &mut hints);
            }
            if hints.len() >= MOST {
                return hints;
            }
        }
    }
    hints
}

/// The names of the columns that an `INSERT` writes to, in their order.
fn columns(names: &Names, index: usize, query: &Query) -> Vec<String> {
    let outline = names.outline;
    if query.rows.is_empty() && query.select.is_none() {
        return Vec::new();
    }
    let Some(target) = query.target else { return Vec::new() };
    if !query.columns.is_empty() {
        return query.columns.iter().map(|column| outline.name(column.end - 1)).collect();
    }
    let Some(fields) = names.fields(index, target) else { return Vec::new() };
    // SQLite takes no value for a column that it computes. The others want `DEFAULT` there.
    let is_left_out = |generated: bool| generated && names.engine == Engine::Sqlite;
    let given = fields.iter().filter(|field| !is_left_out(field.info.is_some_and(|info| info.generated)));
    given.filter_map(|field| field.name.clone()).collect()
}

fn add(outline: &Outline, columns: &[String], values: impl Iterator<Item = Span>, hints: &mut Vec<Hint>) {
    for (column, value) in columns.iter().zip(values) {
        // The value says it itself, as in `SELECT c.name`.
        let says_so = value.len() % 2 == 1 && outline.name(value.end - 1).eq_ignore_ascii_case(column);
        if !value.is_empty() && !says_so {
            hints.push(Hint { offset: outline.range(&value).start, text: format!("{column}:") });
        }
    }
}
