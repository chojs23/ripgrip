//! Rows as points, lines and areas on a map.
//!
//! [`places`] says which columns tell where something is. A [`Map`] has the shapes of all rows,
//! and a [`View`] the part of it that is on the screen.

mod geometry;
mod text;
mod view;
mod wkb;
mod world;

use std::f64::consts::{PI, TAU};

pub use geometry::{At, Geometry, Shape};
pub use view::{Pixel, View};
pub use world::{City, Outline, World};

use crate::{Column, Value};

/// Latitude and longitude as GPS has them. Others differ by less than anybody can see here.
const DEGREES: u32 = 4326;
const ALL_DEGREES: std::ops::Range<u32> = 4001..5000;
/// The metres that the maps on the web use, under all of its numbers.
const WEB_MERCATOR: [u32; 4] = [3857, 3785, 102_100, 900_913];
const EARTH_RADIUS: f64 = 6_378_137.;
/// Further to the north and south, the map would never end.
const LAST_LATITUDE: f64 = 85.051_129;

/// How many values have to look like a place before a column counts as one.
const SAMPLE: usize = 20;

/// The whole world is this large where a single tile of a web map shows it.
const WORLD_AT_ZOOM_0: f64 = 256.;
/// About a city, for a single point.
const CLOSEST_START: f64 = WORLD_AT_ZOOM_0 * 2048.;
const CLOSEST_START_ON_PLANE: f64 = 600.;
const SCALES: (f64, f64) = (WORLD_AT_ZOOM_0, WORLD_AT_ZOOM_0 * 4_194_304.);

/// The columns that say where something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Shape(usize),
    Degrees { latitude: usize, longitude: usize },
}

impl Place {
    pub fn uses(self, column: usize) -> bool {
        match self {
            Self::Shape(shape) => shape == column,
            Self::Degrees { latitude, longitude } => latitude == column || longitude == column,
        }
    }

    fn read(self, columns: &[Column], row: &[Value]) -> Option<Geometry> {
        match self {
            Self::Shape(column) => Geometry::read(&row[column], &columns[column].type_name),
            Self::Degrees { latitude, longitude } => {
                let at = At { x: degrees(&row[longitude])?, y: degrees(&row[latitude])? };
                is_on_earth(&at).then(|| Geometry { shapes: vec![Shape::Point(at)], srid: Some(DEGREES) })
            }
        }
    }
}

fn degrees(value: &Value) -> Option<f64> {
    match value {
        Value::Number(text) | Value::Text(text) => text.trim().parse().ok(),
        _ => None,
    }
}

/// Finds the columns to show on a map, by their values and by names such as `pickup_lat`.
pub fn places(columns: &[Column], rows: &[&[Value]]) -> Vec<Place> {
    let is_place = |place: &Place| {
        let has_value = |row: &&&[Value]| match *place {
            Place::Shape(column) => row[column] != Value::Null,
            Place::Degrees { latitude, longitude } => row[latitude] != Value::Null && row[longitude] != Value::Null,
        };
        let mut sample = rows.iter().filter(has_value).take(SAMPLE).peekable();
        sample.peek().is_some() && sample.all(|row| place.read(columns, row).is_some())
    };
    let shapes = (0..columns.len()).map(Place::Shape);
    let names: Vec<_> = columns.iter().map(|column| axis(&column.name)).collect();
    let find = |wanted: Axis, rest: &str| {
        names.iter().position(|name| name.as_ref().is_some_and(|(axis, other)| *axis == wanted && other == rest))
    };
    let pairs = names.iter().enumerate().filter_map(|(latitude, name)| {
        let (_, rest) = name.as_ref().filter(|(axis, _)| *axis == Axis::Latitude)?;
        Some(Place::Degrees { latitude, longitude: find(Axis::Longitude, rest)? })
    });
    shapes.chain(pairs).filter(is_place).collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Axis {
    Latitude,
    Longitude,
}

/// Which of the two a column is, and the rest of its name, which both have in common.
fn axis(name: &str) -> Option<(Axis, String)> {
    const NAMES: [(&str, Axis); 8] = [
        ("latitude", Axis::Latitude),
        ("lat", Axis::Latitude),
        ("위도", Axis::Latitude),
        ("longitude", Axis::Longitude),
        ("long", Axis::Longitude),
        ("lng", Axis::Longitude),
        ("lon", Axis::Longitude),
        ("경도", Axis::Longitude),
    ];
    // `pickupLat` has the same words as `pickup_lat`.
    let mut words = vec![String::new()];
    let mut was_lower = false;
    for letter in name.chars() {
        if !letter.is_alphanumeric() || (was_lower && letter.is_uppercase()) {
            words.push(String::new());
        }
        was_lower = letter.is_lowercase();
        if let Some(word) = words.last_mut().filter(|_| letter.is_alphanumeric()) {
            word.extend(letter.to_lowercase());
        }
    }
    let (at, axis) = words.iter().enumerate().find_map(|(at, word)| {
        let (_, axis) = NAMES.iter().find(|(name, _)| name == word)?;
        Some((at, *axis))
    })?;
    words.remove(at);
    Some((axis, words.join("_")))
}

/// A part of the map, or of the plane of a database.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Extent {
    pub min: At,
    pub max: At,
}

