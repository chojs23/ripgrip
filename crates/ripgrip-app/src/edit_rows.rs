//! The rows of a page with the edits of the user, and the way back to what they were before.

use std::{collections::BTreeMap, mem, ops::Deref, sync::Arc};

use ripgrip_db::Value;

/// How many steps can be taken back.
const MAX_STEPS: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditRow {
    /// Position in the loaded page. `None` for a new row.
    pub loaded: Option<usize>,
    pub values: Vec<Value>,
    pub edits: Vec<Edit>,
    /// A new row is gone then, and only keeps its place.
    pub deleted: bool,
}

/// What the user has done to a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    /// In a new row, the database fills in the default.
    None,
    Value,
    /// Brings a saved row back to the default, or takes a field away from a document.
    Default,
    /// The text in `values` is SQL, and the server computes the value.
    Sql,
}

impl EditRow {
    pub fn unchanged(loaded: usize, values: &[Value]) -> Self {
        let edits = vec![Edit::None; values.len()];
        Self { loaded: Some(loaded), values: values.to_vec(), edits, deleted: false }
    }

    fn gone(columns: usize) -> Self {
        Self { loaded: None, values: vec![Value::Null; columns], edits: vec![Edit::None; columns], deleted: true }
    }

    pub fn is_new(&self) -> bool {
        self.loaded.is_none() && !self.deleted
    }

    pub fn is_gone(&self) -> bool {
        self.loaded.is_none() && self.deleted
    }

    pub fn is_changed(&self) -> bool {
        match self.loaded {
            Some(_) => self.deleted || self.edits.iter().any(|edit| *edit != Edit::None),
            None => !self.deleted,
        }
    }
}

/// What one action of the user has changed: the place of each row, and how it is on the other side
/// of the step.
type Step = BTreeMap<usize, EditRow>;

/// A row keeps its place in here, as the steps know it by that.
#[derive(Default, Clone)]
pub struct EditRows {
    /// Nobody else has the same one. The place of a row means nothing among other rows.
    page: Arc<()>,
    rows: Vec<EditRow>,
    /// The step that goes on.
    open: Step,
    done: Vec<Step>,
    undone: Vec<Step>,
}

impl Deref for EditRows {
    type Target = [EditRow];

    fn deref(&self) -> &[EditRow] {
        &self.rows
    }
}

impl EditRows {
    pub fn new(rows: Vec<EditRow>) -> Self {
        Self { rows, ..Self::default() }
    }

    pub fn page(&self) -> &Arc<()> {
        &self.page
    }

    /// The only way to change a row, so that a step cannot miss one.
    pub fn change(&mut self, index: usize) -> &mut EditRow {
        let row = &mut self.rows[index];
        self.open.entry(index).or_insert_with(|| row.clone());
        row
    }

    pub fn push(&mut self, row: EditRow) {
        self.rows.push(EditRow::gone(row.values.len()));
        *self.change(self.rows.len() - 1) = row;
    }

    /// Makes room for another column, also in the rows that can come back.
    pub fn add_column(&mut self) {
        let steps = self.done.iter_mut().chain(&mut self.undone).chain([&mut self.open]);
        for row in self.rows.iter_mut().chain(steps.flat_map(Step::values_mut)) {
            row.values.push(Value::Null);
            row.edits.push(Edit::None);
        }
    }

    /// The database has another value now. Wherever a row comes back with the cell as it was loaded, it has this one.
    /// Where the user has already typed the same, that is no edit any more.
    pub fn reload(&mut self, index: usize, column: usize, value: &Value) {
        let steps = self.done.iter_mut().chain(&mut self.undone).chain([&mut self.open]);
        for row in self.rows.get_mut(index).into_iter().chain(steps.filter_map(|step| step.get_mut(&index))) {
            match row.edits[column] {
                Edit::None => row.values[column] = value.clone(),
                Edit::Value if row.values[column] == *value => row.edits[column] = Edit::None,
                _ => {}
            }
        }
    }

    /// What changes from now on is another step.
    pub fn end_step(&mut self) {
        let mut step = mem::take(&mut self.open);
        step.retain(|index, before| self.rows[*index] != *before);
        if step.is_empty() {
            return;
        }
        self.undone.clear();
        self.done.push(step);
        if self.done.len() > MAX_STEPS {
            self.done.remove(0);
        }
    }

    /// Takes back the last step, if there is one. Returns the row and the column of each cell that is
    /// different now.
    pub fn undo(&mut self) -> Option<Vec<(usize, usize)>> {
        self.end_step();
        let mut step = self.done.pop()?;
        let cells = self.swap(&mut step);
        self.undone.push(step);
        Some(cells)
    }

    pub fn redo(&mut self) -> Option<Vec<(usize, usize)>> {
        self.end_step();
        let mut step = self.undone.pop()?;
        let cells = self.swap(&mut step);
        self.done.push(step);
        Some(cells)
    }

    fn swap(&mut self, step: &mut Step) -> Vec<(usize, usize)> {
        let mut cells = Vec::new();
        for (&index, other) in step {
            let row = &mut self.rows[index];
            mem::swap(row, other);
            let differs = |&column: &usize| {
                row.deleted != other.deleted
                    || row.edits[column] != other.edits[column]
                    || row.values[column] != other.values[column]
            };
            cells.extend((0..row.values.len()).filter(differs).map(|column| (index, column)));
        }
        cells
    }
}
