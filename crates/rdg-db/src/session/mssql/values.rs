//! The types of SQL Server, and how their values come over the wire.

use std::fmt::Write as _;

use encoding_rs::Encoding;
use jiff::{ToSpan as _, civil};

use super::wire::{Wire, not_tds, utf16};
use crate::{Result, Value, ValueKind, value::is_plain_number};

/// A column of a result.
pub struct Field {
    pub name: String,
    pub type_name: String,
    pub kind: ValueKind,
    /// The server has added it by itself.
    pub is_hidden: bool,
    what: What,
    shape: Shape,
}

/// How to read the bytes of a value.
#[derive(Debug, Clone, Copy, PartialEq)]
enum What {
    Nothing,
    /// Only the smallest one has no sign.
    Whole,
    Bit,
    Float,
    /// The digits after the point.
    Decimal(u8),
    Money,
    Guid,
    /// Two numbers since 1900. The short form has minutes.
    OldDateTime,
    Date,
    Time(u8),
    DateTime(u8),
    DateTimeOffset(u8),
    Text(Letters),
    Bytes,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Letters {
    Utf16,
    Page(&'static Encoding),
    /// The upper half of an alphabet of DOS, which old collations still have.
    Dos(&'static str),
}

/// Where a value ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Fixed(usize),
    /// The length is in one byte, and 0 is NULL.
    Byte,
    /// The length is in two bytes.
    Short,
    /// It comes in pieces.
    Pieces,
    /// The old types for long texts, with a pointer before the length.
    Pointer,
    /// Each value has its own type.
    Variant,
}

/// Reads the columns of a result.
pub async fn fields(wire: &mut Wire) -> Result<Vec<Field>> {
    let count = wire.u16().await?;
    if count == u16::MAX {
        return Ok(Vec::new());
    }
    let mut fields = Vec::with_capacity(count.into());
    for _ in 0..count {
        let user_type = wire.u32().await?;
        let flags = wire.u16().await?;
        let id = wire.u8().await?;
        let (mut type_name, what, shape) = read_type(wire, id).await?;
        if shape == Shape::Pointer {
            // The names of the table.
            for _ in 0..wire.u8().await? {
                wire.long_text().await?;
            }
        }
        if user_type == 80 {
            type_name = "rowversion".into();
        }
        let kind = kind(&type_name, what, shape);
        fields.push(Field {
            name: wire.short_text().await?,
            type_name,
            kind,
            is_hidden: flags & 0x2000 != 0,
            what,
            shape,
        });
    }
    Ok(fields)
}

fn kind(type_name: &str, what: What, shape: Shape) -> ValueKind {
    match what {
        _ if shape == Shape::Variant || type_name == "xml" => ValueKind::Other,
        What::Whole | What::Float | What::Decimal(_) | What::Money => ValueKind::Number,
        What::Bit => ValueKind::Bool,
        What::OldDateTime | What::Date | What::Time(_) | What::DateTime(_) | What::DateTimeOffset(_) => {
            ValueKind::DateTime
        }
        What::Text(_) => ValueKind::Text,
        What::Bytes => ValueKind::Binary,
        What::Guid | What::Nothing => ValueKind::Other,
    }
}

/// Reads what follows the number of a type.
async fn read_type(wire: &mut Wire, id: u8) -> Result<(String, What, Shape)> {
    let whole = |size: usize| match size {
        1 => "tinyint",
        2 => "smallint",
        4 => "int",
        _ => "bigint",
    };
    let limit = |length: u16, unit: u16| match length {
        u16::MAX => "max".to_owned(),
        length => (length / unit).to_string(),
    };
    let sized = |length: u16| if length == u16::MAX { Shape::Pieces } else { Shape::Short };
    let named = |name: &str, what: What, shape: Shape| Ok((name.to_owned(), what, shape));

    match id {
        0x1F => named("null", What::Nothing, Shape::Fixed(0)),
        0x30 => named("tinyint", What::Whole, Shape::Fixed(1)),
        0x34 => named("smallint", What::Whole, Shape::Fixed(2)),
        0x38 => named("int", What::Whole, Shape::Fixed(4)),
        0x7F => named("bigint", What::Whole, Shape::Fixed(8)),
        0x32 => named("bit", What::Bit, Shape::Fixed(1)),
        0x3B => named("real", What::Float, Shape::Fixed(4)),
        0x3E => named("float", What::Float, Shape::Fixed(8)),
        0x7A => named("smallmoney", What::Money, Shape::Fixed(4)),
        0x3C => named("money", What::Money, Shape::Fixed(8)),
        0x3A => named("smalldatetime", What::OldDateTime, Shape::Fixed(4)),
        0x3D => named("datetime", What::OldDateTime, Shape::Fixed(8)),
        0x26 => named(whole(wire.u8().await?.into()), What::Whole, Shape::Byte),
        0x68 => wire.u8().await.and(named("bit", What::Bit, Shape::Byte)),
        0x6D => named(if wire.u8().await? == 4 { "real" } else { "float" }, What::Float, Shape::Byte),
        0x6E => named(if wire.u8().await? == 4 { "smallmoney" } else { "money" }, What::Money, Shape::Byte),
        0x6F => named(if wire.u8().await? == 4 { "smalldatetime" } else { "datetime" }, What::OldDateTime, Shape::Byte),
        0x24 => wire.u8().await.and(named("uniqueidentifier", What::Guid, Shape::Byte)),
        0x37 | 0x3F | 0x6A | 0x6C => {
            let [_, precision, scale] = wire.array().await?;
            let name = if matches!(id, 0x37 | 0x6A) { "decimal" } else { "numeric" };
            Ok((format!("{name}({precision},{scale})"), What::Decimal(scale), Shape::Byte))
        }
        0x28 => named("date", What::Date, Shape::Byte),
        0x29..=0x2B => {
            let scale = wire.u8().await?;
            let (name, what) = match id {
                0x29 => ("time", What::Time(scale)),
                0x2A => ("datetime2", What::DateTime(scale)),
                _ => ("datetimeoffset", What::DateTimeOffset(scale)),
            };
            Ok((format!("{name}({scale})"), what, Shape::Byte))
        }
        0xA5 | 0xAD => {
            let length = wire.u16().await?;
            let name = if id == 0xA5 { "varbinary" } else { "binary" };
            Ok((format!("{name}({})", limit(length, 1)), What::Bytes, sized(length)))
        }
        0xA7 | 0xAF => {
            let length = wire.u16().await?;
            let letters = letters(wire.array().await?);
            let name = if id == 0xA7 { "varchar" } else { "char" };
            Ok((format!("{name}({})", limit(length, 1)), What::Text(letters), sized(length)))
        }
        0xE7 | 0xEF => {
            let length = wire.u16().await?;
            wire.array::<5>().await?;
            let name = if id == 0xE7 { "nvarchar" } else { "nchar" };
            Ok((format!("{name}({})", limit(length, 2)), What::Text(Letters::Utf16), sized(length)))
        }
        0xF1 => {
            if wire.u8().await? != 0 {
                wire.short_text().await?;
                wire.short_text().await?;
                wire.long_text().await?;
            }
            named("xml", What::Text(Letters::Utf16), Shape::Pieces)
        }
        // A type of its own, such as `geography`.
        0xF0 => {
            wire.u16().await?;
            wire.short_text().await?;
            wire.short_text().await?;
            let name = wire.short_text().await?;
            wire.long_text().await?;
            Ok((name, What::Bytes, Shape::Pieces))
        }
        0x22 => wire.u32().await.and(named("image", What::Bytes, Shape::Pointer)),
        0x23 => {
            wire.u32().await?;
            let letters = letters(wire.array().await?);
            named("text", What::Text(letters), Shape::Pointer)
        }
        0x63 => {
            wire.u32().await?;
            wire.array::<5>().await?;
            named("ntext", What::Text(Letters::Utf16), Shape::Pointer)
        }
        0x62 => wire.u32().await.and(named("sql_variant", What::Nothing, Shape::Variant)),
        _ => Err(not_tds()),
    }
}

/// Reads a row. In one of the two kinds of rows, a list of bits tells before the values which of
/// them are NULL, and these are left out.
pub async fn row(wire: &mut Wire, fields: &[Field], has_bits: bool) -> Result<Vec<Value>> {
    let bits = if has_bits { wire.bytes(fields.len().div_ceil(8)).await?.to_vec() } else { Vec::new() };
    let mut values = Vec::with_capacity(fields.len());
    for (index, field) in fields.iter().enumerate() {
        let is_null = bits.get(index / 8).is_some_and(|byte| byte >> (index % 8) & 1 == 1);
        let value = if is_null { Value::Null } else { read(wire, field.what, field.shape).await? };
        if !field.is_hidden {
            values.push(value);
        }
    }
    Ok(values)
}

/// Reads a value that a procedure returns. They are not shown, as the app declares none.
pub async fn skip_returned(wire: &mut Wire) -> Result<()> {
    wire.u16().await?;
    wire.short_text().await?;
    wire.array::<7>().await?;
    let id = wire.u8().await?;
    let (_, what, shape) = read_type(wire, id).await?;
    read(wire, what, shape).await.map(drop)
}

async fn read(wire: &mut Wire, what: What, shape: Shape) -> Result<Value> {
    let length = match shape {
        Shape::Fixed(length) => length,
        Shape::Byte => match wire.u8().await? {
            0 => return Ok(Value::Null),
            length => length.into(),
        },
        Shape::Short => match wire.u16().await? {
            u16::MAX => return Ok(Value::Null),
            length => length.into(),
        },
        Shape::Pointer => {
            let pointer = wire.u8().await?;
            if pointer == 0 {
                return Ok(Value::Null);
            }
            // With the time of the last change.
            wire.bytes(usize::from(pointer) + 8).await?;
            wire.u32().await? as usize
        }
        Shape::Pieces => {
            if wire.u64().await? == u64::MAX {
                return Ok(Value::Null);
            }
            let mut whole = Vec::new();
            loop {
                match wire.u32().await? {
                    0 => return decode(what, &whole),
                    length => whole.extend_from_slice(wire.bytes(length as usize).await?),
                }
            }
        }
        Shape::Variant => return read_variant(wire).await,
    };
    decode(what, wire.bytes(length).await?)
}

async fn read_variant(wire: &mut Wire) -> Result<Value> {
    let length = wire.u32().await? as usize;
    if length == 0 {
        return Ok(Value::Null);
    }
    let [id, count] = wire.array().await?;
    let facts = wire.bytes(count.into()).await?.to_vec();
    let scale = |at: usize| facts.get(at).copied().unwrap_or_default();
    let what = match id {
        0x30 | 0x34 | 0x38 | 0x7F => What::Whole,
        0x32 => What::Bit,
        0x3B | 0x3E => What::Float,
        0x7A | 0x3C => What::Money,
        0x3A | 0x3D => What::OldDateTime,
        0x24 => What::Guid,
        0x6A | 0x6C => What::Decimal(scale(1)),
        0x28 => What::Date,
        0x29 => What::Time(scale(0)),
        0x2A => What::DateTime(scale(0)),
        0x2B => What::DateTimeOffset(scale(0)),
        0xA7 | 0xAF => What::Text(letters(facts.get(..5).and_then(|five| five.try_into().ok()).unwrap_or_default())),
        0xE7 | 0xEF => What::Text(Letters::Utf16),
        _ => What::Bytes,
    };
    let rest = length.checked_sub(2 + facts.len()).ok_or_else(not_tds)?;
    decode(what, wire.bytes(rest).await?)
}

fn decode(what: What, bytes: &[u8]) -> Result<Value> {
    // Up to 16 bytes, the smallest first.
    let number = |bytes: &[u8]| bytes.iter().rev().fold(0_u128, |number, byte| number << 8 | u128::from(*byte));
    let text = match what {
        What::Nothing => return Ok(Value::Null),
        What::Bytes => return Ok(Value::Bytes(bytes.to_vec())),
        What::Text(letters) => return Ok(Value::Text(letters.read(bytes))),
        What::Whole => {
            let number = match *bytes {
                [one] => i64::from(one),
                [a, b] => i16::from_le_bytes([a, b]).into(),
                [a, b, c, d] => i32::from_le_bytes([a, b, c, d]).into(),
                _ => i64::from_le_bytes(bytes.try_into().map_err(|_| not_tds())?),
            };
            return Ok(Value::Number(number.to_string()));
        }
        What::Bit => if bytes.first() == Some(&0) { "false" } else { "true" }.to_owned(),
        What::Float => {
            // The shortest text that reads back as the same number.
            let text = match *bytes {
                [a, b, c, d] => format!("{:?}", f32::from_le_bytes([a, b, c, d])),
                _ => format!("{:?}", f64::from_le_bytes(bytes.try_into().map_err(|_| not_tds())?)),
            };
            let text = text.strip_suffix(".0").map(str::to_owned).unwrap_or(text);
            return Ok(if is_plain_number(&text) { Value::Number(text) } else { Value::Text(text) });
        }
        What::Decimal(scale) => {
            let (sign, digits) = bytes.split_first().ok_or_else(not_tds)?;
            return Ok(Value::Number(with_point(*sign == 0, number(digits), scale)));
        }
        What::Money => {
            // The larger one comes as two halves, the upper one first.
            let number = match *bytes {
                [a, b, c, d] => i32::from_le_bytes([a, b, c, d]).into(),
                [a, b, c, d, e, f, g, h] => i64::from_le_bytes([e, f, g, h, a, b, c, d]),
                _ => return Err(not_tds()),
            };
            return Ok(Value::Number(with_point(number < 0, number.unsigned_abs().into(), 4)));
        }
        What::Guid => {
            // The first three parts have their bytes the other way around.
            let [a, b, c, d, e, f, g, h, rest @ ..] = bytes else { return Err(not_tds()) };
            let mut text = String::with_capacity(36);
            for (index, byte) in [d, c, b, a, f, e, h, g].into_iter().chain(rest).enumerate() {
                let dash = if matches!(index, 4 | 6 | 8 | 10) { "-" } else { "" };
                let _ = write!(text, "{dash}{byte:02X}");
            }
            text
        }
        What::OldDateTime => {
            let start = civil::date(1900, 1, 1);
            match *bytes {
                [a, b, c, d] => {
                    let minutes = u16::from_le_bytes([c, d]);
                    let date = after(start, u16::from_le_bytes([a, b]).into())?;
                    format!("{date} {:02}:{:02}:00", minutes / 60, minutes % 60)
                }
                [a, b, c, d, e, f, g, h] => {
                    let date = after(start, i32::from_le_bytes([a, b, c, d]))?;
                    // Three hundred of them are a second.
                    let parts = u64::from(u32::from_le_bytes([e, f, g, h]));
                    format!("{date} {}", time((parts * 10 + 1) / 3, 3))
                }
                _ => return Err(not_tds()),
            }
        }
        What::Date => date(bytes)?.to_string(),
        What::Time(scale) => time(number(bytes) as u64, scale),
        What::DateTime(scale) => {
            let (clock, day) = bytes.split_at_checked(bytes.len().wrapping_sub(3)).ok_or_else(not_tds)?;
            format!("{} {}", date(day)?, time(number(clock) as u64, scale))
        }
        What::DateTimeOffset(scale) => {
            let [clock @ .., a, b, c, low, high] = bytes else { return Err(not_tds()) };
            // It comes in the time of Greenwich, and is shown in that of the place.
            let offset = i16::from_le_bytes([*low, *high]);
            let unit = 10_u64.pow(scale.into());
            let clock = number(clock) as u64;
            let whole = date(&[*a, *b, *c])?.at(0, 0, 0, 0);
            let seconds = (clock / unit) as i64 + i64::from(offset) * 60;
            let whole = whole.checked_add(seconds.seconds()).map_err(|_| not_tds())?;
            let fraction = if scale == 0 { String::new() } else { format!(".{:0w$}", clock % unit, w = scale.into()) };
            let sign = if offset < 0 { '-' } else { '+' };
            let (hours, minutes) = (offset.unsigned_abs() / 60, offset.unsigned_abs() % 60);
            format!("{} {}{fraction} {sign}{hours:02}:{minutes:02}", whole.date(), whole.time())
        }
    };
    Ok(Value::Text(text))
}

fn with_point(is_negative: bool, digits: u128, scale: u8) -> String {
    let scale = usize::from(scale);
    let mut text = format!("{digits:0width$}", width = scale + 1);
    if scale > 0 {
        text.insert(text.len() - scale, '.');
    }
    if is_negative && digits != 0 { format!("-{text}") } else { text }
}

fn after(start: civil::Date, days: i32) -> Result<civil::Date> {
    start.checked_add(i64::from(days).days()).map_err(|_| not_tds())
}

/// Counts from the first day of the calendar.
fn date(bytes: &[u8]) -> Result<civil::Date> {
    let [a, b, c] = *bytes else { return Err(not_tds()) };
    after(civil::date(1, 1, 1), i32::from_le_bytes([a, b, c, 0]))
}

/// `scale` is the number of digits after the seconds.
fn time(parts: u64, scale: u8) -> String {
    let unit = 10_u64.pow(scale.into());
    let (seconds, fraction) = (parts / unit, parts % unit);
    let text = format!("{:02}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60);
    if scale == 0 { text } else { format!("{text}.{fraction:0width$}", width = scale.into()) }
}

impl Letters {
    fn read(self, bytes: &[u8]) -> String {
        match self {
            Letters::Utf16 => utf16(bytes),
            Letters::Page(page) => page.decode_without_bom_handling(bytes).0.into_owned(),
            Letters::Dos(upper) => {
                let letter = |byte: &u8| match byte.checked_sub(0x80) {
                    Some(index) => upper.chars().nth(index.into()).unwrap_or(char::REPLACEMENT_CHARACTER),
                    None => char::from(*byte),
                };
                bytes.iter().map(letter).collect()
            }
        }
    }
}

/// The alphabet of a collation, by its language.
fn letters(collation: [u8; 5]) -> Letters {
    use encoding_rs::*;
    let [a, b, c, d, sort_order] = collation;
    let facts = u32::from_le_bytes([a, b, c, d]);
    if facts >> 26 & 1 == 1 {
        return Letters::Page(UTF_8);
    }
    match sort_order {
        30..=35 => return Letters::Dos(PAGE_437),
        40..=45 | 49 | 55..=61 => return Letters::Dos(PAGE_850),
        _ => {}
    }
    let language = facts & 0xFFFF;
    // The lower part is the language, and the upper one the country.
    Letters::Page(match (language & 0x3FF, language) {
        (0x1A, 0x0C1A | 0x1C1A | 0x201A) => WINDOWS_1251,
        (0x05 | 0x0E | 0x15 | 0x18 | 0x1A | 0x1B | 0x1C | 0x24 | 0x42, _) => WINDOWS_1250,
        (0x02 | 0x19 | 0x22 | 0x23 | 0x2F | 0x3F | 0x40 | 0x44 | 0x50 | 0x6D | 0x85, _) => WINDOWS_1251,
        (0x2C | 0x43, 0x082C | 0x0843) => WINDOWS_1251,
        (0x08, _) => WINDOWS_1253,
        (0x1F | 0x2C | 0x43, _) => WINDOWS_1254,
        (0x0D, _) => WINDOWS_1255,
        (0x01 | 0x20 | 0x29 | 0x5A | 0x63 | 0x80 | 0x8C, _) => WINDOWS_1256,
        (0x25..=0x27, _) => WINDOWS_1257,
        (0x2A, _) => WINDOWS_1258,
        (0x1E, _) => WINDOWS_874,
        (0x11, _) => SHIFT_JIS,
        (0x12, _) => EUC_KR,
        (0x04, 0x0404 | 0x0C04 | 0x1404) => BIG5,
        (0x04, _) => GBK,
        _ => WINDOWS_1252,
    })
}

const PAGE_437: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";
const PAGE_850: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜø£Ø×ƒáíóúñÑªº¿®¬½¼¡«»░▒▓│┤ÁÂÀ©╣║╗╝¢¥┐└┴┬├─┼ãÃ╚╔╩╦╠═╬¤ðÐÊËÈıÍÎÏ┘┌█▄¦Ì▀ÓßÔÒõÕµþÞÚÛÙýÝ¯´\u{ad}±‗¾¶§÷¸°¨·¹³²■\u{a0}";
