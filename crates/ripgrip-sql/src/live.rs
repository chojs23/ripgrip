//! Keeps a script cut into its statements while somebody writes it.
//!
//! Reading a script of a few megabytes takes longer than the time between two frames. But behind
//! each statement the lexer and the splitter start anew. So after a change only the statements
//! from there on are read again, up to the first one that starts where one started before.

use std::{borrow::Cow, ops::Range, sync::Arc};

use crate::{Dialect, ParameterStyles, Splitter, Token, fragment, routine::Routine};

pub struct LiveScript {
    dialect: Dialect,
    styles: ParameterStyles,
    source: String,
    /// The source with usual parameters in the place of all others, if there are any.
    hidden: Option<String>,
    /// They cover the text without a gap.
    parts: Vec<Part>,
    version: usize,
}

/// One statement with what is around it.
struct Part {
    start: usize,
    /// From the start of the part.
    statement: Option<Range<usize>>,
    /// What ends the statement.
    delimiter: Arc<str>,
    /// As in [`Cut`](crate::split::Cut).
    ends_batch: bool,
    declares: bool,
}

/// A piece of the script that says as much about a place in it as the whole script does.
pub struct Around<'a> {
    pub text: Cow<'a, str>,
    /// Where it starts in the script.
    pub start: usize,
}

impl Around<'_> {
    /// Where something in this piece is in the script.
    pub fn in_script(&self, place: Range<usize>) -> Range<usize> {
        self.start + place.start..self.start + place.end
    }
}

impl LiveScript {
    pub fn new(dialect: Dialect, styles: ParameterStyles) -> Self {
        Self { dialect, styles, source: String::new(), hidden: None, parts: Vec::new(), version: 0 }
    }

    /// Reads the text in another way, if it is another one.
    pub fn read_as(&mut self, dialect: Dialect, styles: ParameterStyles) {
        if (self.dialect, &self.styles) != (dialect, &styles) {
            (self.dialect, self.styles) = (dialect, styles);
            self.parts.clear();
            self.hidden = None;
            let source = std::mem::take(&mut self.source);
            self.update(source);
        }
    }

    /// Takes the text after a change.
    pub fn update(&mut self, source: String) {
        self.version += 1;
        let hidden = match self.styles.hide(&source, self.dialect).text {
            Cow::Borrowed(_) => None,
            Cow::Owned(hidden) => Some(hidden),
        };
        let (old, new) = (self.text(), hidden.as_deref().unwrap_or(&source));
        let same = common(old.as_bytes().chunks(BLOCK), new.as_bytes().chunks(BLOCK), |block| block.iter());
        let (old_rest, new_rest) = (&old.as_bytes()[same..], &new.as_bytes()[same..]);
        let after = common(old_rest.rchunks(BLOCK), new_rest.rchunks(BLOCK), |block| block.iter().rev());
        let (end, old_length) = (new.len() - after, old.len());

        // The part that ends where the change starts can go on now.
        let mut first = self.parts.partition_point(|part| part.start < same).saturating_sub(1);
        // A statement that makes a variable goes on up to where that is used.
        let batch = self.parts[..first].iter().rposition(|part| part.ends_batch).map_or(0, |last| last + 1);
        first = (batch..first).find(|index| self.parts[*index].declares).unwrap_or(first);
        let mut start = self.parts.get(first).map_or(0, |part| part.start);
        let mut splitter = Splitter::new(self.dialect);
        if let Some(part) = self.parts.get(first) {
            splitter.delimiter = part.delimiter.clone();
        }
        let (mut last, mut parts) = (first, Vec::new());
        while start < new.len() {
            if start >= end {
                let before = start + old_length - new.len();
                last += self.parts[last..].partition_point(|part| part.start < before);
                let is_same = |part: &Part| part.start == before && part.delimiter == splitter.delimiter;
                if self.parts.get(last).is_some_and(is_same) {
                    break;
                }
            }
            let delimiter = splitter.delimiter.clone();
            let cut = splitter.cut(new, start);
            let statement = cut.statement.map(|range| range.start - start..range.end - start);
            parts.push(Part { start, statement, delimiter, ends_batch: cut.ends_batch, declares: cut.declares });
            start = cut.end;
        }
        if start == new.len() {
            last = self.parts.len();
        }
        let added = new.len();
        for part in &mut self.parts[last..] {
            part.start = part.start + added - old_length;
        }
        self.parts.splice(first..last, parts);
        (self.source, self.hidden) = (source, hidden);
    }

    /// Counts the changes.
    pub fn version(&self) -> usize {
        self.version
    }

    /// The text as somebody has written it.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The text with only usual parameters. All places in it are the same.
    pub fn text(&self) -> &str {
        self.hidden.as_deref().unwrap_or(&self.source)
    }

