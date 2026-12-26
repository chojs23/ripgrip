//! Finds things by a part of their name.

/// What the user has typed to find something.
pub struct Search {
    words: Vec<String>,
}

/// A word that is not in the name itself, but in the place where the thing is.
const IN_PLACE: usize = 4;

impl Search {
    /// `public.orders` and `public orders` look for the same.
    pub fn new(text: &str) -> Self {
        let words = text.split(|c: char| c.is_whitespace() || c == '.').filter(|word| !word.is_empty());
        Self { words: words.map(str::to_lowercase).collect() }
    }

    /// How well a name fits, or `None` if it does not. Lower is better. Words can also be
    /// part of `places`, such as the schema, but not all of them.
    pub fn rank(&self, name: &str, places: &[&str]) -> Option<usize> {
        let mut in_name = self.words.is_empty();
        let ranks = self.words.iter().map(|word| match rank(name, word) {
            Some(rank) => {
                in_name = true;
                Some(rank)
            }
            None => places.iter().filter_map(|place| rank(place, word)).min().map(|rank| IN_PLACE + rank),
        });
        let sum = ranks.sum::<Option<usize>>();
        sum.filter(|_| in_name)
    }
}

/// Lower is better. `uid` and `usid` find `user_id` and `UserId` through the start of their
/// words. The typed text has to be in lower case.
pub(crate) fn rank(name: &str, typed: &str) -> Option<usize> {
    // Most names end here, and this needs no memory.
    let mut letters = name.chars().flat_map(char::to_lowercase);
    if !typed.chars().all(|typed| letters.any(|letter| letter == typed)) {
        return None;
    }
    let lower = name.to_lowercase();
    if lower == typed {
        Some(0)
    } else if lower.starts_with(typed) {
        Some(1)
    } else if starts_words(&words(name), typed) {
        Some(2)
    } else if typed.len() > 1 && lower.contains(typed) {
        Some(3)
    } else {
        None
    }
}

/// The words of `order_items` and `OrderItems`, in lower case.
fn words(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut after_small = false;
    for c in name.chars() {
        let is_letter = c.is_alphanumeric();
        if !is_letter || after_small && c.is_uppercase() {
            words.push(String::new());
        }
        if is_letter {
            words.last_mut().expect("there is always one").extend(c.to_lowercase());
        }
        after_small = is_letter && !c.is_uppercase();
    }
    words
}

/// Whether `typed` consists of the first letters of some of the words.
fn starts_words(words: &[String], typed: &str) -> bool {
    let typed = typed.chars().filter(|c| c.is_alphanumeric()).collect::<Vec<_>>();
    // How far into `typed` the words up to here can lead.
    let mut reached = vec![false; typed.len() + 1];
    reached[0] = true;
    for word in words {
        // From the back, so that a word does not go on from its own letters.
        for start in (0..typed.len()).rev() {
            if !reached[start] {
                continue;
            }
            let shared = word.chars().zip(&typed[start..]).take_while(|(letter, typed)| letter == *typed).count();
            reached[start + 1..=start + shared].fill(true);
        }
    }
    reached[typed.len()]
}
