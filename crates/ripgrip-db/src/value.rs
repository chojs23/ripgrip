use serde::{Deserialize, Serialize};

use crate::{Flow, Result, Sink};

/// A cell.
///
/// Servers send values as text, and they stay text here. Turning them into native
/// types would lose detail (numeric scale, time zones, types we do not know) that
/// the user expects to see, and to write back, unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Value {
    Null,
    Number(String),
    Text(String),
    Bytes(Vec<u8>),
    /// `true`, a list, a map, a set or a type of MongoDB, written as in [`crate::document`].
    ///
    /// Only DynamoDB and MongoDB have them. There the types belong to the values and not to the columns, and
    /// a text can look the same. For Redshift, it is JSON on its way into a `SUPER`.
    Document(String),
}

impl Value {
    /// The cell as text. `None` for NULL.
    pub fn display(&self) -> Option<String> {
        match self {
            Value::Null => None,
            Value::Number(text) | Value::Text(text) | Value::Document(text) => Some(text.clone()),
            Value::Bytes(bytes) => Some(format!("0x{}", hex(bytes))),
        }
    }

    /// The cell as Redis has it. Only what is no text comes as [`Value::Bytes`].
    pub fn into_bytes(self) -> Vec<u8> {
        match self {
            Value::Null => Vec::new(),
            Value::Number(text) | Value::Text(text) | Value::Document(text) => text.into_bytes(),
            Value::Bytes(bytes) => bytes,
        }
    }

    /// Reads what the user typed into a cell of the given kind.
    ///
    /// An empty string is only a valid value for text. Everywhere else it can only
    /// mean "no value".
    pub fn parse(text: &str, kind: ValueKind) -> Value {
        match kind {
            ValueKind::Text => Value::Text(text.to_owned()),
            _ if text.is_empty() => Value::Null,
            ValueKind::Number if is_plain_number(text) => Value::Number(text.to_owned()),
            ValueKind::Binary => unhex(text.strip_prefix("0x").unwrap_or(text))
                .map_or_else(|| Value::Text(text.to_owned()), Value::Bytes),
            _ => Value::Text(text.to_owned()),
        }
    }
}

/// `-12.5e3` yes, `NaN` and `Infinity` no: those need quotes in SQL.
pub(crate) fn is_plain_number(text: &str) -> bool {
    text.parse::<f64>().is_ok_and(f64::is_finite)
        && text.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E'))
}

/// A row as bytes. With a dozen values it would take a dozen allocations otherwise, and there can be
/// millions of them.
pub(crate) fn pack(row: &[Value]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for value in row {
        match value {
            Value::Null => push(&mut bytes, 0, &[]),
            Value::Number(text) => push(&mut bytes, 1, text.as_bytes()),
            Value::Text(text) => push(&mut bytes, 2, text.as_bytes()),
            Value::Bytes(value) => push(&mut bytes, 3, value),
            Value::Document(text) => push(&mut bytes, 4, text.as_bytes()),
        }
    }
    bytes.shrink_to_fit();
    bytes
}

/// Adds one value, with its kind and its length before it.
pub(crate) fn push(bytes: &mut Vec<u8>, kind: u8, value: &[u8]) {
    bytes.push(kind);
    bytes.extend((value.len() as u64).to_le_bytes());
    bytes.extend(value);
}

pub(crate) fn unpack(mut bytes: &[u8]) -> Vec<Value> {
    let mut row = Vec::new();
    while let Some((kind, rest)) = bytes.split_first() {
        let (length, rest) = rest.split_first_chunk::<8>().expect("each value has a length");
        let (value, rest) = rest.split_at(u64::from_le_bytes(*length) as usize);
        let text = || String::from_utf8_lossy(value).into_owned();
        row.push(match kind {
            0 => Value::Null,
            1 => Value::Number(text()),
            2 => Value::Text(text()),
            3 => Value::Bytes(value.to_vec()),
            _ => Value::Document(text()),
        });
        bytes = rest;
    }
    row
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

pub(crate) fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.is_ascii() || !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
}

/// How a column's values are shown, aligned, edited and exported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    Number,
    Bool,
    Text,
    Json,
    DateTime,
    Binary,
    /// Only PostgreSQL and CockroachDB tell. In MySQL these are a [`ValueKind::Text`].
    Enum,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    pub type_name: String,
    pub kind: ValueKind,
    /// `None` for a calculated value.
    pub origin: Option<Origin>,
}

/// The table column that a result column shows unchanged.
///
/// The name of a result column cannot tell: in `SELECT upper(email) AS email` it
/// only looks like one of the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    pub schema: String,
    pub table: String,
    pub column: String,
}

/// Which rows of a result to keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub offset: usize,
    pub limit: Option<usize>,
}

impl Window {
    pub const ALL: Window = Window { offset: 0, limit: None };

    pub fn first(limit: usize) -> Self {
        Self { offset: 0, limit: Some(limit) }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResultSet {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Value>>,
    /// Number of rows before the first one in `rows`.
    pub offset: usize,
    /// There are more rows after the last one in `rows`.
    pub has_more: bool,
}

impl ResultSet {
    /// Whether these are not all rows.
    pub fn is_part(&self) -> bool {
        self.has_more || self.offset > 0
    }

    /// The same rows with only these columns.
    pub fn with_columns(&self, columns: &[usize]) -> Self {
        let pick = |row: &Vec<Value>| columns.iter().map(|&column| row[column].clone()).collect();
        Self {
            columns: columns.iter().map(|&column| self.columns[column].clone()).collect(),
            rows: self.rows.iter().map(pick).collect(),
            ..*self
        }
    }
}

/// Gathers rows in memory, up to a limit.
pub struct Collector {
    window: Window,
    pub results: Vec<ResultSet>,
}

impl Collector {
    pub fn new(window: Window) -> Self {
        Self { window, results: Vec::new() }
    }
}

impl Sink for Collector {
    fn begin(&mut self, columns: Vec<Column>) -> Result<()> {
        self.results.push(ResultSet { columns, offset: self.window.offset, ..Default::default() });
        Ok(())
    }

    fn row(&mut self, row: Vec<Value>) -> Result<Flow> {
        let result = self.results.last_mut().expect("begin is called before row");
        // One row past the limit is read, only to know that it exists.
        if self.window.limit.is_some_and(|limit| result.rows.len() >= limit) {
            result.has_more = true;
            return Ok(Flow::Stop);
        }
        result.rows.push(row);
        Ok(Flow::Continue)
    }
}
