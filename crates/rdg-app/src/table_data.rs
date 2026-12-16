//! A loaded page of a table or query, and the edits that are not submitted yet.

use std::{cmp::Ordering, ops::RangeInclusive};

use rdg_db::{
    Column, ColumnInfo, ResultSet, Table, Value,
    edit::{EditTarget, RowChange, RowKey},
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

/// Column and direction: `true` is ascending.
pub type Sort = (usize, bool);

/// How the loaded rows are shown. This happens in memory, and only to the rows of a
/// query: a table is sorted and filtered by the database.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Arrangement {
    pub sort: Option<Sort>,
    pub filter: String,
}

#[derive(Default)]
pub struct TableData {
    pub result: ResultSet,
    /// The table column behind each column of the result, if there is one.
    info: Vec<Option<ColumnInfo>>,
    rows: Vec<EditRow>,
    /// Positions in `rows`, in display order.
    visible: Vec<usize>,
    /// The order in which the database sent the rows. It only needs its mark.
    sorted: Option<Sort>,
    arrangement: Arrangement,
    /// Where edits go. Without it nothing can be changed.
    pub target: Option<EditTarget>,
}

impl GridModel for TableData {
    fn columns(&self) -> &[Column] {
        &self.result.columns
    }
    fn row_count(&self) -> usize {
        self.visible.len()
    }
    fn value(&self, row: usize, column: usize) -> &Value {
        &self.row(row).values[column]
    }
    fn row_label(&self, row: usize) -> String {
        self.row(row).loaded.map_or_else(|| "*".into(), |loaded| (self.result.offset + loaded + 1).to_string())
    }
    fn sorted(&self, column: usize) -> Option<bool> {
        self.arrangement.sort.or(self.sorted).filter(|(sorted, _)| *sorted == column).map(|(_, ascending)| ascending)
    }
    fn row_state(&self, row: usize) -> RowState {
        match self.row(row) {
            EditRow { deleted: true, .. } => RowState::Deleted,
            EditRow { loaded: None, .. } => RowState::Inserted,
            _ => RowState::Unchanged,
        }
    }
    fn is_modified(&self, row: usize, column: usize) -> bool {
        self.row(row).changed[column]
    }
    fn is_default(&self, row: usize, column: usize) -> bool {
        self.row(row).loaded.is_none() && !self.row(row).changed[column]
    }
    fn is_editable(&self, column: usize) -> bool {
        self.target.is_some() && self.info[column].as_ref().is_some_and(|info| !info.generated)
    }
    fn is_key(&self, column: usize) -> bool {
        self.info[column].as_ref().is_some_and(|info| info.primary_key)
    }
}

impl TableData {
    /// `sort` names the column that the database has sorted by.
    pub fn of_table(
        result: ResultSet,
        table: &Table,
        target: Option<EditTarget>,
        sort: Option<&(String, bool)>,
    ) -> Self {
        let info = |column: &Column| {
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
        };
        let info = result.columns.iter().map(|column| Some(info(column))).collect();
        let sorted = sort.and_then(|(name, ascending)| {
            result.columns.iter().position(|column| column.name == *name).map(|column| (column, *ascending))
        });
        Self { result, info, sorted, target, ..Self::default() }.loaded()
    }

    /// Read-only, until [`Self::set_target`] tells which table the rows come from.
    pub fn of_query(result: ResultSet, arrangement: Arrangement) -> Self {
        let info = vec![None; result.columns.len()];
        Self { result, info, arrangement, ..Self::default() }.loaded()
    }

    fn loaded(mut self) -> Self {
        self.revert();
        self
    }

    /// Sets where edits go, and the table column behind each result column.
    pub fn set_target(&mut self, target: Option<(EditTarget, Vec<Option<ColumnInfo>>)>) {
        match target {
            Some((target, info)) => (self.target, self.info) = (Some(target), info),
            None => self.target = None,
        }
    }

    fn row(&self, row: usize) -> &EditRow {
        &self.rows[self.visible[row]]
    }

    pub fn arrangement(&self) -> &Arrangement {
        &self.arrangement
    }

    pub fn arrange(&mut self, arrangement: Arrangement) {
        self.arrangement = arrangement;
        self.refresh();
    }

