//! A loaded page of a table or query, and the edits that are not submitted yet.

use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    ops::RangeInclusive,
    sync::Arc,
};

use ripgrip_db::{
    Column, ColumnInfo, DbError, Engine, ResultSet, RowColor, RowColors, SourceColor, Table, Value, cell_file,
    choices::ChoicesFrom,
    compare_rows::{RowDifference, RowDifferences},
    complete::identifier,
    condition,
    csv_table::{self, CsvRow},
    document::attribute,
    edit::{self, EditTarget, LoadedCell, LoadedCells, LoadedRow, NewValue, OutdatedCell, RowChange, RowKey},
    export_options::{ExportOptions, Exported},
    key_edit::{KeyChange, KeyEdit},
    key_memory::SIZE_TYPE,
    keys::KeyKind,
    navigate::Link,
    related::ChosenRows,
    shell::field,
    status::Stop,
    totals::compare_numbers,
};

use uuid::Uuid;

use crate::{
    edit_rows::{Edit, EditRow, EditRows},
    grid::{Block, GridModel, RowState},
    language::tr,
};

/// Where edits go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Destination {
    Table(EditTarget),
    /// A value of Redis.
    Key(Vec<u8>, KeyKind),
    /// A file with separated values.
    File,
}

impl Destination {
    fn has_types(&self) -> bool {
        matches!(self, Destination::Table(target) if target.engine.is_relational())
    }
}

/// Column and direction: `true` is ascending.
pub type Sort = (usize, bool);

/// How the loaded rows are shown. This happens in memory, and only to the rows of a
/// query: a table is sorted and filtered by the database.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Arrangement {
    /// The most important one comes first.
    pub sort: Vec<Sort>,
    pub filter: String,
    /// The values that are shown, for each column that hides some.
    pub columns: BTreeMap<usize, HashSet<Value>>,
}

impl Arrangement {
    /// The part of it that also fits rows with other columns.
    pub fn without_columns(self) -> Self {
        Self { filter: self.filter, ..Self::default() }
    }
}

/// What the rows should have in common with a cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Condition {
    /// The database looks for them, with this in its `WHERE`.
    Sql(String),
    Is(usize, Value),
    IsNot(usize, Value),
}

/// Sorts by a column, which has a place or a name: up, then down, then not at all. The other
/// columns only stay if it `adds` to them.
pub fn next_sort<C: PartialEq>(sort: &mut Vec<(C, bool)>, column: C, adds: bool) {
    if !adds {
        sort.retain(|(sorted, _)| *sorted == column);
    }
    match sort.iter_mut().find(|(sorted, _)| *sorted == column) {
        None => sort.push((column, true)),
        Some((_, ascending)) if *ascending => *ascending = false,
        Some(_) => sort.retain(|(sorted, _)| *sorted != column),
    }
}

/// A row to come back to later, as it can move or go away until then.
pub struct RememberedRow {
    page: Arc<()>,
    index: usize,
    /// What it has in the database. Later on, a changed row can have anything there.
    loaded: Option<Vec<Value>>,
}

