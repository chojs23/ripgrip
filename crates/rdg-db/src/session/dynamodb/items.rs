//! Items as rows. Each of them can have other attributes, and other types in the same one.

use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::{BufRead as _, BufReader, BufWriter, Seek as _, Write as _},
};

use aws_sdk_dynamodb::types::AttributeValue;
use serde::{Deserialize, Serialize};

use super::super::Sink;
use crate::{
    Column, Flow, Result, Value, ValueKind,
    value::{hex, unhex},
};

/// An attribute of an item.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cell {
    name: String,
    kind: Kind,
    text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Kind {
    Null,
    String,
    Number,
    Boolean,
    Binary,
    List,
    Map,
    Set,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Kind::Null => "null",
            Kind::String => "string",
            Kind::Number => "number",
            Kind::Boolean => "boolean",
            Kind::Binary => "binary",
            Kind::List => "list",
            Kind::Map => "map",
            Kind::Set => "set",
        }
    }

    fn value_kind(self) -> ValueKind {
        match self {
            Kind::Null | Kind::String => ValueKind::Text,
            Kind::Number => ValueKind::Number,
            Kind::Boolean => ValueKind::Bool,
            Kind::Binary => ValueKind::Binary,
            Kind::List | Kind::Map | Kind::Set => ValueKind::Json,
        }
    }
}

impl Cell {
    fn into_value(self) -> Value {
        match self.kind {
            Kind::Null => Value::Null,
            Kind::Number => Value::Number(self.text),
            Kind::Binary => unhex(&self.text).map_or(Value::Text(self.text), Value::Bytes),
            _ => Value::Text(self.text),
        }
    }
}

pub fn cells(item: HashMap<String, AttributeValue>) -> Vec<Cell> {
    item.into_iter()
        .map(|(name, value)| {
            let (kind, text) = match value {
                AttributeValue::S(text) => (Kind::String, text),
                AttributeValue::N(text) => (Kind::Number, text),
                AttributeValue::Bool(value) => (Kind::Boolean, value.to_string()),
                AttributeValue::B(bytes) => (Kind::Binary, hex(bytes.as_ref())),
                AttributeValue::Null(_) => (Kind::Null, String::new()),
                AttributeValue::L(_) => (Kind::List, json(&value)),
                AttributeValue::M(_) => (Kind::Map, json(&value)),
                _ => (Kind::Set, json(&value)),
            };
            Cell { name, kind, text }
        })
        .collect()
}

/// Written by hand, as numbers can have more digits than those of other libraries.
fn json(value: &AttributeValue) -> String {
    let text = |text: &str| serde_json::Value::from(text).to_string();
    let list = |parts: Vec<String>| format!("[{}]", parts.join(","));
    let binary = |bytes: &[u8]| text(&format!("0x{}", hex(bytes)));
    match value {
        AttributeValue::S(value) => text(value),
        AttributeValue::N(number) => number.clone(),
        AttributeValue::Bool(value) => value.to_string(),
        AttributeValue::B(bytes) => binary(bytes.as_ref()),
        AttributeValue::L(values) => list(values.iter().map(json).collect()),
        AttributeValue::M(map) => {
            let sorted: BTreeMap<_, _> = map.iter().collect();
            let parts: Vec<_> = sorted.iter().map(|(name, value)| format!("{}:{}", text(name), json(value))).collect();
            format!("{{{}}}", parts.join(","))
        }
        AttributeValue::Ss(values) => list(values.iter().map(|value| text(value)).collect()),
        AttributeValue::Ns(numbers) => list(numbers.clone()),
        AttributeValue::Bs(values) => list(values.iter().map(|bytes| binary(bytes.as_ref())).collect()),
        _ => "null".into(),
    }
}

/// Keeps items until it is clear which columns they need.
pub struct Items {
    store: Store,
    pub count: usize,
    /// What each attribute holds. `None` if that differs.
    kinds: BTreeMap<String, Option<Kind>>,
}

enum Store {
    Memory(Vec<Vec<Cell>>),
    /// For a whole table, which can be larger than the memory. The system deletes the file with
    /// the last handle, so nothing stays behind.
    File(BufWriter<File>),
}

impl Items {
    pub fn in_memory() -> Self {
        Self { store: Store::Memory(Vec::new()), count: 0, kinds: BTreeMap::new() }
    }

    pub fn in_file() -> Result<Self> {
        Ok(Self { store: Store::File(BufWriter::new(tempfile::tempfile()?)), ..Self::in_memory() })
    }

    pub fn push(&mut self, item: Vec<Cell>) -> Result<()> {
        for cell in &item {
            match self.kinds.get_mut(&cell.name) {
                None => drop(self.kinds.insert(cell.name.clone(), Some(cell.kind))),
                Some(kind) if *kind == Some(Kind::Null) => *kind = Some(cell.kind),
                Some(kind) if cell.kind != Kind::Null && *kind != Some(cell.kind) => *kind = None,
                Some(_) => {}
            }
        }
        self.count += 1;
        match &mut self.store {
            Store::Memory(items) => items.push(item),
            Store::File(file) => {
                serde_json::to_writer(&mut *file, &item)?;
                file.write_all(b"\n")?;
            }
        }
        Ok(())
    }

    /// Hands everything on. The columns in `first` come before all others.
    pub fn pass(self, first: &[String], sink: &mut dyn Sink) -> Result<()> {
        let mut names: Vec<&String> = Vec::new();
        let is_empty = self.count == 0;
        let first = first.iter().filter(|name| is_empty || self.kinds.contains_key(*name));
        for name in first.chain(self.kinds.keys()) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let column = |name: &&String| {
            let kind = self.kinds.get(*name).copied().flatten();
            Column {
                name: (*name).clone(),
                type_name: kind.map(Kind::label).unwrap_or_default().to_owned(),
                kind: kind.map_or(ValueKind::Text, Kind::value_kind),
                origin: None,
            }
        };
        sink.begin(names.iter().map(column).collect())?;

        let places: HashMap<&String, usize> = names.iter().enumerate().map(|(place, name)| (*name, place)).collect();
        let mut pass = |item: Vec<Cell>| {
            let mut row = vec![Value::Null; places.len()];
            for cell in item {
                let place = places[&cell.name];
                row[place] = cell.into_value();
            }
            sink.row(row)
        };
        match self.store {
            Store::Memory(items) => {
                for item in items {
                    if pass(item)? == Flow::Stop {
                        break;
                    }
                }
            }
            Store::File(file) => {
                let mut file = file.into_inner().map_err(std::io::IntoInnerError::into_error)?;
                file.rewind()?;
                for line in BufReader::new(file).lines() {
                    if pass(serde_json::from_str(&line?)?)? == Flow::Stop {
                        break;
                    }
                }
            }
        }
        Ok(())
    }
}
