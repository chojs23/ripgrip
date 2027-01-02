//! Reads an answer of ClickHouse while it comes in.

use memchr::{memchr, memmem};

use super::{
    super::{Finish, Flow, Sink, connection_error},
    FORMAT,
    values::{Reader, text_or_bytes, unescape},
};
use crate::{Column, DbError, ErrorKind, Result, ValueKind, Window};

/// An error behind some rows stands between two of these lines.
const MARK: &[u8] = b"__exception__\r";

/// More than that is no message.
const LONGEST_MESSAGE: usize = 64 * 1024;

pub struct Answer {
    shape: Shape,
    /// Whether the server marks an error that comes behind rows. Older ones write it as if it was the next row.
    has_marks: bool,
    /// What has no end of a line yet.
    rest: Vec<u8>,
    /// How much of it has been searched for one.
    searched: usize,
    /// How many rows to leave out.
    skip: usize,
    /// What may be an error behind the rows, with all that came after it.
    failure: Option<Vec<u8>>,
}

enum Shape {
    Names,
    Types(Vec<String>),
    Rows(Vec<Reader>),
    /// The user has asked for another format.
    Lines,
    Nothing,
}

impl Answer {
    pub fn new(format: &str, has_marks: bool, window: Window, sink: &mut dyn Sink) -> Result<Self> {
        let shape = match format {
            FORMAT => Shape::Names,
            "Null" => Shape::Nothing,
            _ => {
                let (name, type_name) = (format.to_owned(), "String".into());
                sink.begin(vec![Column { name, type_name, kind: ValueKind::Text, origin: None }])?;
                Shape::Lines
            }
        };
        Ok(Self { shape, has_marks, rest: Vec::new(), searched: 0, skip: window.offset, failure: None })
    }

    /// Passes the rows on. Returns whether the sink has enough of them.
    pub fn take(&mut self, data: &[u8], sink: &mut dyn Sink) -> Result<bool> {
        if let Some(failure) = &mut self.failure
            && failure.len() < LONGEST_MESSAGE
        {
            failure.extend_from_slice(data);
        }
        let mut rest = std::mem::take(&mut self.rest);
        rest.extend_from_slice(data);
        let (mut start, mut searched) = (0, self.searched);
        while let Some(length) = memchr(b'\n', &rest[searched..]) {
            let end = searched + length;
            let line = &rest[start..end];
            if self.is_failure(line) {
                self.failure = Some(rest[start..].to_vec());
            }
            (start, searched) = (end + 1, end + 1);
            if self.line(line, sink)? == Flow::Stop {
                return Ok(true);
            }
        }
        rest.drain(..start);
        self.searched = rest.len();
        self.rest = rest;
        Ok(false)
    }

    fn is_failure(&self, line: &[u8]) -> bool {
        match self.has_marks {
            true => line == MARK && self.failure.is_none(),
            // The same words can be a value of a row.
            false => place_of_error(line) == Some(0),
        }
    }

    fn line(&mut self, line: &[u8], sink: &mut dyn Sink) -> Result<Flow> {
        if self.has_marks && self.failure.is_some() {
            return Ok(Flow::Continue);
        }
        let fields = || line.split(|byte| *byte == b'\t');
        let row = match &self.shape {
            Shape::Nothing => return Ok(Flow::Continue),
            Shape::Names => {
                self.shape = Shape::Types(fields().map(plain).collect());
                return Ok(Flow::Continue);
            }
            Shape::Types(names) => {
                let columns: Vec<(Column, Reader)> =
                    names.iter().zip(fields()).map(|(name, own)| Reader::column(name, &plain(own))).collect();
                let (columns, readers) = columns.into_iter().unzip();
                sink.begin(columns)?;
                self.shape = Shape::Rows(readers);
                return Ok(Flow::Continue);
            }
            // The error of an older server has no columns, and neither has the line before the totals of a query.
            Shape::Rows(readers) if fields().count() != readers.len() => return Ok(Flow::Continue),
            Shape::Rows(readers) if line.is_empty() && !readers[0].can_be_empty() => return Ok(Flow::Continue),
            // To read all pages before this one would take far longer than to pass over them.
            Shape::Rows(_) if self.skip > 0 => Vec::new(),
            Shape::Rows(readers) => readers.iter().zip(fields()).map(|(reader, field)| reader.read(field)).collect(),
            Shape::Lines => vec![text_or_bytes(line.to_vec())],
        };
        if self.skip > 0 {
            self.skip -= 1;
            return Ok(Flow::Continue);
        }
        sink.row(row)
    }