#[derive(Default, Clone)]
pub struct TableData {
    pub result: ResultSet,
    /// The table column behind each column of the result, if there is one.
    info: Vec<Option<ColumnInfo>>,
    rows: EditRows,
    /// Positions in `rows`, in display order.
    visible: Vec<usize>,
    /// The order in which the database sent the rows. It only needs its marks.
    sorted: Vec<Sort>,
    arrangement: Arrangement,
    /// Where edits go. Without it nothing can be changed.
    pub target: Option<Destination>,
    /// The table that has the rows, also if nothing can be changed. Only if the rows can be found there again.
    pub home: Option<EditTarget>,
    /// The database that can look for rows again, with another condition.
    pub filtered_by: Option<Engine>,
    /// Lead from the rows to those of other tables.
    pub links: Vec<Link>,
    /// Which rows have a color, with the column that has the value for it. The first one that fits counts. `None` if
    /// nobody keeps them.
    pub colors: Option<Vec<(usize, RowColor)>>,
    /// Cells with what the user has looked for, as positions in `result`.
    pub found: HashSet<(usize, usize)>,
    /// The rows are no longer those of the database. The data source can be about another one since they were read, or
    /// the database has made up values for submitted edits that are not loaded yet.
    pub is_outdated: bool,
    /// Other rows are about to take the place of these, and what the user changed until then would be lost.
    pub is_locked: bool,
    /// The rows are what differs from another table, and not the content of one.
    pub is_comparison: bool,
    /// The rows are keys of Redis, which the user may delete.
    has_keys: bool,
    /// How many of the last columns only the user knows.
    virtual_columns: usize,
    /// The app has made the table, and not a database.
    is_list: bool,
    /// The rows are sessions of a server, which the user may stop.
    stops: &'static [Stop],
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
        if self.is_comparison {
            let sign = match self.row_state(row) {
                RowState::Inserted => "+",
                RowState::Deleted => "−",
                RowState::Unchanged if self.row(row).is_changed() => "~",
                RowState::Unchanged => "",
            };
            return sign.into();
        }
        self.row(row).loaded.map_or_else(|| "*".into(), |loaded| (self.result.offset + loaded + 1).to_string())
    }
    fn sorted(&self) -> &[Sort] {
        if self.arrangement.sort.is_empty() { &self.sorted } else { &self.arrangement.sort }
    }
    fn is_filtered(&self, column: usize) -> bool {
        self.arrangement.columns.contains_key(&column)
    }
    fn conditions(&self, row: usize, column: usize) -> Vec<String> {
        let name = &self.result.columns[column].name;
        let text = |value: &Value| value.display().map_or_else(|| "<null>".into(), |text| text.replace('\n', " "));
        let label = |condition| match condition {
            Condition::Sql(sql) => sql,
            Condition::Is(_, value) => format!("{name} = {}", text(&value)),
            Condition::IsNot(_, value) => format!("{name} ≠ {}", text(&value)),
        };
        self.conditions_of(row, column).into_iter().map(label).collect()
    }
    fn row_state(&self, row: usize) -> RowState {
        match self.row(row) {
            EditRow { deleted: true, .. } => RowState::Deleted,
            EditRow { loaded: None, .. } => RowState::Inserted,
            _ => RowState::Unchanged,
        }
    }
    fn is_modified(&self, row: usize, column: usize) -> bool {
        self.row(row).edits[column] != Edit::None
    }
    fn replaced(&self, row: usize, column: usize) -> Option<&Value> {
        let loaded = self.row(row).loaded.filter(|_| self.is_comparison && self.is_modified(row, column))?;
        Some(&self.result.rows[loaded][column])
    }
    fn is_found(&self, row: usize, column: usize) -> bool {
        self.row(row).loaded.is_some_and(|loaded| self.found.contains(&(loaded, column)))
    }
    fn row_color(&self, row: usize) -> Option<SourceColor> {
        let fits = |(column, color): &&(usize, RowColor)| self.settled_value(row, *column) == Some(&color.value);
        self.colors.iter().flatten().find(fits).map(|(_, color)| color.color)
    }
    fn color_by(&self, row: usize, column: usize) -> Option<Option<SourceColor>> {
        let (colors, _) = self.colors.as_ref().zip(self.result.columns[column].origin.as_ref())?;
        let value = self.settled_value(row, column).filter(|value| RowColors::takes(value))?;
        let known = colors.iter().find(|(place, color)| *place == column && color.value == *value);
        Some(known.map(|(_, color)| color.color))
    }
    fn takes_null(&self) -> bool {
        !matches!(self.target, Some(Destination::Key(..) | Destination::File))
    }
    fn has_defaults(&self) -> bool {
        self.has_types()
    }
    fn is_field(&self, column: usize) -> bool {
        self.has_attributes() == Some(Engine::MongoDb) && !self.is_key(column)
    }
    fn is_default(&self, row: usize, column: usize) -> bool {
        match self.row(row).edits[column] {
            Edit::None => self.has_defaults() && self.row(row).loaded.is_none(),
            Edit::Value | Edit::Sql => false,
            Edit::Default => true,
        }
    }
    fn takes_sql(&self) -> bool {
        self.target.as_ref().is_some_and(Destination::has_types)
    }
    fn is_sql(&self, row: usize, column: usize) -> bool {
        self.row(row).edits[column] == Edit::Sql
    }
    fn to_sql(&self, row: usize, column: usize) -> String {
        let (Some(Destination::Table(target)), Some(info)) = (&self.target, &self.info[column]) else {
            return String::new();
        };
        let (edited, value) = (self.row(row), self.value(row, column));
        match edited.edits[column] {
            Edit::Sql => value.display().unwrap_or_default(),
            Edit::Value => edit::literal(target.engine, value),
            // Of all selected rows, each one starts from its own value.
            Edit::None | Edit::Default if edited.loaded.is_some() => identifier(target.engine, &info.name),
            Edit::None | Edit::Default => String::new(),
        }
    }
    fn is_editable(&self, column: usize) -> bool {
        self.target.is_some() && self.info[column].as_ref().is_some_and(|info| !info.generated)
    }
    fn can_edit(&self, row: usize, column: usize) -> bool {
        // An entry of a stream never changes.
        let is_fixed = matches!(self.target, Some(Destination::Key(_, KeyKind::Stream)));
        let state = self.row_state(row);
        let is_open = state != RowState::Deleted && !(is_fixed && state == RowState::Unchanged);
        self.is_editable(column) && is_open && !self.is_locked
    }
    fn has_choices(&self, row: usize, column: usize) -> bool {
        self.can_edit(row, column) && self.choices(column).is_some()
    }
    fn is_key(&self, column: usize) -> bool {
        self.info[column].as_ref().is_some_and(|info| info.primary_key)
    }
    fn table_columns(&self, columns: &[usize]) -> Vec<Option<ColumnInfo>> {
        let has_key = (0..self.info.len()).all(|column| !self.is_key(column) || columns.contains(&column));
        if has_key { columns.iter().map(|&column| self.info[column].clone()).collect() } else { Vec::new() }
    }
    fn has_names(&self, column: usize) -> bool {
        self.is_key(column) || self.links.iter().any(|link| link.uses(column))
    }
    fn is_size(&self, column: usize) -> bool {
        self.is_list && self.result.columns[column].type_name == SIZE_TYPE
    }
    fn has_keys(&self) -> bool {
        self.has_keys
    }
    fn stops(&self) -> &'static [Stop] {
        self.stops
    }
    fn has_related(&self) -> bool {
        self.home.as_ref().is_some_and(|home| home.engine.has_structure()) && !self.links.is_empty()
    }
    fn links(&self, row: usize, column: usize) -> Vec<String> {
        let label = |(link, filter): (&Link, String)| format!("{} where {filter}", link.table);
        self.followed(row, column).into_iter().map(label).collect()
    }
}

