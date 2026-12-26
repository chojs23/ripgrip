//! Takes a script apart into what can be understood alone: a statement, or each piece of SQL in
//! the body of a routine.

use std::{ops::Range, rc::Rc};

use ripgrip_sql::{outline::Outline, routine::Routine, statement_at};

use super::Names;
use crate::{Catalog, Engine};

pub(crate) struct Unit<'a> {
    pub outline: Outline<'a>,
    /// The routine that it is a part of.
    pub routine: Option<Rc<Routine>>,
}

impl<'a> Unit<'a> {
    pub fn names<'b>(&'b self, engine: Engine, catalog: Option<&'b Catalog>) -> Names<'b>
    where
        'a: 'b,
    {
        Names::new(&self.outline, engine, catalog).inside(self.routine.as_deref())
    }

    /// Its place in the text.
    pub fn range(&self) -> Option<Range<usize>> {
        let tokens = &self.outline.tokens;
        Some(tokens.first()?.start..tokens.last()?.end)
    }

    fn of_piece(text: &'a str, routine: &Rc<Routine>, index: usize, engine: Engine) -> Option<Self> {
        let piece = &routine.pieces[index];
        let outline = match piece.is_expression {
            true => Outline::of_expression(text, piece.range.clone(), engine.dialect()),
            false => Outline::new(text, piece.range.clone(), engine.dialect()),
        };
        Some(Unit { outline: outline?, routine: Some(routine.clone()) })
    }
}

/// All units of a statement, and the routine that it creates.
pub(crate) fn units(text: &str, statement: Range<usize>, engine: Engine) -> (Vec<Unit<'_>>, Option<Rc<Routine>>) {
    let Some(routine) = Routine::new(text, statement.clone(), engine.dialect()).map(Rc::new) else {
        let outline = Outline::new(text, statement, engine.dialect());
        let unit = outline.map(|outline| Unit { outline, routine: None });
        return (unit.into_iter().collect(), None);
    };
    let pieces = 0..routine.pieces.len();
    (pieces.filter_map(|index| Unit::of_piece(text, &routine, index, engine)).collect(), Some(routine))
}

/// The unit at a place in the text. A place in a routine can also be in none of them.
pub(crate) fn unit_at(text: &str, offset: usize, engine: Engine) -> Option<Unit<'_>> {
    let statement = statement_at(text, offset, engine.dialect())?.range;
    match Routine::new(text, statement.clone(), engine.dialect()).map(Rc::new) {
        Some(routine) => {
            let around = |index: &usize| {
                let range = &routine.pieces[*index].range;
                range.start <= offset && offset <= range.end
            };
            let index = (0..routine.pieces.len()).rfind(around)?;
            Unit::of_piece(text, &routine, index, engine)
        }
        None => {
            let outline = Outline::new(text, statement, engine.dialect())?;
            Some(Unit { outline, routine: None })
        }
    }
}

/// The routine at a place in the text.
pub(crate) fn routine_at(text: &str, offset: usize, engine: Engine) -> Option<Rc<Routine>> {
    let statement = statement_at(text, offset, engine.dialect())?.range;
    Routine::new(text, statement, engine.dialect()).map(Rc::new)
}
