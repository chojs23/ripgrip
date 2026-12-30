//! Writes query results as an Excel file.
//!
//! Numbers and times become those of Excel, so that it can add, sort and filter them. What it
//! could not show exactly stays a text, such as a number with more than 15 digits.

use std::{collections::HashMap, io::Write};

use rust_xlsxwriter::{ExcelDateTime, Format, Workbook, XlsxError, utility::check_sheet_name};
use unicode_width::UnicodeWidthStr;

use crate::{Column, DbError, ErrorKind, Flow, Result, Sink, Value, ValueKind};

/// The largest number of rows in a sheet, with the names of the columns.
const SHEET_ROWS: u32 = 1_048_576;
/// The longest text in a cell, in UTF-16.
const CELL_LENGTH: usize = 32_767;
/// A sheet starts with the widths of its columns. This many rows tell them.
const SAMPLE_ROWS: usize = 100;

impl From<XlsxError> for DbError {
    fn from(error: XlsxError) -> Self {
        Self::new(ErrorKind::Io, error.to_string())
    }
}

/// Writes rows as they arrive, so exporting a large table needs little memory.
pub struct ExcelWriter {
    book: Workbook,
    title: String,
    /// Whether the names of the columns are in the first row.
    has_header: bool,
    sheets: usize,
    columns: Vec<Column>,
    /// The first rows, until the widths are known.
    sample: Option<Vec<Vec<Value>>>,
    widths: Vec<usize>,
    /// Where the next row goes in the sheet.
    next: u32,
    /// By their code, as in `yyyy-mm-dd`.
    formats: HashMap<String, Format>,
    /// The number of texts that were too long.
    cut: usize,
}

impl ExcelWriter {
    pub fn new(out: impl Write + Send + 'static, title: &str, has_header: bool) -> Result<Self> {
        let mut book = Workbook::new();
        book.save_to_writer_start(out)?;
        Ok(Self {
            book,
            title: title.to_owned(),
            has_header,
            sheets: 0,
            columns: Vec::new(),
            sample: Some(Vec::new()),
            widths: Vec::new(),
            next: 0,
            formats: HashMap::new(),
            cut: 0,
        })
    }

    /// What the user should know, if there is something.
    pub fn finish(mut self) -> Result<Option<String>> {
        self.write_sample()?;
        self.book.save_to_writer_finish()?;
        Ok((self.cut > 0).then(|| {
            let cells = if self.cut == 1 { "1 cell was".to_owned() } else { format!("{} cells were", self.cut) };
            format!("{cells} cut, as Excel only allows 32,767 characters")
        }))
    }

    fn write_sample(&mut self) -> Result<()> {
        let Some(sample) = self.sample.take() else { return Ok(()) };
        let width = |text: &str| text.lines().map(UnicodeWidthStr::width).max().unwrap_or(0);
        self.widths = self.columns.iter().map(|column| width(&column.name)).collect();
        for row in &sample {
            for (known, value) in self.widths.iter_mut().zip(row) {
                *known = (*known).max(value.display().map_or(0, |text| width(&text)));
            }
        }
        self.start_sheet()?;
        sample.iter().try_for_each(|row| self.write_row(row))
    }

    fn start_sheet(&mut self) -> Result<()> {
        self.sheets += 1;
        let name = sheet_name(&self.title, self.sheets);
        let sheet = self.book.add_worksheet_with_streaming()?;
        // It has a plain name already, in case that Excel does not allow this one.
        if check_sheet_name(&name).is_ok() {
            sheet.set_name(name)?;
        }
        for (index, width) in self.widths.iter().enumerate() {
            sheet.set_column_width(position(index), (width + 2).clamp(9, 60) as f64)?;
        }
        self.next = 0;
        if self.has_header {
            sheet.set_freeze_panes(1, 0)?;
            let bold = Format::new().set_bold();
            for (index, column) in self.columns.iter().enumerate() {
                sheet.write_string_with_format(0, position(index), &column.name, &bold)?;
            }
            self.next = 1;
        }
        Ok(())
    }

