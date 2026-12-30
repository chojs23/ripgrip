//! Brings two versions of a text together, line by line.

use std::ops::Range;

use crate::text_diff::{TextDiff, line_ranges};

pub const LEFT: usize = 0;
pub const RIGHT: usize = 1;
/// The text that both versions were made from. Its lines stand here if neither side is taken.
const BASE: usize = 2;

/// Lines that at least one of the two versions has changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// The lines in the left text, the right one and the base.
    lines: [Range<usize>; 3],
    pub changed: [bool; 2],
    /// The sides that the result has its lines from. `None` as long as the user has to decide.
    taken: Option<Vec<usize>>,
}

/// A line in one of the texts.
pub type Line = (usize, usize);

/// What stands side by side: a line of the left text, of the result and of the right text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub cells: [Option<Line>; 3],
    pub part: Option<usize>,
}

#[derive(Debug)]
pub struct TextMerge {
    texts: [String; 3],
    lines: [Vec<Range<usize>>; 3],
    pub parts: Vec<Part>,
}

impl TextMerge {
    /// Without a base, nobody knows which version is the newer one, so every difference is a question.
    pub fn new([left, right]: [String; 2], base: Option<String>) -> Self {
        let parts = match &base {
            Some(base) => {
                let [of_left, of_right] = [&left, &right].map(|side| TextDiff::new([base, side]).parts);
                parts([&of_left, &of_right])
            }
            None => {
                let parts = TextDiff::new([&left, &right]).parts.into_iter();
                parts
                    .map(|[left, right]| Part { lines: [left, right, 0..0], changed: [true; 2], taken: None })
                    .collect()
            }
        };
        let texts = [left, right, base.unwrap_or_default()];
        let lines = texts.each_ref().map(|text| line_ranges(text));
        let mut merge = Self { texts, lines, parts };
        for index in 0..merge.parts.len() {
            let Part { lines: [left, right, _], changed, .. } = &merge.parts[index];
            let is_same = left.len() == right.len()
                && left
                    .clone()
                    .zip(right.clone())
                    .all(|(left, right)| merge.line((LEFT, left)) == merge.line((RIGHT, right)));
            merge.parts[index].taken = match changed {
                _ if is_same => Some(vec![LEFT]),
                [true, true] => None,
                [is_left, _] => Some(vec![if *is_left { LEFT } else { RIGHT }]),
            };
        }
        merge
    }

    pub fn text(&self, index: usize) -> &str {
        &self.texts[index]
    }

    pub fn place(&self, (text, line): Line) -> Range<usize> {
        self.lines[text][line].clone()
    }

    fn line(&self, line: Line) -> &str {
        &self.texts[line.0][self.place(line)]
    }

    pub fn is_open(&self, part: usize) -> bool {
        self.parts[part].taken.is_none()
    }

    /// How many parts the user has to decide.
    pub fn open(&self) -> usize {
        (0..self.parts.len()).filter(|part| self.is_open(*part)).count()
    }

    pub fn has(&self, part: usize, side: usize) -> bool {
        self.parts[part].taken.as_ref().is_some_and(|taken| taken.contains(&side))
    }

    /// Adds the lines of a side behind those that are there, or takes them out again.
    pub fn toggle(&mut self, part: usize, side: usize) {
        let taken = self.parts[part].taken.get_or_insert_default();
        match taken.iter().position(|other| *other == side) {
            Some(place) => drop(taken.remove(place)),
            None => taken.push(side),
        }
    }

    /// Decides what is still open.
    pub fn accept(&mut self, side: usize) {
        for part in &mut self.parts {
            part.taken.get_or_insert_with(|| vec![side]);
        }
    }

