//! What the values of a column are like: how many are missing, the smallest and the largest, how they are
//! spread, and which ones come up most.
//!
//! A server answers this for a table, see `Session::summarize`. For rows that are already here, [`Summary::of`]
//! comes to the same.

use std::{cmp::Ordering, collections::HashMap};

use crate::{
    Column, Engine, Value, ValueKind,
    chart::{scale, time},
    edit::literal,
    totals::Totals,
    value::is_plain_number,
};

/// Nobody has asked to read a huge table from start to end, so that takes another question.
pub const MOST_ROWS: u64 = 1_000_000;

/// With this many different values or fewer, a list says everything.
pub(crate) const MOST_VALUES: usize = 10;

const MOST_BARS: usize = 30;

/// A column of a table, and which of its rows count.
#[derive(Debug, Clone)]
pub struct Subject {
    pub schema: String,
    pub table: String,
    pub column: Column,
    /// As the user types it for `WHERE`.
    pub filter: String,
    /// Also the rows after the first [`MOST_ROWS`].
    pub reads_all: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary {
    pub rows: u64,
    pub nulls: u64,
    /// How many different values there are, without NULL.
    pub different: u64,
    pub details: Details,
    /// The values that come up most and in how many rows, if any comes up twice.
    pub top: Vec<(Value, u64)>,
    /// How numbers and times are spread. Empty if `top` has all of them.
    pub bars: Vec<Bar>,
    /// Only the first [`MOST_ROWS`] are in here.
    pub is_part: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Details {
    Numbers {
        min: Value,
        max: Value,
        average: Option<String>,
    },
    Times {
        min: Value,
        max: Value,
    },
    /// The number of letters in the shortest and the longest one, and how many have none at all.
    Texts {
        shortest: u64,
        longest: u64,
        empty: u64,
    },
    #[default]
    Other,
}

/// The rows from `low` up to `high`, which belongs to the next one if there is one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bar {
    pub low: String,
    pub high: String,
    pub count: u64,
}

impl Summary {
    /// For the loaded rows of a grid.
    pub fn of<'a>(column: &Column, values: impl Iterator<Item = &'a Value>) -> Self {
        let mut counts: HashMap<&Value, u64> = HashMap::new();
        values.for_each(|value| *counts.entry(value).or_default() += 1);
        let rows = counts.values().sum();
        let nulls = counts.remove(&Value::Null).unwrap_or_default();
        let details = Details::of(column, &counts);
        let mut summary = Self { rows, nulls, different: counts.len() as u64, details, ..Self::default() };
        if let Some(steps) = summary.steps() {
            let mut spread = vec![0; steps.count()];
            for (value, count) in &counts {
                if let Some(at) = place(value) {
                    spread[steps.position(at)] += count;
                }
            }
            summary.bars = steps.bars(&spread);
        }
        if summary.has_repeated() {
            let mut top: Vec<_> = counts.into_iter().collect();
            top.sort_by(|(a, a_count), (b, b_count)| b_count.cmp(a_count).then_with(|| order(a, b)));
            top.truncate(MOST_VALUES);
            summary.top = top.into_iter().map(|(value, count)| (value.clone(), count)).collect();
        }
        summary
    }

    pub fn values(&self) -> u64 {
        self.rows.saturating_sub(self.nulls)
    }

    pub fn has_repeated(&self) -> bool {
        self.different < self.values()
    }

    /// `None` if the list of the values is enough.
    pub(crate) fn steps(&self) -> Option<Steps> {
        (self.different > MOST_VALUES as u64).then(|| Steps::of(&self.details)).flatten()
    }
}

impl Details {
    fn of(column: &Column, counts: &HashMap<&Value, u64>) -> Self {
        let texts: Option<Vec<&str>> =
            counts.keys().map(|value| if let Value::Text(text) = value { Some(text.as_str()) } else { None }).collect();
        if let Some(texts) = texts.filter(|texts| !texts.is_empty()) {
            let times: Option<Vec<(f64, &str)>> =
                texts.iter().map(|text| time::parse(text).map(|at| (at, *text))).collect();
            let text = |found: Option<&(f64, &str)>| Value::Text(found.map_or("", |(_, text)| text).to_owned());
            return match times {
                Some(times) => Details::Times {
                    min: text(times.iter().min_by(|a, b| a.0.total_cmp(&b.0))),
                    max: text(times.iter().max_by(|a, b| a.0.total_cmp(&b.0))),
                },
                None if is_text(column) => {
                    let lengths = || texts.iter().map(|text| text.chars().count() as u64);
                    Details::Texts {
                        shortest: lengths().min().unwrap_or_default(),
                        longest: lengths().max().unwrap_or_default(),
                        empty: counts.get(&Value::Text(String::new())).copied().unwrap_or_default(),
                    }
                }
                None => Details::Other,
            };
        }
        if !counts.keys().all(|value| matches!(value, Value::Number(text) if is_plain_number(text))) {
            return Details::Other;
        }
        let every = counts.iter().flat_map(|(value, count)| std::iter::repeat_n(*value, *count as usize));
        match Totals::of(every).numbers {
            Some(numbers) => Details::Numbers {
                min: Value::Number(numbers.min),
                max: Value::Number(numbers.max),
                average: Some(short_average(&numbers.average)),
            },
            None => Details::Other,
        }
    }
}

