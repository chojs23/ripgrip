//! A file with separated values that the user edits as a table.
//!
//! Saving writes only the lines of changed rows anew. All others keep their quotes and line breaks, so that a
//! comparison with the old file shows what the user has done, and nothing else.

use std::path::Path;

use encoding_rs::{Encoding, UTF_8};

use crate::{
    Column, Result, ResultSet, Value, ValueKind,
    csv::{CsvFormat, Reader, delimiter_of},
    csv_style::CsvStyle,
    records::Record,
    text_file::{Charset, LineBreak, TextFormat},
    value::is_plain_number,
};

pub struct CsvTable {
    pub style: CsvStyle,
    /// The whole file.
    text: String,
    /// Where the first row starts, and where each one ends.
    ends: Vec<usize>,
    width: usize,
}

/// A row as it should be in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvRow {
    /// Its place in the file as it was read. `None` for a new one.
    pub loaded: Option<usize>,
    /// What the user has put into each cell. `None` where they have changed nothing.
    pub cells: Vec<Option<String>>,
}

impl CsvTable {
    /// Without a style, the text tells how it is written. Columns without a name have an empty one.
    pub fn read(bytes: &[u8], style: Option<CsvStyle>) -> Result<(Self, ResultSet)> {
        let (text, charset) = Charset::decode(bytes, style.as_ref().map(|style| style.charset))?;
        let is_guess = style.is_none();
        let delimiter = || delimiter_of(&text).into();
        let mut style = style.unwrap_or_else(|| CsvStyle { delimiter: delimiter(), ..CsvStyle::default() });
        style.charset = Charset { has_bom: Encoding::for_bom(bytes).is_some(), ..charset };

        let mut reader = Reader::new(text.as_bytes(), CsvFormat { encoding: UTF_8, ..style.format() })?;
        let place = |reader: &Reader<&[u8]>| text.len() - reader.input.len();
        let mut ends = vec![place(&reader)];
        let mut rows = Vec::new();
        while let Some((_, record)) = reader.read()? {
            rows.push(record.into_iter().map(|field| Value::Text(field.unwrap_or_default())).collect::<Vec<_>>());
            ends.push(place(&reader));
        }
        // An empty file is a table to fill in.
        let width = reader.width.unwrap_or(1);
        let mut names = reader.header.unwrap_or_default().into_iter().map(Option::unwrap_or_default);
        let columns = (0..width).map(|column| {
            let kind = if is_numeric(&rows, column) { ValueKind::Number } else { ValueKind::Text };
            Column { name: names.next().unwrap_or_default(), type_name: String::new(), kind, origin: None }
        });
        let columns: Vec<_> = columns.collect();
        for row in &mut rows {
            for (value, column) in row.iter_mut().zip(&columns) {
                if let Value::Text(text) = value {
                    *value = cell(std::mem::take(text), column);
                }
            }
        }

        let mut table = Self { style, text, ends, width };
        if is_guess {
            table.guess_style()?;
        }
        Ok((table, ResultSet { columns, rows, ..ResultSet::default() }))
    }

    /// Finds out how new lines should look, from a line that is there.
    fn guess_style(&mut self) -> Result<()> {
        let count = self.ends.len() - 1;
        let sample = if count > 0 { self.line(0) } else { &self.text };
        let line_break = if sample.ends_with("\r\n") { LineBreak::CrLf } else { LineBreak::Lf };
        let fields = self.fields(sample)?;
        let written = |quote_all| {
            let style = CsvStyle { quote_all, line_break, ..self.style.clone() };
            style.line(fields.iter().cloned())
        };
        let quote_all = written(true) == sample && written(false) != sample;
        (self.style.line_break, self.style.quote_all) = (line_break, quote_all);
        Ok(())
    }

    fn line(&self, row: usize) -> &str {
        &self.text[self.ends[row]..self.ends[row + 1]]
    }

    fn fields(&self, line: &str) -> Result<Record> {
        let format = CsvFormat { encoding: UTF_8, has_header: false, ..self.style.format() };
        let mut reader = Reader::new(line.as_bytes(), format)?;
        reader.width = Some(self.width);
        Ok(reader.read()?.map(|(_, record)| record).unwrap_or_default())
    }

