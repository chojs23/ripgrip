//! Reads files with separated values, record by record.
//!
//! An empty field and an empty text in quotes are not the same here. Our own exports
//! write NULL as the first and an empty text as the second, and so does PostgreSQL.

use std::{
    fs::File,
    io::{BufRead, BufReader, Read as _},
    path::Path,
};

use encoding_rs::{EUC_KR, Encoding, SHIFT_JIS, UTF_8, WINDOWS_1252};
use encoding_rs_io::DecodeReaderBytesBuilder;

use crate::{DbError, ErrorKind, Result, records::Record};

pub const DELIMITERS: [u8; 4] = *b",;\t|";

/// Encodings that files still come in. Those with a byte order mark, such as UTF-16,
/// are always recognized.
pub const ENCODINGS: [&Encoding; 4] = [UTF_8, EUC_KR, SHIFT_JIS, WINDOWS_1252];

/// A longer field means that a quote is never closed, or that this is not such a file.
const MAX_FIELD: usize = 64 << 20;

/// How much of a file is read to guess its format.
const SAMPLE: u64 = 64 << 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvFormat {
    pub delimiter: u8,
    pub quote: u8,
    /// What stands for NULL. If this is empty, an empty field does.
    pub null: String,
    pub encoding: &'static Encoding,
    /// The first record has the names of the fields.
    pub has_header: bool,
}

impl CsvFormat {
    /// Looks at the start of a file. The header is only assumed.
    pub fn guess(path: &Path) -> Result<Self> {
        let mut sample = Vec::new();
        File::open(path)?.take(SAMPLE).read_to_end(&mut sample)?;
        // Otherwise it could end in the middle of a character, and fit to no encoding.
        if let Some(end) = sample.iter().rposition(|byte| *byte == b'\n') {
            sample.truncate(end + 1);
        }
        let is_utf8 = std::str::from_utf8(&sample).is_ok();
        let encoding = match is_utf8 || Encoding::for_bom(&sample).is_some() {
            true => UTF_8,
            false => {
                let mut others = ENCODINGS.into_iter().skip(1);
                others.find(|encoding| !encoding.decode_without_bom_handling(&sample).1).unwrap_or(WINDOWS_1252)
            }
        };
        let delimiter = delimiter_of(&encoding.decode(&sample).0);
        Ok(Self { delimiter, quote: b'"', null: String::new(), encoding, has_header: true })
    }
}

/// The delimiter that the first line has most of.
pub(crate) fn delimiter_of(text: &str) -> u8 {
    let first = text.lines().next().unwrap_or_default();
    let count = |delimiter: &u8| first.bytes().filter(|byte| byte == delimiter).count();
    // The first one wins a tie, and `max_by_key` takes the last.
    DELIMITERS.into_iter().rev().max_by_key(count).unwrap_or(b',')
}

pub struct Reader<R = Box<dyn BufRead + Send>> {
    pub(crate) input: R,
    format: CsvFormat,
    /// Counts from 1.
    line: usize,
    /// Every record needs as many fields as the first one.
    pub width: Option<usize>,
    /// The names, if the file has them.
    pub header: Option<Record>,
}

/// Reads a file as UTF-8.
///
/// UTF-8 passes as it is, so that bytes that are not UTF-8 are noticed later and not replaced
/// without a word.
pub(crate) fn decoded(path: &Path, encoding: &'static Encoding) -> Result<Box<dyn BufRead + Send>> {
    let decoder = DecodeReaderBytesBuilder::new()
        .encoding(Some(encoding))
        .utf8_passthru(true)
        .strip_bom(true)
        .bom_override(true)
        .build(File::open(path)?);
    Ok(Box::new(BufReader::with_capacity(64 << 10, decoder)))
}

impl Reader {
    pub fn open(path: &Path, format: CsvFormat) -> Result<Self> {
        let input = decoded(path, format.encoding)?;
        Self::new(input, format)
    }
}