    /// There is nothing more to come. `is_broken` tells that the connection has ended before the answer.
    pub fn end(mut self, is_broken: bool, sql: &str, sink: &mut dyn Sink) -> Result<Finish> {
        let mut failure = self.failure.take();
        if !self.has_marks && place_of_error(&self.rest) == Some(0) {
            failure = Some(std::mem::take(&mut self.rest));
        }
        if let Some(failure) = failure {
            let text = String::from_utf8_lossy(&failure);
            let (code, error) = problem(&text, 200, sql);
            // With a single column, it can also be a value.
            let is_value = matches!(&self.shape, Shape::Rows(readers) if readers.len() == 1) || code.is_none();
            if self.has_marks || is_broken || !is_value {
                return Err(error);
            }
        }
        if is_broken {
            return Err(connection_error("The connection was lost in the middle of the answer"));
        }
        if !self.rest.is_empty() {
            let rest = std::mem::take(&mut self.rest);
            self.line(&rest, sink)?;
        }
        Ok(if matches!(self.shape, Shape::Nothing) { Finish::Done } else { Finish::Rows })
    }
}

fn plain(field: &[u8]) -> String {
    String::from_utf8_lossy(&unescape(field)).into_owned()
}

/// Where `Code: 395. DB::Exception: …` starts.
fn place_of_error(text: &[u8]) -> Option<usize> {
    let end = memmem::find(text, b"Exception: ")?;
    let start = memmem::rfind(&text[..end], b"Code: ")?;
    let between = text[start + 6..end].strip_suffix(b"DB::").unwrap_or(&text[start + 6..end]);
    let is_code = between.iter().take_while(|byte| byte.is_ascii_digit()).count();
    (is_code > 0 && between.get(is_code) == Some(&b'.') && between.len() < 40).then_some(start)
}

/// Reads an error such as `Code: 62. DB::Exception: Syntax error: failed at position 1 (SELEC): SELEC. Expected one of:
/// SELECT query. (SYNTAX_ERROR) (version 26.12.14.7 (official build))`.
pub fn problem(text: &str, status: u16, sql: &str) -> (Option<u32>, DbError) {
    let Some(start) = place_of_error(text.as_bytes()) else {
        // Something else than ClickHouse has answered, or it speaks another protocol at this port.
        let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("there is no answer");
        let line: String = line.chars().take(300).collect();
        return (None, connection_error(format!("HTTP {status}: {line}")));
    };
    let text = &text[start + "Code: ".len()..];
    let code = text.split('.').next().and_then(|code| code.parse().ok());
    let text = text.split_once("Exception: ").map_or(text, |(_, text)| text);
    // Behind it, there can be the calls that have led to it, or the end of the mark.
    let text = text.split("\n\n").next().unwrap_or(text);
    let text = text.split_once(" (version ").map_or(text, |(text, _)| text);
    let text = text.split_once("Stack trace:").map_or(text, |(text, _)| text).trim_end_matches([',', ' ', '\n', '\r']);
    let (text, name) = match text.rsplit_once(" (") {
        Some((text, name)) if is_error_name(name) => (text, name.trim_end_matches(')')),
        _ => (text, ""),
    };
    // All words that would have been possible, or the whole statement once more.
    let long = ["Expected one of: ", ". In scope ", ": In scope ", ": While executing ", ": while executing "];
    let end = long.iter().filter_map(|part| text.find(part)).min().unwrap_or(text.len());
    let text = text[..end].trim_end_matches(['.', ' ', ':']);

    let position = text.split_once("failed at position ").and_then(|(_, rest)| {
        let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        rest[..digits].parse::<usize>().ok()?.checked_sub(1)
    });
    let kind = match code {
        Some(192..=194 | 516) => ErrorKind::Auth,
        Some(394) => ErrorKind::Cancelled,
        _ => ErrorKind::Query,
    };
    let message = if name.is_empty() { text.to_owned() } else { format!("{text} ({name})") };
    (code, DbError { kind, message, position: position.filter(|position| *position <= sql.len()) })
}

/// `UNKNOWN_TABLE)`
fn is_error_name(text: &str) -> bool {
    text.strip_suffix(')').is_some_and(|name| {
        name.len() > 2 && name.bytes().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
    })
}