struct Edge {
    is_across: bool,
    limit: f64,
    /// Whether more than the limit is inside.
    is_lower: bool,
}

impl Edge {
    fn along(&self, at: &At) -> f64 {
        if self.is_across { at.y } else { at.x }
    }

    fn is_inside(&self, at: &At) -> bool {
        if self.is_lower { self.along(at) >= self.limit } else { self.along(at) <= self.limit }
    }

    fn crossing(&self, from: &At, to: &At) -> At {
        let part = (self.limit - self.along(from)) / (self.along(to) - self.along(from));
        let (x, y) = (from.x + (to.x - from.x) * part, from.y + (to.y - from.y) * part);
        if self.is_across { At { x, y: self.limit } } else { At { x: self.limit, y } }
    }
}

impl Extent {
    pub fn around<'a>(points: impl IntoIterator<Item = &'a At>) -> Option<Self> {
        let mut points = points.into_iter();
        let first = *points.next()?;
        Some(points.fold(Self { min: first, max: first }, |Self { min, max }, at| Self {
            min: At { x: min.x.min(at.x), y: min.y.min(at.y) },
            max: At { x: max.x.max(at.x), y: max.y.max(at.y) },
        }))
    }

    pub fn touches(&self, other: &Self) -> bool {
        self.min.x <= other.max.x && other.min.x <= self.max.x && self.min.y <= other.max.y && other.min.y <= self.max.y
    }

    pub fn contains(&self, other: &Self) -> bool {
        self.has(&other.min) && self.has(&other.max)
    }

    pub fn has(&self, at: &At) -> bool {
        self.edges().iter().all(|edge| edge.is_inside(at))
    }

    fn edges(&self) -> [Edge; 4] {
        [(false, self.min.x, true), (false, self.max.x, false), (true, self.min.y, true), (true, self.max.y, false)]
            .map(|(is_across, limit, is_lower)| Edge { is_across, limit, is_lower })
    }

    fn area(&self) -> f64 {
        (self.max.x - self.min.x) * (self.max.y - self.min.y)
    }
}

/// What is behind the shapes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ground {
    World,
    /// Nothing, as nobody here knows where in the world the shapes are.
    Plane {
        srid: Option<u32>,
        /// The whole map is this wide, in the units of the coordinates.
        width: f64,
    },
}

/// A shape of a row.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub row: usize,
    pub shape: Shape,
    pub extent: Extent,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Map {
    pub marks: Vec<Mark>,
    pub ground: Ground,
    /// How many rows are nowhere.
    pub left_out: usize,
    extent: Extent,
}

