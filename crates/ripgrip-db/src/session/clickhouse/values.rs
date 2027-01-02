//! The values of ClickHouse in its format `TabSeparated`.

use ripgrip_sql::{Dialect, TokenKind, tokenize};

use crate::{Column, Value, ValueKind};

/// Reads the values of a column.
pub struct Reader {
    kind: ValueKind,
    form: Form,
}

enum Form {
    Escaped,
    /// It is filled up with zeros.
    Fixed,
    /// A list or a map is already written as in SQL, where a `\` belongs to it.
    Literal,
    /// Each value has a type of its own, and only looks tell which ones are lists.
    Mixed,
}

impl Reader {
    pub fn column(name: &str, type_name: &str) -> (Column, Self) {
        let inner = inner_type(type_name);
        let base = inner.split('(').next().unwrap_or_default();
        let kind = match base {
            "Bool" => ValueKind::Bool,
            "JSON" | "Object" => ValueKind::Json,
            "Enum8" | "Enum16" => ValueKind::Enum,
            "String" | "FixedString" => ValueKind::Text,
            "Date" | "Date32" | "DateTime" | "DateTime64" | "Time" | "Time64" => ValueKind::DateTime,
            "AggregateFunction" => ValueKind::Binary,
            _ if is_number(base) => ValueKind::Number,
            _ => ValueKind::Other,
        };
        let form = match base {
            "Array" | "Map" | "Tuple" | "Nested" => Form::Literal,
            "FixedString" => Form::Fixed,
            "Variant" | "Dynamic" => Form::Mixed,
            _ => Form::Escaped,
        };
        (Column { name: name.to_owned(), type_name: type_name.to_owned(), kind, origin: None }, Self { kind, form })
    }

    /// Whether a value can have no letters at all.
    pub fn can_be_empty(&self) -> bool {
        !matches!(self.form, Form::Literal)
            && !matches!(self.kind, ValueKind::Bool | ValueKind::DateTime | ValueKind::Json | ValueKind::Number)
    }

    pub fn read(&self, field: &[u8]) -> Value {
        if field == b"\\N" {
            return Value::Null;
        }
        if matches!(self.form, Form::Literal) || matches!(self.form, Form::Mixed) && looks_like_a_list(field) {
            return text_or_bytes(field.to_vec());
        }
        let bytes = unescape(field);
        match (self.kind, &self.form) {
            (ValueKind::Binary, _) => Value::Bytes(bytes),
            (ValueKind::Number, _) => Value::Number(String::from_utf8_lossy(&bytes).into_owned()),
            (_, Form::Fixed) => {
                let length = bytes.iter().rposition(|byte| *byte != 0).map_or(0, |last| last + 1);
                match std::str::from_utf8(&bytes[..length]) {
                    Ok(text) => Value::Text(text.to_owned()),
                    Err(_) => Value::Bytes(bytes),
                }
            }
            _ => text_or_bytes(bytes),
        }
    }
}

fn looks_like_a_list(field: &[u8]) -> bool {
    matches!(
        (field.first(), field.last()),
        (Some(b'['), Some(b']')) | (Some(b'('), Some(b')')) | (Some(b'{'), Some(b'}'))
    )
}

/// The type without what only tells how its values are kept.
pub fn inner_type(type_name: &str) -> &str {
    for outer in ["Nullable(", "LowCardinality("] {
        if let Some(inner) = type_name.strip_prefix(outer) {
            return inner_type(inner.strip_suffix(')').unwrap_or(inner));
        }
    }
    // `SimpleAggregateFunction(max, UInt64)`
    match type_name.strip_prefix("SimpleAggregateFunction(").and_then(|rest| rest.split_once(", ")) {
        Some((_, inner)) => inner_type(inner.strip_suffix(')').unwrap_or(inner)),
        None => type_name,
    }
}

fn is_number(base: &str) -> bool {
    let is_size = |rest: &str| rest.parse::<u16>().is_ok();
    ["Int", "UInt", "Float", "BFloat", "Decimal"].iter().any(|name| base.strip_prefix(name).is_some_and(is_size))
        || base == "Decimal"
        || base.starts_with("Interval")
}

pub fn text_or_bytes(bytes: Vec<u8>) -> Value {
    String::from_utf8(bytes).map_or_else(|error| Value::Bytes(error.into_bytes()), Value::Text)
}

pub fn unescape(field: &[u8]) -> Vec<u8> {
    if !field.contains(&b'\\') {
        return field.to_vec();
    }
    let mut bytes = Vec::with_capacity(field.len());
    let mut rest = field.iter();
    while let Some(&byte) = rest.next() {
        bytes.push(match byte {
            b'\\' => match rest.next() {
                Some(b'b') => 8,
                Some(b'f') => 12,
                Some(b'n') => b'\n',
                Some(b'r') => b'\r',
                Some(b't') => b'\t',
                Some(b'0') => 0,
                Some(&other) => other,
                None => byte,
            },
            byte => byte,
        });
    }
    bytes
}

/// `{'a':1}` as `map('a',1)`. `None` if there is anything else than values in it.
pub fn map_literal(text: &str) -> Option<String> {
    let mut sql = String::new();
    let mut open = Vec::new();
    for token in tokenize(text, Dialect::ClickHouse) {
        let word = &text[token.range()];
        match (token.kind, word) {
            (TokenKind::Whitespace | TokenKind::String | TokenKind::Number, _) | (_, "," | "-" | "+") => {
                sql.push_str(word);
            }
            (_, "{" | "[" | "(") => {
                open.push(word.as_bytes()[0]);
                sql.push_str(if word == "{" { "map(" } else { word });
            }
            (_, "}" | "]" | ")") => {
                let is_pair = matches!((open.pop()?, word), (b'{', "}") | (b'[', "]") | (b'(', ")"));
                sql.push_str(if !is_pair {
                    return None;
                } else if word == "}" {
                    ")"
                } else {
                    word
                });
            }
            (_, ":") if open.last() == Some(&b'{') => sql.push(','),
            (_, word) if ["true", "false", "null", "nan", "inf"].iter().any(|own| word.eq_ignore_ascii_case(own)) => {
                sql.push_str(word);
            }
            _ => return None,
        }
    }
    (open.is_empty() && sql.trim_start().starts_with("map(")).then_some(sql)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_becomes_an_expression() {
        assert_eq!(map_literal(r"{'a':[1,-2],'it\'s':[]}").unwrap(), r"map('a',[1,-2],'it\'s',[])");
        assert_eq!(map_literal("{'a':sleep(3)}"), None);
    }
}
