//! Shapes as text: "well-known text", GeoJSON, bytes in hexadecimal digits, and the types that
//! PostgreSQL has without PostGIS.

use std::f64::consts::TAU;

use serde_json::Value as Json;

use super::{
    DEGREES,
    geometry::{At, Geometry, Shape},
    wkb,
};
use crate::value::unhex;

const CIRCLE_POINTS: usize = 64;
/// See the one for bytes.
const MAX_DEPTH: usize = 16;

pub(super) fn read(text: &str, type_name: &str) -> Option<Geometry> {
    let text = text.trim();
    let shape = match type_name {
        "point" | "lseg" | "box" | "path" | "polygon" | "circle" => postgres(text, type_name),
        _ => None,
    };
    if let Some(shape) = shape {
        return Some(Geometry { shapes: vec![shape], srid: None });
    }
    match text.as_bytes() {
        [b'{', ..] => json(text),
        [b'0', b'0' | b'1', ..] => wkb::read(&unhex(text)?),
        [b'A'..=b'Z' | b'a'..=b'z', ..] => words(text),
        _ => None,
    }
}

/// `(1,2)`, `[(1,2),(3,4)]` and so on. All that matters are the numbers.
fn postgres(text: &str, type_name: &str) -> Option<Shape> {
    let is_part = |c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E');
    let numbers = text.split(|c| !is_part(c)).filter(|part| !part.is_empty());
    let numbers: Vec<f64> = numbers.map(|number| number.parse().ok()).collect::<Option<_>>()?;
    let points: Vec<At> = numbers.as_chunks().0.iter().map(|&[x, y]| At { x, y }).collect();
    match (type_name, points.as_slice(), numbers.as_slice()) {
        ("point", &[at], _) => Some(Shape::Point(at)),
        ("box", &[a, b], _) => Some(Shape::Area(vec![vec![a, At { x: a.x, y: b.y }, b, At { x: b.x, y: a.y }]])),
        ("circle", _, &[x, y, radius]) => {
            let angles = (0..CIRCLE_POINTS).map(|index| TAU * index as f64 / CIRCLE_POINTS as f64);
            let around = angles.map(|angle| At { x: x + radius * angle.cos(), y: y + radius * angle.sin() });
            Some(Shape::Area(vec![around.collect()]))
        }
        ("polygon", [_, _, ..], _) => Some(Shape::Area(vec![points])),
        // An open path has other brackets.
        ("path", [_, ..], _) if text.starts_with('(') => Some(Shape::Area(vec![points])),
        ("path" | "lseg", [_, _, ..], _) => Some(Shape::Line(points)),
        _ => None,
    }
}

// ----------------------------------------------------------------------------
// Lists in lists
// ----------------------------------------------------------------------------

/// Both texts nest their coordinates in the same way.
enum Node {
    At(At),
    List(Vec<Node>),
}

impl Node {
    fn position(&self) -> Option<At> {
        match self {
            Self::At(at) => Some(*at),
            Self::List(list) => match list.as_slice() {
                [only] => only.position(),
                _ => None,
            },
        }
    }

    fn list(&self) -> Option<&[Node]> {
        match self {
            Self::At(_) => None,
            Self::List(list) => Some(list),
        }
    }

    fn line(&self) -> Option<Vec<At>> {
        self.list()?.iter().map(Self::position).collect()
    }

    fn area(&self) -> Option<Shape> {
        self.list()?.iter().map(Self::line).collect::<Option<_>>().map(Shape::Area)
    }

    fn shapes(&self, kind: &str) -> Option<Vec<Shape>> {
        let each = |shape: fn(&Node) -> Option<Shape>| self.list()?.iter().map(shape).collect();
        let is = |name: &str| kind.eq_ignore_ascii_case(name);
        match () {
            () if is("Point") => Some(vec![Shape::Point(self.position()?)]),
            () if is("LineString") => Some(vec![Shape::Line(self.line()?)]),
            () if is("Polygon") || is("Triangle") => Some(vec![self.area()?]),
            () if is("MultiPoint") => each(|node| node.position().map(Shape::Point)),
            () if is("MultiLineString") => each(|node| node.line().map(Shape::Line)),
            () if is("MultiPolygon") || is("PolyhedralSurface") || is("Tin") => each(Self::area),
            () => None,
        }
    }
}

