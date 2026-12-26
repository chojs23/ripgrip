//! How the rows of tables look.
//!
//! Only what the user sees changes. Editing, copying and exporting use the value as the database
//! has sent it, as a changed one could mean something else there.

use serde::{Deserialize, Serialize};

use crate::{Value, ValueKind, value::is_plain_number};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Display {
    pub digits: Digits,
    pub dates: Dates,
    pub nulls: Nulls,
    /// Whether every other row has a darker background.
    pub stripes: bool,
}

/// What stands in a cell without a value.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Nulls {
    #[default]
    Brackets,
    Uppercase,
    Lowercase,
    Sign,
}

/// How the digits of large numbers are grouped.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Digits {
    #[default]
    AsSent,
    /// `1,234,567.5`
    Commas,
    /// `1 234 567.5`
    Spaces,
    /// `1.234.567,5`
    Dots,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Dates {
    #[default]
    AsSent,
    /// `2026/01/31`
    YearFirst,
    /// `31.01.2026`
    DayFirstDots,
    /// `31/01/2026`
    DayFirst,
    /// `01/31/2026`
    MonthFirst,
    /// `Jan 31, 2026`
    MonthName,
}

impl Nulls {
    pub const ALL: [Self; 4] = [Self::Brackets, Self::Uppercase, Self::Lowercase, Self::Sign];

    pub fn text(self) -> &'static str {
        match self {
            Self::Brackets => "<null>",
            Self::Uppercase => "NULL",
            Self::Lowercase => "null",
            Self::Sign => "∅",
        }
    }
}

impl Digits {
    pub const ALL: [Self; 4] = [Self::AsSent, Self::Commas, Self::Spaces, Self::Dots];
}

impl Dates {
    pub const ALL: [Self; 6] =
        [Self::AsSent, Self::YearFirst, Self::DayFirstDots, Self::DayFirst, Self::MonthFirst, Self::MonthName];
}

impl Display {
    /// The text of a value, if it is another one than the database has sent.
    pub fn text(&self, value: &Value, kind: ValueKind) -> Option<String> {
        match value {
            Value::Number(text) => self.digits.group(text),
            Value::Text(text) if kind == ValueKind::DateTime => self.dates.arrange(text),
            _ => None,
        }
    }
}

impl Digits {
    pub fn group(self, number: &str) -> Option<String> {
        let (separator, point) = match self {
            Self::AsSent => return None,
            Self::Commas => (',', '.'),
            // It must not look like two numbers when it is at the end of a line.
            Self::Spaces => ('\u{a0}', '.'),
            Self::Dots => ('.', ','),
        };
        if !is_plain_number(number) || number.contains(['e', 'E']) {
            return None;
        }
        let digits = number.trim_start_matches(['+', '-']);
        let sign = &number[..number.len() - digits.len()];
        let (whole, fraction) = digits.split_once('.').map_or((digits, None), |(whole, rest)| (whole, Some(rest)));
        let mut out = String::from(sign);
        for (index, digit) in whole.chars().enumerate() {
            if index > 0 && (whole.len() - index).is_multiple_of(3) {
                out.push(separator);
            }
            out.push(digit);
        }
        if let Some(fraction) = fraction {
            out.push(point);
            out.push_str(fraction);
        }
        Some(out)
    }
}

impl Dates {
    /// The time and the time zone after the date stay as they are.
    pub fn arrange(self, text: &str) -> Option<String> {
        const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        let (date, rest) = text.split_at_checked(10)?;
        if !rest.is_empty() && !rest.starts_with([' ', 'T']) {
            return None;
        }
        let mut parts = date.split('-');
        let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
        let is_number = |part: &str, length| part.len() == length && part.bytes().all(|byte| byte.is_ascii_digit());
        if !is_number(year, 4) || !is_number(month, 2) || !is_number(day, 2) {
            return None;
        }
        let date = match self {
            Self::AsSent => return None,
            Self::YearFirst => format!("{year}/{month}/{day}"),
            Self::DayFirstDots => format!("{day}.{month}.{year}"),
            Self::DayFirst => format!("{day}/{month}/{year}"),
            Self::MonthFirst => format!("{month}/{day}/{year}"),
            // MySQL can have a date without a month, such as 0000-00-00.
            Self::MonthName => format!("{} {day}, {year}", MONTHS.get(month.parse::<usize>().ok()?.checked_sub(1)?)?),
        };
        Some(date + rest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_the_digits_of_numbers() {
        let group = |digits: Digits, number| digits.group(number).unwrap();
        assert_eq!(group(Digits::Commas, "-1234567.8901"), "-1,234,567.8901");
        assert_eq!(group(Digits::Spaces, "1234567"), "1\u{a0}234\u{a0}567");
        assert_eq!(group(Digits::Dots, "123456.50"), "123.456,50");
        assert_eq!(group(Digits::Commas, "999"), "999");
    }

    #[test]
    fn writes_dates_in_the_usual_ways() {
        let sent = "2026-01-31 14:05:09.25+09";
        let written = Dates::ALL.map(|dates| dates.arrange(sent).unwrap_or(sent.into()));
        assert_eq!(
            written,
            [
                "2026-01-31 14:05:09.25+09",
                "2026/01/31 14:05:09.25+09",
                "31.01.2026 14:05:09.25+09",
                "31/01/2026 14:05:09.25+09",
                "01/31/2026 14:05:09.25+09",
                "Jan 31, 2026 14:05:09.25+09",
            ]
        );
    }
}
