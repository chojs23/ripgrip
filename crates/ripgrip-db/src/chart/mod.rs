//! Turns rows into what a chart draws.
//!
//! Every column can give the places along the chart, and those with numbers can give the
//! values. Rows at the same place are put together, as `GROUP BY` would do. That way a chart
//! works for the rows of a table too, and not only for the results of a report.

mod guess;
mod places;
pub(crate) mod scale;
pub mod time;

use std::collections::{HashMap, HashSet};

use crate::{Column, Value, ValueKind, value::is_plain_number};
use places::Places;

pub use scale::{Axis, number_label};

/// More colours than this are hard to tell apart.
pub const MAX_SERIES: usize = 8;
/// Points of all series lie next to each other, and only the first three colours differ enough
/// from all the others for people who see fewer colours.
const MAX_POINT_SERIES: usize = 3;
/// More bars than this next to each other are thinner than a pixel.
const MAX_BARS: usize = 600;
/// Sums of such numbers, and the distance between two of them, may not fit into a number any more.
const TOO_LARGE: f64 = 1e300;
/// Longer names do not fit next to a bar.
const NAME_LENGTH: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Bars,
    Line,
    Points,
}

/// How rows get to the same place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    /// They have the same value.
    Exact,
    /// For numbers, which makes a histogram.
    Ranges,
    Hour,
    Day,
    Week,
    Month,
    Year,
}

impl Group {
    pub fn all_for(role: Role) -> &'static [Self] {
        use Group::*;
        match role {
            Role::Number => &[Exact, Ranges],
            Role::Time => &[Exact, Hour, Day, Week, Month, Year],
            Role::Name => &[Exact],
        }
    }
}

/// What becomes of the values at the same place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Combine {
    Sum,
    Average,
    Count,
    Smallest,
    Largest,
}

impl Combine {
    pub const ALL: [Self; 5] = [Self::Sum, Self::Average, Self::Count, Self::Smallest, Self::Largest];

    pub fn label(self) -> &'static str {
        match self {
            Combine::Sum => "Sum",
            Combine::Average => "Average",
            Combine::Count => "Count",
            Combine::Smallest => "Smallest",
            Combine::Largest => "Largest",
        }
    }
}

/// What the values of a column are good for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Number,
    Time,
    Name,
}

impl Role {
    fn of(column: &Column, index: usize, rows: &[&[Value]]) -> Self {
        let mut values = rows.iter().map(|row| &row[index]).filter(|value| **value != Value::Null).peekable();
        match column.kind {
            ValueKind::Number => return Role::Number,
            ValueKind::Bool => return Role::Name,
            // MySQL can have dates such as `0000-00-00` among the others.
            ValueKind::DateTime if values.any(|value| time_of(value).is_some()) => return Role::Time,
            _ if values.peek().is_none() => return Role::Name,
            _ => {}
        }
        // SQLite has no types for dates, and many functions of SQL make a text out of one. Redis and
        // imported files have texts for everything.
        let mut role = None;
        for value in values {
            let found = match value {
                Value::Number(_) => Role::Number,
                Value::Text(text) if is_amount(text) => Role::Number,
                _ if time_of(value).is_some() => Role::Time,
                _ => Role::Name,
            };
            if *role.get_or_insert(found) != found {
                return Role::Name;
            }
        }
        role.unwrap_or(Role::Name)
    }
}

fn number_of(value: &Value) -> Option<f64> {
    let (Value::Number(text) | Value::Text(text)) = value else { return None };
    text.parse().ok().filter(|number: &f64| number.abs() < TOO_LARGE)
}

/// Whether a text is a number to count with, and not a code such as `00420`.
fn is_amount(text: &str) -> bool {
    let digits = text.trim_start_matches('-').as_bytes();
    is_plain_number(text) && text.len() <= 15 && !matches!(digits, [b'0', b'0'..=b'9', ..])
}

fn time_of(value: &Value) -> Option<f64> {
    let Value::Text(text) = value else { return None };
    time::parse(text)
}

/// Which chart to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub kind: Kind,
    /// The column with the places, or `None` for the numbers of the rows.
    pub x: Option<usize>,
    pub group: Group,
    /// The columns with the values. Without any, the rows are counted.
    pub y: Vec<usize>,
    pub combine: Combine,
    /// A column whose values get a series each.
    pub split: Option<usize>,
    /// Every column gets its own chart. Values of different sizes cannot share one.
    pub separate: bool,
}