impl<R: BufRead> Reader<R> {
    /// The input is UTF-8 already, whatever the format says.
    pub(crate) fn new(input: R, format: CsvFormat) -> Result<Self> {
        let mut reader = Self { input, format, line: 1, width: None, header: None };
        if reader.format.has_header {
            reader.header = reader.read()?.map(|(_, record)| record);
        }
        Ok(reader)
    }

    /// The next record, and the line that it starts on.
    pub fn read(&mut self) -> Result<Option<(usize, Record)>> {
        loop {
            let start = self.line;
            let Some(record) = self.parse()? else { return Ok(None) };
            let empty = (!self.format.null.is_empty()).then(String::new);
            let is_blank = record == [empty];
            let width = *self.width.get_or_insert(record.len());
            // With a single field, a blank line is a record.
            if is_blank && width > 1 {
                continue;
            }
            if record.len() != width {
                let found = record.len();
                return Err(self.error(start, format!("has {found} fields, but the first one has {width}")));
            }
            return Ok(Some((start, record)));
        }
    }

    fn error(&self, line: usize, problem: String) -> DbError {
        DbError::new(ErrorKind::Io, format!("Line {line} {problem}"))
    }

    fn next_byte(&mut self) -> Result<Option<u8>> {
        let byte = self.input.fill_buf()?.first().copied();
        if byte.is_some() {
            self.input.consume(1);
        }
        Ok(byte)
    }

    fn parse(&mut self) -> Result<Option<Record>> {
        #[derive(PartialEq)]
        enum State {
            Start,
            Plain,
            Quoted,
            /// After a quote inside of quotes. Another one makes it a part of the text.
            Closed,
        }
        let (start, quote) = (self.line, self.format.quote);
        let (mut record, mut field, mut state) = (Record::new(), Vec::new(), State::Start);
        loop {
            let byte = self.next_byte()?;
            match (&state, byte) {
                (State::Start, None) if record.is_empty() => return Ok(None),
                (State::Quoted, None) => return Err(self.error(start, "has a quote that is never closed".into())),
                (State::Quoted, Some(byte)) if byte == quote => state = State::Closed,
                (State::Quoted, Some(byte)) => {
                    self.line += usize::from(byte == b'\n');
                    field.push(byte);
                }
                (State::Closed, Some(byte)) if byte == quote => {
                    field.push(quote);
                    state = State::Quoted;
                }
                (State::Start, Some(byte)) if byte == quote => state = State::Quoted,
                (_, byte) => {
                    let ends_record = matches!(byte, None | Some(b'\n' | b'\r'));
                    if !ends_record && byte != Some(self.format.delimiter) {
                        field.extend(byte);
                        state = State::Plain;
                    } else {
                        let has_quotes = state == State::Closed;
                        let text = self.text(start, std::mem::take(&mut field))?;
                        record.push(Some(text).filter(|text| has_quotes || *text != self.format.null));
                        state = State::Start;
                    }
                    if ends_record {
                        if byte == Some(b'\r') && self.input.fill_buf()?.first() == Some(&b'\n') {
                            self.input.consume(1);
                        }
                        self.line += 1;
                        return Ok(Some(record));
                    }
                }
            }
            if field.len() > MAX_FIELD {
                return Err(self.error(start, "has a field with more than 64 MB. Is a quote never closed?".into()));
            }
        }
    }

    fn text(&self, line: usize, bytes: Vec<u8>) -> Result<String> {
        let name = self.format.encoding.name();
        let text = String::from_utf8(bytes).ok();
        // The decoder puts this in the place of bytes that it does not know.
        let is_whole = |text: &String| self.format.encoding == UTF_8 || !text.contains(char::REPLACEMENT_CHARACTER);
        text.filter(is_whole).ok_or_else(|| self.error(line, format!("is not {name}. Choose another encoding")))
    }
}