impl Map {
    /// `is_swapped` is for shapes that have the latitude first, which is a common mistake.
    ///
    /// Without any shape, there is no map.
    pub fn new(columns: &[Column], rows: &[&[Value]], place: Place, is_swapped: bool) -> Option<Self> {
        let geometries = rows.iter().enumerate().filter_map(|(row, values)| {
            let geometry = place.read(columns, values).filter(|geometry| !geometry.shapes.is_empty())?;
            let swap = |at: &At| if is_swapped { At { x: at.y, y: at.x } } else { *at };
            Some((row, geometry.srid, geometry.shapes.iter().map(|shape| shape.map(swap)).collect::<Vec<_>>()))
        });
        let geometries: Vec<_> = geometries.collect();
        let is_in_world = |srid: Option<u32>, shapes: &[Shape]| {
            let mut positions = shapes.iter().flat_map(Shape::positions);
            positions.all(|at| to_degrees(at, srid).is_some_and(|at| is_on_earth(&at)))
        };
        // A few wrong rows should not take the world away from the others.
        let known = geometries.iter().filter(|(_, srid, shapes)| is_in_world(*srid, shapes)).count();
        let is_world = known * 2 > geometries.len();

        let positions = geometries.iter().flat_map(|(.., shapes)| shapes).flat_map(Shape::positions);
        let all = Extent::around(positions.filter(|at| at.x.is_finite() && at.y.is_finite()))?;
        let width = (all.max.x - all.min.x).max(all.max.y - all.min.y);
        let width = if width > 0. { width } else { 1. };
        let on_plane = |at: &At| At { x: (at.x - all.min.x) / width, y: (all.max.y - at.y) / width };

        let mut marks = Vec::new();
        for (row, srid, shapes) in &geometries {
            if is_world && !is_in_world(*srid, shapes) {
                continue;
            }
            marks.extend(shapes.iter().filter_map(|shape| {
                let shape = match is_world {
                    true => shape.map(|at| to_world(&to_degrees(at, *srid).unwrap_or(*at))),
                    false => shape.map(on_plane),
                };
                Some(Mark { row: *row, extent: Extent::around(shape.positions())?, shape })
            }));
        }
        let shown = if is_world { known } else { geometries.len() };
        let ground = match geometries.first() {
            Some((_, srid, _)) if !is_world => Ground::Plane { srid: srid.filter(|srid| *srid != 0), width },
            _ => Ground::World,
        };
        let corners = marks.iter().flat_map(|mark| [&mark.extent.min, &mark.extent.max]);
        Some(Self { extent: Extent::around(corners)?, ground, left_out: rows.len() - shown, marks })
    }

    /// Shows all shapes.
    pub fn view(&self, size: Pixel) -> View {
        let closest = if self.ground == Ground::World { CLOSEST_START } else { CLOSEST_START_ON_PLANE };
        View::around(&self.extent, size, closest)
    }

    pub fn zoomed(&self, view: &View, factor: f64, around: Pixel) -> View {
        view.zoomed(factor, around, SCALES)
    }

    /// Finds what is under the pointer. Points may be a bit away from it, as they are small. Of
    /// areas in others, the smallest one counts.
    pub fn find(&self, view: &View, pixel: Pixel, reach: f32) -> Option<usize> {
        let at = view.at(pixel);
        let reach_here = f64::from(reach) / view.scale;
        let near = Extent {
            min: At { x: at.x - reach_here, y: at.y - reach_here },
            max: At { x: at.x + reach_here, y: at.y + reach_here },
        };
        let distances =
            self.marks.iter().enumerate().filter(|(_, mark)| mark.extent.touches(&near)).filter_map(|(index, mark)| {
                match &mark.shape {
                    Shape::Point(point) => Some((index, 0, (point.x - at.x).hypot(point.y - at.y))),
                    Shape::Line(line) => {
                        let segments = line.windows(2).map(|pair| distance(&at, &pair[0], &pair[1]));
                        Some((index, 1, segments.min_by(f64::total_cmp)?))
                    }
                    Shape::Area(rings) => is_within(&at, rings).then(|| (index, 2, mark.extent.area())),
                }
            });
        let found = distances.filter(|(_, kind, distance)| *kind == 2 || *distance <= reach_here);
        let nearest = found.min_by(|(_, a_kind, a), (_, b_kind, b)| a_kind.cmp(b_kind).then(a.total_cmp(b)));
        nearest.map(|(index, ..)| index)
    }