/// The colours that groups have. They stay the same while a filter hides other groups.
#[derive(Debug, Default)]
pub struct Colors(Vec<String>);

impl Colors {
    fn give(&mut self, names: &[String]) -> Vec<usize> {
        for name in names {
            if !self.0.contains(name) {
                match self.0.iter_mut().find(|holder| !names.contains(holder)) {
                    Some(free) => *free = name.clone(),
                    None => self.0.push(name.clone()),
                }
            }
        }
        names.iter().filter_map(|name| self.0.iter().position(|holder| holder == name)).collect()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chart {
    /// Numbers and times have a distance from each other, and names have none.
    pub role: Role,
    pub places: Vec<Place>,
    pub panels: Vec<Panel>,
    /// How many rows have no place.
    pub left_out: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub at: f64,
    pub label: String,
}

/// The words in a chart. They depend on the language of the user.
pub struct Words<'a> {
    /// Names a series that counts the rows.
    pub rows: &'a str,
    /// Names the groups that are too many to have their own series.
    pub others: &'a str,
    pub title: &'a dyn Fn(&Title) -> String,
}

/// What a panel is about.
#[derive(Debug, Clone, PartialEq)]
pub struct Title<'a> {
    /// The columns, or the word for the number of rows.
    pub what: String,
    /// Set if several rows are put together.
    pub combine: Option<Combine>,
    /// `None` for the number of the row.
    pub x: Option<&'a str>,
    pub group: Group,
    pub split: Option<&'a str>,
}

/// Series that share their axes.
#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub title: String,
    pub series: Vec<Series>,
}

impl Panel {
    /// The smallest and the largest value.
    pub fn range(&self) -> (f64, f64) {
        let values = self.series.iter().flat_map(|series| series.values.iter().flatten());
        values.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| (low.min(*value), high.max(*value)))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub name: String,
    /// `None` for the groups that are too many to have their own.
    pub color: Option<usize>,
    /// One for each place.
    pub values: Vec<Option<f64>>,
}

/// The rows that a chart can use.
pub struct Sheet<'a> {
    columns: &'a [Column],
    rows: Vec<&'a [Value]>,
    pub roles: Vec<Role>,
}

/// The values at one place.
#[derive(Clone, Copy)]
struct Cell {
    count: usize,
    sum: f64,
    smallest: f64,
    largest: f64,
}

impl Cell {
    const EMPTY: Self = Self { count: 0, sum: 0., smallest: f64::INFINITY, largest: f64::NEG_INFINITY };

    fn add(&mut self, value: f64) {
        self.count += 1;
        self.sum += value;
        self.smallest = self.smallest.min(value);
        self.largest = self.largest.max(value);
    }

    fn get(&self, combine: Combine) -> Option<f64> {
        (self.count > 0).then_some(match combine {
            Combine::Sum => self.sum,
            Combine::Average => self.sum / self.count as f64,
            Combine::Count => self.count as f64,
            Combine::Smallest => self.smallest,
            Combine::Largest => self.largest,
        })
    }
}

impl<'a> Sheet<'a> {
    pub fn new(columns: &'a [Column], rows: Vec<&'a [Value]>) -> Self {
        let roles = columns.iter().enumerate().map(|(index, column)| Role::of(column, index, &rows)).collect();
        Self { columns, rows, roles }
    }

    /// The role of the column with the places. The numbers of the rows are numbers.
    pub fn role_of(&self, column: Option<usize>) -> Role {
        column.map_or(Role::Number, |column| self.roles[column])
    }

