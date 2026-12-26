//! The value of a cell in a file of its own.

use crate::{Column, DbError, ErrorKind, Result, Value, document::is_json, edit};

/// As the database would give it to a program: bytes as they are, everything else as text.
pub fn to_bytes(value: &Value) -> Vec<u8> {
    match value {
        Value::Bytes(bytes) => bytes.clone(),
        _ => value.display().unwrap_or_default().into_bytes(),
    }
}

/// Reads what [`to_bytes`] has written. What is not text only fits into a column for bytes.
pub fn from_bytes(bytes: Vec<u8>, column: &Column, old: Option<&Value>) -> Result<Value> {
    if edit::holds_bytes(column, old) {
        return Ok(Value::Bytes(bytes));
    }
    let text = String::from_utf8(bytes);
    text.map(Value::Text).map_err(|_| DbError::new(ErrorKind::Io, "The file is not a text in UTF-8"))
}

/// The usual ending of the name of such a file, so that other programs can open it.
pub fn extension(value: &Value) -> &'static str {
    const KNOWN: [(&[u8], &str); 8] = [
        (b"\x89PNG", "png"),
        (b"\xff\xd8\xff", "jpg"),
        (b"GIF8", "gif"),
        (b"%PDF", "pdf"),
        (b"PK\x03\x04", "zip"),
        (b"\x1f\x8b", "gz"),
        (b"BM", "bmp"),
        (b"SQLite format 3", "db"),
    ];
    match value {
        Value::Bytes(bytes) if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => "webp",
        Value::Bytes(bytes) => KNOWN.iter().find(|(start, _)| bytes.starts_with(start)).map_or("bin", |(_, name)| name),
        Value::Document(_) => "json",
        Value::Text(text) if text.trim_start().starts_with(['{', '[']) && is_json(text) => "json",
        _ => "txt",
    }
}