    /// A round length and how many pixels it takes, but not more than this. In metres, unless
    /// there is no world.
    pub fn ruler(&self, view: &View, longest: f32) -> (f64, f32) {
        let whole = match self.ground {
            Ground::World => {
                // The map gets wider than the world to the north and south.
                let latitude = ((0.5 - view.center.y) * TAU).sinh().atan();
                EARTH_RADIUS * TAU * latitude.cos()
            }
            Ground::Plane { width, .. } => width,
        };
        let in_pixel = whole / view.scale;
        let longest = in_pixel * f64::from(longest);
        let unit = 10_f64.powf(longest.log10().floor());
        let length = [5., 2., 1.].into_iter().map(|times| times * unit).find(|length| *length <= longest);
        let length = length.unwrap_or(unit);
        (length, (length / in_pixel) as f32)
    }
}

impl City {
    /// Whether there is room for its name, if it is on the screen.
    pub fn is_shown(&self, view: &View) -> bool {
        self.zoom <= (view.scale / WORLD_AT_ZOOM_0).log2() + 1. && view.extent().has(&self.at)
    }
}

fn is_on_earth(at: &At) -> bool {
    at.x.abs() <= 180. && at.y.abs() <= 90.
}

/// Longitude and latitude, if the numbers of this coordinate system are known here.
fn to_degrees(at: &At, srid: Option<u32>) -> Option<At> {
    match srid.unwrap_or(0) {
        // Without a system, they are what most people mean.
        0 => Some(*at),
        srid if ALL_DEGREES.contains(&srid) => Some(*at),
        srid if WEB_MERCATOR.contains(&srid) => {
            let latitude = (at.y / EARTH_RADIUS).sinh().atan();
            Some(At { x: (at.x / EARTH_RADIUS).to_degrees(), y: latitude.to_degrees() })
        }
        _ => None,
    }
}

/// From degrees to the map, as the maps on the web have it.
fn to_world(at: &At) -> At {
    let latitude = at.y.clamp(-LAST_LATITUDE, LAST_LATITUDE) / 180. * PI;
    At { x: at.x / 360. + 0.5, y: 0.5 - latitude.tan().asinh() / TAU }
}

/// From a point to a segment.
fn distance(at: &At, from: &At, to: &At) -> f64 {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let length = dx * dx + dy * dy;
    let along = if length > 0. { ((at.x - from.x) * dx + (at.y - from.y) * dy) / length } else { 0. };
    let along = along.clamp(0., 1.);
    (from.x + dx * along - at.x).hypot(from.y + dy * along - at.y)
}