    fn write_row(&mut self, row: &[Value]) -> Result<()> {
        if self.next == SHEET_ROWS {
            self.start_sheet()?;
        }
        let sheet = self.book.worksheet_from_index(self.sheets - 1)?;
        for (index, (column, value)) in self.columns.iter().zip(row).enumerate() {
            let (row, index) = (self.next, position(index));
            match Cell::of(column.kind, value) {
                Cell::Empty => {}
                Cell::Bool(value) => _ = sheet.write_boolean(row, index, value)?,
                Cell::Number(number) => _ = sheet.write_number(row, index, number)?,
                Cell::Time(days, code) => {
                    let format = self.formats.entry(code);
                    let format = format.or_insert_with_key(|code| Format::new().set_num_format(code));
                    sheet.write_number_with_format(row, index, days, format)?;
                }
                Cell::Text(mut text) => {
                    if let Some(end) = end_of_cell(&text) {
                        text.truncate(end);
                        self.cut += 1;
                    }
                    sheet.write_string(row, index, text)?;
                }
            }
        }
        self.next += 1;
        Ok(())
    }
}

impl Sink for ExcelWriter {
    /// Each result has a sheet of its own.
    fn begin(&mut self, columns: Vec<Column>) -> Result<()> {
        if !self.columns.is_empty() {
            self.write_sample()?;
        }
        self.columns = columns;
        self.sample = Some(Vec::new());
        Ok(())
    }

    fn row(&mut self, row: Vec<Value>) -> Result<Flow> {
        match &mut self.sample {
            Some(sample) => {
                sample.push(row);
                if sample.len() == SAMPLE_ROWS {
                    self.write_sample()?;
                }
            }
            None => self.write_row(&row)?,
        }
        Ok(Flow::Continue)
    }
}

/// The library reports the ones that no sheet has.
fn position(column: usize) -> u16 {
    u16::try_from(column).unwrap_or(u16::MAX)
}

/// Fits the name of a table into the rules of Excel, which also allows only 31 characters.
fn sheet_name(title: &str, number: usize) -> String {
    let name: String = title.chars().map(|c| if r"*?:[]\/".contains(c) { '_' } else { c }).take(24).collect();
    match (name.trim_matches('\''), number) {
        // Excel keeps this name for itself.
        (name, 1) if name.eq_ignore_ascii_case("history") => format!("{name}_"),
        (name, 1) => name.to_owned(),
        (name, _) => format!("{name} ({number})"),
    }
}

/// Where to cut a text that is too long for a cell.
fn end_of_cell(text: &str) -> Option<usize> {
    if text.len() <= CELL_LENGTH {
        return None;
    }
    let mut length = 0;
    let mut chars = text.char_indices();
    chars.find_map(|(at, c)| {
        length += c.len_utf16();
        (length > CELL_LENGTH).then_some(at)
    })
}

#[derive(Debug, PartialEq)]
enum Cell {
    Empty,
    Bool(bool),
    Number(f64),
    /// In days, with the code of the format that shows it.
    Time(f64, String),
    Text(String),
}

impl Cell {
    fn of(kind: ValueKind, value: &Value) -> Self {
        let known = match (kind, value) {
            (_, Value::Null) => Some(Cell::Empty),
            (_, Value::Number(text)) => number(text).map(Cell::Number),
            (ValueKind::Bool, Value::Text(text) | Value::Document(text)) => text.parse().ok().map(Cell::Bool),
            (ValueKind::DateTime, Value::Text(text)) => time(text).map(|(days, code)| Cell::Time(days, code)),
            _ => None,
        };
        known.unwrap_or_else(|| Cell::Text(value.display().unwrap_or_default()))
    }
}

/// Excel shows 15 digits and makes zeros of the others, which would change a long identifier
/// or amount.
pub(crate) fn number(text: &str) -> Option<f64> {
    let number: f64 = text.parse().ok().filter(|number: &f64| number.is_finite())?;
    let digits = text.split(['e', 'E']).next()?.trim_start_matches(['-', '0', '.']);
    let digits = if text.contains('.') { digits.trim_end_matches('0') } else { digits };
    let is_short = digits.bytes().filter(u8::is_ascii_digit).count() <= 15;
    // The last digits of a floating point number mean nothing. It has up to 17 of them.
    let is_float = text.contains(['e', 'E']) || (text.contains('.') && number.to_string() == text);
    (is_short || is_float).then_some(number)
}

