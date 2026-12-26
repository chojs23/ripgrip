//! The places in an inserted text that the user fills in, one after the other with Tab.

use std::ops::Range;

use ripgrip_db::code::merge;
use ripgrip_sql::Edit;

/// The first place is the current one. They follow what is typed into it.
#[derive(Default)]
pub struct Stops {
    text: String,
    /// In the order of the text.
    places: Vec<Place>,
}

struct Place {
    range: Range<usize>,
    /// What was in it at first. Places that start with the same text also get the same one.
    name: String,
}

impl Stops {
    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    /// Starts with new places. If they are in the current place, the others come after them.
    pub fn enter(&mut self, text: String, places: Vec<Range<usize>>) -> Option<Range<usize>> {
        let place = |range: Range<usize>| Place { name: text[range.clone()].to_owned(), range };
        let mut places: Vec<Place> = places.into_iter().map(place).collect();
        self.text = text;
        if self.places.len() > 1 {
            // Not the one behind the inserted text, as it still goes on there.
            places.pop();
            places.extend(self.places.drain(1..));
        }
        self.places = places;
        self.current()
    }

    fn current(&mut self) -> Option<Range<usize>> {
        let current = self.places.first().map(|place| place.range.clone());
        // There is nowhere to go from the last one.
        if self.places.len() < 2 {
            self.places.clear();
        }
        current
    }

    /// Takes the places along with a change of the text. A change anywhere else than in the
    /// current place ends it all.
    pub fn follow(&mut self, text: &str, caret: usize) {
        if self.places.is_empty() || self.text == text {
            return;
        }
        let same = self.text.bytes().zip(text.bytes()).take_while(|(old, new)| old == new).count();
        // A change mostly ends at the caret. The editor can also add the second quote behind it.
        let after = text.get(caret..).filter(|rest| self.text.ends_with(rest)).map_or_else(
            || {
                let most = self.text.len().min(text.len()) - same;
                let pairs = self.text.bytes().rev().zip(text.bytes().rev());
                pairs.take(most).take_while(|(old, new)| old == new).count()
            },
            str::len,
        );
        let end = self.text.len() - after;
        let start = same.min(end).min(caret);
        let current = &self.places[0].range;
        if start < current.start || end > current.end {
            return self.places.clear();
        }
        let moved = |offset: usize| offset + text.len() - self.text.len();
        self.places[0].range.end = moved(self.places[0].range.end);
        for Place { range, .. } in &mut self.places[1..] {
            *range = moved(range.start)..moved(range.end);
        }
        self.text = text.to_owned();
    }

    /// Goes on from the current place, if the caret is still there. The edit puts what was typed
    /// into the later places of the same name, so that nobody has to go there.
    pub fn next(&mut self, caret: usize) -> Option<(Option<Edit>, Range<usize>)> {
        if !self.places.first().is_some_and(|Place { range, .. }| range.start <= caret && caret <= range.end) {
            self.places.clear();
            return None;
        }
        let done = self.places.remove(0);
        let typed = &self.text[done.range.clone()];
        let (mut edits, mut added, mut removed) = (Vec::new(), 0, 0);
        self.places.retain_mut(|Place { range, name }| {
            let old = range.clone();
            *range = old.start + added - removed..old.end + added - removed;
            let is_same = !name.is_empty() && *name == done.name;
            if is_same && *typed != done.name {
                added += typed.len();
                removed += old.len();
                edits.push(Edit { range: old, text: typed.to_owned() });
            }
            !is_same
        });
        let edit = merge(&self.text, edits, caret).map(|(edit, _)| edit);
        if let Some(Edit { range, text }) = &edit {
            self.text.replace_range(range.clone(), text);
        }
        let place = self.current().or_else(|| edit.is_some().then_some(done.range))?;
        Some((edit, place))
    }

    /// The places that come later and have a text to replace.
    pub fn later(&self) -> impl Iterator<Item = Range<usize>> {
        self.places.iter().skip(1).map(|place| place.range.clone()).filter(|range| !range.is_empty())
    }
}
