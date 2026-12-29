//! The outlines of the land and the cities behind the rows.
//!
//! They come with the app. Pictures of a map server would show more, but that server would see
//! where the rows of the user are.
//!
//! `packaging/world.py` makes the file. All numbers have seven bits in each byte. Positions count
//! 1/1000 of a degree, those of outlines from the point before.

use std::sync::LazyLock;

use super::{Extent, geometry::At, to_world};
use crate::Language;

static WORLD: LazyLock<World> =
    LazyLock::new(|| read(include_bytes!("../../assets/world.bin")).expect("the file comes with the app"));

const STEPS_PER_DEGREE: f64 = 1000.;

pub struct World {
    /// Rings, where one in another is a hole.
    pub land: Vec<Outline>,
    pub lakes: Vec<Outline>,
    /// Between countries.
    pub borders: Vec<Outline>,
    /// The ones that matter most come first.
    pub cities: Vec<City>,
}

pub struct Outline {
    pub points: Vec<At>,
    pub extent: Extent,
}

pub struct City {
    pub at: At,
    /// The zoom from which on it is worth a name.
    pub zoom: f64,
    name: &'static str,
    /// In [`LANGUAGES`]. Empty where it is the same.
    others: [&'static str; LANGUAGES.len()],
}

/// Those that `packaging/world.py` puts behind the English name.
const LANGUAGES: [Language; 6] = [
    Language::Korean,
    Language::Japanese,
    Language::SimplifiedChinese,
    Language::German,
    Language::Spanish,
    Language::French,
];

impl City {
    pub fn name(&self, language: Language) -> &'static str {
        let other = LANGUAGES.iter().position(|known| *known == language).map(|index| self.others[index]);
        other.filter(|name| !name.is_empty()).unwrap_or(self.name)
    }
}

impl World {
    /// The first call takes a moment.
    pub fn get() -> &'static Self {
        &WORLD
    }
}

fn read(bytes: &'static [u8]) -> Option<World> {
    let mut reader = Reader(bytes);
    let mut outlines = || {
        let count = reader.count()?;
        (0..count).map(|_| reader.outline()).collect::<Option<Vec<_>>>()
    };
    let (land, lakes, borders) = (outlines()?, outlines()?, outlines()?);
    let count = reader.count()?;
    let cities = (0..count).map(|_| {
        let zoom = reader.number()? as f64 / 10.;
        let (x, y) = (reader.number()?, reader.number()?);
        let name = reader.text()?;
        let mut others = [""; LANGUAGES.len()];
        for other in &mut others {
            *other = reader.text()?;
        }
        Some(City { at: at(x, y), zoom, name, others })
    });
    Some(World { land, lakes, borders, cities: cities.collect::<Option<_>>()? })
}

fn at(x: i64, y: i64) -> At {
    to_world(&At { x: x as f64 / STEPS_PER_DEGREE, y: y as f64 / STEPS_PER_DEGREE })
}

struct Reader(&'static [u8]);

impl Reader {
    fn number(&mut self) -> Option<i64> {
        let (mut value, mut shift) = (0, 0);
        loop {
            let (byte, rest) = self.0.split_first()?;
            self.0 = rest;
            value |= i64::from(byte & 127) << shift;
            shift += 7;
            if byte & 128 == 0 {
                // The lowest bit is the sign.
                return Some(value >> 1 ^ -(value & 1));
            }
        }
    }

    fn count(&mut self) -> Option<usize> {
        self.number()?.try_into().ok()
    }

    fn text(&mut self) -> Option<&'static str> {
        let length = self.count()?;
        let (text, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        str::from_utf8(text).ok()
    }

    fn outline(&mut self) -> Option<Outline> {
        let count = self.count()?;
        let (mut x, mut y) = (0, 0);
        let points = (0..count).map(|_| {
            (x, y) = (x + self.number()?, y + self.number()?);
            Some(at(x, y))
        });
        let points: Vec<At> = points.collect::<Option<_>>()?;
        Some(Outline { extent: Extent::around(&points)?, points })
    }
}
