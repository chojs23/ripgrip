//! Finds every place where a name is used.

use std::ops::Range;

use rdg_sql::{outline::Outline, split, statement_at};

use super::{Names, Thing};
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
    let outline = Outline::new(text, statement.clone(), dialect)?;
    let names = Names::new(&outline, engine, catalog);
    let thing = names.thing(outline.token_at(offset)?)?;
    let is_local = !matches!(thing, Thing::Table { .. } | Thing::Column { .. });
    let mut places = places(&names, &thing);
    if script && !is_local {
        for other in split(text, dialect).into_iter().map(|other| other.range).filter(|other| *other != statement) {
            if let Some(outline) = Outline::new(text, other, dialect) {
                places.extend(self::places(&Names::new(&outline, engine, catalog), &thing));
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
