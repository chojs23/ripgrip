//! Finds the differences between two texts, line by line and then word by word.

use std::{
    ops::Range,
    time::{Duration, Instant},
};

use ripgrip_sql::Edit;
use similar::{Algorithm, DiffOp, DiffTag, capture_diff_slices_deadline};

/// After this time the rest is compared roughly. Two dumps with nothing in common would
/// otherwise take minutes.
const PATIENCE: Duration = Duration::from_secs(1);
/// In longer parts, single words that are the same say nothing.
const MAX_PART: usize = 20_000;
/// With less in common than this, the words of two parts are not compared either.
const LEAST_RATIO: f32 = 0.3;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextDiff {
    /// Where the lines of both texts are, without the line breaks.
    pub lines: [Vec<Range<usize>>; 2],
    /// The lines that differ, from the top to the bottom. One of the two can be empty.
    pub parts: Vec<[Range<usize>; 2]>,
    /// The words that differ in lines that have others in common.
    pub words: [Vec<Range<usize>>; 2],
}

impl TextDiff {
    pub fn new(texts: [&str; 2]) -> Self {
        let deadline = Some(Instant::now() + PATIENCE);
        let lines = texts.map(line_ranges);
        let [old, new] = [0, 1].map(|side| lines[side].iter().map(|line| &texts[side][line.clone()]).collect());
        let (old, new): (Vec<&str>, Vec<&str>) = (old, new);
        let parts = differences(capture_diff_slices_deadline(Algorithm::Myers, &old, &new, deadline));
        let mut diff = Self { lines, parts, words: Default::default() };
        for part in diff.parts.clone() {
            let places = [0, 1].map(|side| diff.place(side, &part[side]));
            for (side, words) in changed_words(texts, places, deadline).into_iter().enumerate() {
                diff.words[side].extend(words);
            }
        }
        diff
    }

    /// Where some lines are in their text.
    fn place(&self, side: usize, lines: &Range<usize>) -> Range<usize> {
        match &self.lines[side][lines.clone()] {
            [] => 0..0,
            [first, .., last] => first.start..last.end,
            [only] => only.clone(),
        }
    }

    /// The change to the second text that gives it the lines of the first in this part.
    pub fn take(&self, part: usize, texts: [&str; 2]) -> Edit {
        let [from, to] = &self.parts[part];
        let text = &texts[0][self.place(0, from)];
        let (lines, end) = (&self.lines[1], texts[1].len());
        let edit = |range, text: String| Edit { range, text };
        // Whole lines come and go with a line break, which the last line does not have.
        if to.is_empty() {
            return match lines.get(to.start) {
                Some(next) => edit(next.start..next.start, format!("{text}\n")),
                None => edit(end..end, format!("\n{text}")),
            };
        }
        if !from.is_empty() {
            return edit(self.place(1, to), text.to_owned());
        }
        match (lines.get(to.end), to.start.checked_sub(1)) {
            (Some(next), _) => edit(lines[to.start].start..next.start, String::new()),
            (None, Some(before)) => edit(lines[before].end..end, String::new()),
            (None, None) => edit(0..end, String::new()),
        }
    }
}

pub(crate) fn line_ranges(text: &str) -> Vec<Range<usize>> {
    let mut start = 0;
    let range = |line: &str| {
        let range = start..start + line.len();
        start = range.end + 1;
        range
    };
    text.split('\n').map(range).collect()
}

/// Neighbours become one, so that a changed line is not one that was deleted and another that is new.
fn differences(ops: Vec<DiffOp>) -> Vec<[Range<usize>; 2]> {
    let mut parts: Vec<[Range<usize>; 2]> = Vec::new();
    let (mut old, mut new) = (0, 0);
    for op in ops {
        // The library does not keep the place in the other text exact, so only the lengths count.
        let (tag, left, right) = op.as_tag_tuple();
        let (left, right) = (old..old + left.len(), new..new + right.len());
        (old, new) = (left.end, right.end);
        match parts.last_mut() {
            _ if tag == DiffTag::Equal => {}
            Some(part) if part[0].end == left.start && part[1].end == right.start => {
                (part[0].end, part[1].end) = (left.end, right.end);
            }
            _ => parts.push([left, right]),
        }
    }
    parts
}

fn changed_words(texts: [&str; 2], places: [Range<usize>; 2], deadline: Option<Instant>) -> [Vec<Range<usize>>; 2] {
    if places.iter().any(|place| place.is_empty() || place.len() > MAX_PART) {
        return Default::default();
    }
    let words = [0, 1].map(|side| word_ranges(texts[side], places[side].clone()));
    let [old, new] = [0, 1].map(|side| words[side].iter().map(|word| &texts[side][word.clone()]).collect());
    let (old, new): (Vec<&str>, Vec<&str>) = (old, new);
    let ops = capture_diff_slices_deadline(Algorithm::Myers, &old, &new, deadline);
    if similar::get_diff_ratio(&ops, old.len(), new.len()) < LEAST_RATIO {
        return Default::default();
    }
    let mut changed: [Vec<Range<usize>>; 2] = Default::default();
    for part in differences(ops) {
        for side in [0, 1] {
            if let [first, ..] = &words[side][part[side].clone()] {
                changed[side].push(first.start..words[side][part[side].end - 1].end);
            }
        }
    }
    changed
}

/// Names and numbers are words, and so is every other letter.
fn word_ranges(text: &str, place: Range<usize>) -> Vec<Range<usize>> {
    let mut words: Vec<Range<usize>> = Vec::new();
    let mut in_name = false;
    for (index, letter) in text[place.clone()].char_indices() {
        let start = place.start + index;
        let is_name = letter.is_alphanumeric() || letter == '_';
        match words.last_mut() {
            Some(word) if is_name && in_name => word.end = start + letter.len_utf8(),
            _ => words.push(start..start + letter.len_utf8()),
        }
        in_name = is_name;
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_lines_and_words_that_differ() {
        let texts = ["SELECT id, total\nFROM orders\nLIMIT 5", "SELECT id, amount\nFROM orders\nWHERE id > 1\nLIMIT 5"];
        let diff = TextDiff::new(texts);
        assert_eq!(diff.parts, [[0..1, 0..1], [2..2, 2..3]]);
        let words = |side: usize| diff.words[side].iter().map(|word| &texts[side][word.clone()]).collect::<Vec<_>>();
        assert_eq!((words(0), words(1)), (vec!["total"], vec!["amount"]));
    }

    /// Taking all parts, from the last to the first, makes the second text like the first.
    #[test]
    fn a_text_takes_over_the_lines_of_the_other() {
        let texts = ["", "a", "a\n", "a\nb\nc", "b\nc\nd\n", "x\nb\ny", "c", "a\nb\nb\nc\n\n"];
        for from in texts {
            for to in texts {
                let diff = TextDiff::new([from, to]);
                let mut text = to.to_owned();
                for part in (0..diff.parts.len()).rev() {
                    let edit = diff.take(part, [from, to]);
                    text.replace_range(edit.range, &edit.text);
                }
                assert_eq!(text, from, "from {to:?}");
            }
        }
    }
}
