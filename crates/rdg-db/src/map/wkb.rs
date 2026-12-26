//! Shapes as bytes: "well-known binary", and what PostGIS, MySQL and GeoPackage files add to it.

use super::geometry::{At, Geometry, Shape};

/// PostGIS adds these to the number of the type.
const HAS_Z: u32 = 0x8000_0000;
const HAS_M: u32 = 0x4000_0000;
const HAS_SRID: u32 = 0x2000_0000;

/// Collections can contain collections. Real ones are never this deep.
const MAX_DEPTH: usize = 16;

pub(super) fn read(bytes: &[u8]) -> Option<Geometry> {
    if let Some(rest) = bytes.strip_prefix(b"GP") {
        return geo_package(rest);
    }
    whole(bytes).or_else(|| {
        // MySQL puts the coordinate system in front.
        let (srid, rest) = bytes.split_first_chunk()?;
        Some(Geometry { srid: Some(u32::from_le_bytes(*srid)), ..whole(rest)? })
    })
}

/// Reads the header of a GeoPackage, which is a version, flags, the coordinate system and maybe
/// the extent.
fn geo_package(bytes: &[u8]) -> Option<Geometry> {
    let flags = *bytes.get(1)?;
    let srid = <[u8; 4]>::try_from(bytes.get(2..6)?).ok()?;
    let srid = if flags & 1 == 1 { u32::from_le_bytes(srid) } else { u32::from_be_bytes(srid) };
    let extent = match flags >> 1 & 7 {
        0 => 0,
        1 => 32,
        2 | 3 => 48,
        4 => 64,
        _ => return None,
    };
    Some(Geometry { srid: Some(srid), ..whole(bytes.get(6 + extent..)?)? })
}

/// Bytes that are something else can start like a shape, but do not end like one.
fn whole(bytes: &[u8]) -> Option<Geometry> {
    let mut reader = Reader { rest: bytes, is_little: true };
    let mut shapes = Vec::new();
    let srid = reader.geometry(&mut shapes, 0)?;
    reader.rest.is_empty().then_some(Geometry { shapes, srid })
}

struct Reader<'a> {
    rest: &'a [u8],
    is_little: bool,
}

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (taken, rest) = self.rest.split_first_chunk()?;
        self.rest = rest;
        Some(*taken)
    }

    fn number(&mut self) -> Option<u32> {
        let bytes = self.take()?;
        Some(if self.is_little { u32::from_le_bytes(bytes) } else { u32::from_be_bytes(bytes) })
    }

    fn coordinate(&mut self) -> Option<f64> {
        let bytes = self.take()?;
        Some(if self.is_little { f64::from_le_bytes(bytes) } else { f64::from_be_bytes(bytes) })
    }

    fn position(&mut self, dimensions: usize) -> Option<At> {
        let at = At { x: self.coordinate()?, y: self.coordinate()? };
        for _ in 2..dimensions {
            self.coordinate()?;
        }
        Some(at)
    }

    fn line(&mut self, dimensions: usize) -> Option<Vec<At>> {
        let count = self.number()?;
        (0..count).map(|_| self.position(dimensions)).collect()
    }

    /// Adds the shapes, and returns the coordinate system.
    fn geometry(&mut self, shapes: &mut Vec<Shape>, depth: usize) -> Option<Option<u32>> {
        self.is_little = match self.take()? {
            [0] => false,
            [1] => true,
            _ => return None,
        };
        let kind = self.number()?;
        let srid = if kind & HAS_SRID != 0 { Some(self.number()?) } else { None };
        // The standard counts on from 1000, 2000 and 3000 instead.
        let code = kind & !(HAS_Z | HAS_M | HAS_SRID);
        let more = match code / 1000 {
            0 => usize::from(kind & HAS_Z != 0) + usize::from(kind & HAS_M != 0),
            1 | 2 => 1,
            3 => 2,
            _ => return None,
        };
        let dimensions = 2 + more;
        match code % 1000 {
            1 => {
                let at = self.position(dimensions)?;
                // An empty point has no numbers.
                shapes.extend((at.x.is_finite() && at.y.is_finite()).then_some(Shape::Point(at)));
            }
            2 => shapes.push(Shape::Line(self.line(dimensions)?)),
            3 | 17 => {
                let count = self.number()?;
                let rings = (0..count).map(|_| self.line(dimensions)).collect::<Option<_>>()?;
                shapes.push(Shape::Area(rings));
            }
            // Several of them, a surface of many sides, or many triangles.
            4..=7 | 15 | 16 if depth < MAX_DEPTH => {
                for _ in 0..self.number()? {
                    self.geometry(shapes, depth + 1)?;
                }
            }
            // Arcs are left out.
            _ => return None,
        }
        Some(srid)
    }
}
