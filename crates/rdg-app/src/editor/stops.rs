//! The places in an inserted text that the user fills in, one after the other with Tab.

use std::ops::Range;

/// The first place is the current one. They follow what is typed into it.
#[derive(Default)]
pub struct Stops {
    text: String,
    places: Vec<Range<usize>>,
}

impl Stops {
    /// Starts with new places. If they are in the current place, the others come after them.
    pub fn enter(&mut self, text: String, mut places: Vec<Range<usize>>) -> Option<Range<usize>> {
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
        let current = self.places.first().cloned();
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
        let current = &self.places[0];
        if start < current.start || end > current.end {
            return self.places.clear();
        }
        let moved = |offset: usize| offset + text.len() - self.text.len();
        self.places[0].end = moved(self.places[0].end);
        for place in &mut self.places[1..] {
            *place = moved(place.start)..moved(place.end);
        }
        self.text = text.to_owned();
    }

    /// Goes on from the current place, if the caret is still there.
    pub fn next(&mut self, caret: usize) -> Option<Range<usize>> {
        if !self.places.first().is_some_and(|place| place.start <= caret && caret <= place.end) {
            self.places.clear();
            return None;
        }
        self.places.remove(0);
        self.current()
    }

    /// The places that come later and have a text to replace.
    pub fn later(&self) -> impl Iterator<Item = &Range<usize>> {
        self.places.iter().skip(1).filter(|place| !place.is_empty())
    }
}