    /// The text of the file with these rows.
    pub fn text_with(&self, rows: &[CsvRow]) -> Result<String> {
        let mut text = self.text[..self.ends[0]].to_owned();
        for row in rows {
            // The last line of a file can lack its end.
            if !text.is_empty() && !text.ends_with(['\n', '\r']) {
                text += self.style.line_break.text();
            }
            let line = row.loaded.map(|place| self.line(place));
            match line.filter(|_| row.cells.iter().all(Option::is_none)) {
                Some(line) => text += line,
                None => text += &self.written(line, &row.cells)?,
            }
        }
        let last = self.ends.last().copied().unwrap_or_default();
        text += &self.text[last..];
        if !self.text.is_empty() && !self.text.ends_with(['\n', '\r']) {
            let end = text.trim_end_matches(['\n', '\r']).len();
            text.truncate(end);
        }
        Ok(text)
    }

    fn written(&self, line: Option<&str>, cells: &[Option<String>]) -> Result<String> {
        let old = line.map(|line| self.fields(line)).transpose()?.unwrap_or_default();
        let empty = self.style.quote_all.then(String::new);
        let fields = cells.iter().enumerate().map(|(column, cell)| match (cell, old.get(column)) {
            (Some(text), old) if text.is_empty() && old != Some(&Some(String::new())) => empty.clone(),
            (Some(text), _) => Some(text.clone()),
            (None, Some(old)) => old.clone(),
            (None, None) => empty.clone(),
        });
        Ok(self.style.line(fields))
    }

    /// The bytes for a text of [`Self::text_with`].
    pub fn encode(&self, text: &str) -> Result<Vec<u8>> {
        // The other line breaks would also get into quotes.
        TextFormat { charset: self.style.charset, line_break: LineBreak::Lf }.encode(text)
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

/// Whether the name of a file says that it is one.
pub fn is_csv(path: &Path) -> bool {
    let extension = path.extension().map(|extension| extension.to_string_lossy().to_lowercase());
    extension.is_some_and(|extension| matches!(&*extension, "csv" | "tsv" | "tab" | "psv"))
}

/// Whether the column has numbers. Those with a zero or a plus in front are codes or telephone numbers.
fn is_numeric(rows: &[Vec<Value>], column: usize) -> bool {
    let is_code = |text: &str| {
        let digits = text.trim_start_matches('-');
        text.starts_with('+') || digits.len() > 1 && digits.starts_with('0') && !digits.starts_with("0.")
    };
    let texts = rows.iter().filter_map(|row| match &row[column] {
        Value::Text(text) if !text.is_empty() => Some(text),
        _ => None,
    });
    let mut texts = texts.peekable();
    texts.peek().is_some() && texts.all(|text| is_plain_number(text) && !is_code(text))
}

/// The value of a cell, which keeps every letter of the text.
pub fn cell(text: String, column: &Column) -> Value {
    if column.kind == ValueKind::Number && is_plain_number(&text) { Value::Number(text) } else { Value::Text(text) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_changed_rows_are_written_anew() {
        let file = "id;name;note\r\n1;\"Ada\";\"two\nlines\"\r\n2;\u{AC00};\r\n\r\n3;Bob;\"\"";
        let (bytes, ..) = encoding_rs::EUC_KR.encode(file);
        let (table, rows) = CsvTable::read(&bytes, None).unwrap();
        assert_eq!(table.style.delimiter, ';');
        assert_eq!(rows.columns.iter().map(|column| &*column.name).collect::<Vec<_>>(), ["id", "name", "note"]);
        assert_eq!(rows.rows[1], [Value::Number("2".into()), Value::Text("\u{AC00}".into()), Value::Text("".into())]);

        let kept = |place| CsvRow { loaded: Some(place), cells: vec![None; 3] };
        let mut changed = kept(1);
        changed.cells[2] = Some("a;b".into());
        let new = CsvRow { loaded: None, cells: vec![Some("4".into()), None, None] };
        let text = table.text_with(&[kept(0), changed, kept(2), new]).unwrap();
        let expected = "id;name;note\r\n1;\"Ada\";\"two\nlines\"\r\n2;\u{AC00};\"a;b\"\r\n\r\n3;Bob;\"\"\r\n4;;";
        assert_eq!(text, expected);
        assert_eq!(table.encode(&text).unwrap(), *encoding_rs::EUC_KR.encode(expected).0);
    }
}