// ----------------------------------------------------------------------------
// GeoJSON
// ----------------------------------------------------------------------------

fn json(text: &str) -> Option<Geometry> {
    // Most JSON is about something else, and reading it all takes time.
    if !text.contains("\"coordinates\"") && !text.contains("\"geometries\"") {
        return None;
    }
    let mut shapes = Vec::new();
    json_shapes(&serde_json::from_str(text).ok()?, &mut shapes)?;
    Some(Geometry { shapes, srid: Some(DEGREES) })
}

fn json_shapes(object: &Json, shapes: &mut Vec<Shape>) -> Option<()> {
    let mut all = |parts: &Json| parts.as_array()?.iter().try_for_each(|part| json_shapes(part, shapes));
    match object["type"].as_str()? {
        "FeatureCollection" => all(&object["features"]),
        "GeometryCollection" => all(&object["geometries"]),
        "Feature" => json_shapes(&object["geometry"], shapes),
        kind => {
            shapes.extend(json_node(&object["coordinates"])?.shapes(kind)?);
            Some(())
        }
    }
}

fn json_node(json: &Json) -> Option<Node> {
    let list = json.as_array()?;
    match list.as_slice() {
        [x, y, ..] if x.is_number() => Some(Node::At(At { x: x.as_f64()?, y: y.as_f64()? })),
        _ => list.iter().map(json_node).collect::<Option<_>>().map(Node::List),
    }
}

// ----------------------------------------------------------------------------
// Well-known text
// ----------------------------------------------------------------------------

/// `SRID=4326;POINT(1 2)`
fn words(text: &str) -> Option<Geometry> {
    let (srid, text) = match text.get(..5).filter(|start| start.eq_ignore_ascii_case("SRID=")) {
        Some(_) => text[5..].split_once(';').map(|(srid, rest)| (srid.trim().parse().ok(), rest))?,
        None => (None, text),
    };
    let mut reader = Reader { rest: text };
    let mut shapes = Vec::new();
    reader.geometry(&mut shapes, 0)?;
    reader.rest.trim().is_empty().then_some(Geometry { shapes, srid })
}

struct Reader<'a> {
    rest: &'a str,
}

impl<'a> Reader<'a> {
    fn is_next(&mut self, wanted: char) -> bool {
        let rest = self.rest.trim_start().strip_prefix(wanted);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    fn word(&mut self) -> &'a str {
        let rest = self.rest.trim_start();
        let (word, rest) = rest.split_at(rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len()));
        self.rest = rest;
        word
    }

    fn geometry(&mut self, shapes: &mut Vec<Shape>, depth: usize) -> Option<()> {
        let kind = self.word();
        let next = match self.word() {
            // More dimensions follow, which are left out.
            "Z" | "M" | "ZM" => self.word(),
            next => next,
        };
        match next {
            "EMPTY" => return Some(()),
            "" => {}
            _ => return None,
        }
        if !kind.eq_ignore_ascii_case("GeometryCollection") {
            shapes.extend(self.node(depth)?.shapes(kind)?);
            return Some(());
        }
        if !self.is_next('(') || depth > MAX_DEPTH {
            return None;
        }
        loop {
            self.geometry(shapes, depth + 1)?;
            if !self.is_next(',') {
                return self.is_next(')').then_some(());
            }
        }
    }

    /// Numbers with spaces in between, or a list of such nodes in brackets.
    fn node(&mut self, depth: usize) -> Option<Node> {
        if !self.is_next('(') {
            let (numbers, rest) = self.rest.split_at(self.rest.find([',', ')'])?);
            self.rest = rest;
            let mut numbers = numbers.split_ascii_whitespace().map(|number| number.parse().ok());
            return Some(Node::At(At { x: numbers.next()??, y: numbers.next()?? }));
        }
        let mut list = Vec::new();
        loop {
            if depth > MAX_DEPTH {
                return None;
            }
            list.push(self.node(depth + 1)?);
            if !self.is_next(',') {
                return self.is_next(')').then_some(Node::List(list));
            }
        }
    }
}
