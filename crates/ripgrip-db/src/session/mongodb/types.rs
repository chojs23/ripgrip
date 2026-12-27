//! Values as they travel, and as the app has them.

use std::ops::RangeInclusive;

use base64::prelude::{BASE64_STANDARD, Engine as _};
use bson::{
    Binary, Bson, DateTime, Document, JavaScriptCodeWithScope, Regex, Timestamp, Uuid, oid::ObjectId,
    spec::BinarySubtype,
};

use super::super::items::Cell;
use crate::{
    Column, DbError, Engine, Result, Value,
    document::Node,
    edit,
    shell::{self, call, is_whole},
    value::unhex,
};

/// From 0000-01-01 to 9999-12-31, in milliseconds. Others would be shown as the last of them.
const YEARS_WITH_FOUR_DIGITS: RangeInclusive<i64> = -62_167_219_200_000..=253_402_300_799_999;

pub fn cells(document: Document) -> Vec<Cell> {
    document.into_iter().map(|(name, value)| Cell { name, node: node(value) }).collect()
}

pub fn node(value: Bson) -> Node {
    let made = |name: &str, arguments: Vec<Node>| Node::Call { name: name.to_owned(), arguments };
    let text = |text: String| Node::String(text);
    match value {
        Bson::Null | Bson::Undefined => Node::Null,
        Bson::Boolean(value) => Node::Bool(value),
        Bson::Int32(number) => Node::Number(number.to_string()),
        Bson::Double(number) if number.is_nan() => Node::Number("NaN".into()),
        Bson::Double(number) if number.is_infinite() => {
            Node::Number(if number > 0.0 { "Infinity" } else { "-Infinity" }.into())
        }
        // Unlike the other form, this one always has a dot or an exponent.
        Bson::Double(number) => Node::Number(format!("{number:?}")),
        Bson::Int64(number) => call("NumberLong", number.to_string()),
        Bson::Decimal128(number) => call("NumberDecimal", number.to_string()),
        Bson::String(value) | Bson::Symbol(value) => text(value),
        Bson::Array(values) => Node::List(values.into_iter().map(node).collect()),
        Bson::Document(document) => Node::Map(document.into_iter().map(|(name, value)| (name, node(value))).collect()),
        Bson::ObjectId(id) => call("ObjectId", id.to_hex()),
        Bson::DateTime(time) => match time.try_to_rfc3339_string() {
            Ok(shown) if YEARS_WITH_FOUR_DIGITS.contains(&time.timestamp_millis()) => call("ISODate", shown),
            _ => made("ISODate", vec![Node::Number(time.timestamp_millis().to_string())]),
        },
        Bson::Binary(Binary { subtype: BinarySubtype::Generic, bytes }) => Node::Bytes(bytes),
        Bson::Binary(binary) => match binary.to_uuid() {
            Ok(uuid) => call("UUID", uuid.to_string()),
            Err(_) => {
                let subtype = u8::from(binary.subtype).to_string();
                made("BinData", vec![Node::Number(subtype), text(BASE64_STANDARD.encode(binary.bytes))])
            }
        },
        Bson::RegularExpression(Regex { pattern, options }) => {
            made("RegExp", vec![text(pattern.to_string()), text(options.to_string())])
        }
        Bson::Timestamp(Timestamp { time, increment }) => {
            made("Timestamp", [time, increment].map(|part| Node::Number(part.to_string())).into())
        }
        Bson::JavaScriptCode(code) => call("Code", code),
        Bson::JavaScriptCodeWithScope(JavaScriptCodeWithScope { code, scope }) => {
            made("Code", vec![text(code), node(scope.into())])
        }
        Bson::MinKey => made("MinKey", Vec::new()),
        Bson::MaxKey => made("MaxKey", Vec::new()),
        // Nobody has used this type since version 1 of MongoDB.
        Bson::DbPointer(pointer) => text(format!("{pointer:?}")),
    }
}

/// How `mongoexport` writes a cell: with its type, wherever JSON has no such value. An import can read it.
pub fn to_json(column: &Column, value: &Value) -> Option<String> {
    let value = edit::exact(Engine::MongoDb, column, Some(value), value);
    bson(Node::from(&value)).ok().map(|value| extended_json(&value))
}