impl TableData {
    /// `sort` names the columns that the database has sorted by.
    pub fn of_table(result: ResultSet, table: &Table, target: Option<EditTarget>, sort: &[(String, bool)]) -> Self {
        let target = target.map(Destination::Table);
        let info = |column: &Column| {
            // A column added since the last refresh is not in the catalog yet.
            table.columns.iter().find(|c| c.name == column.name).cloned().unwrap_or_else(|| ColumnInfo {
                name: column.name.clone(),
                type_name: column.type_name.clone(),
                ..ColumnInfo::default()
            })
        };
        let info = result.columns.iter().map(|column| Some(info(column))).collect();
        let sorted = sort.iter().filter_map(|(name, ascending)| {
            result.columns.iter().position(|column| column.name == *name).map(|column| (column, *ascending))
        });
        let sorted = sorted.collect();
        Self { result, info, sorted, target, ..Self::default() }.loaded()
    }

    /// The database works out the last columns from the others, so nobody can change them.
    pub fn with_virtual_columns(mut self, count: usize) -> Self {
        self.virtual_columns = count;
        let start = self.info.len().saturating_sub(count);
        self.info[start..].iter_mut().flatten().for_each(|info| info.generated = true);
        self
    }

    /// These columns for an export under this name.
    pub fn exported(&self, name: &str, columns: &[usize], options: ExportOptions) -> Exported {
        let has_key = !self.table_columns(columns).is_empty();
        let info = |&column: &usize| {
            let info = self.info[column].clone()?;
            Some(ColumnInfo { primary_key: info.primary_key && has_key, ..info })
        };
        Exported { name: name.to_owned(), columns: columns.iter().map(info).collect(), options }
    }

    /// The columns that go into this format. No statement can write a virtual one.
    pub fn columns_for(&self, is_insert: bool) -> Vec<usize> {
        (0..self.columns().len()).filter(|&column| !(is_insert && self.is_virtual(column))).collect()
    }

    pub fn is_virtual(&self, column: usize) -> bool {
        column + self.virtual_columns >= self.info.len()
    }

    /// Read-only, until [`Self::set_target`] tells which table the rows come from.
    pub fn of_query(result: ResultSet, arrangement: Arrangement) -> Self {
        let info = vec![None; result.columns.len()];
        Self { result, info, arrangement, ..Self::default() }.loaded()
    }

    /// The keys of a Redis database.
    pub fn of_keys(result: ResultSet, arrangement: Arrangement, can_change: bool) -> Self {
        Self { has_keys: can_change, ..Self::of_query(result, arrangement) }
    }

    /// A list about a server.
    pub fn of_list(result: ResultSet, arrangement: Arrangement, stops: &'static [Stop]) -> Self {
        Self { stops, is_list: true, ..Self::of_query(result, arrangement) }
    }

    /// What is in a key of Redis.
    pub fn of_key(result: ResultSet, arrangement: Arrangement, key: &[u8], kind: KeyKind, can_edit: bool) -> Self {
        let info = |(index, column): (usize, &Column)| ColumnInfo {
            name: column.name.clone(),
            type_name: column.type_name.clone(),
            primary_key: index == 0 && kind.has_names(),
            // Redis numbers these by itself.
            generated: index == 0 && matches!(kind, KeyKind::List | KeyKind::Stream),
            ..ColumnInfo::default()
        };
        let info = result.columns.iter().enumerate().map(|column| Some(info(column))).collect();
        let target = can_edit.then(|| Destination::Key(key.to_vec(), kind));
        Self { result, info, arrangement, target, ..Self::default() }.loaded()
    }

    /// The rows of a file with separated values.
    pub fn of_file(result: ResultSet, arrangement: Arrangement) -> Self {
        let info = |column: &Column| Some(ColumnInfo { name: column.name.clone(), ..ColumnInfo::default() });
        let info = result.columns.iter().map(info).collect();
        Self { result, info, arrangement, target: Some(Destination::File), ..Self::default() }.loaded()
    }

    /// Shows the differences as edits that make the table like the other one.
    pub fn of_differences(found: &RowDifferences, info: Vec<ColumnInfo>, target: Option<EditTarget>) -> Self {
        let result = ResultSet { columns: found.columns.clone(), ..ResultSet::default() };
        let info = info.into_iter().map(Some).collect();
        let target = target.map(Destination::Table);
        let mut data = Self { result, info, target, is_comparison: true, ..Self::default() };
        let unchanged = vec![Edit::None; found.columns.len()];
        let mut rows = Vec::new();
        for difference in &found.rows {
            let mut row = EditRow { loaded: None, values: Vec::new(), edits: unchanged.clone(), deleted: false };
            match difference {
                RowDifference::Missing(values) => {
                    row.values = values.clone();
                    row.edits.fill(Edit::Value);
                }
                RowDifference::Extra(values) => {
                    row.values = values.clone();
                    row.deleted = true;
                }
                RowDifference::Changed { row: values, changes } => {
                    row.values = values.clone();
                    for (column, value) in changes {
                        row.values[*column] = value.clone();
                        row.edits[*column] = Edit::Value;
                    }
                }
            }
            if let RowDifference::Extra(values) | RowDifference::Changed { row: values, .. } = difference {
                row.loaded = Some(data.result.rows.len());
                data.result.rows.push(values.clone());
            }
            rows.push(row);
        }
        data.rows = EditRows::new(rows);
        data.refresh();
        data
    }