/// A line from the point to the right crosses the rings an odd number of times.
fn is_within(at: &At, rings: &[Vec<At>]) -> bool {
    let crossings = rings.iter().flat_map(|ring| {
        let next = ring.iter().cycle().skip(1);
        ring.iter().zip(next)
    });
    let crossings = crossings.filter(|(from, to)| {
        (from.y > at.y) != (to.y > at.y) && at.x < from.x + (to.x - from.x) * (at.y - from.y) / (to.y - from.y)
    });
    crossings.count() % 2 == 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ValueKind, value::unhex};

    fn column(name: &str, type_name: &str) -> Column {
        Column { name: name.into(), type_name: type_name.into(), kind: ValueKind::Other, origin: None }
    }

    fn text(text: &str) -> Value {
        Value::Text(text.into())
    }

    fn seoul() -> Shape {
        Shape::Point(At { x: 127., y: 37.5 })
    }

    #[test]
    fn reads_the_shapes_of_all_databases() {
        let bytes = |hex: &str| Value::Bytes(unhex(hex).unwrap());
        let of = |value: Value, type_name| Geometry::read(&value, type_name).unwrap();
        // What the servers have sent.
        let postgis = text("0101000020E61000000000000000C05F400000000000C04240");
        let mysql = bytes("E610000001010000000000000000C05F400000000000C04240");
        let without_system = bytes("0000000001010000000000000000C05F400000000000C04240");
        assert_eq!(of(postgis, "geometry"), Geometry { shapes: vec![seoul()], srid: Some(4326) });
        assert_eq!(of(mysql, "geometry"), Geometry { shapes: vec![seoul()], srid: Some(4326) });
        assert_eq!(of(without_system, "geometry"), Geometry { shapes: vec![seoul()], srid: Some(0) });
        assert_eq!(of(text("0101000020E6100000000000000000F87F000000000000F87F"), "geometry").shapes, []);
        let package = bytes("47500001E61000000101000000 0000000000C05F40 0000000000C04240".replace(' ', "").as_str());
        assert_eq!(of(package, "BLOB"), Geometry { shapes: vec![seoul()], srid: Some(4326) });

        let line = Shape::Line(vec![At { x: 1., y: 2. }, At { x: 3., y: 4. }]);
        let one_and_line = [Shape::Point(At { x: 1., y: 2. }), line.clone()];
        let collection = "0107000020E6100000020000000101000000000000000000F03F0000000000000040010200000002000000\
                          000000000000F03F000000000000004000000000000008400000000000001040";
        assert_eq!(of(text(collection), "geometry").shapes, one_and_line);
        assert_eq!(of(text("GEOMETRYCOLLECTION(POINT(1 2),LINESTRING(1 2,3 4))"), "text").shapes, one_and_line);

        assert_eq!(of(text("SRID=4326;POINT Z (127 37.5 3)"), "text").srid, Some(4326));
        assert_eq!(of(text("SRID=4326;POINT Z (127 37.5 3)"), "text").shapes, [seoul()]);
        assert_eq!(of(text("MULTIPOINT((127 37.5),(127 37.5))"), "text").shapes, [seoul(), seoul()]);
        let Shape::Area(rings) = &of(text("POLYGON((0 0,4 0,4 4,0 0),(1 1,2 1,2 2,1 1))"), "text").shapes[0] else {
            panic!("no area")
        };
        assert_eq!(rings.iter().map(Vec::len).collect::<Vec<_>>(), [4, 4]);

        let feature = r#"{"type":"Feature","properties":{},"geometry":{"type":"Point","coordinates":[127,37.5]}}"#;
        assert_eq!(of(text(feature), "json").shapes, [seoul()]);
        let lines = r#"{"type":"MultiLineString","coordinates":[[[1,2],[3,4]],[[1,2],[3,4]]]}"#;
        assert_eq!(of(text(lines), "json").shapes, [line.clone(), line.clone()]);

        assert_eq!(of(text("(127,37.5)"), "point").shapes, [seoul()]);
        assert_eq!(of(text("[(1,2),(3,4)]"), "path").shapes, [line]);
        assert_eq!(Geometry::read(&text("(127,37.5)"), "text"), None);
    }

    #[test]
    fn finds_the_columns_that_say_where_a_row_is() {
        let columns = ["id", "pickup_lat", "pickup_lng", "Latitude", "Longitude", "note", "shape"];
        let columns: Vec<_> = columns.iter().map(|name| column(name, "text")).collect();
        let number = |text: &str| Value::Number(text.into());
        let row = |lat: &str, shape| {
            [number("1"), number(lat), number("127"), text("37.5"), text("127"), text("Point of sale"), shape]
        };
        let rows = [row("37.5", Value::Null), row("37.6", text("POINT(1 2)"))];
        let rows: Vec<&[Value]> = rows.iter().map(|row| row.as_slice()).collect();
        let pairs = [Place::Degrees { latitude: 1, longitude: 2 }, Place::Degrees { latitude: 3, longitude: 4 }];
        assert_eq!(places(&columns, &rows), [&[Place::Shape(6)], pairs.as_slice()].concat());
    }

    #[test]
    fn shows_the_world_behind_the_shapes_if_it_is_known() {
        let columns = [column("shape", "geometry")];
        let map = |values: &[&str]| {
            let rows: Vec<[Value; 1]> = values.iter().map(|value| [text(value)]).collect();
            let rows: Vec<&[Value]> = rows.iter().map(|row| row.as_slice()).collect();
            Map::new(&columns, &rows, Place::Shape(0), false).unwrap()
        };
        let size = (800., 600.);
        let in_degrees = map(&["SRID=4326;POINT(127 37.5)", "nowhere", "SRID=4326;POINT(129 35.1)"]);
        assert_eq!((in_degrees.ground, in_degrees.left_out), (Ground::World, 1));
        // PostGIS has turned the same place into metres.
        let in_metres = map(&["0101000020110F00001A7895EA1CF76A41FB2A28D959335141"]);
        let (degrees, metres) = (in_degrees.marks[0].extent.min, in_metres.marks[0].extent.min);
        assert!((degrees.x - metres.x).abs() < 1e-9 && (degrees.y - metres.y).abs() < 1e-9, "{degrees:?} {metres:?}");

        let view = in_degrees.view(size);
        let (x, y) = view.pixel(&degrees);
        assert_eq!(in_degrees.find(&view, (x + 3., y), 10.), Some(0));
        assert_eq!(in_degrees.find(&view, (400., 300.), 10.), None);
        // Closer, the same place is still under the pointer.
        let closer = in_degrees.zoomed(&view, 8., (x, y));
        let (new_x, new_y) = closer.pixel(&degrees);
        assert!((x - new_x).abs() < 0.01 && (y - new_y).abs() < 0.01);
        assert!(
            World::get()
                .cities
                .iter()
                .any(|city| city.name(crate::Language::German) == "Seoul" && city.is_shown(&view))
        );

        let elsewhere = map(&["SRID=5179;POLYGON((955000 1944000,956000 1944000,956000 1945000,955000 1944000))"]);
        assert_eq!(elsewhere.ground, Ground::Plane { srid: Some(5179), width: 1000. });
        assert_eq!(elsewhere.ruler(&elsewhere.view(size), 120.), (200., 104.));
        // The corner at the bottom right is inside, and that at the top left is not.
        let view = elsewhere.view(size);
        assert_eq!(elsewhere.find(&view, view.pixel(&At { x: 0.9, y: 0.9 }), 10.), Some(0));
        assert_eq!(elsewhere.find(&view, view.pixel(&At { x: 0.1, y: 0.1 }), 10.), None);
    }

    #[test]
    fn cuts_off_what_is_outside_of_the_screen() {
        let view = View { center: At { x: 0.5, y: 0.5 }, scale: 1000., size: (100., 100.) };
        let square = [(0., 0.), (1., 0.), (1., 1.), (0., 1.)].map(|(x, y)| At { x, y });
        let extent = Extent::around(&square).unwrap();
        let ring = view.ring(&square, &extent);
        assert_eq!(ring.len(), 4);
        assert!(
            ring.iter().all(|(x, y)| [x, y].iter().all(|at| (at.abs() - 16.).abs() < 0.1 || (*at - 116.).abs() < 0.1))
        );

        let there_and_back = [(0., 0.5), (1., 0.5), (1., 0.51), (0., 0.51)].map(|(x, y)| At { x, y });
        let parts = view.line(&there_and_back, &Extent::around(&there_and_back).unwrap());
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[1][0].1.round(), 60.);
    }
}
