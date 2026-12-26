//! Values as the library for DynamoDB has them.

use std::collections::{BTreeMap, HashMap};

use aws_sdk_dynamodb::{primitives::Blob, types::AttributeValue};

use super::super::items::Cell;
use crate::{DbError, Result, document::Node};

pub fn cells(item: HashMap<String, AttributeValue>) -> Vec<Cell> {
    // DynamoDB sends them in no order.
    let sorted: BTreeMap<_, _> = item.into_iter().collect();
    sorted.into_iter().map(|(name, value)| Cell { name, node: value.into() }).collect()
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
            // Nobody can type one here.
            Node::Call { .. } => AttributeValue::S(node.to_text()),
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