    fn loaded(mut self) -> Self {
        self.start();
        self
    }

    /// Takes the rows as they are in the result. There is no way back to what was before.
    fn start(&mut self) {
        let rows = self.result.rows.iter().enumerate();
        self.rows = EditRows::new(rows.map(|(index, values)| EditRow::unchanged(index, values)).collect());
        self.refresh();
    }

    /// Sets which table has the rows, and its column behind each result column.
    pub fn set_home(&mut self, home: Option<(EditTarget, Vec<Option<ColumnInfo>>)>, can_edit: bool) {
        (self.home, self.target) = (None, None);
        if let Some((home, info)) = home {
            self.info = info;
            self.target = can_edit.then(|| Destination::Table(home.clone()));
            self.home = Some(home);
        }
    }

    /// Tells how to find some of the rows again. Those that are not saved yet are left out.
    pub fn chosen(&self, rows: RangeInclusive<usize>) -> Option<ChosenRows> {
        let target = self.home.clone()?;
        let keys: Vec<_> = rows.filter_map(|row| self.key_of(target.engine, self.row(row))).collect();
        (!keys.is_empty()).then_some(ChosenRows { target, keys })
    }

    fn key_of(&self, engine: Engine, row: &EditRow) -> Option<RowKey> {
        let cells = self.info.iter().zip(self.result.columns.iter().zip(&self.result.rows[row.loaded?]));
        let cells: Vec<_> = cells
            .filter_map(|(info, (column, value))| {
                Some((info.as_ref()?, edit::exact(engine, column, Some(value), value)))
            })
            .collect();
        Some(RowKey::new(cells.iter().map(|(info, value)| (*info, value))))
    }

    /// The links of a row, with the filter that finds the rows at the other end. Those
    /// that use the column come first.
    pub fn followed(&self, row: usize, column: usize) -> Vec<(&Link, String)> {
        let filter = |link: &Link| link.condition(|column| self.known_value(row, column));
        let mut links: Vec<_> = self.links.iter().filter_map(|link| Some((link, filter(link)?))).collect();
        links.sort_by_key(|(link, _)| !link.uses(column));
        links
    }

    /// What can be picked for a column, with the columns that get the values. Of a foreign key, these are all.
    pub fn choices(&self, column: usize) -> Option<(Vec<usize>, ChoicesFrom)> {
        let rows = self.links.iter().filter(|link| link.uses(column)).filter_map(|link| {
            let columns: Vec<_> = link.places().collect();
            Some((columns, link.choices.clone()?))
        });
        // The shorter one of two keys says more about their common column.
        rows.min_by_key(|(columns, _)| columns.len()).or_else(|| {
            let Some(Destination::Table(target)) = &self.target else { return None };
            let from = ChoicesFrom::of_type(target, &self.result.columns[column], self.info[column].as_ref()?)?;
            Some((vec![column], from))
        })
    }

    pub fn can_be_null(&self, column: usize) -> bool {
        self.info[column].as_ref().is_some_and(|info| !info.not_null && !info.primary_key)
    }

    /// What the user may want of the other rows, because of this cell.
    pub fn conditions_of(&self, row: usize, column: usize) -> Vec<Condition> {
        let (info, value) = (&self.result.columns[column], self.value(row, column));
        match self.filtered_by {
            Some(engine) => {
                let conditions = condition::conditions(engine, info, self.known_value(row, column));
                conditions.into_iter().map(Condition::Sql).collect()
            }
            None => vec![Condition::Is(column, value.clone()), Condition::IsNot(column, value.clone())],
        }
    }

    /// The value of a cell for the database. Until its SQL has run, that is the old one.
    fn known_value(&self, row: usize, column: usize) -> &Value {
        match self.is_sql(row, column) {
            true => self.loaded_value(self.row(row), column).unwrap_or(&Value::Null),
            false => self.value(row, column),
        }
    }

    /// The value of a cell, unless only the database can tell what it will be.
    fn settled_value(&self, row: usize, column: usize) -> Option<&Value> {
        let is_open = self.is_sql(row, column) || self.is_default(row, column);
        (!is_open).then(|| self.value(row, column))
    }

    /// The table that has the rows is somewhere else now, or has another name.
    pub fn follow_rename(&mut self, old: (&str, &str), (schema, table): (&str, &str)) {
        let origins = self.result.columns.iter_mut().filter_map(|column| column.origin.as_mut());
        for origin in origins.filter(|origin| (&*origin.schema, &*origin.table) == old) {
            (origin.schema, origin.table) = (schema.to_owned(), table.to_owned());
        }
        if let Some(home) = self.home.as_mut().filter(|home| (&*home.schema, &*home.table) == old) {
            (home.schema, home.table) = (schema.to_owned(), table.to_owned());
        }
    }

