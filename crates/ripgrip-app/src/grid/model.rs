//! What the grid needs to know about its rows.

use ripgrip_db::{Column, ColumnInfo, SourceColor, Value, status::Stop};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowState {
    Unchanged,
    Inserted,
    Deleted,
}

/// What a grid shows. Implemented by query results and by editable table data.
pub trait GridModel: 'static {
    fn columns(&self) -> &[Column];
    fn row_count(&self) -> usize;
    fn value(&self, row: usize, column: usize) -> &Value;
    /// The number in front of a row, or a sign for rows that are not saved yet.
    fn row_label(&self, row: usize) -> String;
    /// The columns that the rows are sorted by, the most important one first. `true` is ascending.
    fn sorted(&self) -> &[(usize, bool)];

    /// Whether some of the rows are hidden because of their value in this column.
    fn is_filtered(&self, _column: usize) -> bool {
        false
    }
    /// What the user may want of the other rows, because of this cell.
    fn conditions(&self, _row: usize, _column: usize) -> Vec<String> {
        Vec::new()
    }
    fn row_state(&self, _row: usize) -> RowState {
        RowState::Unchanged
    }
    fn is_modified(&self, _row: usize, _column: usize) -> bool {
        false
    }
    /// The old value of a modified cell, if the grid should show it next to the new one.
    fn replaced(&self, _row: usize, _column: usize) -> Option<&Value> {
        None
    }
    /// Whether the cell has what the user has looked for.
    fn is_found(&self, _row: usize, _column: usize) -> bool {
        false
    }
    /// What the user has chosen for rows like this one.
    fn row_color(&self, _row: usize) -> Option<SourceColor> {
        None
    }
    /// The color for all rows with the value of this cell, or that there is none yet. `None` if they cannot have any.
    fn color_by(&self, _row: usize, _column: usize) -> Option<Option<SourceColor>> {
        None
    }
    /// Whether a cell can be without a value.
    fn takes_null(&self) -> bool {
        true
    }
    /// Whether a column can have a default, which the database fills in.
    fn has_defaults(&self) -> bool {
        true
    }
    /// Whether a row can be without this column, as each document has fields of its own.
    fn is_field(&self, _column: usize) -> bool {
        false
    }
    /// An inserted row gets this cell from the database. A field goes away.
    fn is_default(&self, _row: usize, _column: usize) -> bool {
        false
    }
    /// Whether SQL can stand in the place of a value.
    fn takes_sql(&self) -> bool {
        false
    }
    /// The text of the cell is SQL, which the server turns into a value later.
    fn is_sql(&self, _row: usize, _column: usize) -> bool {
        false
    }
    /// What the user starts from when they want SQL in this cell.
    fn to_sql(&self, _row: usize, _column: usize) -> String {
        String::new()
    }
    fn is_editable(&self, _column: usize) -> bool {
        false
    }
    /// Whether the user can type into this cell, as some rows only come and go as a whole.
    fn can_edit(&self, row: usize, column: usize) -> bool {
        self.is_editable(column) && self.row_state(row) != RowState::Deleted
    }
    /// Whether rows can be added and deleted.
    fn has_editable_rows(&self) -> bool {
        (0..self.columns().len()).any(|column| self.is_editable(column))
    }
    /// Whether there is a list of what can stand in this cell, and the user can pick from it.
    fn has_choices(&self, _row: usize, _column: usize) -> bool {
        false
    }
    fn is_key(&self, _column: usize) -> bool {
        false
    }
    /// The table column behind each of these columns, if all rows are from one table and have its whole key here.
    fn table_columns(&self, _columns: &[usize]) -> Vec<Option<ColumnInfo>> {
        Vec::new()
    }
    /// Whether the numbers of a column stand for rows and are no amounts.
    fn has_names(&self, column: usize) -> bool {
        self.is_key(column)
    }
    /// Whether the numbers of a column are bytes.
    fn is_size(&self, _column: usize) -> bool {
        false
    }
    /// Whether each row stands for a key of Redis, and the user may change those.
    fn has_keys(&self) -> bool {
        false
    }
    /// What the user may do with each row, if they stand for sessions of a server.
    fn stops(&self) -> &'static [Stop] {
        &[]
    }
    /// Whether rows of other tables can belong to these ones, and all of them can go into a file.
    fn has_related(&self) -> bool {
        false
    }
    /// Names the rows elsewhere that belong to this cell and its row.
    fn links(&self, _row: usize, _column: usize) -> Vec<String> {
        Vec::new()
    }
}
