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
    match value {
        Value::Bytes(bytes) => extension_of(bytes),
        Value::Document(_) => "json",
        Value::Text(text) if text.trim_start().starts_with(['{', '[']) && is_json(text) => "json",
        _ => "txt",
    }
}

/// The same for bytes, as their start tells.
pub fn extension_of(bytes: &[u8]) -> &'static str {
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
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return "webp";
    }
    KNOWN.iter().find(|(start, _)| bytes.starts_with(start)).map_or("bin", |(_, name)| name)
}

/// How wide and high a picture is, as its first bytes tell without decoding it. `None` if it is none, or one that
/// moves in a way that [`still`] cannot stop.
pub fn picture_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let part = |at: usize, length: usize| bytes.get(at..at + length);
    let join = |all: u32, byte: &u8| all << 8 | u32::from(*byte);
    let big = |at, length| Some(part(at, length)?.iter().fold(0, join));
    let little = |at, length| Some(part(at, length)?.iter().rev().fold(0, join));
    match extension_of(bytes) {
        "png" => Some((big(16, 4)?, big(20, 4)?)),
        "gif" => Some((little(6, 2)?, little(8, 2)?)),
        // The first version of its header had less room.
        "bmp" if little(14, 4)? == 12 => Some((little(18, 2)?, little(20, 2)?)),
        // The height is negative if the first line is at the top.
        "bmp" => Some((little(18, 4)?, little(22, 4)?.cast_signed().unsigned_abs())),
        "webp" => match part(12, 4)? {
            b"VP8 " => Some((little(26, 2)? & 0x3fff, little(28, 2)? & 0x3fff)),
            b"VP8L" => little(21, 4).map(|bits| ((bits & 0x3fff) + 1, (bits >> 14 & 0x3fff) + 1)),
            b"VP8X" if little(20, 1)? & 2 == 0 => Some((little(24, 3)? + 1, little(27, 3)? + 1)),
            _ => None,
        },
        "jpg" => {
            // Other parts can come before the one with the size, such as a small preview.
            let mut at = 2;
            loop {
                at += match big(at, 2)? {
                    0xffc4 | 0xffc8 | 0xffcc => 2 + big(at + 2, 2)? as usize,
                    0xffc0..=0xffcf => return Some((big(at + 7, 2)?, big(at + 5, 2)?)),
                    0xff01 | 0xffd0..=0xffd7 => 2,
                    0xffff => 1,
                    0xff02.. => 2 + big(at + 2, 2)? as usize,
                    _ => return None,
                }
            }
        }
        _ => None,
    }
}

/// The picture without those that come after it in a GIF. A small file can have so many that they fill the memory.
pub fn still(bytes: &[u8]) -> Vec<u8> {
    match (extension_of(bytes), end_of_first_frame(bytes)) {
        // It says that nothing else comes.
        ("gif", Some(end)) => [&bytes[..end], b";"].concat(),
        _ => bytes.to_vec(),
    }
}

fn end_of_first_frame(gif: &[u8]) -> Option<usize> {
    let colors = |flags: u8| if flags & 0x80 == 0 { 0 } else { 6 << (flags & 7) };
    let mut at = 13 + colors(*gif.get(10)?);
    loop {
        let is_frame = match gif.get(at)? {
            b',' => true,
            b'!' => false,
            _ => return None,
        };
        at += if is_frame { 11 + colors(*gif.get(at + 9)?) } else { 2 };
        while let length @ 1.. = *gif.get(at)? {
            at += 1 + usize::from(length);
        }
        at += 1;
        if is_frame {
            return Some(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_size_of_a_picture_from_its_start() {
        let files: [(&[u8], (u32, u32)); 8] = [
            (b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x01\x40\0\0\0\xc8", (320, 200)),
            (b"GIF89a\x78\0\x50\0", (120, 80)),
            (b"BM\x9a\x0e\0\0\0\0\0\0\x8a\0\0\0\x28\0\0\0\x28\0\0\0\xe2\xff\xff\xff", (40, 30)),
            (b"BM\x2a\x0e\0\0\0\0\0\0\x1a\0\0\0\x0c\0\0\0\x28\0\x1e\0", (40, 30)),
            (b"\xff\xd8\xff\xe0\0\x04ab\xff\xff\xc2\0\x11\x08\x07\xd0\x0b\xb8", (3000, 2000)),
            (b"RIFF\xe8\x0b\0\0WEBPVP8 \xdc\x0b\0\0\xd0\x49\0\x9d\x01\x2a\xc8\0\x78\0", (200, 120)),
            (b"RIFF\x22\0\0\0WEBPVP8L\x15\0\0\0\x2f\xc8\0\x1e\x10", (201, 121)),
            (b"RIFF\x9e\x06\0\0WEBPVP8X\x0a\0\0\0\x10\0\0\0\xca\0\0\x62\0\0", (203, 99)),
        ];
        for (bytes, size) in files {
            assert_eq!(picture_size(bytes), Some(size), "{}", bytes.escape_ascii());
        }
    }
}