    /// `Err` says why there is nothing to see.
    pub fn draw(&self, options: &Options, colors: &mut Colors, words: &Words) -> Result<Chart, String> {
        if self.rows.is_empty() {
            return Err("There are no rows to draw".into());
        }
        let role = self.role_of(options.x);
        let is_points = options.kind == Kind::Points;
        if is_points && role == Role::Name {
            return Err("Points need numbers or times for X".into());
        }
        if is_points && options.y.is_empty() {
            return Err("Points need a column with numbers for Y".into());
        }
        let is_grouped = !is_points && Group::all_for(role).contains(&options.group);
        let group = if is_grouped { options.group } else { Group::Exact };

        // Where each row goes.
        let step = self.range_step(options.x).filter(|_| group == Group::Ranges);
        let mut places = Places::new(role, group, step, is_points);
        let place = |(index, row): (usize, &&'a [Value])| match options.x {
            Some(column) => places.of_value(index, &row[column]),
            None => Some(places.of_number((index + 1) as f64, index, || (index + 1).to_string())),
        };
        let of_rows: Vec<Option<usize>> = self.rows.iter().enumerate().map(place).collect();
        // Nothing adds up to zero, but it has no average.
        let combine = match options.y[..] {
            [] => Combine::Count,
            // Every point has a single value.
            _ if is_points => Combine::Sum,
            _ => options.combine,
        };
        let is_filled = group != Group::Exact && matches!(combine, Combine::Sum | Combine::Count);
        if is_filled {
            places.fill_gaps();
        }
        let mut places = places.found;
        if role == Role::Time && group == Group::Exact {
            places::shorten_times(&mut places);
        }

        // What each row adds to.
        let most = if is_points { MAX_POINT_SERIES } else { MAX_SERIES };
        let (groups, of_group) = self.groups(options, most, colors, words.others);
        let measures: Vec<Option<usize>> = match &options.y[..] {
            [] => vec![None],
            columns => columns.iter().take(MAX_SERIES).copied().map(Some).collect(),
        };
        let index =
            |measure: usize, group: usize, place: usize| (measure * groups.len() + group) * places.len() + place;
        let mut cells = vec![Cell::EMPTY; measures.len() * groups.len() * places.len()];
        for ((row, place), group) in self.rows.iter().zip(&of_rows).zip(of_group) {
            let Some(place) = *place else { continue };
            for (measure, column) in measures.iter().enumerate() {
                if let Some(value) = column.map_or(Some(1.), |column| number_of(&row[column])) {
                    cells[index(measure, group, place)].add(value);
                }
            }
        }
        if cells.iter().all(|cell| cell.count == 0) {
            return Err("There are no numbers to draw".into());
        }

        // The order of the places. Rows that a query has sorted stay as they are.
        let is_combined = !is_points && cells.iter().any(|cell| cell.count > 1);
        let value = |measure: usize, group: usize, place: usize| {
            let value = cells[index(measure, group, place)].get(combine);
            value.or(is_filled.then_some(0.))
        };
        let mut order: Vec<usize> = (0..places.len()).collect();
        if role != Role::Name {
            order.sort_by(|a, b| places[*a].at.total_cmp(&places[*b].at));
        } else if is_combined && options.kind == Kind::Bars {
            let size = |place: usize| (0..groups.len()).filter_map(|group| value(0, group, place)).sum::<f64>();
            let sizes: Vec<f64> = order.iter().map(|place| size(*place)).collect();
            order.sort_by(|a, b| sizes[*b].total_cmp(&sizes[*a]));
        }

        // One chart for all, or one for each column.
        let name = |measure: usize| measures[measure].map_or(words.rows, |column| &self.columns[column].name);
        let series = |measure: usize, group: usize| {
            let (group_name, color) = &groups[group];
            let color = if options.split.is_some() { *color } else { Some(measure) };
            let name = if options.split.is_some() { group_name.clone() } else { name(measure).to_owned() };
            Series { name, color, values: order.iter().map(|place| value(measure, group, *place)).collect() }
        };
        let name_of = |column: usize| self.columns[column].name.as_str();
        let title = |what: String| {
            let is_told = !options.y.is_empty() && (is_combined || combine == Combine::Count);
            let combine = is_told.then_some(combine);
            (words.title)(&Title { what, combine, x: options.x.map(name_of), group, split: options.split.map(name_of) })
        };
        let is_separate = measures.len() > 1
            && (options.separate || options.split.is_some() || is_points && measures.len() > MAX_POINT_SERIES);
        let panels: Vec<Panel> = match is_separate {
            true => (0..measures.len())
                .map(|measure| Panel {
                    title: title(name(measure).to_owned()),
                    series: (0..groups.len()).map(|group| series(measure, group)).collect(),
                })
                .collect(),
            false => {
                let names: Vec<&str> = (0..measures.len()).map(name).collect();
                let all = (0..measures.len()).flat_map(|measure| (0..groups.len()).map(move |group| (measure, group)));
                let series = all.map(|(measure, group)| series(measure, group)).collect();
                vec![Panel { title: title(names.join(", ")), series }]
            }
        };

        let bars = places.len() * panels.iter().map(|panel| panel.series.len()).max().unwrap_or(0);
        if options.kind == Kind::Bars && role != Role::Name && bars > MAX_BARS {
            let bars = number_label(bars as f64);
            return Err(format!("{bars} bars are too many to tell apart. Draw a line, or put more rows together"));
        }
        let left_out = of_rows.iter().filter(|place| place.is_none()).count();
        let places = order.iter().map(|place| places[*place].clone()).collect();
        Ok(Chart { role, places, panels, left_out })
    }

