//! Values with parts, such as the maps and lists of DynamoDB and MongoDB.
//!
//! They are shown and typed as JSON, with two additions for what JSON does not have: `<<1, 2>>`
//! is a set, and `X'00ff'` holds bytes. Both are also how PartiQL and SQL write them. Values of
//! MongoDB can have more types, such as `ObjectId("…")`. See [`crate::shell`].

use base64::prelude::{BASE64_STANDARD, Engine as _};
use ripgrip_sql::mongo::is_plain_name;
use serde::{Deserialize, Serialize};

use crate::{
    Column, Value, ValueKind, shell,
    value::{hex, is_plain_number, unhex},
};

/// Real ones have a handful of levels. DynamoDB allows 32.
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Node {
    Null,
    Bool(bool),
    /// As it was written, since it can have more digits than any type of Rust.
    Number(String),
    String(String),
    Bytes(Vec<u8>),
    List(Vec<Node>),
    Map(Vec<(String, Node)>),
    Set(Vec<Node>),
    /// A type that only MongoDB has, as its shell writes it: `ISODate("2026-01-02")`.
    Call {
        name: String,
        arguments: Vec<Node>,
    },
}

/// The types that an attribute of DynamoDB can have.
pub const ATTRIBUTE_TYPES: [&str; 7] = ["string", "number", "boolean", "map", "list", "set", "binary"];

/// A column for an attribute. `type_name` is empty if the items differ in it.
pub fn attribute(name: &str, type_name: &str) -> Column {
    let kind = match type_name {
        "number" => ValueKind::Number,
        "boolean" => ValueKind::Bool,
        "binary" => ValueKind::Binary,
        "list" | "map" | "set" => ValueKind::Json,
        _ => ValueKind::Text,
    };
    Column { name: name.to_owned(), type_name: type_name.to_owned(), kind, origin: None }
}

impl From<Node> for Value {
    fn from(node: Node) -> Self {
        match node {
            Node::Null => Value::Null,
            Node::Number(text) => Value::Number(text),
            Node::String(text) => Value::Text(text),
            Node::Bytes(bytes) => Value::Bytes(bytes),
            Node::Bool(_) | Node::List(_) | Node::Map(_) | Node::Set(_) | Node::Call { .. } => {
                Value::Document(node.to_text())
            }
        }
    }
}