/// The order in which a server puts two values.
fn order(a: &Value, b: &Value) -> Ordering {
    match (a, b, place(a), place(b)) {
        (Value::Number(_), Value::Number(_), Some(a), Some(b)) => a.total_cmp(&b),
        _ => a.display().cmp(&b.display()),
    }
}

/// Without a type, only the values tell.
pub(crate) fn is_text(column: &Column) -> bool {
    column.kind == ValueKind::Text || column.type_name.is_empty()
}

/// Where a value is on an axis.
fn place(value: &Value) -> Option<f64> {
    match value {
        Value::Number(text) if is_plain_number(text) => text.parse().ok(),
        Value::Text(text) => time::parse(text),
        _ => None,
    }
}

/// An average has more digits than anybody wants to see.
pub(crate) fn short_average(text: &str) -> String {
    let Some(number) = text.parse::<f64>().ok().filter(|number| (1e-9..1e15).contains(&number.abs())) else {
        return if text.parse() == Ok(0.) { "0".into() } else { text.to_owned() };
    };
    let digits = if number.abs() < 1. { 3 - number.abs().log10().floor() as i32 } else { 4 };
    let text = format!("{number:.*}", digits as usize);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The parts that the numbers or times of a column are counted in. All are equally wide, or a part of the
/// calendar.
#[derive(Debug)]
pub(crate) struct Steps {
    /// Where the parts start, and where the last one ends.
    edges: Vec<f64>,
    unit: Unit,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Unit {
    Number,
    /// With what the text has between the date and the time.
    Moment(char),
    Clock,
}

impl Steps {
    fn of(details: &Details) -> Option<Self> {
        let (Details::Numbers { min, max, .. } | Details::Times { min, max }) = details else { return None };
        let (low, high) = (place(min)?, place(max)?);
        // Numbers can be so close together or so far apart that nothing fits between them.
        if low >= high || !(high - low).is_normal() {
            return None;
        }
        let (edges, unit) = match min {
            Value::Text(text) => {
                let is_clock = text.as_bytes().get(4) != Some(&b'-');
                let separator = if text.as_bytes().get(10) == Some(&b'T') { 'T' } else { ' ' };
                // The next larger part of the calendar can be several times as long, so the marks around both ends
                // can be some way off.
                let rough = (high - low) / MOST_BARS as f64;
                let marks: Vec<f64> = time::ticks(low - 6. * rough.max(1.), high + 6. * rough.max(1.), rough)
                    .into_iter()
                    .map(|(at, _)| at)
                    .collect();
                let first = marks.iter().rposition(|at| *at <= low)?;
                let last = marks.iter().position(|at| *at > high)?;
                (marks[first..=last].to_vec(), if is_clock { Unit::Clock } else { Unit::Moment(separator) })
            }
            _ => {
                // Between two whole numbers next to each other there may be nothing to count.
                let is_whole = low.fract() == 0. && high.fract() == 0. && high - low >= MOST_VALUES as f64;
                let most = if is_whole { MOST_BARS.min((high - low) as usize) } else { MOST_BARS };
                let axis = scale::Axis::of_values(low, high, false, most);
                (axis.ticks.into_iter().map(|(at, _)| scale::rounded(at)).collect(), Unit::Number)
            }
        };
        (edges.len() > 2).then_some(Self { edges, unit })
    }

    fn count(&self) -> usize {
        self.edges.len() - 1
    }

    /// What separates two parts.
    fn inner(&self) -> &[f64] {
        &self.edges[1..self.edges.len() - 1]
    }

    fn position(&self, at: f64) -> usize {
        self.inner().partition_point(|edge| *edge <= at)
    }

    fn label(&self, at: f64) -> String {
        match self.unit {
            Unit::Number if at != 0. && !(1e-6..1e15).contains(&at.abs()) => format!("{at:e}"),
            Unit::Number => at.to_string(),
            Unit::Moment(_) => time::moment_label(at, false),
            Unit::Clock => time::moment_label(at, true),
        }
    }

    /// The same for a statement.
    fn literal(&self, engine: Engine, at: f64) -> String {
        let text = match (engine, self.unit) {
            (_, Unit::Number) => return self.label(at),
            (Engine::MongoDb, _) => {
                return format!("ISODate(\"{}Z\")", time::whole_label(at, 'T'));
            }
            // What it makes of a date depends on the language of the user, unless there is a time as well.
            (Engine::SqlServer, Unit::Moment(_)) => time::whole_label(at, 'T'),
            (Engine::Oracle, Unit::Moment(_)) => return format!("TIMESTAMP '{}'", time::whole_label(at, ' ')),
            // There, dates are texts, and compared as such.
            (Engine::Sqlite, Unit::Moment(separator)) => self.label(at).replace(' ', &separator.to_string()),
            _ => self.label(at),
        };
        literal(engine, &Value::Text(text))
    }

    /// Tells the position of a value, as SQL.
    pub fn case(&self, engine: Engine, value: &str) -> String {
        let parts = self.inner().iter().enumerate();
        let parts = parts.map(|(index, at)| format!(" WHEN {value} < {} THEN {index}", self.literal(engine, *at)));
        format!("CASE{} ELSE {} END", parts.collect::<String>(), self.count() - 1)
    }

    /// The same as an expression of MongoDB.
    pub fn switch(&self, value: &str) -> String {
        let parts = self.inner().iter().enumerate();
        let parts = parts.map(|(index, at)| {
            format!("{{case: {{$lt: [{value}, {}]}}, then: {index}}}", self.literal(Engine::MongoDb, *at))
        });
        let parts = parts.collect::<Vec<_>>().join(", ");
        format!("{{$switch: {{branches: [{parts}], default: {}}}}}", self.count() - 1)
    }

    /// With the number of rows for each position.
    pub fn bars(&self, counts: &[u64]) -> Vec<Bar> {
        let bar = |(index, edges): (usize, &[f64])| Bar {
            low: self.label(edges[0]),
            high: self.label(edges[1]),
            count: counts.get(index).copied().unwrap_or_default(),
        };
        self.edges.windows(2).enumerate().map(bar).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(kind: ValueKind, values: impl IntoIterator<Item = Value>) -> Summary {
        let column = Column { name: "a".into(), type_name: "a".into(), kind, origin: None };
        Summary::of(&column, values.into_iter().collect::<Vec<_>>().iter())
    }

    fn bars(summary: &Summary) -> Vec<(&str, &str, u64)> {
        summary.bars.iter().map(|bar| (bar.low.as_str(), bar.high.as_str(), bar.count)).collect()
    }

    #[test]
    fn counts_numbers_in_round_steps() {
        let numbers = (1..=100).map(|number| Value::Number(number.to_string()));
        let found = summary(ValueKind::Number, numbers.chain([Value::Null, Value::Number("7".into())]));
        assert_eq!((found.rows, found.nulls, found.different), (102, 1, 100));
        assert_eq!(found.top[0], (Value::Number("7".into()), 2));
        assert_eq!(bars(&found)[..2], [("0", "5", 4), ("5", "10", 6)]);
        assert_eq!(found.bars.iter().map(|bar| bar.count).sum::<u64>(), 101);
        let Details::Numbers { min, max, average } = found.details else { panic!("{found:?}") };
        assert_eq!((min.display(), max.display()), (Some("1".into()), Some("100".into())));
        assert_eq!(average.as_deref(), Some("50.0693"));
    }

    #[test]
    fn counts_times_in_parts_of_the_calendar() {
        let days = |step: usize| {
            let months = (1..=12).flat_map(move |month| (1..=28).step_by(step).map(move |day| (month, day)));
            months.map(|(month, day)| Value::Text(format!("2025-{month:02}-{day:02} 08:00:00")))
        };
        let found = summary(ValueKind::DateTime, days(3));
        assert_eq!(found.bars.len(), 12);
        assert_eq!(bars(&found)[1], ("2025-02-01", "2025-03-01", 10));
        let hours = (6..20).map(|hour| Value::Text(format!("{hour:02}:30")));
        assert_eq!(bars(&summary(ValueKind::DateTime, hours))[0], ("06:30", "07:00", 1));
    }

    #[test]
    fn measures_texts() {
        let texts = ["", "", "a", "한국어"].map(|text| Value::Text(text.into()));
        let found = summary(ValueKind::Text, texts);
        assert_eq!(found.details, Details::Texts { shortest: 0, longest: 3, empty: 2 });
        assert_eq!((found.top.len(), found.bars.len()), (3, 0));
        assert!(!summary(ValueKind::Text, ["a", "b"].map(|text| Value::Text(text.into()))).has_repeated());
    }
}
