//! Reads the records of a file, which can be one with separated values or a sheet of Excel.

use std::{fs::File, io::Read as _, path::Path};

use crate::{
    DbError, ErrorKind, Result,
    csv::{self, CsvFormat},
    sheet::{self, SheetFormat, SheetReader},
};

/// `None` is a field with nothing in it, not even quotes.
pub type Record = Vec<Option<String>>;

/// How to read a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Layout {
    Csv(CsvFormat),
    Sheet(SheetFormat),
}

impl Layout {
    /// Looks at the start of a file. The header is only assumed.
    pub fn guess(path: &Path) -> Result<Self> {
        let mut start = Vec::new();
        File::open(path)?.take(8).read_to_end(&mut start)?;
        Ok(match sheet::is_book(&start) {
            true => Layout::Sheet(SheetFormat { sheet: 0, has_header: true }),
            false => Layout::Csv(CsvFormat::guess(path)?),
        })
    }

    /// Whether the first record has the names of the fields.
    pub fn has_header(&self) -> bool {
        match self {
            Layout::Csv(format) => format.has_header,
            Layout::Sheet(format) => format.has_header,
        }
    }

    /// Whether something else than an empty field stands for NULL.
    pub fn names_null(&self) -> bool {
        matches!(self, Layout::Csv(format) if !format.null.is_empty())
    }

    /// Where a record is, for a message.
    pub(crate) fn place(&self, number: usize) -> String {
        match self {
            Layout::Csv(_) => format!("Line {number}"),
            Layout::Sheet(_) => format!("Row {number}"),
        }
    }

    pub fn with_header(self, has_header: bool) -> Self {
        match self {
            Layout::Csv(format) => Layout::Csv(CsvFormat { has_header, ..format }),
            Layout::Sheet(format) => Layout::Sheet(SheetFormat { has_header, ..format }),
        }
    }
}

pub enum Records {
    Csv(csv::Reader),
    Sheet(SheetReader),
}

impl Records {
    pub fn open(path: &Path, layout: &Layout) -> Result<Self> {
        match layout {
            Layout::Csv(format) => csv::Reader::open(path, format.clone()).map(Records::Csv),
            Layout::Sheet(format) => SheetReader::open(path, *format).map(Records::Sheet),
        }
    }

    /// Opens a file whose fields the user has already seen. Other programs can write it again in the meantime, and
    /// each value would go where another field was.
    pub(crate) fn open_again(path: &Path, layout: &Layout, fields: &[String]) -> Result<Self> {
        let mut records = Self::open(path, layout)?;
        let is_text = matches!(records, Records::Csv(_));
        if is_text {
            // Without names, only a record tells how many fields there are.
            records.read()?;
        }
        if records.fields() != fields {
            let message = "The fields of the file have changed since it was chosen. Choose it again";
            return Err(DbError::new(ErrorKind::Io, message));
        }
        if is_text { Self::open(path, layout) } else { Ok(records) }
    }

    /// Names, or numbers if the file has no names.
    fn fields(&self) -> Vec<String> {
        let numbered = |index: usize| format!("Field {}", index + 1);
        match self.header() {
            Some(names) => {
                names.iter().enumerate().map(|(i, name)| name.clone().unwrap_or_else(|| numbered(i))).collect()
            }
            None => (0..self.width()).map(numbered).collect(),
        }
    }

    /// The names, if the file has them.
    pub fn header(&self) -> Option<&Record> {
        match self {
            Records::Csv(reader) => reader.header.as_ref(),
            Records::Sheet(reader) => reader.header.as_ref(),
        }
    }

    /// The next record, and the line or row that it starts on.
    pub fn read(&mut self) -> Result<Option<(usize, Record)>> {
        match self {
            Records::Csv(reader) => reader.read(),
            Records::Sheet(reader) => Ok(reader.read()),
        }
    }

    fn width(&self) -> usize {
        match self {
            Records::Csv(reader) => reader.width.unwrap_or(0),
            Records::Sheet(reader) => reader.width,
        }
    }
}

/// What a file starts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    pub layout: Layout,
    /// The names of the sheets, if it has any.
    pub sheets: Vec<String>,
    /// Names, or numbers if the file has no names.
    pub fields: Vec<String>,
    pub records: Vec<Record>,
}

impl Preview {
    /// Guesses the layout if there is none yet.
    pub fn read(path: &Path, layout: Option<Layout>) -> Result<Self> {
        let layout = layout.map_or_else(|| Layout::guess(path), Ok)?;
        let mut reader = Records::open(path, &layout)?;
        let sheets = match &reader {
            Records::Csv(_) => Vec::new(),
            Records::Sheet(reader) => reader.sheets.clone(),
        };
        let mut records = Vec::new();
        while records.len() < 5
            && let Some((_, record)) = reader.read()?
        {
            records.push(record);
        }
        Ok(Self { layout, sheets, fields: reader.fields(), records })
    }
}