    /// The different values in a column of the loaded rows, sorted, and how many rows have each.
    pub fn values_of(&self, column: usize) -> Vec<(Value, usize)> {
        let mut counts: HashMap<&Value, usize> = HashMap::new();
        let rows = self.rows.iter().filter(|row| !row.is_gone());
        rows.for_each(|row| *counts.entry(&row.values[column]).or_default() += 1);
        let mut values: Vec<_> = counts.into_iter().map(|(value, count)| (value.clone(), count)).collect();
        values.sort_by(|(a, _), (b, _)| compare(a, b));
        values
    }

    /// The values of the rows in the grid, with the changes of the user.
    pub fn shown_rows(&self) -> impl Iterator<Item = &[Value]> {
        (0..self.visible.len()).map(|row| self.row(row).values.as_slice())
    }

    /// Another one as soon as the rows are loaded again.
    pub fn page(&self) -> &Arc<()> {
        self.rows.page()
    }

    pub fn remember(&self, row: usize) -> RememberedRow {
        let edited = Some(self.row(row)).filter(|row| !row.is_changed());
        let loaded = edited.and_then(|row| row.loaded).map(|place| self.result.rows[place].clone());
        RememberedRow { page: self.rows.page().clone(), index: self.visible[row], loaded }
    }

    /// Where a row is now. If the page was loaded again since then, only one row may have the values that it had in
    /// the database.
    pub fn find(&self, row: &RememberedRow) -> Option<usize> {
        if Arc::ptr_eq(self.rows.page(), &row.page) {
            return self.visible.iter().position(|index| *index == row.index);
        }
        let loaded = row.loaded.as_ref()?;
        let is_same = |place: &usize| self.row(*place).loaded.is_some_and(|other| self.result.rows[other] == *loaded);
        let mut found = (0..self.visible.len()).filter(is_same);
        found.next().filter(|_| found.next().is_none())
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
        let Arrangement { sort, filter, columns } = &self.arrangement;
        let filter = filter.to_lowercase();
        let matches = |value: &Value| match value {
            Value::Number(text) | Value::Text(text) | Value::Document(text) => has_part(text, &filter),
            _ => value.display().is_some_and(|text| has_part(&text, &filter)),
        };
        let is_wanted = |row: &EditRow| columns.iter().all(|(column, values)| values.contains(&row.values[*column]));
        let is_found = |row: &EditRow| filter.is_empty() || row.values.iter().any(matches);
        let shows = |row: &EditRow| row.is_new() || !row.is_gone() && is_found(row) && is_wanted(row);
        self.visible = (0..self.rows.len()).filter(|&row| shows(&self.rows[row])).collect();
        if !sort.is_empty() {
            self.visible.sort_by(|&a, &b| {
                let (a, b) = (&self.rows[a], &self.rows[b]);
                let mut orders = sort.iter().map(|&(column, ascending)| {
                    let order = compare(&a.values[column], &b.values[column]);
                    if ascending { order } else { order.reverse() }
                });
                // New rows stay at the end, where they were added.
                let order = a.is_new().cmp(&b.is_new());
                order.then_with(|| orders.find(|order| order.is_ne()).unwrap_or(Ordering::Equal))
            });
        }
    }

    /// The first column worth filling in by hand in a new row.
    pub fn first_value_column(&self) -> usize {
        // A database with types often numbers the keys. Elsewhere they come first.
        let numbers_keys = self.has_types() || self.has_attributes() == Some(Engine::MongoDb);
        let is_open = |info: &ColumnInfo| !info.generated && !(info.primary_key && numbers_keys);
        let by_hand = |info: &Option<ColumnInfo>| info.as_ref().is_some_and(is_open);
        self.info.iter().position(by_hand).unwrap_or(0)
    }

    /// The database has the edits now, so they are no longer pending.
    pub fn accept(&mut self) {
        let kept = self.rows.iter().filter(|row| !row.deleted);
        // Only the database knows what has become of SQL and of defaults, which can be keys.
        let is_made_up = |row: &EditRow| {
            row.edits
                .iter()
                .any(|edit| matches!(edit, Edit::Sql | Edit::Default) || row.is_new() && *edit == Edit::None)
        };
        self.is_outdated |= kept.clone().any(is_made_up);
        let value = |(value, edit): (&Value, &Edit)| if *edit == Edit::Sql { Value::Null } else { value.clone() };
        self.result.rows = kept.map(|row| row.values.iter().zip(&row.edits).map(value).collect()).collect();
        self.start();
    }

    /// Shows the rows as they were loaded.
    pub fn revert(&mut self) {
        (0..self.rows.len()).for_each(|index| self.revert_row(index));
        self.refresh();
    }

    /// What changes from now on is another step to undo.
    pub fn end_step(&mut self) {
        self.rows.end_step();
    }

    /// Takes back the last step, if there is one. Returns the cells in the grid that have changed.
    pub fn undo(&mut self) -> Option<Vec<(usize, usize)>> {
        let changed = self.rows.undo()?;
        Some(self.show_changed(&changed))
    }

    pub fn redo(&mut self) -> Option<Vec<(usize, usize)>> {
        let changed = self.rows.redo()?;
        Some(self.show_changed(&changed))
    }

