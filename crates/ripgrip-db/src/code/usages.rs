//! Finds every place where a name is used.

use std::ops::Range;

use ripgrip_sql::{split, statement_at};

use super::{Names, Thing, units};
use crate::{Catalog, Engine};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usages {
    /// In the order of the text. They include the place where the name is defined.
    pub places: Vec<Range<usize>>,
    /// The statement defines the name itself, as an alias. If not, it is one of the database.
    pub is_local: bool,
}

/// The places that mean the same as the name at `offset`: in its statement, or in the whole
/// script for something in the database.
pub fn usages(catalog: Option<&Catalog>, engine: Engine, text: &str, offset: usize, script: bool) -> Option<Usages> {
    let dialect = engine.dialect();
    let statement = statement_at(text, offset, dialect)?.range;
    let (all, routine) = units(text, statement.clone(), engine);
    let declared = routine.as_ref().and_then(|routine| routine.variable_at(text, offset));
    let is_around =
        |range: Option<Range<usize>>| range.is_some_and(|range| range.start <= offset && offset <= range.end);
    let unit = all.iter().rfind(|unit| routine.is_none() || is_around(unit.range()));
    let thing = match declared {
        Some((variable, _)) => Thing::Variable(variable),
        None => unit?.names(engine, catalog).thing(unit?.outline.token_at(offset)?)?,
    };
    let is_local = !matches!(thing, Thing::Table { .. } | Thing::Column { .. });
    let mut places = match (&thing, &routine) {
        (Thing::Variable(variable), Some(routine)) => routine.places_of(text, *variable),
        _ => Vec::new(),
    };
    // Those of other pieces are only the same if they do not belong to a query.
    let is_shared = !is_local || matches!(thing, Thing::Variable(_));
    for own in all.iter().filter(|own| is_shared || unit.is_some_and(|unit| std::ptr::eq(*own, unit))) {
        places.extend(self::places(&own.names(engine, catalog), &thing));
    }
    places.sort_by_key(|place| place.start);
    places.dedup();
    if script && !is_local {
        for other in split(text, dialect).into_iter().map(|other| other.range).filter(|other| *other != statement) {
            for unit in units(text, other, engine).0 {
                places.extend(self::places(&unit.names(engine, catalog), &thing));
            }
        }
        places.sort_by_key(|place| place.start);
    }
    Some(Usages { places, is_local })
}

fn places(names: &Names, thing: &Thing) -> Vec<Range<usize>> {
    let same = |index: &usize| names.thing(*index).as_ref() == Some(thing);
    (0..names.outline.tokens.len()).filter(same).map(|index| names.outline.tokens[index].range()).collect()
}
