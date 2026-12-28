//! The axes of a chart, and how numbers are written on them.

use super::{Role, time};

/// From one end of the chart to the other.
#[derive(Debug, Clone, PartialEq)]
pub struct Axis {
    pub low: f64,
    pub high: f64,
    /// The marks, with their labels.
    pub ticks: Vec<(f64, String)>,
}

impl Axis {
    /// For the values. It ends at marks.
    ///
    /// Bars have to start at zero, as their length is what people compare. Other charts do so if
    /// zero is near.
    pub fn of_values(low: f64, high: f64, needs_zero: bool, most: usize) -> Self {
        let is_near = low.max(-high) <= high - low;
        let (low, high) = if needs_zero || is_near { (low.min(0.), high.max(0.)) } else { (low, high) };
        let (low, high) = widen(low, high);
        let step = step_of((high - low) / most.max(1) as f64);
        let (low, high) = ((low / step).floor() * step, (high / step).ceil() * step);
        Self { low, high, ticks: number_ticks(low, high, step) }
    }

    /// For the places. It ends where they do.
    pub fn of_places(role: Role, low: f64, high: f64, most: usize) -> Self {
        let (low, high) = widen(low, high);
        let rough = (high - low) / most.max(1) as f64;
        let ticks = match role {
            Role::Time => time::ticks(low, high, rough),
            _ => number_ticks(low, high, step_of(rough)),
        };
        Self { low, high, ticks }
    }

    /// How far along the axis it is, from 0 to 1.
    pub fn share(&self, value: f64) -> f64 {
        (value - self.low) / (self.high - self.low)
    }
}

/// A single value needs some room around it. So do values that are so close to each other that the
/// distance between two marks would be zero.
fn widen(low: f64, high: f64) -> (f64, f64) {
    if low < high && (high - low).is_normal() {
        return (low, high);
    }
    let room = if low.is_normal() { low.abs() / 2. } else { 1. };
    (low - room, high + room)
}

/// The next larger one of 1, 2, 5, 10, 20, 50 and so on.
pub(super) fn step_of(rough: f64) -> f64 {
    let power = 10_f64.powf(rough.log10().floor());
    // The logarithm is not exact.
    let step = [1., 2., 5., 10.].into_iter().find(|step| step * power >= rough * (1. - 1e-9));
    step.unwrap_or(10.) * power
}

fn number_ticks(low: f64, high: f64, step: f64) -> Vec<(f64, String)> {
    // A little is missing or too much after a division.
    let (first, last) = ((low / step - 1e-6).ceil() as i64, (high / step + 1e-6).floor() as i64);
    let largest = low.abs().max(high.abs());
    let units = [(1e12, "T"), (1e9, "B"), (1e6, "M"), (1e4, "K")];
    let (size, unit) = units.into_iter().find(|(size, _)| largest >= *size).unwrap_or((1., ""));
    let size = if unit == "K" { 1e3 } else { size };
    let is_plain = (1e-6..1e15).contains(&largest);
    let digits = (0..12).find(|digits| {
        let scaled = step / size * 10_f64.powi(*digits);
        (scaled - scaled.round()).abs() < 1e-6 * scaled
    });
    let label = |at: f64| match digits {
        _ if at == 0. => "0".into(),
        Some(digits) if is_plain => format!("{:.*}{unit}", digits as usize, at / size),
        _ => format!("{:e}", rounded(at)),
    };
    (first..=last).map(|count| count as f64 * step).map(|at| (at, label(at))).collect()
}

/// Adding fractions leaves digits at the end that nobody has put there.
pub fn rounded(value: f64) -> f64 {
    format!("{value:.11e}").parse().unwrap_or(value)
}

/// A value of the chart, such as `1,234.5`.
pub fn number_label(value: f64) -> String {
    let value = rounded(value);
    if value != 0. && !(1e-6..1e15).contains(&value.abs()) {
        return format!("{value:e}");
    }
    let text = value.abs().to_string();
    let (whole, fraction) = text.split_once('.').map_or((&*text, None), |(whole, fraction)| (whole, Some(fraction)));
    let mut label = String::from(if value < 0. { "-" } else { "" });
    for (index, digit) in whole.char_indices() {
        if index > 0 && (whole.len() - index).is_multiple_of(3) {
            label.push(',');
        }
        label.push(digit);
    }
    if let Some(fraction) = fraction {
        label += &format!(".{fraction}");
    }
    label
}