    /// Only new rows come and go with a step. All others stay where they are, or hidden.
    fn show_changed(&mut self, changed: &[(usize, usize)]) -> Vec<(usize, usize)> {
        self.hide_gone();
        let shown: HashSet<usize> = self.visible.iter().copied().collect();
        let is_back = |index: &usize| self.rows[*index].is_new() && !shown.contains(index);
        let back: BTreeSet<usize> = changed.iter().map(|(index, _)| *index).filter(is_back).collect();
        for index in back {
            let before = self.visible.iter().rposition(|other| *other < index);
            self.visible.insert(before.map_or(0, |before| before + 1), index);
        }
        let places: HashMap<usize, usize> = self.visible.iter().enumerate().map(|(row, index)| (*index, row)).collect();
        changed.iter().filter_map(|(index, column)| Some((*places.get(index)?, *column))).collect()
    }

    fn hide_gone(&mut self) {
        self.visible.retain(|index| !self.rows[*index].is_gone());
    }

    /// Takes over what the user typed into a cell.
    pub fn enter(&mut self, row: usize, column: usize, text: &str) {
        let info = &self.result.columns[column];
        let old = self.loaded_value(self.row(row), column);
        let value = match &self.target {
            Some(Destination::Table(to)) if to.engine.is_relational() => {
                edit::read_typed_cell(to.engine, text, info, old)
            }
            None => Value::parse(text, info.kind),
            Some(Destination::File) => csv_table::cell(text.to_owned(), info),
            Some(_) => edit::read_cell(text, info, old),
        };
        self.set(row, column, value);
    }

    pub fn enter_sql(&mut self, row: usize, column: usize, sql: &str) {
        let edited = self.rows.change(self.visible[row]);
        edited.edits[column] = Edit::Sql;
        edited.values[column] = Value::Text(sql.to_owned());
    }

    /// Puts cells into the rows from this one on, and into these columns. Rows that are missing are
    /// added. Returns how many cells found a place, and how many did not.
    pub fn paste(&mut self, first: usize, columns: &[usize], block: Block) -> (usize, usize) {
        let (mut done, all) = (0, block.iter().map(Vec::len).sum::<usize>());
        for (row, cells) in (first..).zip(block) {
            if row == self.visible.len() {
                self.add_row();
            }
            for (&column, cell) in columns.iter().zip(cells) {
                if !self.can_edit(row, column) || cell.is_none() && !self.takes_null() {
                    continue;
                }
                match cell {
                    Some(text) => self.enter(row, column, &text),
                    None => self.set_null(row, column),
                }
                done += 1;
            }
        }
        (done, all - done)
    }

    /// Takes over what was in a file.
    pub fn load(&mut self, row: usize, column: usize, bytes: Vec<u8>) -> Result<(), DbError> {
        let old = self.loaded_value(self.row(row), column);
        match cell_file::from_bytes(bytes, &self.result.columns[column], old)? {
            Value::Text(text) => self.enter(row, column, &text),
            value => self.set(row, column, value),
        }
        Ok(())
    }

    pub fn set_uuid(&mut self, row: usize, column: usize) {
        let (new, old) = (Uuid::new_v4(), self.loaded_value(self.row(row), column));
        match edit::holds_bytes(&self.result.columns[column], old) {
            true => self.set(row, column, Value::Bytes(new.as_bytes().to_vec())),
            false => self.enter(row, column, &new.to_string()),
        }
    }

    /// Whether the server refuses values that do not fit into their column, and fills in defaults.
    pub fn has_types(&self) -> bool {
        self.target.as_ref().is_none_or(Destination::has_types)
    }

    fn loaded_value(&self, row: &EditRow, column: usize) -> Option<&Value> {
        Some(&self.result.rows[row.loaded?][column])
    }

    pub fn set(&mut self, row: usize, column: usize, value: Value) {
        // Typing the old value back removes the mark.
        let is_old = self.loaded_value(self.row(row), column) == Some(&value);
        let edited = self.rows.change(self.visible[row]);
        edited.edits[column] = if is_old { Edit::None } else { Edit::Value };
        edited.values[column] = value;
    }

    pub fn set_null(&mut self, row: usize, column: usize) {
        if self.takes_null() {
            self.set(row, column, Value::Null);
        }
    }

    pub fn set_default(&mut self, row: usize, column: usize) {
        if !self.has_defaults() && !self.is_field(column) {
            return;
        }
        let edited = self.rows.change(self.visible[row]);
        edited.edits[column] = if edited.loaded.is_some() { Edit::Default } else { Edit::None };
        edited.values[column] = Value::Null;
    }

    /// The engine, if each row can have attributes that others do not have.
    pub fn has_attributes(&self) -> Option<Engine> {
        match &self.target {
            Some(Destination::Table(target)) if !target.engine.is_relational() => Some(target.engine),
            _ => None,
        }
    }

    /// Makes room for another attribute, and returns its column. There may be one of this name.
    pub fn add_attribute(&mut self, name: &str, type_name: &str) -> usize {
        if let Some(known) = self.result.columns.iter().position(|column| column.name == name) {
            return known;
        }
        let column = if self.has_attributes() == Some(Engine::MongoDb) { field } else { attribute };
        self.result.columns.push(column(name, type_name));
        self.info.push(Some(ColumnInfo { name: name.into(), type_name: type_name.into(), ..ColumnInfo::default() }));
        self.result.rows.iter_mut().for_each(|row| row.push(Value::Null));
        self.rows.add_column();
        self.result.columns.len() - 1
    }

    /// Adds an empty row at the end, and returns its place in the grid.
    pub fn add_row(&mut self) -> usize {
        let count = self.result.columns.len();
        let empty = if self.is_of_file() { Value::Text(String::new()) } else { Value::Null };
        self.push(vec![empty; count], vec![Edit::None; count])
    }

