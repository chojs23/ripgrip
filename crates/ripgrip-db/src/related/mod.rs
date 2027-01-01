//! Rows with the rows of other tables that belong to them, as SQL for another database.
//!
//! [`Session::find_related`] gathers them in two steps. First come those that refer to the chosen rows, such as the
//! items of an order, and those that refer to these in turn. The user can leave them out. Then come the rows that all
//! of these refer to, such as the customer. Without them, another database would refuse the rest.
//!
//! [`Related::write`] needs no server, as the rows are in memory by then. So the user can try what to leave out, and
//! the file has exactly the rows that the user has seen the numbers of.

mod find;
pub(crate) mod mask;
mod order;
mod write;

use std::collections::HashSet;

use crate::{
    Column, Engine, Table, Value, ValueKind,
    edit::{EditTarget, RowKey},
    value::unpack,
};

/// The rows to start from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChosenRows {
    pub target: EditTarget,
    pub keys: Vec<RowKey>,
}

/// What the user wants of the rows that were found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    /// Tables whose rows only come along if others need them.
    pub left_out: HashSet<usize>,
    /// Columns whose values nobody should see, by table and column.
    pub masked: HashSet<(usize, usize)>,
    /// Rows that the other database has already stay as they are there.
    pub skips_existing: bool,
}

pub struct Related {
    engine: Engine,
    /// How MySQL reads the values in the file. Empty for the others.
    mode: String,
    /// All tables of the database, also those without any row here.
    tables: Vec<RelatedTable>,
    /// The table of the chosen rows, and how many these are. They are its first ones.
    chosen: (usize, usize),
}

pub struct RelatedTable {
    pub schema: String,
    pub info: Table,
    /// As the server has described them. Empty without rows.
    columns: Vec<Column>,
    references: Vec<Reference>,
    rows: Vec<Row>,
    /// How Oracle numbers the rows, such as `ALWAYS`. Empty for the others.
    numbering: String,
    /// Some of the rows only refer to others, so the user can leave them out.
    pub is_optional: bool,
    /// More rows refer to the others than are here.
    pub is_cut: bool,
}

/// A row by its table, and its position there.
type Place = (usize, usize);

/// A foreign key whose other table is known.
struct Reference {
    columns: Vec<usize>,
    target: usize,
    target_columns: Vec<usize>,
    /// No database checks it.
    is_virtual: bool,
}

struct Row {
    /// See [`crate::value::pack`].
    values: Vec<u8>,
    /// The rows that this one refers to, each with the position in [`RelatedTable::references`].
    parents: Vec<(usize, Place)>,
    /// The rows that refer to this one. The position is that of their table.
    children: Vec<(usize, Place)>,
}

/// What can happen to the values of a column that nobody should see.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Masking {
    /// Each letter and digit becomes another one.
    Scramble,
    Null,
}

impl Related {
    pub fn tables(&self) -> &[RelatedTable] {
        &self.tables
    }

    /// How many rows of each table there are without those of some tables.
    pub fn counts(&self, left_out: &HashSet<usize>) -> Vec<usize> {
        let included = self.included(left_out);
        included.iter().map(|rows| rows.iter().filter(|is_in| **is_in).count()).collect()
    }

    fn included(&self, left_out: &HashSet<usize>) -> Vec<Vec<bool>> {
        let mut included = self.referring(left_out);
        let mut open: Vec<Place> = places(&included).collect();
        while let Some((table, row)) = open.pop() {
            for &(_, parent) in &self.tables[table].rows[row].parents {
                if !std::mem::replace(&mut included[parent.0][parent.1], true) {
                    open.push(parent);
                }
            }
        }
        included
    }

    /// The chosen rows, and those that refer to them.
    fn referring(&self, left_out: &HashSet<usize>) -> Vec<Vec<bool>> {
        let mut found: Vec<_> = self.tables.iter().map(|table| vec![false; table.rows.len()]).collect();
        let (start, count) = self.chosen;
        found[start][..count].fill(true);
        let mut open: Vec<Place> = (0..count).map(|row| (start, row)).collect();
        while let Some((table, row)) = open.pop() {
            for &(_, child) in &self.tables[table].rows[row].children {
                if !left_out.contains(&child.0) && !std::mem::replace(&mut found[child.0][child.1], true) {
                    open.push(child);
                }
            }
        }
        found
    }

    /// How a column can be masked, if at all. Rows would lose each other without the values of a key.
    pub fn masking(&self, table: usize, column: usize) -> Option<Masking> {
        let RelatedTable { info, columns, references, .. } = &self.tables[table];
        let (kind, info) = (columns.get(column)?.kind, &info.columns[column]);
        // A virtual key is no reason to show somebody's address. The same text still becomes the same one everywhere.
        let is_source = |reference: &Reference| !reference.is_virtual && reference.columns.contains(&column);
        let is_target = |reference: &Reference| {
            !reference.is_virtual && reference.target == table && reference.target_columns.contains(&column)
        };
        let is_key = info.primary_key
            || references.iter().any(is_source)
            || self.tables.iter().flat_map(|table| &table.references).any(is_target);
        // The server only takes what is in the list of such a type.
        let has_list = ["enum(", "set("].iter().any(|list| info.type_name.to_lowercase().starts_with(list));
        match kind {
            _ if info.generated || is_key => None,
            ValueKind::Text if !has_list => Some(Masking::Scramble),
            _ => (!info.not_null).then_some(Masking::Null),
        }
    }

    /// The columns that seem to tell something about a person.
    pub fn personal_columns(&self) -> HashSet<(usize, usize)> {
        let columns = self.tables.iter().enumerate().flat_map(|(table, found)| {
            found
                .info
                .columns
                .iter()
                .enumerate()
                .map(move |(column, info)| (table, column, &found.info.name, &info.name))
        });
        let personal = columns.filter(|&(table, column, table_name, name)| match self.masking(table, column) {
            Some(Masking::Scramble) => mask::is_personal(table_name, name),
            Some(Masking::Null) => name.to_lowercase().contains("birth"),
            None => false,
        });
        personal.map(|(table, column, ..)| (table, column)).collect()
    }
}

impl RelatedTable {
    fn values(&self, row: usize) -> Vec<Value> {
        unpack(&self.rows[row].values)
    }
}

fn places(included: &[Vec<bool>]) -> impl Iterator<Item = Place> {
    included.iter().enumerate().flat_map(|(table, rows)| {
        rows.iter().enumerate().filter(|(_, is_in)| **is_in).map(move |(row, _)| (table, row))
    })
}
