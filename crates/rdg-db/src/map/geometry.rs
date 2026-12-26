//! Reads the many ways in which databases write shapes.

use super::{text, wkb};
use crate::Value;

/// In the coordinates of the database, where x goes to the east and y to the north. On a [`Map`]
/// both are between 0 and 1, and y goes down.
///
/// [`Map`]: super::Map
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct At {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Point(At),
    Line(Vec<At>),
    /// The first ring is around the others, which are holes.
    Area(Vec<Vec<At>>),
}

impl Shape {
    pub fn positions(&self) -> impl Iterator<Item = &At> {
        let (point, line, rings): (_, &[At], &[Vec<At>]) = match self {
            Self::Point(at) => (Some(at), &[], &[]),
            Self::Line(line) => (None, line, &[]),
            Self::Area(rings) => (None, &[], rings),
        };
        point.into_iter().chain(line).chain(rings.iter().flatten())
    }

    pub(super) fn map(&self, to: impl Fn(&At) -> At) -> Self {
        let line = |line: &Vec<At>| line.iter().map(&to).collect();
        match self {
            Self::Point(at) => Self::Point(to(at)),
            Self::Line(points) => Self::Line(line(points)),
            Self::Area(rings) => Self::Area(rings.iter().map(line).collect()),
        }
    }
}

/// What is in one cell.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Geometry {
    /// Several for the types with `MULTI` in front, and none for an empty one.
    pub shapes: Vec<Shape>,
    /// The number of the coordinate system.
    pub srid: Option<u32>,
}

impl Geometry {
    /// The type is that of the column. A plain `(1,2)` says too little without it.
    pub fn read(value: &Value, type_name: &str) -> Option<Self> {
        match value {
            Value::Bytes(bytes) => wkb::read(bytes),
            Value::Text(text) | Value::Document(text) => text::read(text, type_name),
            Value::Null | Value::Number(_) => None,
        }
    }
}
