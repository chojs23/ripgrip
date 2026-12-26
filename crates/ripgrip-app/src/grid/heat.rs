//! Colors behind numbers, which show how large they are.

use gpui_kit::Hsla;
use ripgrip_db::Value;

use super::GridModel;
use crate::theme::Palette;

/// Behind the largest number. More of it would make the text hard to read.
const STRONGEST: f32 = 0.45;

/// The numbers that one is compared with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heat {
    OfColumn,
    OfTable,
}

type Range = (f64, f64);

#[derive(Default)]
pub(super) struct Heats {
    pub compared: Option<Heat>,
    /// The smallest and the largest number for each column of the model. A drawn cell asks for
    /// them, and other rows need new ones.
    ranges: Option<Vec<Option<Range>>>,
}

impl Heats {
    pub fn new(compared: Option<Heat>) -> Self {
        Self { compared, ranges: None }
    }

    pub fn forget(&mut self) {
        self.ranges = None;
    }

    pub fn color(&mut self, model: &impl GridModel, row: usize, column: usize, colors: &Palette) -> Option<Hsla> {
        let compared = self.compared?;
        let ranges = self.ranges.get_or_insert_with(|| ranges(model, compared));
        let heat = heat(number(model, row, column)?, ranges[column]?)?;
        let [blue, .., red] = colors.series;
        Some(if heat < 0. { red } else { blue }.opacity(STRONGEST * heat.abs()))
    }
}

fn ranges(model: &impl GridModel, compared: Heat) -> Vec<Option<Range>> {
    let join = |a: Range, b: Range| (a.0.min(b.0), a.1.max(b.1));
    let of_column = |column| {
        let numbers = (0..model.row_count()).filter_map(|row| number(model, row, column));
        numbers.map(|number| (number, number)).reduce(join)
    };
    let columns: Vec<_> = (0..model.columns().len()).map(of_column).collect();
    match compared {
        Heat::OfColumn => columns,
        Heat::OfTable => vec![columns.iter().flatten().copied().reduce(join); columns.len()],
    }
}

fn number(model: &impl GridModel, row: usize, column: usize) -> Option<f64> {
    match model.value(row, column) {
        // The number of a customer is not large or small.
        Value::Number(text) if !model.has_names(column) => text.parse().ok().filter(|number: &f64| number.is_finite()),
        _ => None,
    }
}

/// From 0 for the smallest number to 1 for the largest one. If some are below zero and some
/// above, then 0 is for zero, and those below it have a sign.
fn heat(number: f64, (low, high): Range) -> Option<f32> {
    let heat = match low < 0. && high > 0. {
        true => number / high.max(-low),
        false => (number - low) / (high - low),
    };
    heat.is_finite().then_some(heat as f32)
}

#[cfg(test)]
mod tests {
    use super::heat;

    #[test]
    fn larger_numbers_get_more_color() {
        assert_eq!([10., 15., 20.].map(|number| heat(number, (10., 20.))), [Some(0.), Some(0.5), Some(1.)]);
        assert_eq!([-5., 0., 10.].map(|number| heat(number, (-5., 10.))), [Some(-0.5), Some(0.), Some(1.)]);
        assert_eq!(heat(7., (7., 7.)), None);
    }
}
