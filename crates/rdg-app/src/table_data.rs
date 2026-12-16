//! A loaded page of a table, and the edits that are not submitted yet.

use std::ops::RangeInclusive;

use rdg_db::{
    Column, ColumnInfo, ResultSet, Table, Value,
    edit::{RowChange, RowKey},
};

use crate::grid::{GridModel, RowState};

struct EditRow {
    /// Position in the loaded page. `None` for a new row.
    loaded: Option<usize>,
    values: Vec<Value>,
    /// For a new row: cells that were filled in. The rest get their default.
    changed: Vec<bool>,
    deleted: bool,
}

#[derive(Default)]
pub struct TableData {
    pub result: ResultSet,
    /// Catalog information for each column of the result.
    info: Vec<ColumnInfo>,
    rows: Vec<EditRow>,
    pub editable: bool,
    sort: Option<(String, bool)>,
}

impl GridModel for TableData {
    fn columns(&self) -> &[Column] {
        &self.result.columns
    }
    fn row_count(&self) -> usize {
        self.rows.len()
    }
    fn value(&self, row: usize, column: usize) -> &Value {
        &self.rows[row].values[column]
    }
    fn row_label(&self, row: usize) -> String {
        self.rows[row].loaded.map_or_else(|| "*".into(), |loaded| (self.result.offset + loaded + 1).to_string())
    }
    fn sorted(&self, column: usize) -> Option<bool> {
        let name = &self.result.columns[column].name;
        self.sort.as_ref().filter(|(sorted, _)| sorted == name).map(|(_, ascending)| *ascending)
    }
    fn row_state(&self, row: usize) -> RowState {
        match &self.rows[row] {
            EditRow { deleted: true, .. } => RowState::Deleted,
            EditRow { loaded: None, .. } => RowState::Inserted,
            _ => RowState::Unchanged,
        }
    }
    fn is_modified(&self, row: usize, column: usize) -> bool {
        self.rows[row].changed[column]
    }
    fn is_default(&self, row: usize, column: usize) -> bool {
        self.rows[row].loaded.is_none() && !self.rows[row].changed[column]
    }
    fn is_editable(&self, column: usize) -> bool {
        self.editable && !self.info[column].generated
    }
    fn is_key(&self, column: usize) -> bool {
        self.info[column].primary_key
    }
}

impl TableData {
    pub fn new(result: ResultSet, table: &Table, editable: bool, sort: Option<(String, bool)>) -> Self {
        let info = result
            .columns
            .iter()
            .map(|column| {
                // A column added since the last refresh is not in the catalog yet.
                table.columns.iter().find(|c| c.name == column.name).cloned().unwrap_or_else(|| ColumnInfo {
                    name: column.name.clone(),
                    type_name: column.type_name.clone(),
                    not_null: false,
                    primary_key: false,
                    generated: false,
                    default: None,
                    comment: None,
                })
            })
            .collect();
        let mut data = Self { result, info, rows: Vec::new(), editable, sort };
        data.revert();
        data
    }

    /// The first column worth filling in by hand in a new row.
    pub fn first_value_column(&self) -> usize {
        self.info.iter().position(|column| !column.primary_key).unwrap_or(0)
    }

    pub fn has_changes(&self) -> bool {
        self.rows.iter().any(|row| row.loaded.is_none() || row.deleted || row.changed.contains(&true))
    }

    /// The database has the edits now, so they are no longer pending.
    pub fn accept(&mut self) {
        self.rows.retain(|row| !row.deleted);
        self.result.rows = self.rows.iter().map(|row| row.values.clone()).collect();
        self.revert();
    }

    /// Shows the rows as they were loaded.
    pub fn revert(&mut self) {
        let rows = self.result.rows.iter().enumerate();
        self.rows = rows
            .map(|(index, values)| EditRow {
                loaded: Some(index),
                changed: vec![false; values.len()],
                values: values.clone(),
                deleted: false,
            })
            .collect();
    }

    pub fn set(&mut self, row: usize, column: usize, value: Value) {
        let edited = &mut self.rows[row];
        // Typing the old value back removes the mark.
        edited.changed[column] = edited.loaded.is_none_or(|loaded| self.result.rows[loaded][column] != value);
        edited.values[column] = value;
    }

    pub fn add_row(&mut self) -> usize {
        let count = self.result.columns.len();
        self.rows.push(EditRow {
            loaded: None,
            values: vec![Value::Null; count],
            changed: vec![false; count],
            deleted: false,
        });
        self.rows.len() - 1
    }

    /// Marks saved rows as deleted, and removes new ones right away.
    pub fn delete(&mut self, rows: RangeInclusive<usize>) {
        for row in rows.rev() {
            if self.rows[row].loaded.is_some() {
                self.rows[row].deleted = true;
            } else {
                self.rows.remove(row);
            }
        }
    }

    /// Deletes come first and inserts last, so that a deleted key can be used again.
    pub fn changes(&self) -> Vec<RowChange> {
        let key = |row: &EditRow| row.loaded.map(|loaded| RowKey::new(&self.info, &self.result.rows[loaded]));
        let edited = |row: &EditRow| -> Vec<(String, Value)> {
            let cells = self.info.iter().zip(&row.values).zip(&row.changed);
            cells.filter(|(_, changed)| **changed).map(|((i, v), _)| (i.name.clone(), v.clone())).collect()
        };
        let (mut deletes, mut updates, mut inserts) = (Vec::new(), Vec::new(), Vec::new());
        for row in &self.rows {
            match key(row) {
                Some(key) if row.deleted => deletes.push(RowChange::Delete { key }),
                Some(key) if row.changed.contains(&true) => updates.push(RowChange::Update { key, set: edited(row) }),
                Some(_) => {}
                None => inserts.push(RowChange::Insert { values: edited(row) }),
            }
        }
        deletes.into_iter().chain(updates).chain(inserts).collect()
    }
}
