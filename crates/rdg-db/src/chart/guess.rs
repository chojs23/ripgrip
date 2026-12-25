//! Chooses the chart that the user sees first.

use std::collections::HashSet;

use super::{Combine, Group, Kind, Options, Role, Sheet, distinct, number_of, time, time_of};
use crate::{Value, ValueKind};

/// A chart with more columns than this says nothing at first sight.
const MAX_VALUES: usize = 3;
/// A column with more names than this does not divide the rows into groups.
const MAX_GROUPS: usize = 12;
/// One bar for each row is fine up to here.
const FEW_ROWS: usize = 50;
/// How many times as large the values of one column may be, before those of another look flat.
const MAX_RATIO: f64 = 10.;

impl Sheet<'_> {
    pub fn guess(&self) -> Options {
        let with = |role: Role| (0..self.columns.len()).filter(move |column| self.roles[*column] == role);
        let mut numbers: Vec<usize> = with(Role::Number).filter(|column| !self.is_key(*column)).collect();
        // Numbers in texts can be anything, so they are only the second choice.
        if numbers.iter().any(|column| !self.is_text(*column)) {
            numbers.retain(|column| !self.is_text(*column));
        }
        let key = with(Role::Number).find(|column| self.is_key(*column));
        let mut names = with(Role::Name);
        let is_short = |column: &usize| !matches!(self.columns[*column].kind, ValueKind::Json | ValueKind::Binary);
        let name = names.clone().find(is_short).or_else(|| names.next());

        let mut options = Options {
            kind: Kind::Bars,
            x: with(Role::Time).next().or(name),
            group: Group::Exact,
            y: Vec::new(),
            combine: Combine::Sum,
            split: None,
            separate: false,
        };
        match (options.x, &numbers[..]) {
            (Some(_), numbers) => options.y = numbers.to_vec(),
            // A year with its total is a line, and two measurements are points.
            (None, [x, y, ..]) => {
                (options.x, options.y) = (Some(*x), numbers[1..].to_vec());
                let values: Vec<f64> = self.values(*x).collect();
                let is_sorted = values.is_sorted_by(|a, b| a < b) || values.is_sorted_by(|a, b| a > b);
                options.kind = if is_sorted { Kind::Line } else { Kind::Points };
                if !is_sorted {
                    options.y = vec![*y];
                }
            }
            (None, [y]) if key.is_some() && self.rows.len() <= FEW_ROWS => (options.x, options.y) = (key, vec![*y]),
            (None, [only]) => (options.x, options.group) = (Some(*only), Group::Ranges),
            (None, []) => options.x = key,
        }
        // A table has many columns. Those of a report are all there for a reason.
        if options.y.len() > MAX_VALUES {
            options.y.truncate(1);
        }

        let Some(x) = options.x else { return options };
        let places = distinct(self.rows.iter().map(|row| &row[x]));
        if self.roles[x] == Role::Time && places > 1 {
            options.kind = Kind::Line;
            if options.y.is_empty() {
                options.group = self.fitting_group(x);
            }
        }
        if places < self.rows.len() && options.kind != Kind::Points {
            options.split = with(Role::Name).find(|column| *column != x && self.divides(x, *column));
            if options.split.is_some() {
                options.y.truncate(1);
            }
        }
        options.separate = self.differ_in_size(&options.y);
        options
    }

    /// Adding up the numbers of rows makes no sense.
    fn is_key(&self, column: usize) -> bool {
        let name = &self.columns[column].name;
        name.eq_ignore_ascii_case("id") || ["_id", "_ID", "Id", "ID"].iter().any(|end| name.ends_with(end))
    }

    fn is_text(&self, column: usize) -> bool {
        self.rows.iter().any(|row| matches!(row[column], Value::Text(_)))
    }

    fn values(&self, column: usize) -> impl Iterator<Item = f64> {
        self.rows.iter().filter_map(move |row| number_of(&row[column]))
    }

    /// Whether the result has a row for each place and name, such as the sales of every shop
    /// on every day.
    fn divides(&self, x: usize, column: usize) -> bool {
        let count = distinct(self.rows.iter().map(|row| &row[column]));
        let mut pairs: HashSet<(&Value, &Value)> = HashSet::new();
        (2..=MAX_GROUPS).contains(&count) && self.rows.iter().all(|row| pairs.insert((&row[x], &row[column])))
    }

    /// The shortest time that does not give too many places.
    fn fitting_group(&self, x: usize) -> Group {
        let times: Vec<f64> = self.rows.iter().filter_map(|row| time_of(&row[x])).collect();
        let low = times.iter().copied().fold(f64::INFINITY, f64::min);
        let high = times.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let groups = [Group::Hour, Group::Day, Group::Week, Group::Month];
        let fits = |group: &Group| (time::next(low, *group) - time::start(low, *group)) * 60. >= high - low;
        groups.into_iter().find(fits).unwrap_or(Group::Year)
    }

    fn differ_in_size(&self, columns: &[usize]) -> bool {
        let sizes = columns.iter().map(|column| self.values(*column).map(f64::abs).fold(0., f64::max));
        let sizes: Vec<f64> = sizes.filter(|size| *size > 0.).collect();
        let smallest = sizes.iter().copied().fold(f64::INFINITY, f64::min);
        sizes.iter().any(|size| *size > smallest * MAX_RATIO)
    }
}
