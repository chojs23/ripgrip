//! The places along a chart, which come from the rows.

use std::collections::HashMap;

use super::{Group, Place, Role, number_label, number_of, short_name, time, time_of};
use crate::Value;

/// Empty places between the others. An odd date far away would make millions of them.
const MAX_PLACES: usize = 2_000;

/// Finds the places while the rows are read.
pub struct Places<'a> {
    known: HashMap<PlaceKey<'a>, usize>,
    /// In the order in which they appear.
    pub found: Vec<Place>,
    role: Role,
    group: Group,
    /// How wide the ranges are.
    step: Option<f64>,
    is_points: bool,
}

#[derive(PartialEq, Eq, Hash)]
enum PlaceKey<'a> {
    Name(&'a Value),
    At(u64),
    Row(usize),
}

impl<'a> Places<'a> {
    pub fn new(role: Role, group: Group, step: Option<f64>, is_points: bool) -> Self {
        Self { known: HashMap::new(), found: Vec::new(), role, group, step, is_points }
    }

    fn find(&mut self, key: PlaceKey<'a>, at: f64, label: impl FnOnce() -> String) -> usize {
        *self.known.entry(key).or_insert_with(|| {
            self.found.push(Place { at, label: label() });
            self.found.len() - 1
        })
    }

    fn at(&mut self, at: f64, label: impl FnOnce() -> String) -> usize {
        // There are two zeros.
        let at = at + 0.;
        self.find(PlaceKey::At(at.to_bits()), at, label)
    }

    pub fn of_value(&mut self, row: usize, value: &'a Value) -> Option<usize> {
        let text = || short_name(value);
        Some(match self.role {
            Role::Name => self.find(PlaceKey::Name(value), self.found.len() as f64, text),
            Role::Number => self.of_number(number_of(value)?, row, text),
            Role::Time if self.is_points => self.find(PlaceKey::Row(row), time_of(value)?, text),
            Role::Time if self.group == Group::Exact => self.at(time_of(value)?, text),
            Role::Time => {
                let group = self.group;
                let start = time::start(time_of(value)?, group);
                self.at(start, || time::label(start, group))
            }
        })
    }

    pub fn of_number(&mut self, value: f64, row: usize, label: impl FnOnce() -> String) -> usize {
        match self.step {
            // Points are not put together, not even those that lie at the same place.
            None if self.is_points => self.find(PlaceKey::Row(row), value, label),
            None => self.at(value, label),
            Some(step) => {
                let start = (value / step).floor() * step;
                self.at(start, || range_label(start, step))
            }
        }
    }

    /// Adds the places between the others, where there are no rows. A chart without them would
    /// hide that nothing was there.
    pub fn fill_gaps(&mut self) {
        let (group, step) = (self.group, self.step);
        let ends = |(low, high): (f64, f64), place: &Place| (low.min(place.at), high.max(place.at));
        let (first, last) = self.found.iter().fold((f64::INFINITY, f64::NEG_INFINITY), ends);
        let after = |count: usize, at: f64| match step {
            // Adding the steps up would add up their errors too.
            Some(step) => ((first / step).round() + count as f64) * step,
            None => time::next(at, group),
        };
        let mut between = Vec::new();
        let mut at = first;
        while at < last {
            between.push(at);
            if between.len() > MAX_PLACES {
                return;
            }
            at = after(between.len(), at);
        }
        for at in between {
            self.at(at, || step.map_or_else(|| time::label(at, group), |step| range_label(at, step)));
        }
    }
}

fn range_label(start: f64, step: f64) -> String {
    match step == 1. {
        true => number_label(start),
        false => format!("{}–{}", number_label(start), number_label(start + step)),
    }
}

/// Leaves out the part of the times that says nothing: `00:00:00` after every date.
pub fn shorten_times(places: &mut [Place]) {
    let every = |length: f64| places.iter().all(|place| place.at.rem_euclid(length) == 0.);
    let length = match () {
        () if every(time::DAY) => "2024-03-01".len(),
        () if every(60.) => "2024-03-01 09:30".len(),
        () => return,
    };
    for Place { label, .. } in places {
        if label.is_char_boundary(length.min(label.len())) {
            label.truncate(length);
        }
    }
}
