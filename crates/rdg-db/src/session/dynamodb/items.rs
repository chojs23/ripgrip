//! Items as rows. Each of them can have other attributes, and other types in the same one.

use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::{BufRead as _, BufReader, BufWriter, Seek as _, Write as _},
};

use aws_sdk_dynamodb::{primitives::Blob, types::AttributeValue};
use serde::{Deserialize, Serialize};

use super::super::Sink;
use crate::{Column, DbError, Flow, Result, Value, ValueKind, document::Node};

/// An attribute of an item.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cell {
    name: String,
    node: Node,
}

pub fn cells(item: HashMap<String, AttributeValue>) -> Vec<Cell> {
    item.into_iter().map(|(name, value)| Cell { name, node: value.into() }).collect()
}

impl From<AttributeValue> for Node {
    fn from(value: AttributeValue) -> Self {
        let parts = |values: Vec<String>, part: fn(String) -> Node| Node::Set(values.into_iter().map(part).collect());
        match value {
            AttributeValue::S(text) => Node::String(text),
            AttributeValue::N(number) => Node::Number(number),
            AttributeValue::Bool(value) => Node::Bool(value),
            AttributeValue::B(bytes) => Node::Bytes(bytes.into_inner()),
            AttributeValue::L(values) => Node::List(values.into_iter().map(Node::from).collect()),
            AttributeValue::M(map) => {
                let sorted: BTreeMap<_, _> = map.into_iter().collect();
                Node::Map(sorted.into_iter().map(|(name, value)| (name, value.into())).collect())
            }
            AttributeValue::Ss(values) => parts(values, Node::String),
            AttributeValue::Ns(numbers) => parts(numbers, Node::Number),
            AttributeValue::Bs(values) => {
                Node::Set(values.into_iter().map(|bytes| Node::Bytes(bytes.into_inner())).collect())
            }
            _ => Node::Null,
        }
    }
}

impl TryFrom<Node> for AttributeValue {
    type Error = DbError;

    fn try_from(node: Node) -> Result<Self> {
        Ok(match node {
            Node::Null => AttributeValue::Null(true),
            Node::Bool(value) => AttributeValue::Bool(value),
            Node::Number(number) => AttributeValue::N(number),
            Node::String(text) => AttributeValue::S(text),
            Node::Bytes(bytes) => AttributeValue::B(Blob::new(bytes)),
            Node::List(parts) => {
                AttributeValue::L(parts.into_iter().map(AttributeValue::try_from).collect::<Result<_>>()?)
            }
            Node::Map(parts) => {
                let parts = parts.into_iter().map(|(name, node)| Ok((name, node.try_into()?)));
                AttributeValue::M(parts.collect::<Result<_>>()?)
            }
            Node::Set(parts) => {
                let (mut texts, mut numbers, mut binaries, count) = (vec![], vec![], vec![], parts.len());
                for part in parts {
                    match part {
                        Node::String(text) => texts.push(text),
                        Node::Number(number) => numbers.push(number),
                        Node::Bytes(bytes) => binaries.push(Blob::new(bytes)),
                        _ => {}
                    }
                }
                match count {
                    0 => return Err(DbError::query("DynamoDB has no empty sets")),
                    _ if texts.len() == count => AttributeValue::Ss(texts),
                    _ if numbers.len() == count => AttributeValue::Ns(numbers),
                    _ if binaries.len() == count => AttributeValue::Bs(binaries),
                    _ => return Err(DbError::query("A set has only strings, only numbers or only binary values")),
                }
            }
        })
    }
}

fn value_kind(type_name: &str) -> ValueKind {
    match type_name {
        "number" => ValueKind::Number,
        "boolean" => ValueKind::Bool,
        "binary" => ValueKind::Binary,
        "list" | "map" | "set" => ValueKind::Json,
        _ => ValueKind::Text,
    }
}

/// Keeps items until it is clear which columns they need.
pub struct Items {
    store: Store,
    pub count: usize,
    /// The type of each attribute. `None` if the items differ in it.
    types: BTreeMap<String, Option<&'static str>>,
}

enum Store {
    Memory(Vec<Vec<Cell>>),
    /// For a whole table, which can be larger than the memory. The system deletes the file with
    /// the last handle, so nothing stays behind.
    File(BufWriter<File>),
}

impl Items {
    pub fn in_memory() -> Self {
        Self { store: Store::Memory(Vec::new()), count: 0, types: BTreeMap::new() }
    }

    pub fn in_file() -> Result<Self> {
        Ok(Self { store: Store::File(BufWriter::new(tempfile::tempfile()?)), ..Self::in_memory() })
    }

    pub fn push(&mut self, item: Vec<Cell>) -> Result<()> {
        for cell in &item {
            let new = cell.node.type_name();
            match self.types.get_mut(&cell.name) {
                None => drop(self.types.insert(cell.name.clone(), Some(new))),
                Some(known) if *known == Some("null") => *known = Some(new),
                Some(known) if cell.node != Node::Null && *known != Some(new) => *known = None,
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
        let first = first.iter().filter(|name| is_empty || self.types.contains_key(*name));
        for name in first.chain(self.types.keys()) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let column = |name: &&String| {
            let type_name = self.types.get(*name).copied().flatten().unwrap_or_default();
            Column { name: (*name).clone(), type_name: type_name.to_owned(), kind: value_kind(type_name), origin: None }
        };
        sink.begin(names.iter().map(column).collect())?;

        let places: HashMap<&String, usize> = names.iter().enumerate().map(|(place, name)| (*name, place)).collect();
        let mut pass = |item: Vec<Cell>| {
            let mut row = vec![Value::Null; places.len()];
            for cell in item {
                let place = places[&cell.name];
                row[place] = cell.node.into();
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
