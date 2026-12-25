//! Places that the user wants to find again.

use serde::{Deserialize, Serialize};

use crate::{
    Result, SavedTab, Store,
    store::{read_optional, write_atomic},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub tab: SavedTab,
    /// The place in the text of the tab. Without one, the bookmark is for the whole tab.
    pub line: Option<MarkedLine>,
    #[serde(default)]
    pub note: String,
}

/// A line that can be found again after the text has changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkedLine {
    /// The first line is 0.
    pub number: usize,
    /// What it says, without the spaces around.
    pub text: String,
}

impl Bookmark {
    /// Whether both are for the same place, whatever their notes say.
    pub fn is_at(&self, other: &Bookmark) -> bool {
        let number = |bookmark: &Bookmark| bookmark.line.as_ref().map(|line| line.number);
        self.tab.is_same_as(&other.tab) && number(self) == number(other)
    }
}

impl MarkedLine {
    pub fn new(number: usize, line: &str) -> Self {
        /// The rest of a longer line is not needed to tell it from others.
        const LENGTH: usize = 200;
        Self { number, text: line.trim().chars().take(LENGTH).collect() }
    }

    /// Where the line is in a text that has changed in another program: the nearest one that
    /// still says the same, or else the one that has its number now.
    pub fn find_in(&self, text: &str) -> usize {
        let is_same = |(number, line): (usize, &str)| (Self::new(number, line).text == self.text).then_some(number);
        let same = text.lines().enumerate().filter_map(is_same);
        let nearest = same.min_by_key(|number| number.abs_diff(self.number)).filter(|_| !self.text.is_empty());
        nearest.unwrap_or(self.number.min(text.matches('\n').count()))
    }
}

/// Puts those of each tab together, in the order of their lines.
pub fn sort_bookmarks(list: &mut Vec<Bookmark>) {
    let mut sorted: Vec<Bookmark> = Vec::with_capacity(list.len());
    for bookmark in list.drain(..) {
        let number = |bookmark: &Bookmark| bookmark.line.as_ref().map(|line| line.number);
        let is_before = |other: &Bookmark| other.tab.is_same_as(&bookmark.tab) && number(other) <= number(&bookmark);
        let after_own = sorted.iter().rposition(is_before).map(|index| index + 1);
        let before_own = || sorted.iter().position(|other| other.tab.is_same_as(&bookmark.tab));
        let index = after_own.or_else(before_own).unwrap_or(sorted.len());
        sorted.insert(index, bookmark);
    }
    *list = sorted;
}

impl Store {
    pub fn load_bookmarks(&self) -> Result<Vec<Bookmark>> {
        match read_optional(&self.root.join("bookmarks.json"))? {
            Some(text) => Ok(serde_json::from_str(&text)?),
            None => Ok(Vec::new()),
        }
    }

    pub fn save_bookmarks(&self, bookmarks: &[Bookmark]) -> Result<()> {
        write_atomic(&self.root.join("bookmarks.json"), &serde_json::to_string_pretty(bookmarks)?)
    }
}