    pub fn statements(&self) -> impl Iterator<Item = Range<usize>> {
        (0..self.parts.len()).filter_map(|index| self.statement(index))
    }

    /// The same as [`statement_at`](crate::statement_at).
    pub fn statement_at(&self, offset: usize) -> Option<Range<usize>> {
        self.statement(self.part_at(offset)?)
    }

    fn statement(&self, index: usize) -> Option<Range<usize>> {
        let part = &self.parts[index];
        part.statement.as_ref().map(|range| part.start + range.start..part.start + range.end)
    }

    /// The part of the last statement that starts before a place, or else of the first one.
    fn part_at(&self, offset: usize) -> Option<usize> {
        let next = self.parts.partition_point(|part| part.start <= offset);
        let is_before = |&index: &usize| self.statement(index).is_some_and(|range| range.start <= offset);
        let is_any = |&index: &usize| self.parts[index].statement.is_some();
        (0..next).rev().find(is_before).or_else(|| (0..self.parts.len()).find(is_any))
    }

    fn range(&self, index: usize) -> Range<usize> {
        self.parts[index].start..self.parts.get(index + 1).map_or(self.text().len(), |part| part.start)
    }

    /// The parts that touch a range.
    fn touched(&self, range: &Range<usize>) -> Range<usize> {
        let first = self.parts.partition_point(|part| part.start < range.start).saturating_sub(1);
        first..self.parts.partition_point(|part| part.start <= range.end)
    }

    /// The statement at a place, and all up to there.
    pub fn around(&self, offset: usize) -> Around<'_> {
        let mut touched = self.touched(&(offset..offset));
        if let Some(statement) = self.part_at(offset) {
            touched = touched.start.min(statement)..touched.end.max(statement + 1);
        }
        let Some(start) = self.parts.get(touched.start).map(|part| part.start) else {
            return Around { text: Cow::Borrowed(""), start: 0 };
        };
        let mut text = Cow::Borrowed(&self.text()[start..self.range(touched.end - 1).end]);
        for index in touched {
            self.end_as_usual(index, start, &mut text);
        }
        Around { text, start }
    }

    /// Nobody knows from a piece of the script that another delimiter was set before it. So the
    /// usual one takes its place, and that of the line that sets it.
    fn end_as_usual(&self, index: usize, start: usize, text: &mut Cow<str>) {
        if self.dialect != Dialect::Mysql {
            return;
        }
        let (range, delimiter) = (self.range(index), &*self.parts[index].delimiter);
        let part = range.start - start..range.end - start;
        if self.parts[index].statement.is_none()
            && let Some(command) = self.command(index)
        {
            text.to_mut().replace_range(command.start - start..part.end, &blank(range.end - command.start));
        } else if delimiter != ";" && text[part.clone()].ends_with(delimiter) {
            let usual = format!(";{}", blank(delimiter.len() - 1));
            text.to_mut().replace_range(part.end - delimiter.len()..part.end, &usual);
        }
    }

    /// The line in a part that sets the delimiter.
    fn command(&self, index: usize) -> Option<Range<usize>> {
        let first = self.tokens_of(index).into_iter().find(|token| !token.is_trivia())?;
        let is_command = Splitter::new(self.dialect).is_delimiter_command(&self.text()[first.range()]);
        is_command.then(|| first.start..self.range(index).end)
    }

    /// The tokens of all parts that touch a range.
    pub fn tokens(&self, range: &Range<usize>) -> impl Iterator<Item = Token> {
        self.touched(range).flat_map(|index| {
            let tokens = self.tokens_of(index);
            let routine =
                self.statement(index).and_then(|statement| Routine::new(self.text(), statement, self.dialect));
            let tokens = match routine {
                Some(routine) => routine.opened(self.text(), tokens, self.dialect),
                None => tokens,
            };
            fragment::opened(self.text(), tokens, self.dialect)
        })
    }

    fn tokens_of(&self, index: usize) -> Vec<Token> {
        let mut splitter = Splitter::new(self.dialect);
        splitter.delimiter = self.parts[index].delimiter.clone();
        let Range { start, end } = self.range(index);
        splitter.tokens(&self.text()[..end], start)
    }
}

fn blank(length: usize) -> String {
    " ".repeat(length)
}

/// Comparing blocks is many times faster than comparing bytes.
const BLOCK: usize = 4096;

/// How many bytes are the same until the first difference.
fn common<'a, I: Iterator<Item = &'a u8>>(
    mut old: impl Iterator<Item = &'a [u8]>,
    mut new: impl Iterator<Item = &'a [u8]>,
    bytes: impl Fn(&'a [u8]) -> I,
) -> usize {
    let mut length = 0;
    while let (Some(old), Some(new)) = (old.next(), new.next()) {
        if old != new {
            return length + bytes(old).zip(bytes(new)).take_while(|(old, new)| old == new).count();
        }
        length += old.len();
    }
    length
}