impl From<&Value> for Node {
    fn from(value: &Value) -> Self {
        match value {
            Value::Null => Node::Null,
            Value::Number(text) => Node::Number(text.clone()),
            Value::Text(text) => Node::String(text.clone()),
            Value::Bytes(bytes) => Node::Bytes(bytes.clone()),
            Value::Document(text) => Node::parse(text).unwrap_or_else(|| Node::String(text.clone())),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Notation {
    /// What the user sees. It can be read again.
    Shown,
    /// Without the additions, for programs that only know JSON.
    Json,
    PartiQl,
    /// The shell of MongoDB.
    Shell,
}

impl Node {
    /// Reads all of the text. Strings can have the quotes of JSON or those of SQL.
    pub fn parse(text: &str) -> Option<Self> {
        let whole = |(node, end): (Self, usize)| text[end..].trim().is_empty().then_some(node);
        Self::parse_start(text).and_then(whole).or_else(|| shell::value(text).ok())
    }

    /// Reads the value at the start of the text, and tells where it ends.
    pub(crate) fn parse_start(text: &str) -> Option<(Self, usize)> {
        let mut parser = Parser { text, at: 0 };
        let node = parser.node(0)?;
        Some((node, parser.at))
    }

    /// As DynamoDB calls it, if it has the type.
    pub fn type_name(&self) -> &'static str {
        match self {
            Node::Null => "null",
            Node::Bool(_) => "boolean",
            Node::Number(_) => "number",
            Node::String(_) => "string",
            Node::Bytes(_) => "binary",
            Node::List(_) => "list",
            Node::Map(_) => "map",
            Node::Set(_) => "set",
            Node::Call { .. } => shell::type_of(self),
        }
    }

    pub fn to_text(&self) -> String {
        self.written(Notation::Shown)
    }

    pub fn to_json(&self) -> String {
        self.written(Notation::Json)
    }

    pub fn to_partiql(&self) -> String {
        self.written(Notation::PartiQl)
    }

    pub fn to_shell(&self) -> String {
        self.written(Notation::Shell)
    }

    fn written(&self, notation: Notation) -> String {
        let mut out = String::new();
        self.write(notation, &mut out);
        out
    }

    fn write(&self, notation: Notation, out: &mut String) {
        match self {
            Node::Null if notation == Notation::PartiQl => out.push_str("NULL"),
            Node::Null => out.push_str("null"),
            Node::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Node::Number(text) => out.push_str(text),
            Node::String(text) => write_string(text, notation, out),
            Node::Bytes(bytes) if notation == Notation::Json => out.push_str(&format!("\"0x{}\"", hex(bytes))),
            Node::Bytes(bytes) if notation == Notation::Shell => {
                out.push_str(&format!("BinData(0, \"{}\")", BASE64_STANDARD.encode(bytes)));
            }
            Node::Bytes(bytes) => out.push_str(&format!("X'{}'", hex(bytes))),
            Node::Set(parts) if !matches!(notation, Notation::Json | Notation::Shell) => {
                write_parts(["<<", ">>"], parts, notation, out);
            }
            Node::List(parts) | Node::Set(parts) => write_parts(["[", "]"], parts, notation, out),
            Node::Map(parts) => {
                out.push('{');
                for (index, (name, node)) in parts.iter().enumerate() {
                    if index > 0 {
                        out.push_str(notation.comma());
                    }
                    match notation {
                        Notation::Shell if is_plain_name(name) => out.push_str(name),
                        _ => write_string(name, notation, out),
                    }
                    out.push_str(if notation == Notation::Shell { ": " } else { ":" });
                    node.write(notation, out);
                }
                out.push('}');
            }
            Node::Call { name, arguments } if notation == Notation::Json => match (name.as_str(), arguments.as_slice())
            {
                ("NumberLong" | "NumberDecimal", [Node::String(text)]) if is_plain_number(text) => out.push_str(text),
                ("ObjectId" | "ISODate" | "UUID", [text]) => text.write(notation, out),
                _ => write_string(&self.to_text(), notation, out),
            },
            Node::Call { name, arguments } => {
                out.push_str(name);
                write_parts(["(", ")"], arguments, notation, out);
            }
        }
    }
}

impl Notation {
    fn comma(self) -> &'static str {
        if self == Notation::Shell { ", " } else { "," }
    }
}

fn write_string(text: &str, notation: Notation, out: &mut String) {
    match notation {
        Notation::PartiQl => out.push_str(&format!("'{}'", text.replace('\'', "''"))),
        Notation::Shown | Notation::Json | Notation::Shell => out.push_str(&serde_json::Value::from(text).to_string()),
    }
}

fn write_parts([open, close]: [&str; 2], parts: &[Node], notation: Notation, out: &mut String) {
    out.push_str(open);
    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            out.push_str(notation.comma());
        }
        part.write(notation, out);
    }
    out.push_str(close);
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Parser<'a> {
    /// What comes next, after any space.
    fn rest(&mut self) -> &'a str {
        let rest = self.text[self.at..].trim_start();
        self.at = self.text.len() - rest.len();
        rest
    }

    fn takes(&mut self, sign: &str) -> bool {
        let found = self.rest().starts_with(sign);
        if found {
            self.at += sign.len();
        }
        found
    }

    fn node(&mut self, depth: usize) -> Option<Node> {
        if depth > MAX_DEPTH {
            return None;
        }
        let rest = self.rest();
        if rest.starts_with(['"', '\'']) {
            return self.string().map(Node::String);
        }
        if rest.starts_with("X'") || rest.starts_with("x'") {
            self.at += 1;
            return unhex(&self.string()?).map(Node::Bytes);
        }
        if self.takes("{") {
            let entry = |parser: &mut Self| {
                let name = parser.string()?;
                parser.takes(":").then_some(())?;
                Some((name, parser.node(depth + 1)?))
            };
            return self.parts("}", entry).map(Node::Map);
        }
        if self.takes("[") {
            return self.parts("]", |parser| parser.node(depth + 1)).map(Node::List);
        }
        if self.takes("<<") {
            return self.parts(">>", |parser| parser.node(depth + 1)).map(Node::Set);
        }
        let is_part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.');
        let word = &rest[..rest.find(|c| !is_part(c)).unwrap_or(rest.len())];
        self.at += word.len();
        match word {
            _ if is_plain_number(word) => Some(Node::Number(word.to_owned())),
            _ if word.eq_ignore_ascii_case("true") => Some(Node::Bool(true)),
            _ if word.eq_ignore_ascii_case("false") => Some(Node::Bool(false)),
            _ if word.eq_ignore_ascii_case("null") => Some(Node::Null),
            _ => None,
        }
    }

    fn parts<T>(&mut self, close: &str, part: impl Fn(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let mut parts = Vec::new();
        if self.takes(close) {
            return Some(parts);
        }
        loop {
            parts.push(part(self)?);
            if self.takes(close) {
                return Some(parts);
            }
            self.takes(",").then_some(())?;
        }
    }

    fn string(&mut self) -> Option<String> {
        let rest = self.rest();
        let end = string_end(rest)?;
        self.at += end;
        let quoted = &rest[..end];
        match quoted.starts_with('"') {
            true => serde_json::from_str(quoted).ok(),
            false => Some(quoted[1..end - 1].replace("''", "'")),
        }
    }
}