    /// Adds a copy of a row at the end. A copied key could never be saved, so the
    /// database makes a new one. Only a key of several columns is copied, as there the
    /// user has to change one of them. A column that numbers the rows goes on counting.
    pub fn clone_row(&mut self, row: usize) -> usize {
        let keys = self.info.iter().flatten().filter(|info| info.primary_key).count();
        let copies = |column: usize| {
            let info = self.info[column].as_ref();
            info.is_some_and(|info| !info.generated && !info.is_numbered() && !(info.primary_key && keys == 1))
                && !self.is_default(row, column)
        };
        let cells = self.row(row).values.iter().enumerate().map(|(column, value)| match copies(column) {
            true if self.is_sql(row, column) => (value.clone(), Edit::Sql),
            true => (value.clone(), Edit::Value),
            false => (Value::Null, Edit::None),
        });
        let (values, edits) = cells.unzip();
        self.push(values, edits)
    }

    fn push(&mut self, values: Vec<Value>, edits: Vec<Edit>) -> usize {
        self.visible.push(self.rows.len());
        self.rows.push(EditRow { loaded: None, values, edits, deleted: false });
        self.visible.len() - 1
    }

    /// Marks saved rows as deleted. New ones go away.
    pub fn delete(&mut self, rows: RangeInclusive<usize>) {
        rows.for_each(|row| self.rows.change(self.visible[row]).deleted = true);
        self.hide_gone();
    }

    /// Takes back what was done to these rows. New ones go away.
    pub fn revert_rows(&mut self, rows: RangeInclusive<usize>) {
        rows.for_each(|row| self.revert_row(self.visible[row]));
        self.hide_gone();
    }

    fn revert_row(&mut self, index: usize) {
        if !self.rows[index].is_changed() {
            return;
        }
        let row = self.rows.change(index);
        match row.loaded {
            Some(loaded) => *row = EditRow::unchanged(loaded, &self.result.rows[loaded]),
            None => row.deleted = true,
        }
    }

    /// The number of rows, also of those that the filter hides.
    pub fn row_total(&self) -> usize {
        self.rows.iter().filter(|row| !row.is_gone()).count()
    }

    pub fn has_changes(&self) -> bool {
        self.rows.iter().any(EditRow::is_changed)
    }

    /// The number of changed rows.
    pub fn change_count(&self) -> usize {
        self.rows.iter().filter(|row| row.is_changed()).count()
    }

    /// The SQL that writes the edits. Deletes come first and inserts last, so that a
    /// deleted key can be used again. Fails if a value cannot be saved.
    ///
    /// For a value of Redis, these are the commands to show. [`Self::key_edit`] is what saves it.
    pub fn statements(&self) -> Result<Vec<String>, String> {
        if self.is_outdated && self.change_count() > 0 {
            return Err(tr!("These rows are out of date. Reload them first.").into());
        }
        if let Some(problem) = self.misfit() {
            return Err(problem);
        }
        let target = match &self.target {
            Some(Destination::Table(target)) => target,
            Some(Destination::Key(..)) => return self.key_edit().map_or_else(|| Ok(Vec::new()), |edit| edit.to_text()),
            Some(Destination::File) | None => return Ok(Vec::new()),
        };
        let key = |row: &EditRow| self.key_of(target.engine, row);
        let cells = |row: &EditRow| -> Result<Vec<(String, NewValue)>, String> {
            let cells = self.info.iter().zip(row.values.iter().zip(&row.edits)).enumerate();
            let cells = cells.filter_map(|(index, (info, (value, edit)))| {
                let info = info.as_ref()?;
                let old = self.loaded_value(row, index);
                let value = match edit {
                    Edit::None => return None,
                    Edit::Value => edit::new_value(target.engine, &self.result.columns[index], old, value),
                    Edit::Default => NewValue::Default(info.default.clone()),
                    Edit::Sql => {
                        let sql = NewValue::sql(target.engine, &info.name, &value.display().unwrap_or_default());
                        return Some(sql.map(|sql| (info.name.clone(), sql)));
                    }
                };
                Some(Ok((info.name.clone(), value)))
            });
            cells.collect()
        };
        let sets_identity = |row: &EditRow| {
            let cells = &mut self.info.iter().flatten().zip(&row.edits);
            cells.any(|(info, edit)| info.identity && matches!(edit, Edit::Value | Edit::Sql))
        };
        let (mut deletes, mut updates, mut inserts) = (Vec::new(), Vec::new(), Vec::new());
        for row in self.rows.iter().filter(|row| row.is_changed()) {
            match key(row) {
                Some(key) if row.deleted => deletes.push(RowChange::Delete { key }),
                Some(key) => updates.push(RowChange::Update { key, set: cells(row)? }),
                None => {
                    let mut values = cells(row)?;
                    if values.is_empty() && target.engine == Engine::Oracle {
                        // There, an empty row has to name a column.
                        let first = self.info.iter().flatten().next();
                        values.extend(first.map(|info| (info.name.clone(), NewValue::Default(None))));
                    }
                    inserts.push(RowChange::Insert { values, sets_identity: sets_identity(row) });
                }
            }
        }
        Ok(deletes.into_iter().chain(updates).chain(inserts).map(|change| change.to_sql(target)).collect())
    }