    fn result(&self, part: &Part) -> Vec<Line> {
        let of = |text: usize| part.lines[text].clone().map(move |line| (text, line));
        match &part.taken {
            None => Vec::new(),
            Some(taken) if taken.is_empty() => of(BASE).collect(),
            Some(taken) => taken.iter().flat_map(|side| of(*side)).collect(),
        }
    }

    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        let mut at = [0, 0];
        let ends = [LEFT, RIGHT].map(|side| self.lines[side].len());
        for index in 0..=self.parts.len() {
            let part = self.parts.get(index);
            let starts = part.map_or(ends, |part| [LEFT, RIGHT].map(|side| part.lines[side].start));
            rows.extend((0..starts[LEFT] - at[LEFT]).map(|line| {
                let [left, right] = [LEFT, RIGHT].map(|side| (side, at[side] + line));
                Row { cells: [Some(left), Some(left), Some(right)], part: None }
            }));
            let Some(part) = part else { break };
            let result = self.result(part);
            let [left, right] = [LEFT, RIGHT].map(|side| part.lines[side].clone());
            // A part without any lines would have no place for its buttons.
            let height = left.len().max(right.len()).max(result.len()).max(1);
            rows.extend((0..height).map(|line| {
                let of = |side: usize, lines: &Range<usize>| (line < lines.len()).then(|| (side, lines.start + line));
                Row { cells: [of(LEFT, &left), result.get(line).copied(), of(RIGHT, &right)], part: Some(index) }
            }));
            at = [left.end, right.end];
        }
        rows
    }

    /// The whole result.
    pub fn merged(&self) -> String {
        let lines = self.rows().into_iter().filter_map(|row| row.cells[1]);
        lines.map(|line| self.line(line)).collect::<Vec<_>>().join("\n")
    }
}

/// The changes of both sides to the base. Those that overlap or touch each other are one part.
fn parts(changes: [&[[Range<usize>; 2]]; 2]) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut next = [0, 0];
    // Where each side goes on, and the line of the base that this is.
    let mut same = [[0, 0]; 2];
    loop {
        let starts = [LEFT, RIGHT].into_iter().filter_map(|side| Some(changes[side].get(next[side])?[0].start));
        let Some(start) = starts.min() else { return parts };
        let (mut base, before) = (start..start, next);
        let sides = [LEFT, RIGHT].map(|side| same[side][1] + start - same[side][0]);
        loop {
            let seen = next;
            for side in [LEFT, RIGHT] {
                while let Some([old, new]) = changes[side].get(next[side]).filter(|[old, _]| old.start <= base.end) {
                    base.end = base.end.max(old.end);
                    same[side] = [old.end, new.end];
                    next[side] += 1;
                }
            }
            if seen == next {
                break;
            }
        }
        let [left, right] = [LEFT, RIGHT].map(|side| sides[side]..same[side][1] + base.end - same[side][0]);
        let changed = [LEFT, RIGHT].map(|side| next[side] > before[side]);
        parts.push(Part { lines: [left, right, base], changed, taken: None });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merge(base: Option<&str>, left: &str, right: &str) -> TextMerge {
        TextMerge::new([left.to_owned(), right.to_owned()], base.map(str::to_owned))
    }

    #[test]
    fn changes_in_different_places_come_together() {
        let base = "a\nb\nc\nd\ne\nf\n";
        let merged = merge(Some(base), "a\nB\nc\nd\ne\nf\ng\n", "x\na\nb\nc\ne\nf\n");
        assert_eq!((merged.open(), merged.merged().as_str()), (0, "x\na\nB\nc\ne\nf\ng\n"));
        let same = merge(Some(base), "a\nb\nC\nd\ne\nf\n", "a\nb\nC\nd\ne\nf\n");
        assert_eq!((same.open(), same.merged().as_str()), (0, "a\nb\nC\nd\ne\nf\n"));
    }

    #[test]
    fn the_user_decides_where_both_have_changed_the_same_lines() {
        let mut merge = merge(Some("a\nb\nc"), "a\nleft\nc\nd", "a\nright\nmore\nc");
        assert_eq!(merge.open(), 1);
        merge.toggle(0, RIGHT);
        merge.toggle(0, LEFT);
        assert_eq!((merge.open(), merge.merged().as_str()), (0, "a\nright\nmore\nleft\nc\nd"));
        merge.toggle(0, RIGHT);
        assert_eq!(merge.merged(), "a\nleft\nc\nd");
        merge.toggle(0, LEFT);
        assert_eq!(merge.merged(), "a\nb\nc\nd");
    }

    #[test]
    fn without_a_base_every_difference_is_a_question() {
        let mut merge = merge(None, "a\nb\nc", "a\nc\nd");
        assert_eq!(merge.open(), 2);
        merge.toggle(0, LEFT);
        merge.accept(RIGHT);
        assert_eq!(merge.merged(), "a\nb\nc\nd");
    }
}