    /// Finds the rows to show. Edits do not do this by themselves, as the row would
    /// then jump away while the user works on it.
    fn refresh(&mut self) {
        let Arrangement { sort, filter } = &self.arrangement;
        let filter = filter.to_lowercase();
        let is_new = |row: &EditRow| row.loaded.is_none();
        let matches = |value: &Value| value.display().is_some_and(|text| text.to_lowercase().contains(&filter));
        let shows = |row: &EditRow| filter.is_empty() || is_new(row) || row.values.iter().any(matches);
        self.visible = (0..self.rows.len()).filter(|&row| shows(&self.rows[row])).collect();
        if let Some((column, ascending)) = *sort {
            self.visible.sort_by(|&a, &b| {
                let (a, b) = (&self.rows[a], &self.rows[b]);
                let order = compare(&a.values[column], &b.values[column]);
                // New rows stay at the end, where they were added.
                is_new(a).cmp(&is_new(b)).then(if ascending { order } else { order.reverse() })
            });
        }
    }

    /// The first column worth filling in by hand in a new row.
    pub fn first_value_column(&self) -> usize {
        let by_hand = |info: &Option<ColumnInfo>| info.as_ref().is_some_and(|info| !info.primary_key);
        self.info.iter().position(by_hand).unwrap_or(0)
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
        self.refresh();
    }

    pub fn set(&mut self, row: usize, column: usize, value: Value) {
        let edited = &mut self.rows[self.visible[row]];
        // Typing the old value back removes the mark.
        edited.changed[column] = edited.loaded.is_none_or(|loaded| self.result.rows[loaded][column] != value);
        edited.values[column] = value;
    }

    /// Adds an empty row at the end, and returns its place in the grid.
    pub fn add_row(&mut self) -> usize {
        let count = self.result.columns.len();
        self.visible.push(self.rows.len());
        self.rows.push(EditRow {
            loaded: None,
            values: vec![Value::Null; count],
            changed: vec![false; count],
            deleted: false,
        });
        self.visible.len() - 1
    }

    /// Marks saved rows as deleted, and removes new ones right away.
    pub fn delete(&mut self, rows: RangeInclusive<usize>) {
        for row in rows.rev() {
            let index = self.visible[row];
            if self.rows[index].loaded.is_some() {
                self.rows[index].deleted = true;
            } else {
                self.rows.remove(index);
                self.visible.remove(row);
                self.visible.iter_mut().filter(|other| **other > index).for_each(|other| *other -= 1);
            }
        }
    }

    pub fn has_changes(&self) -> bool {
        self.rows.iter().any(is_changed)
    }

    /// The number of changed rows.
    pub fn change_count(&self) -> usize {
        self.rows.iter().filter(|row| is_changed(row)).count()
    }

    /// The SQL that writes the edits. Deletes come first and inserts last, so that a
    /// deleted key can be used again.
    pub fn statements(&self) -> Vec<String> {
        let Some(target) = &self.target else { return Vec::new() };
        let key = |row: &EditRow| {
            let cells = self.info.iter().zip(&self.result.rows[row.loaded?]);
            Some(RowKey::new(cells.filter_map(|(info, value)| Some((info.as_ref()?, value)))))
        };
        let edited = |row: &EditRow| -> Vec<(String, Value)> {
            let cells = self.info.iter().zip(row.values.iter().zip(&row.changed));
            let edited = cells.filter(|(_, (_, changed))| **changed);
            edited.filter_map(|(info, (value, _))| Some((info.as_ref()?.name.clone(), value.clone()))).collect()
        };
        let (mut deletes, mut updates, mut inserts) = (Vec::new(), Vec::new(), Vec::new());
        for row in self.rows.iter().filter(|row| is_changed(row)) {
            match key(row) {
                Some(key) if row.deleted => deletes.push(RowChange::Delete { key }),
                Some(key) => updates.push(RowChange::Update { key, set: edited(row) }),
                None => inserts.push(RowChange::Insert { values: edited(row) }),
            }
        }
        deletes.into_iter().chain(updates).chain(inserts).map(|change| change.to_sql(target)).collect()
    }
}

fn is_changed(row: &EditRow) -> bool {
    row.loaded.is_none() || row.deleted || row.changed.contains(&true)
}

fn compare(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Null, Value::Null) => Ordering::Equal,
        (Value::Null, _) => Ordering::Less,
        (_, Value::Null) => Ordering::Greater,
        (Value::Number(a), Value::Number(b)) => {
            let number = |text: &str| text.parse::<f64>().unwrap_or(f64::NAN);
            number(a).total_cmp(&number(b))
        }
        _ => a.display().cmp(&b.display()),
    }
}