fn extended_json(value: &Bson) -> String {
    let text = |text: &str| serde_json::Value::from(text).to_string();
    match value {
        Bson::Document(document) => {
            let parts = document.iter().map(|(name, value)| format!("{}:{}", text(name), extended_json(value)));
            format!("{{{}}}", parts.collect::<Vec<_>>().join(","))
        }
        Bson::Array(parts) => format!("[{}]", parts.iter().map(extended_json).collect::<Vec<_>>().join(",")),
        Bson::DateTime(time) if !YEARS_WITH_FOUR_DIGITS.contains(&time.timestamp_millis()) => {
            format!(r#"{{"$date":{{"$numberLong":"{}"}}}}"#, time.timestamp_millis())
        }
        value => value.clone().into_relaxed_extjson().to_string(),
    }
}

pub fn document(node: Node) -> Result<Document> {
    match bson(node)? {
        Bson::Document(document) => Ok(document),
        other => {
            Err(DbError::query(format!("There should be a document in place of {}", self::node(other).to_shell())))
        }
    }
}

pub fn bson(node: Node) -> Result<Bson> {
    Ok(match node {
        Node::Null => Bson::Null,
        Node::Bool(value) => Bson::Boolean(value),
        Node::Number(text) => number(&text),
        Node::String(text) => Bson::String(text),
        Node::Bytes(bytes) => Bson::Binary(Binary { subtype: BinarySubtype::Generic, bytes }),
        Node::List(parts) | Node::Set(parts) => Bson::Array(parts.into_iter().map(bson).collect::<Result<_>>()?),
        Node::Map(parts) => {
            let parts = parts.into_iter().map(|(name, node)| Ok((name, bson(node)?)));
            Bson::Document(parts.collect::<Result<_>>()?)
        }
        Node::Call { .. } => constructed(&node)
            .ok_or_else(|| DbError::query(format!("{} is no value that MongoDB knows", node.to_shell())))?,
    })
}

fn number(text: &str) -> Bson {
    if is_whole(text) {
        if let Ok(number) = text.parse() {
            return Bson::Int32(number);
        }
        if let Ok(number) = text.parse() {
            return Bson::Int64(number);
        }
    }
    match text {
        "NaN" => Bson::Double(f64::NAN),
        "Infinity" => Bson::Double(f64::INFINITY),
        "-Infinity" => Bson::Double(f64::NEG_INFINITY),
        _ => Bson::Double(text.parse().unwrap_or(f64::NAN)),
    }
}

fn constructed(node: &Node) -> Option<Bson> {
    let Node::Call { name, arguments } = node else { return None };
    let part = |node: &Node| match node {
        Node::Number(text) => text.parse::<u32>().ok(),
        _ => None,
    };
    let regex = |pattern: &str, options: &str| {
        // The server only takes the options in the order of the alphabet.
        let mut options: Vec<char> = options.chars().collect();
        options.sort_unstable();
        let options = options.into_iter().collect::<String>().try_into().ok()?;
        Some(Bson::RegularExpression(Regex { pattern: pattern.try_into().ok()?, options }))
    };
    Some(match (name.as_str(), arguments.as_slice()) {
        ("ObjectId", []) => ObjectId::new().into(),
        ("ObjectId", [Node::String(id)]) => ObjectId::parse_str(id).ok()?.into(),
        ("ISODate", []) => DateTime::now().into(),
        ("ISODate", [Node::String(text)]) => DateTime::from_millis(shell::milliseconds(text)?).into(),
        ("ISODate", [Node::Number(text)]) => DateTime::from_millis(text.parse().ok()?).into(),
        ("NumberLong", [Node::String(text)]) => Bson::Int64(text.parse().ok()?),
        ("NumberDecimal", [Node::String(text)]) => Bson::Decimal128(text.parse().ok()?),
        ("UUID", []) => Uuid::new().into(),
        ("UUID", [Node::String(text)]) => Uuid::parse_str(text).ok()?.into(),
        ("BinData", [subtype, Node::String(text)]) => {
            let subtype = u8::try_from(part(subtype)?).ok()?.into();
            Bson::Binary(Binary { subtype, bytes: BASE64_STANDARD.decode(text).ok()? })
        }
        ("HexData", [subtype, Node::String(text)]) => {
            Bson::Binary(Binary { subtype: u8::try_from(part(subtype)?).ok()?.into(), bytes: unhex(text)? })
        }
        ("Timestamp", [time, increment]) => {
            Bson::Timestamp(Timestamp { time: part(time)?, increment: part(increment)? })
        }
        ("RegExp", [Node::String(pattern)]) => regex(pattern, "")?,
        ("RegExp", [Node::String(pattern), Node::String(options)]) => regex(pattern, options)?,
        ("Code", [Node::String(code)]) => Bson::JavaScriptCode(code.clone()),
        ("Code", [Node::String(code), scope]) => Bson::JavaScriptCodeWithScope(JavaScriptCodeWithScope {
            code: code.clone(),
            scope: document(scope.clone()).ok()?,
        }),
        ("MinKey", _) => Bson::MinKey,
        ("MaxKey", _) => Bson::MaxKey,
        _ => return None,
    })
}