    /// How wide the ranges of a histogram are.
    fn range_step(&self, x: Option<usize>) -> Option<f64> {
        let values: Vec<f64> = match x {
            Some(column) => self.rows.iter().filter_map(|row| number_of(&row[column])).collect(),
            None => (1..=self.rows.len()).map(|row| row as f64).collect(),
        };
        let low = values.iter().copied().reduce(f64::min)?;
        let high = values.iter().copied().reduce(f64::max)?;
        if !(high - low).is_normal() {
            return Some(1.);
        }
        // The rule of Sturges, but with a few more ranges.
        let count = ((values.len() as f64).log2().ceil() * 1.5).clamp(5., 30.);
        let step = scale::step_of((high - low) / count);
        let is_whole = values.iter().all(|value| value.fract() == 0.);
        Some(if is_whole { step.max(1.) } else { step })
    }

    /// The names of the groups with their colours, and the group of each row.
    fn groups(
        &self,
        options: &Options,
        most: usize,
        colors: &mut Colors,
        others: &str,
    ) -> (Vec<(String, Option<usize>)>, Vec<usize>) {
        let Some(column) = options.split else { return (vec![(String::new(), None)], vec![0; self.rows.len()]) };
        let mut sizes: HashMap<&Value, f64> = HashMap::new();
        for row in &self.rows {
            let size = match options.y.first() {
                Some(value) => number_of(&row[*value]).unwrap_or(0.).abs(),
                None => 1.,
            };
            *sizes.entry(&row[column]).or_default() += size;
        }
        let mut found: Vec<(&Value, f64)> = sizes.into_iter().collect();
        found.sort_by(|(a, a_size), (b, b_size)| b_size.total_cmp(a_size).then_with(|| a.display().cmp(&b.display())));
        let has_others = found.len() > most;
        if has_others {
            found.truncate(most - 1);
        }
        let names: Vec<String> = found.iter().map(|(value, _)| short_name(value)).collect();
        let given = colors.give(&names);
        let mut groups: Vec<(&Value, String, usize)> =
            found.into_iter().zip(names).zip(given).map(|(((value, _), name), color)| (value, name, color)).collect();
        groups.sort_by_key(|(_, _, color)| *color);
        let of_value: HashMap<&Value, usize> =
            groups.iter().enumerate().map(|(index, (value, ..))| (*value, index)).collect();
        let of_rows = self.rows.iter().map(|row| of_value.get(&row[column]).copied().unwrap_or(groups.len())).collect();
        let mut names: Vec<(String, Option<usize>)> =
            groups.into_iter().map(|(_, name, color)| (name, Some(color))).collect();
        if has_others {
            names.push((others.to_owned(), None));
        }
        (names, of_rows)
    }
}

fn short_name(value: &Value) -> String {
    let Some(text) = value.display() else { return "<null>".into() };
    if text.is_empty() {
        return "<empty>".into();
    }
    let mut letters = text.chars().map(|letter| if letter.is_control() { ' ' } else { letter });
    let mut name: String = letters.by_ref().take(NAME_LENGTH).collect();
    if letters.next().is_some() {
        name.push('…');
    }
    name
}

/// How many different values there are.
fn distinct<'a>(values: impl Iterator<Item = &'a Value>) -> usize {
    values.collect::<HashSet<_>>().len()
}
