//! Reads the rows of a sheet of Excel or LibreOffice.
//!
//! The library reads a whole sheet at once. That is fine, as Excel itself has no more than a
//! million rows in one.

use std::path::Path;

use calamine::{Data, ExcelDateTime, Range, Reader as _, SheetType, open_workbook_auto};

use crate::{DbError, ErrorKind, Result, records::Record};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SheetFormat {
    /// Its position among the sheets with rows.
    pub sheet: usize,
    /// The first row has the names of the fields.
    pub has_header: bool,
}

/// Whether a file that starts like this can be one of Excel or LibreOffice.
pub(crate) fn is_book(start: &[u8]) -> bool {
    // A ZIP archive, or the format that Excel had until 2007.
    start.starts_with(b"PK\x03\x04") || start.starts_with(b"\xd0\xcf\x11\xe0")
}

fn failed(error: impl std::fmt::Display) -> DbError {
    DbError::new(ErrorKind::Io, format!("Not a file of Excel: {error}"))
}

pub struct SheetReader {
    /// The names of all sheets with rows. Others only have a chart.
    pub sheets: Vec<String>,
    /// Each with its number in the sheet.
    rows: std::vec::IntoIter<(usize, Record)>,
    pub header: Option<Record>,
    pub width: usize,
}

impl SheetReader {
    pub fn open(path: &Path, format: SheetFormat) -> Result<Self> {
        let mut book = open_workbook_auto(path).map_err(failed)?;
        let sheets = book.sheets_metadata().iter().filter(|sheet| sheet.typ == SheetType::WorkSheet);
        let sheets: Vec<String> = sheets.map(|sheet| sheet.name.clone()).collect();
        let name = sheets.get(format.sheet).ok_or_else(|| failed("it has no such sheet"))?;
        let range = book.worksheet_range(name).map_err(failed)?;
        let (width, first) = (range.width(), range.start().map_or(0, |(row, _)| row as usize));
        let shapes: Vec<Shape> = (0..width).map(|column| Shape::of(&range, column)).collect();
        let record = |row: &[Data]| row.iter().zip(&shapes).map(|(cell, shape)| shape.text(cell)).collect::<Record>();
        let rows = range.rows().enumerate().map(|(index, row)| (first + index + 1, record(row)));
        // People leave rows free to make a sheet easier to read.
        let mut rows = rows.filter(|(_, record)| record.iter().any(Option::is_some)).collect::<Vec<_>>().into_iter();
        let header = format.has_header.then(|| rows.next()).flatten().map(|(_, record)| record);
        Ok(Self { sheets, rows, header, width })
    }

    pub fn read(&mut self) -> Option<(usize, Record)> {
        self.rows.next()
    }
}

/// How the times of a column look. A cell does not say whether its midnight is a time or only
/// the start of a day, so all of them have to be days for that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Day,
    Clock,
    Both,
}

impl Shape {
    fn of(range: &Range<Data>, column: usize) -> Self {
        let times = range.rows().filter_map(|row| match &row[column] {
            Data::DateTime(time) if time.is_datetime() => Some(time.as_f64()),
            _ => None,
        });
        let (mut all_days, mut all_clocks) = (true, true);
        for time in times {
            all_days &= time.fract() == 0.;
            all_clocks &= time < 1.;
        }
        match (all_clocks, all_days) {
            // The first day of Excel has the number 1.
            (true, _) => Shape::Clock,
            (_, true) => Shape::Day,
            _ => Shape::Both,
        }
    }

    fn text(self, cell: &Data) -> Option<String> {
        Some(match cell {
            Data::Empty => return None,
            Data::Int(number) => number.to_string(),
            Data::Float(number) => digits(*number),
            // From a formula. Nobody can tell such a cell from an empty one.
            Data::String(text) if text.is_empty() => return None,
            Data::String(text) => text.clone(),
            Data::Bool(value) => value.to_string(),
            Data::DateTime(time) if time.is_duration() => span(time),
            Data::DateTime(time) => self.time(time),
            Data::DateTimeIso(text) => text.clone(),
            Data::DurationIso(text) => clock(text).unwrap_or_else(|| text.clone()),
            // `#N/A` and the like, which Excel also writes into a CSV file.
            Data::Error(error) => error.to_string(),
        })
    }

    fn time(self, time: &ExcelDateTime) -> String {
        let (year, month, day, hour, minute, second, milli) = time.to_ymd_hms_milli();
        let date = format!("{year:04}-{month:02}-{day:02}");
        let fraction = if milli > 0 { format!(".{milli:03}") } else { String::new() };
        let clock = format!("{hour:02}:{minute:02}:{second:02}{fraction}");
        match self {
            Shape::Day => date,
            Shape::Clock => clock,
            Shape::Both => format!("{date} {clock}"),
        }
    }
}

/// Excel shows no more than 15 digits. If hardly any are left without the others, those are the errors of its
/// calculations, as in `0.30000000000000004`. Otherwise the number is one with that many digits.
fn digits(number: f64) -> String {
    // The largest ones become infinite.
    let short = format!("{number:.14e}").parse().ok().filter(|short: &f64| short.is_finite()).unwrap_or(number);
    let count = |number: f64| format!("{number:e}").split('e').next().map_or(0, str::len);
    if count(short) + 4 < count(number) { short.to_string() } else { number.to_string() }
}

/// `30:15:00`, which can be longer than a day.
fn span(time: &ExcelDateTime) -> String {
    let millis = (time.as_f64() * 86_400_000.).round();
    let (sign, millis) = (if millis < 0. { "-" } else { "" }, millis.abs() as u64);
    let (seconds, millis) = (millis / 1000, millis % 1000);
    let fraction = if millis > 0 { format!(".{millis:03}") } else { String::new() };
    format!("{sign}{:02}:{:02}:{:02}{fraction}", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

/// LibreOffice writes a time as `PT12H34M56S`, which no database takes for one.
fn clock(duration: &str) -> Option<String> {
    let (sign, rest) = duration.strip_prefix('-').map_or(("", duration), |rest| ("-", rest));
    let (hours, rest) = rest.strip_prefix("PT")?.split_once('H')?;
    let (minutes, rest) = rest.split_once('M')?;
    let (seconds, fraction) = rest.strip_suffix('S')?.split_once(['.', ',']).unwrap_or((rest.strip_suffix('S')?, ""));
    let [hours, minutes, seconds] = [hours, minutes, seconds].map(|part| part.parse::<u64>().ok());
    let fraction = fraction.trim_end_matches('0');
    let point = if fraction.is_empty() { "" } else { "." };
    Some(format!("{sign}{:02}:{:02}:{:02}{point}{fraction}", hours?, minutes?, seconds?))
}

#[cfg(test)]
mod tests {
    use calamine::Data;

    use super::Shape;

    #[test]
    fn a_time_of_libreoffice_looks_like_one_of_excel() {
        let text = |duration: &str| Shape::Both.text(&Data::DurationIso(duration.into())).unwrap();
        assert_eq!(text("PT07H05M00S"), "07:05:00");
        assert_eq!(text("-PT30H00M01.500S"), "-30:00:01.5");
    }
}
