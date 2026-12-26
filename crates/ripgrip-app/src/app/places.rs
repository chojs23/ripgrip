//! Where the user has been, to go back there.

use ripgrip_db::SavedTab;

/// How many steps lead back.
const MAX_PLACES: usize = 100;

#[derive(Debug, Clone)]
pub struct Place {
    pub tab: SavedTab,
    /// Where the caret was in its text.
    pub caret: Option<usize>,
}

#[derive(Default)]
pub struct Places {
    /// The tab that the user is in. Some cannot be opened again, and count as none.
    here: Option<SavedTab>,
    back: Vec<Place>,
    forward: Vec<Place>,
    pub last_edit: Option<Place>,
}

impl Places {
    /// Whether the user was in another tab until now.
    pub fn is_new(&self, tab: Option<&SavedTab>) -> bool {
        match (&self.here, tab) {
            (Some(here), Some(tab)) => !here.is_same_as(tab),
            (here, tab) => here.is_some() != tab.is_some(),
        }
    }

    pub fn here(&self) -> Option<&SavedTab> {
        self.here.as_ref()
    }

    /// The user is in this tab now. How they got there does not matter for the way back.
    pub fn stay(&mut self, tab: Option<SavedTab>) {
        self.here = tab;
    }

    /// From here, a new way begins. The old way forward is gone.
    pub fn leave(&mut self, place: Place) {
        self.forward.clear();
        self.add(true, place);
    }

    pub fn add(&mut self, back: bool, place: Place) {
        let way = if back { &mut self.back } else { &mut self.forward };
        way.push(place);
        if way.len() > MAX_PLACES {
            way.remove(0);
        }
    }

    /// The next place on the way back or forward.
    pub fn next(&mut self, back: bool) -> Option<Place> {
        if back { self.back.pop() } else { self.forward.pop() }
    }
}