/// Where the string ends that the text starts with. JSON has `\"` for a quote inside, and SQL
/// has `''`.
fn string_end(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let quote = *bytes.first().filter(|quote| matches!(quote, b'"' | b'\''))?;
    let mut at = 1;
    loop {
        match *bytes.get(at)? {
            b'\\' if quote == b'"' => at += 2,
            byte if byte != quote => at += 1,
            _ if quote == b'\'' && bytes.get(at + 1) == Some(&quote) => at += 2,
            _ => return Some(at + 1),
        }
    }
}

// ----------------------------------------------------------------------------
// The space between the parts
// ----------------------------------------------------------------------------

/// How a document is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spacing {
    /// `{"a":1,"b":2}`
    None,
    /// `{"a": 1, "b": 2}`, as Python writes it.
    Single,
    /// A line for each part.
    Lines,
}

impl Spacing {
    /// How this document is laid out. `None` if it follows no such rule, so that it could not
    /// be brought back to it.
    pub fn of(document: &str) -> Option<Self> {
        [Spacing::None, Spacing::Single, Spacing::Lines].into_iter().find(|spacing| spacing.apply(document) == document)
    }

    /// Only the space between the parts changes. Reading and writing the document would also
    /// round long numbers.
    pub fn apply(self, document: &str) -> String {
        let mut out = String::with_capacity(document.len());
        let (mut rest, mut depth, mut in_call) = (document.trim(), 0_usize, false);
        let line = |out: &mut String, depth: usize| {
            if self == Spacing::Lines {
                out.push('\n');
                out.extend(std::iter::repeat_n("  ", depth));
            }
        };
        while let Some(first) = rest.chars().next() {
            let sign = ["<<", ">>"].into_iter().find(|sign| rest.starts_with(sign));
            let length = sign.map_or(first.len_utf8(), str::len);
            let length = string_end(rest).unwrap_or(length);
            let part = &rest[..length];
            rest = rest[length..].trim_start();
            match part {
                "{" | "[" | "<<" => {
                    out.push_str(part);
                    depth += 1;
                    if !rest.starts_with(['}', ']']) && !rest.starts_with(">>") {
                        line(&mut out, depth);
                    }
                }
                "}" | "]" | ">>" => {
                    depth = depth.saturating_sub(1);
                    if !out.ends_with(['{', '[']) && !out.ends_with("<<") {
                        line(&mut out, depth);
                    }
                    out.push_str(part);
                }
                "(" | ")" => {
                    out.push_str(part);
                    in_call = part == "(";
                }
                // `BinData(0, "…")` is one value.
                "," if in_call => out.push_str(", "),
                "," => {
                    out.push(',');
                    line(&mut out, depth);
                    if self == Spacing::Single {
                        out.push(' ');
                    }
                }
                ":" => out.push_str(if self == Spacing::None { ":" } else { ": " }),
                _ => out.push_str(part),
            }
        }
        out
    }
}

/// JSON with a line for each part, to read it. `None` for any other text.
pub fn pretty_json(text: &str) -> Option<String> {
    is_json(text).then(|| Spacing::Lines.apply(text))
}

pub fn is_json(text: &str) -> bool {
    json_problem(text).is_none()
}

/// What is wrong with a text that should be JSON.
pub fn json_problem(text: &str) -> Option<String> {
    serde_json::from_str::<serde::de::IgnoredAny>(text).err().map(|error| error.to_string())
}

/// Whether the text is JSON with parts, and not just a word or a number that happens to be JSON
/// too.
pub fn is_json_document(text: &str) -> bool {
    text.trim_start().starts_with(['{', '[']) && is_json(text)
}