/// Reads a date, a time, or both, into days and the code of a format.
///
/// Excel knows no zones, so the format shows the one of the value as a fixed text. Without a date, though, a time
/// with a zone would be the wrong one.
///
/// It has milliseconds only. The rest is cut, as the last moment of a day would be the next day otherwise.
fn time(text: &str) -> Option<(f64, String)> {
    let is_date = |text: &str| text.as_bytes()[4] == b'-';
    let (date, clock) = match text.split_at_checked(10).filter(|(date, _)| is_date(date)) {
        Some((date, "")) => (Some(date), None),
        Some((date, rest)) => (Some(date), Some(rest.strip_prefix([' ', 'T'])?)),
        None => (None, Some(text)),
    };
    let (mut days, mut code) = (0.0, String::new());
    if let Some(date) = date {
        let (year, rest) = date.split_once('-')?;
        let (month, day) = rest.split_once('-')?;
        let date = ExcelDateTime::from_ymd(year.parse().ok()?, month.parse().ok()?, day.parse().ok()?);
        days = date.ok()?.to_excel();
        code += "yyyy-mm-dd";
    }
    if let Some(clock) = clock {
        let (clock, zone) = clock.split_at(clock.find(['Z', '+', '-']).unwrap_or(clock.len()));
        let mut parts = clock.trim_end().split(':');
        let (hours, minutes) = (parts.next()?.parse::<u32>().ok()?, parts.next()?.parse::<u32>().ok()?);
        let seconds: f64 = parts.next().unwrap_or("0").parse().ok()?;
        let is_zone = zone.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'Z' | b'+' | b'-' | b':'));
        if parts.next().is_some() || !is_zone || date.is_none() && !zone.is_empty() {
            return None;
        }
        // Without the small number, some would lose one more, as they are not exact.
        let seconds = (seconds * 1000.0 + 1e-6).floor() / 1000.0;
        days += (f64::from(hours * 3600 + minutes * 60) + seconds) / 86_400.0;
        // In brackets, the hours go on after 23. MySQL has such times.
        code += if date.is_some() { " hh:mm:ss" } else { "[hh]:mm:ss" };
        if seconds.fract() != 0.0 {
            code += ".000";
        }
        if !zone.is_empty() {
            code += &format!("\" {zone}\"");
        }
    }
    Some((days, code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_that_excel_would_change_stay_texts() {
        let cell = |kind, value| Cell::of(kind, &value);
        let number = |text: &str| cell(ValueKind::Number, Value::Number(text.into()));
        assert_eq!(number("-12.50"), Cell::Number(-12.5));
        assert_eq!(number("0.30000000000000004"), Cell::Number(0.1 + 0.2));
        assert_eq!(number("1.7976931348623157e+308"), Cell::Number(f64::MAX));
        for long in ["1234567890123456789", "9007199254740992", "12345678901234.5678", "NaN"] {
            assert_eq!(number(long), Cell::Text(long.into()));
        }

        let time = |text: &str| cell(ValueKind::DateTime, Value::Text(text.into()));
        assert_eq!(time("2024-02-29"), Cell::Time(45351.0, "yyyy-mm-dd".into()));
        assert_eq!(time("2024-02-29 12:00:00.000"), Cell::Time(45351.5, "yyyy-mm-dd hh:mm:ss".into()));
        assert_eq!(
            time("2024-02-29 06:00:00.5+09"),
            Cell::Time(45351.0 + 21_600.5 / 86_400.0, "yyyy-mm-dd hh:mm:ss.000\" +09\"".into())
        );
        assert_eq!(time("36:00:00"), Cell::Time(1.5, "[hh]:mm:ss".into()));
        for other in ["infinity", "0044-03-15 BC", "0001-01-01", "2024-02-30", "-01:00:00", "1 day 02:00:00"] {
            assert_eq!(time(other), Cell::Text(other.into()));
        }
    }
}
