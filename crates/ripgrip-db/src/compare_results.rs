//! Compares two results of queries, as far as their rows are loaded.
//!
//! Nothing is read again, so a result from before a change can be compared with one from after it.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::{
    ColumnInfo, Engine, ResultSet, Value,
    compare_rows::{Reading, RowDifference, RowDifferences, key_of},
    copy_result::family,
};

/// The positions of both results in arrays.
const FIRST: usize = 0;
const SECOND: usize = 1;

/// A result, and what the app knows about it.
#[derive(Debug, Clone)]
pub struct LoadedRows {
    pub engine: Engine,
    pub result: ResultSet,
    /// Positions of the columns with the primary key of the table. Empty if there is none.
    pub primary_key: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct ResultComparison {
    sides: [LoadedRows; 2],
    /// The positions in both results of the columns with the same name, in the order of the first one.
    columns: Vec<[usize; 2]>,
    readings: Vec<Reading>,
    /// Positions in `columns` of those that tell which rows belong together. Without any, the first row
    /// belongs to the first one, and so on.
    pub key: Vec<usize>,
}

impl ResultComparison {
    /// `None` if the results have no column with the same name.
    pub fn new(sides: [LoadedRows; 2]) -> Option<Self> {
        let [first, second] = sides.each_ref().map(|side| &side.result.columns);
        let mut free: Vec<usize> = (0..second.len()).collect();
        let columns = first.iter().enumerate().filter_map(|(index, column)| {
            let place = free.iter().position(|other| second[*other].name.eq_ignore_ascii_case(&column.name))?;
            Some([index, free.remove(place)])
        });
        let columns: Vec<_> = columns.collect();
        let family = |side: usize, index: usize| {
            let LoadedRows { engine, result, .. } = &sides[side];
            family(*engine, &result.columns[index], result.rows.iter().map(|row| &row[index]))
        };
        let reading = |[first, second]: &[usize; 2]| Reading::of([family(FIRST, *first), family(SECOND, *second)]);
        let readings = columns.iter().map(reading).collect();
        let mut comparison = Self { sides, columns, readings, key: Vec::new() };
        comparison.key = comparison.choose_key();
        (!comparison.columns.is_empty()).then_some(comparison)
    }

    fn choose_key(&self) -> Vec<usize> {
        let has_key = |side: usize, index: usize| self.sides[side].primary_key.contains(&self.columns[index][side]);
        let all = 0..self.columns.len();
        let primary: Vec<usize> =
            all.clone().filter(|&index| has_key(FIRST, index) && has_key(SECOND, index)).collect();
        if !primary.is_empty() && self.sides.iter().all(|side| side.primary_key.len() == primary.len()) {
            return primary;
        }
        // The only rows of two results, such as two totals, belong together whatever is in them.
        if self.sides.iter().all(|side| side.result.rows.len() < 2) {
            return Vec::new();
        }
        let mut keys = all.flat_map(|last| [vec![last], (0..=last).collect()]);
        keys.find(|key| self.is_unique(key)).unwrap_or_default()
    }

    fn is_unique(&self, key: &[usize]) -> bool {
        [FIRST, SECOND].into_iter().all(|side| {
            let mut seen = HashSet::new();
            self.sides[side].result.rows.iter().all(|row| seen.insert(self.key_of(side, key, row)))
        })
    }

    fn key_of(&self, side: usize, key: &[usize], row: &[Value]) -> Vec<u8> {
        key_of(key.iter().map(|&index| (self.readings[index], &row[self.columns[index][side]])))
    }

    /// Whether several rows have the same key. Those belong together in their order.
    pub fn is_ambiguous(&self) -> bool {
        !self.key.is_empty() && !self.is_unique(&self.key)
    }

    pub fn results(&self) -> [&ResultSet; 2] {
        self.sides.each_ref().map(|side| &side.result)
    }

    /// The columns that are compared, as in the first result. Those of the key are marked as the primary key.
    pub fn columns(&self) -> Vec<ColumnInfo> {
        let columns = self.columns.iter().enumerate().map(|(index, [first, _])| {
            let column = &self.sides[FIRST].result.columns[*first];
            ColumnInfo {
                name: column.name.clone(),
                type_name: column.type_name.clone(),
                primary_key: self.key.contains(&index),
                ..ColumnInfo::default()
            }
        });
        columns.collect()
    }

    /// Columns that only one of the results has.
    pub fn left_out(&self) -> Vec<&str> {
        let names = [FIRST, SECOND].into_iter().flat_map(|side| {
            let columns = self.sides[side].result.columns.iter().enumerate();
            let left = columns.filter(move |(index, _)| !self.columns.iter().any(|pair| pair[side] == *index));
            left.map(|(_, column)| column.name.as_str())
        });
        names.collect()
    }

