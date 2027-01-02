//! Adds up the numbers in some cells.

use std::cmp::Ordering;

use crate::{Value, value::is_plain_number};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Totals {
    pub cells: usize,
    /// Also counts the cells with other values, but not NULL.
    pub values: usize,
    pub numbers: Option<Numbers>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Numbers {
    pub sum: String,
    pub average: String,
    pub min: String,
    pub max: String,
}

/// More digits than anybody wants to see after a division.
const AVERAGE_DIGITS: u32 = 4;

/// A number without rounding: `12.50` is 1250 with a scale of 2. Adding `0.1` and `0.2` as
/// floating point numbers would not give `0.3`.
#[derive(Clone, Copy)]
struct Decimal {
    units: i128,
    scale: u32,
}

impl Decimal {
    /// `None` if it has an exponent or too many digits.
    fn parse(text: &str) -> Option<Self> {
        let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
        let units = format!("{whole}{fraction}").parse().ok()?;
        Some(Self { units, scale: fraction.len().try_into().ok()? })
    }

    fn rescale(self, scale: u32) -> Option<i128> {
        self.units.checked_mul(10_i128.checked_pow(scale.checked_sub(self.scale)?)?)
    }

    fn pair(self, other: Self) -> Option<(i128, i128, u32)> {
        let scale = self.scale.max(other.scale);
        Some((self.rescale(scale)?, other.rescale(scale)?, scale))
    }

    fn add(self, other: Self) -> Option<Self> {
        let (a, b, scale) = self.pair(other)?;
        Some(Self { units: a.checked_add(b)?, scale })
    }

    fn divide(self, by: usize) -> Option<Self> {
        let (by, scale) = (i128::try_from(by).ok()?, self.scale + AVERAGE_DIGITS);
        let units = self.rescale(scale)?;
        let half = by / 2 * units.signum();
        Some(Self { units: units.checked_add(half)? / by, scale })
    }

    /// Without zeros at the end beyond `digits`.
    fn show(self, digits: u32) -> String {
        let (mut units, mut scale) = (self.units, self.scale);
        while scale > digits && units % 10 == 0 {
            (units, scale) = (units / 10, scale - 1);
        }
        let sign = if units < 0 { "-" } else { "" };
        let text = format!("{:0>width$}", units.unsigned_abs(), width = scale as usize + 1);
        let (whole, fraction) = text.split_at(text.len() - scale as usize);
        if fraction.is_empty() { format!("{sign}{whole}") } else { format!("{sign}{whole}.{fraction}") }
    }
}

/// Which of two numbers is larger. Large ids can be the same as floating point numbers and still be different.
pub fn compare_numbers(a: &str, b: &str) -> Ordering {
    let number = |text: &str| text.parse::<f64>().unwrap_or(f64::NAN);
    let exactly = || {
        let (a, b, _) = Decimal::parse(a)?.pair(Decimal::parse(b)?)?;
        Some(a.cmp(&b))
    };
    number(a)
        .total_cmp(&number(b))
        .then_with(|| if a == b { Ordering::Equal } else { exactly().unwrap_or(Ordering::Equal) })
}

impl Totals {
    pub fn of<'a>(cells: impl Iterator<Item = &'a Value>) -> Self {
        let mut totals = Self { cells: 0, values: 0, numbers: None };
        let mut numbers = Vec::new();
        for value in cells {
            totals.cells += 1;
            totals.values += usize::from(*value != Value::Null);
            if let Value::Number(text) = value
                && is_plain_number(text)
            {
                numbers.push(text.as_str());
            }
        }
        totals.numbers = Numbers::of(&numbers);
        totals
    }
}

impl Numbers {
    fn of(texts: &[&str]) -> Option<Self> {
        let decimals: Option<Vec<Decimal>> = texts.iter().map(|text| Decimal::parse(text)).collect();
        Self::exact(texts, &decimals.unwrap_or_default()).or_else(|| Self::rounded(texts))
    }

    fn exact(texts: &[&str], decimals: &[Decimal]) -> Option<Self> {
        let (first, rest) = decimals.split_first()?;
        let sum = rest.iter().try_fold(*first, |sum, decimal| sum.add(*decimal))?;
        let (mut min, mut max) = (0, 0);
        for (index, decimal) in decimals.iter().enumerate() {
            let order = |other: usize| decimal.pair(decimals[other]).map(|(a, b, _)| a.cmp(&b));
            if order(min)? == Ordering::Less {
                min = index;
            }
            if order(max)? == Ordering::Greater {
                max = index;
            }
        }
        Some(Self {
            sum: sum.show(sum.scale),
            average: sum.divide(decimals.len())?.show(0),
            min: texts[min].to_owned(),
            max: texts[max].to_owned(),
        })
    }

    /// For numbers such as `1e300`.
    fn rounded(texts: &[&str]) -> Option<Self> {
        let numbers: Vec<f64> = texts.iter().filter_map(|text| text.parse().ok()).collect();
        let extreme = |wanted: Ordering| {
            let better = |best: usize, index: usize| numbers[index].total_cmp(&numbers[best]) == wanted;
            (0..numbers.len()).reduce(|best, index| if better(best, index) { index } else { best })
        };
        let sum: f64 = numbers.iter().sum();
        Some(Self {
            sum: sum.to_string(),
            average: (sum / numbers.len() as f64).to_string(),
            min: texts[extreme(Ordering::Less)?].to_owned(),
            max: texts[extreme(Ordering::Greater)?].to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_numbers_are_compared_digit_by_digit() {
        assert_eq!(compare_numbers("9007199254740993", "9007199254740992"), Ordering::Greater);
        assert_eq!(compare_numbers("1.50", "1.5"), Ordering::Equal);
        assert_eq!(compare_numbers("-2", "1e300"), Ordering::Less);
    }

    #[test]
    fn adds_numbers_without_rounding() {
        let number = |text: &str| Value::Number(text.into());
        let cells = [number("0.1"), number("0.20"), Value::Null, number("-12"), Value::Text("7".into())];
        let totals = Totals::of(cells.iter());
        let [sum, average, min, max] = ["-11.70", "-3.9", "-12", "0.20"].map(str::to_owned);
        assert_eq!(totals, Totals { cells: 5, values: 4, numbers: Some(Numbers { sum, average, min, max }) });

        let totals = Totals::of([number("1e3"), number("10"), number("1")].iter()).numbers.unwrap();
        assert_eq!((totals.sum.as_str(), totals.average.as_str(), totals.max.as_str()), ("1011", "337", "1e3"));
    }
}
