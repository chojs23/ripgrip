//! Dates and times as places on an axis: in seconds since 1970, as the text shows them.
//!
//! The zone is left out. Rows then belong to the day that the user sees in the grid.

use super::Group;
use crate::calendar::{date, days};

pub const DAY: f64 = 86_400.;
const EPOCH: i64 = days(1970, 1, 1);

/// Reads `2024-03-01 09:30:00.5+09`, `2024-03-01`, `2024-03` and `09:30`.
pub fn parse(text: &str) -> Option<f64> {
    let text = text.trim();
    if text.as_bytes().get(4) != Some(&b'-') {
        return clock(text);
    }
    let (day, rest) = text.split_at_checked(10).unwrap_or((text, ""));
    let mut parts = day.split('-').map(|part| part.parse::<i64>().ok());
    let (year, month) = (parts.next()??, parts.next()??);
    let (day, is_year) = match parts.next() {
        Some(day) => (day?, year > 0),
        // Something like `4711-12` is more likely a number of a part.
        None => (1, (1900..2200).contains(&year)),
    };
    let count = days(year, month, day);
    if !is_year || !(1..=12).contains(&month) || date(count) != (year, month, day) {
        return None;
    }
    let clock = match rest.strip_prefix([' ', 'T']) {
        Some(rest) => clock(rest).filter(|clock| *clock < DAY)?,
        None if rest.is_empty() => 0.,
        None => return None,
    };
    Some((count - EPOCH) as f64 * DAY + clock)
}

fn clock(text: &str) -> Option<f64> {
    let (clock, zone) = text.split_at(text.find(['Z', '+', '-']).unwrap_or(text.len()));
    if !zone.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'Z' | b'+' | b'-' | b':')) {
        return None;
    }
    let mut parts = clock.trim_end().split(':');
    let (hours, minutes) = (parts.next()?.parse::<u32>().ok()?, parts.next()?.parse::<u32>().ok()?);
    let seconds = parts.next().unwrap_or("0").parse::<f64>().ok()?;
    let is_clock = parts.next().is_none() && minutes < 60 && (0. ..61.).contains(&seconds);
    is_clock.then(|| f64::from(hours) * 3600. + f64::from(minutes) * 60. + seconds)
}

fn day_of(at: f64) -> i64 {
    (at / DAY).floor() as i64 + EPOCH
}

fn start_of_day(year: i64, month: i64, day: i64) -> f64 {
    (days(year, month, day) - EPOCH) as f64 * DAY
}

/// The start of the hour, day, week, month or year.
pub fn start(at: f64, group: Group) -> f64 {
    let day = day_of(at);
    let (year, month, _) = date(day);
    match group {
        Group::Exact | Group::Ranges => at,
        Group::Hour => (at / 3600.).floor() * 3600.,
        Group::Day => (day - EPOCH) as f64 * DAY,
        // The first day of 1970 was a Thursday.
        Group::Week => (day - (day - EPOCH + 3).rem_euclid(7) - EPOCH) as f64 * DAY,
        Group::Month => start_of_day(year, month, 1),
        Group::Year => start_of_day(year, 1, 1),
    }
}

/// The start of the next one.
pub fn next(at: f64, group: Group) -> f64 {
    let length = match group {
        Group::Exact | Group::Ranges => return f64::INFINITY,
        Group::Hour => 3600.,
        Group::Day => DAY,
        Group::Week => 7. * DAY,
        // Longer than each of them, but shorter than two.
        Group::Month => 31. * DAY,
        Group::Year => 366. * DAY,
    };
    start(at + length, group)
}

pub fn label(at: f64, group: Group) -> String {
    let (year, month, day) = date(day_of(at));
    match group {
        Group::Hour => format!("{year:04}-{month:02}-{day:02} {}", clock_label(at, false)),
        Group::Month => format!("{year:04}-{month:02}"),
        Group::Year => format!("{year:04}"),
        _ => format!("{year:04}-{month:02}-{day:02}"),
    }
}

/// As short as it can be: `2024-03-01`, `2024-03-01 09:30` or `09:30`.
pub fn moment_label(at: f64, is_clock: bool) -> String {
    let clock = || clock_label(at, at.rem_euclid(60.) != 0.);
    match at.rem_euclid(DAY) == 0. {
        // A day that ends is not the start of the same one.
        _ if is_clock && at >= DAY => format!("{:02}:{:02}", at as u64 / 3600, at as u64 / 60 % 60),
        _ if is_clock => clock(),
        true => label(at, Group::Day),
        false => format!("{} {}", label(at, Group::Day), clock()),
    }
}

/// With every part of it, as in `2024-03-01T09:30:00`.
pub fn whole_label(at: f64, separator: char) -> String {
    format!("{}{separator}{}", label(at, Group::Day), clock_label(at, true))
}

fn clock_label(at: f64, with_seconds: bool) -> String {
    let seconds = at.rem_euclid(DAY) as u32;
    let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if with_seconds { format!("{hour:02}:{minute:02}:{second:02}") } else { format!("{hour:02}:{minute:02}") }
}

/// A part of the usual date, without the name of the month. So it is the same in every language.
fn day_label(at: f64) -> String {
    let (_, month, day) = date(day_of(at));
    format!("{month:02}-{day:02}")
}

/// The steps between marks on an axis that people count time in.
const CLOCK_STEPS: [f64; 12] = [1., 5., 15., 30., 60., 300., 900., 1800., 3600., 10_800., 21_600., 43_200.];

/// Marks on an axis from `low` to `high`, at least `rough` seconds apart.
pub fn ticks(low: f64, high: f64, rough: f64) -> Vec<(f64, String)> {
    if let Some(step) = CLOCK_STEPS.into_iter().find(|step| *step >= rough) {
        let label = |at: f64| match at.rem_euclid(DAY) == 0. && high - low > DAY {
            true => day_label(at),
            false => clock_label(at, step < 60.),
        };
        return every(low, high, step, label);
    }
    match rough / DAY {
        ..=1. => every(low, high, DAY, day_label),
        ..=2. => every(low, high, 2. * DAY, day_label),
        ..=7. => {
            let monday = start(low + 6. * DAY, Group::Week);
            every(0., high - monday, 7. * DAY, |at| day_label(at + monday))
                .into_iter()
                .map(|(at, label)| (at + monday, label))
                .collect()
        }
        days => {
            let (first, last) = (date(day_of(low)).0, date(day_of(high)).0);
            let months = [1, 3, 6].into_iter().find(|months| f64::from(*months) * 28. >= days);
            let years = super::scale::step_of(days / 365.).max(1.) as i64;
            let starts: Vec<(f64, String)> = match months {
                Some(step) => (first..=last)
                    .flat_map(|year| (1..=12).step_by(step as usize).map(move |month| (year, month)))
                    .map(|(year, month)| start_of_day(year, month, 1))
                    .map(|at| (at, label(at, Group::Month)))
                    .collect(),
                None => (first.div_euclid(years)..=last.div_euclid(years))
                    .map(|count| (start_of_day(count * years, 1, 1), (count * years).to_string()))
                    .collect(),
            };
            starts.into_iter().filter(|(at, _)| (low..=high).contains(at)).collect()
        }
    }
}

fn every(low: f64, high: f64, step: f64, label: impl Fn(f64) -> String) -> Vec<(f64, String)> {
    let (first, last) = ((low / step).ceil() as i64, (high / step).floor() as i64);
    (first..=last).map(|count| count as f64 * step).map(|at| (at, label(at))).collect()
}