    /// The changes that make the first result like the second one. `with_same` also returns the rows that
    /// have none.
    pub fn compare(&self, with_same: bool) -> RowDifferences {
        let [first, second] = self.results().map(|result| &result.rows);
        let cells = |side: usize, row: &[Value]| -> Vec<Value> {
            self.columns.iter().map(|pair| row[pair[side]].clone()).collect()
        };
        let mut free: HashMap<Vec<u8>, VecDeque<usize>> = HashMap::new();
        for (index, row) in second.iter().enumerate() {
            free.entry(self.key_of(SECOND, &self.key, row)).or_default().push_back(index);
        }
        let columns = self.columns.iter().map(|[index, _]| self.sides[FIRST].result.columns[*index].clone());
        let mut found = RowDifferences { columns: columns.collect(), ..RowDifferences::default() };
        // The rows keep the order of the first result. New ones come after the row that they follow in the
        // second one.
        let mut placed: Vec<((Option<usize>, usize), RowDifference)> = Vec::new();
        let mut partners = vec![None; second.len()];
        for (place, row) in first.iter().enumerate() {
            let partner = free.get_mut(&self.key_of(FIRST, &self.key, row)).and_then(VecDeque::pop_front);
            let difference = match partner {
                None => {
                    found.extra += 1;
                    RowDifference::Extra(cells(FIRST, row))
                }
                Some(partner) => {
                    partners[partner] = Some(place);
                    let changes = self.changes(row, &second[partner]);
                    let count = if changes.is_empty() { &mut found.same } else { &mut found.changed };
                    *count += 1;
                    if changes.is_empty() && !with_same {
                        continue;
                    }
                    RowDifference::Changed { row: cells(FIRST, row), changes }
                }
            };
            placed.push(((Some(place), 0), difference));
        }
        let mut before = None;
        for (index, (row, partner)) in second.iter().zip(partners).enumerate() {
            if partner.is_some() {
                before = partner;
                continue;
            }
            found.missing += 1;
            placed.push(((before, index + 1), RowDifference::Missing(cells(SECOND, row))));
        }
        placed.sort_by_key(|(place, _)| *place);
        found.rows = placed.into_iter().map(|(_, difference)| difference).collect();
        found
    }

    fn changes(&self, first: &[Value], second: &[Value]) -> Vec<(usize, Value)> {
        let pairs = self.columns.iter().zip(&self.readings).enumerate();
        let changes = pairs.filter_map(|(index, ([a, b], reading))| {
            let (old, new) = (&first[*a], &second[*b]);
            (!reading.is_same(old, new)).then(|| (index, new.clone()))
        });
        changes.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Column, ValueKind};

    /// A result with these columns and rows. A `*` is at the names of the primary key.
    fn rows(columns: &str, rows: &[&str]) -> LoadedRows {
        let names: Vec<&str> = columns.split(' ').collect();
        let primary_key = (0..names.len()).filter(|&index| names[index].starts_with('*')).collect();
        let column = |name: &&str| Column {
            name: name.trim_start_matches('*').into(),
            type_name: String::new(),
            kind: ValueKind::Other,
            origin: None,
        };
        let value = |text: &str| match text.parse::<f64>() {
            Ok(_) => Value::Number(text.into()),
            Err(_) => Value::Text(text.into()),
        };
        let rows = rows.iter().map(|row| row.split(' ').map(value).collect()).collect();
        let result = ResultSet { columns: names.iter().map(column).collect(), rows, ..ResultSet::default() };
        LoadedRows { engine: Engine::Sqlite, result, primary_key }
    }

    #[test]
    fn the_key_is_what_tells_the_rows_of_both_results_apart() {
        let key = |first: LoadedRows, second: LoadedRows| {
            let comparison = ResultComparison::new([first, second]).unwrap();
            let columns = comparison.columns().into_iter().filter(|column| column.primary_key);
            columns.map(|column| column.name).collect::<Vec<_>>()
        };
        let primary = rows("name *id", &["Ada 1", "Ben 2"]);
        assert_eq!(key(primary.clone(), rows("*id name", &["1 Ada", "2 Eve"])), ["id"]);
        assert_eq!(key(primary, rows("name id", &["Ada 1", "Ben 2"])), ["name"]);
        assert_eq!(key(rows("name id", &["Ada 1", "Ben 2"]), rows("name id", &["Ada 1", "Ada 2"])), ["id"]);
        let sales = rows("city year sold", &["Lyon 1 5", "Lyon 2 5", "Oslo 1 5"]);
        assert_eq!(key(sales.clone(), sales), ["city", "year"]);
        assert_eq!(key(rows("name", &["Ada", "Ada"]), rows("name", &["Ada", "Ben"])), [""; 0]);
        assert_eq!(key(rows("total", &["5"]), rows("total", &["6"])), [""; 0]);
    }

    #[test]
    fn columns_belong_together_by_name_and_rows_stay_in_their_order() {
        let first = rows("*id price note", &["3 1.0 x", "1 2 x", "2 5 x"]);
        let second = rows("Price *id size", &["9 4 L", "1 3 L", "7 5 L", "2.50 1 L"]);
        let comparison = ResultComparison::new([first, second]).unwrap();
        assert_eq!(comparison.left_out(), ["note", "size"]);
        let number = |text: &str| Value::Number(text.into());
        let found = comparison.compare(false);
        assert_eq!(
            found.rows,
            [
                RowDifference::Missing(vec![number("4"), number("9")]),
                RowDifference::Missing(vec![number("5"), number("7")]),
                RowDifference::Changed { row: vec![number("1"), number("2")], changes: vec![(1, number("2.50"))] },
                RowDifference::Extra(vec![number("2"), number("5")]),
            ]
        );
        assert_eq!((found.changed, found.extra, found.missing, found.same), (1, 1, 2, 1));
    }
}
