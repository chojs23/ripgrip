//! Finds things by a part of their name.

use std::ops::Range;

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
    place(&name.to_lowercase(), typed, || words(name).iter().map(|word| word.to_lowercase()).collect())
}

/// The same, but `or` does not find `Orders`.
pub(crate) fn rank_in_case(name: &str, typed: &str) -> Option<usize> {
    place(name, typed, || words(name))
}

fn place(name: &str, typed: &str, words: impl FnOnce() -> Vec<String>) -> Option<usize> {
    if name == typed {
        Some(0)
    } else if name.starts_with(typed) {
        Some(1)
    } else if starts_words(&words(), typed) {
        Some(2)
    } else if typed.len() > 1 && name.contains(typed) {
        Some(3)
    } else {
        None
    }
}

/// The words of `order_items` and `OrderItems`.
fn words(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut after_small = false;
    for c in name.chars() {
        let is_letter = c.is_alphanumeric();
        if !is_letter || after_small && c.is_uppercase() {
            words.push(String::new());
        }
        if is_letter {
            words.last_mut().expect("there is always one").push(c);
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

/// The letters of a name that the user has typed.
pub struct Found {
    /// Lower is better.
    pub rank: usize,
    /// Where they are in the name. Letters next to each other share a range.
    pub places: Vec<Range<usize>>,
}

/// Finds `typed` in one piece, or else its letters one after the other: `ctgr` finds `categories`, and `oit` finds
/// `order_items`. The first one has to start a word then, as most long names would match otherwise. The typed text has
/// to be in lower case.
pub fn fuzzy(name: &str, typed: &str) -> Option<Found> {
    let typed_letters = || typed.chars().filter(|c| c.is_alphanumeric());
    // Most names end here, and this needs no memory.
    let mut rest = name.chars().flat_map(char::to_lowercase);
    if typed.is_empty() || !typed_letters().all(|typed| rest.any(|letter| letter == typed)) {
        return None;
    }
    let letters = letters(name);
    let whole: Vec<char> = typed.chars().collect();
    let pieces = letters.windows(whole.len()).enumerate();
    let pieces = pieces.filter(|(_, piece)| piece.iter().map(|letter| letter.small).eq(whole.iter().copied()));
    let (rank, found) = match pieces.min_by_key(|(start, piece)| (!piece[0].starts_word, *start)) {
        Some((start, piece)) => {
            let rank = match start {
                0 if piece.len() == letters.len() => 0,
                0 => 1,
                _ if piece[0].starts_word => 2,
                _ => 3,
            };
            (rank, (start..start + piece.len()).collect())
        }
        None => {
            let way = best_way(&letters, &typed_letters().collect::<Vec<_>>())?;
            (4 + way.cost, way.letters)
        }
    };
    let mut places: Vec<Range<usize>> = Vec::new();
    for at in found.into_iter().map(|index| letters[index].at.clone()) {
        match places.last_mut() {
            Some(last) if last.end >= at.start => last.end = at.end,
            _ => places.push(at),
        }
    }
    Some(Found { rank, places })
}

struct Letter {
    at: Range<usize>,
    small: char,
    starts_word: bool,
}

fn letters(name: &str) -> Vec<Letter> {
    let mut letters = Vec::with_capacity(name.len());
    let (mut in_word, mut after_small) = (false, false);
    for (start, c) in name.char_indices() {
        let is_letter = c.is_alphanumeric();
        let starts_word = is_letter && (!in_word || after_small && c.is_uppercase());
        let at = start..start + c.len_utf8();
        letters.extend(c.to_lowercase().map(|small| Letter { at: at.clone(), small, starts_word }));
        (in_word, after_small) = (is_letter, is_letter && !c.is_uppercase());
    }
    letters
}

/// One way to find the typed letters.
struct Way {
    cost: usize,
    /// Which letters of the name they are.
    letters: Vec<usize>,
}

/// The way with the fewest jumps. A jump to the start of a word costs less than one into a word.
fn best_way(name: &[Letter], typed: &[char]) -> Option<Way> {
    let (first, rest) = typed.split_first()?;
    let places_of = |typed: char| name.iter().enumerate().filter(move |(_, letter)| letter.small == typed);
    let starts = places_of(*first).filter(|(_, letter)| letter.starts_word);
    // The best way to each place where the letters typed so far can end.
    let mut ways: Vec<Way> = starts.map(|(index, _)| Way { cost: 0, letters: vec![index] }).collect();
    for typed in rest {
        let longer = places_of(*typed).filter_map(|(index, letter)| {
            let jump = if letter.starts_word { 1 } else { 2 };
            let before = ways.iter().filter_map(|way| match way.letters.last() {
                Some(last) if last + 1 == index => Some((way.cost, way)),
                Some(last) if *last < index => Some((way.cost + jump, way)),
                _ => None,
            });
            let (cost, way) = before.min_by_key(|(cost, _)| *cost)?;
            Some(Way { cost, letters: way.letters.iter().copied().chain([index]).collect() })
        });
        ways = longer.collect();
    }
    ways.into_iter().min_by_key(|way| way.cost)
}