    /// The cells that the edits write over. Without a primary key, a row that has changed cannot be found again.
    pub fn loaded_cells(&self) -> Option<LoadedCells> {
        let Some(Destination::Table(target)) = &self.target else { return None };
        let exact = |column: usize, old: &Value, value: &Value| {
            edit::exact(target.engine, &self.result.columns[column], Some(old), value)
        };
        let rows = self.rows.iter().enumerate().filter(|(_, row)| row.is_changed() && !row.deleted);
        let rows = rows.filter_map(|(index, row)| {
            let key = self.key_of(target.engine, row).filter(RowKey::is_primary)?;
            let cells = row.edits.iter().enumerate().filter(|(_, edit)| **edit != Edit::None);
            let cells = cells.filter_map(|(column, edit)| {
                let value = self.loaded_value(row, column)?;
                Some(LoadedCell {
                    place: (index, column),
                    name: self.info[column].as_ref()?.name.clone(),
                    column: self.result.columns[column].clone(),
                    value: value.clone(),
                    new: (*edit == Edit::Value).then(|| exact(column, value, &row.values[column])),
                })
            });
            Some(LoadedRow { key, cells: cells.collect() })
        });
        Some(LoadedCells { target: target.clone(), rows: rows.collect() })
    }

    /// The primary key of a row, and the edit of one of its cells. The place is one of [`Self::loaded_cells`].
    pub fn edited(&self, (row, column): (usize, usize)) -> (Vec<(usize, &Value)>, Edit, &Value) {
        let row = &self.rows[row];
        let key = (0..self.info.len()).filter(|column| self.is_key(*column));
        let key = key.filter_map(|column| Some((column, self.loaded_value(row, column)?)));
        (key.collect(), row.edits[column], &row.values[column])
    }

    /// Goes on from the values that these cells have in the database now. The edits of the user stay or go away. The
    /// cells have to be of this [page](Self::page).
    pub fn settle(&mut self, cells: &[OutdatedCell], keeps_edits: bool) {
        for OutdatedCell { place: (index, column), now } in cells {
            let Some(loaded) = self.rows[*index].loaded else { continue };
            self.result.rows[loaded][*column] = now.clone();
            self.rows.reload(*index, *column, now);
            if !keeps_edits {
                let row = self.rows.change(*index);
                (row.edits[*column], row.values[*column]) = (Edit::None, now.clone());
            }
        }
    }

    fn is_of_file(&self) -> bool {
        self.target == Some(Destination::File)
    }

    pub fn has_file_changes(&self) -> bool {
        self.is_of_file() && self.has_changes()
    }

    /// The rows for their file, in the order that they have there.
    pub fn file_rows(&self) -> Vec<CsvRow> {
        let kept = self.rows.iter().filter(|row| !row.deleted);
        let rows = kept.map(|row| {
            let cells = row.values.iter().zip(&row.edits);
            let cells = cells.map(|(value, edit)| (*edit != Edit::None).then(|| value.display().unwrap_or_default()));
            // Most rows are as they were.
            let cells = if row.is_changed() { cells.collect() } else { Vec::new() };
            CsvRow { loaded: row.loaded, cells }
        });
        rows.collect()
    }

    /// The edits of a value of Redis.
    pub fn key_edit(&self) -> Option<KeyEdit> {
        let Some(Destination::Key(key, kind)) = &self.target else { return None };
        let changes = self.rows.iter().filter(|row| row.is_changed()).map(|row| KeyChange {
            old: row.loaded.map(|loaded| self.result.rows[loaded].clone()),
            new: (!row.deleted).then(|| row.values.clone()),
        });
        Some(KeyEdit { key: key.clone(), kind: *kind, changes: changes.collect() })
    }

    fn misfit(&self) -> Option<String> {
        let engine = match self.target.as_ref()? {
            // It is the only server with types that stores something else in place of a value that does not fit.
            Destination::Table(target) if target.engine == Engine::ClickHouse || !target.engine.is_relational() => {
                target.engine
            }
            Destination::Key(..) => Engine::Redis,
            Destination::Table(_) | Destination::File => return None,
        };
        self.rows.iter().filter(|row| !row.deleted).find_map(|row| {
            let mut cells =
                self.result.columns.iter().enumerate().filter(|(index, _)| row.edits[*index] == Edit::Value);
            cells.find_map(|(index, column)| {
                edit::misfit(engine, column, self.loaded_value(row, index), &row.values[index])
            })
        })
    }
}

/// Whether the text has this part in small letters somewhere, in letters of any size. This runs for each cell, so a
/// usual search makes no copies.
fn has_part(text: &str, part: &str) -> bool {
    if !part.is_ascii() {
        return text.to_lowercase().contains(part);
    }
    part.is_empty() || text.as_bytes().windows(part.len()).any(|place| place.eq_ignore_ascii_case(part.as_bytes()))
}

fn compare(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Null, Value::Null) => Ordering::Equal,
        (Value::Null, _) => Ordering::Less,
        (_, Value::Null) => Ordering::Greater,
        (Value::Number(a), Value::Number(b)) => compare_numbers(a, b),
        // A sort needs one order for all of them, and by their letters numbers have another one.
        (Value::Number(_), _) => Ordering::Less,
        (_, Value::Number(_)) => Ordering::Greater,
        _ => a.display().cmp(&b.display()),
    }
}
