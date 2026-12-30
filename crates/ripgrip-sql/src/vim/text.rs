//! Places in a text: where letters, words, lines and paragraphs start and end.

use unicode_width::UnicodeWidthStr as _;

/// These are drawn into the letter before them, so a caret has no place between the two.
fn is_joined(letter: char) -> bool {
    matches!(letter, '\u{300}'..='\u{36f}' | '\u{1160}'..='\u{11ff}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}'
        | '\u{1f3fb}'..='\u{1f3ff}')
}

/// The start of the next letter.
pub fn after(text: &str, at: usize) -> usize {
    let mut last = None;
    for (offset, letter) in text[at..].char_indices() {
        if last.is_some_and(|last| last != '\u{200d}' && !is_joined(letter)) {
            return at + offset;
        }
        last = Some(letter);
    }
    text.len()
}

/// The start of the letter before.
pub fn before(text: &str, at: usize) -> usize {
    let mut letters = text[..at].char_indices().rev().peekable();
    while let Some((offset, letter)) = letters.next() {
        if !is_joined(letter) && letters.peek().is_none_or(|(_, last)| *last != '\u{200d}') {
            return offset;
        }
    }
    0
}

pub fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |end| end + 1)
}

/// The place of the line break, or the end of the text.
pub fn line_end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |end| at + end)
}

pub fn is_blank(letter: char) -> bool {
    letter == ' ' || letter == '\t'
}

/// The first letter in the line of `at` that is not blank, or the end of this line.
pub fn first_used(text: &str, at: usize) -> usize {
    let line = &text[line_start(text, at)..line_end(text, at)];
    line_start(text, at) + line.len() - line.trim_start_matches(is_blank).len()
}

/// Counts from zero.
pub fn line_of(text: &str, at: usize) -> usize {
    text.as_bytes()[..at].iter().filter(|byte| **byte == b'\n').count()
}

/// Where a line starts. That is the last one if there are not as many.
pub fn start_of(text: &str, line: usize) -> usize {
    match line.checked_sub(1) {
        Some(breaks) => {
            text.match_indices('\n').nth(breaks).map_or_else(|| line_start(text, text.len()), |(at, _)| at + 1)
        }
        None => 0,
    }
}

/// How far a place is from the start of its line, as it looks. A letter of Korean is as wide as two others.
pub fn column(text: &str, at: usize) -> usize {
    width(&text[line_start(text, at)..at])
}

pub fn width(text: &str) -> usize {
    let blanks = text.matches('\t').count();
    text.width().saturating_sub(blanks) + blanks
}

/// The letter in a column of the line that starts at `start`, or the end of the line.
pub fn at_column(text: &str, start: usize, column: usize) -> usize {
    let end = line_end(text, start);
    let (mut at, mut left) = (start, column);
    while at < end {
        let next = after(text, at);
        match left.checked_sub(width(&text[at..next])) {
            Some(rest) => (at, left) = (next, rest),
            None => return at,
        }
    }
    end
}

pub fn letters(text: &str) -> usize {
    let mut at = 0;
    std::iter::from_fn(|| (at < text.len()).then(|| at = after(text, at))).count()
}

/// Goes over so many letters, but not over the end of the line.
pub fn forward(text: &str, at: usize, letters: usize) -> usize {
    let end = line_end(text, at);
    (0..letters).try_fold(at, |at, _| if at < end { Ok(after(text, at)) } else { Err(at) }).unwrap_or_else(|end| end)
}

/// The same to the start of the line.
pub fn backward(text: &str, at: usize, letters: usize) -> usize {
    let start = line_start(text, at);
    (0..letters).try_fold(at, |at, _| if at > start { Ok(before(text, at)) } else { Err(at) }).unwrap_or_else(|at| at)
}

/// The caret of the normal mode is on a letter, so it cannot be behind the last one.
pub fn on_letter(text: &str, at: usize) -> usize {
    if at > line_start(text, at) && at == line_end(text, at) { before(text, at) } else { at }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Blank,
    Word,
    Sign,
}

/// What a letter is a part of. The commands with a big letter only know words between blanks.
pub fn class(letter: char, big: bool) -> Class {
    match letter {
        letter if letter.is_whitespace() => Class::Blank,
        letter if big || letter.is_alphanumeric() || letter == '_' => Class::Word,
        _ => Class::Sign,
    }
}

fn is_empty_line(text: &str, at: usize) -> bool {
    text[at..].starts_with('\n') && (at == 0 || text[..at].ends_with('\n'))
}

/// The start of the next word. An empty line is one, too.
pub fn next_word(text: &str, from: usize, big: bool) -> usize {
    let Some(first) = text[from..].chars().next().map(|letter| class(letter, big)) else { return text.len() };
    let mut is_left = first == Class::Blank;
    for (offset, letter) in text[from..].char_indices().skip(1) {
        let (at, class) = (from + offset, class(letter, big));
        is_left |= class != first;
        if is_left && (class != Class::Blank || is_empty_line(text, at)) {
            return at;
        }
    }
    text.len()
}

pub fn previous_word(text: &str, from: usize, big: bool) -> usize {
    let mut at = from;
    while let Some(letter) = text[..at].chars().next_back().filter(|letter| class(*letter, big) == Class::Blank) {
        at -= letter.len_utf8();
        if is_empty_line(text, at) {
            return at;
        }
    }
    let Some(last) = text[..at].chars().next_back() else { return 0 };
    text[..at].trim_end_matches(|letter| class(letter, big) == class(last, big)).len()
}

/// The end of the run of letters of one class that starts at `at`, or goes through it.
pub fn run_end(text: &str, at: usize, big: bool) -> usize {
    let Some(first) = text[at..].chars().next() else { return at };
    let rest = &text[at..];
    at + rest.len() - rest.trim_start_matches(|letter| class(letter, big) == class(first, big)).len()
}

pub fn run_start(text: &str, at: usize, big: bool) -> usize {
    let Some(first) = text[at..].chars().next() else { return at };
    text[..at].trim_end_matches(|letter| class(letter, big) == class(first, big)).len()
}

/// The last letter of the word that ends next.
pub fn word_end(text: &str, from: usize, big: bool) -> usize {
    let next = after(text, from);
    let start = next + text[next..].len() - text[next..].trim_start().len();
    before(text, run_end(text, start, big)).max(from)
}

/// The last letter of the word that has ended before, or an empty line.
pub fn previous_end(text: &str, from: usize, big: bool) -> usize {
    let is_in_word = text[from..].chars().next().is_some_and(|letter| class(letter, big) != Class::Blank);
    let mut at = if is_in_word { run_start(text, from, big) } else { from };
    while let Some(letter) = text[..at].chars().next_back() {
        at = before(text, at);
        if !letter.is_whitespace() || is_empty_line(text, at) {
            return at;
        }
    }
    0
}

fn is_blank_line(text: &str, at: usize) -> bool {
    first_used(text, at) == line_end(text, at)
}

/// The next blank line behind a paragraph.
pub fn next_paragraph(text: &str, from: usize) -> Option<usize> {
    let mut at = from;
    let mut was_blank = is_blank_line(text, at);
    while line_end(text, at) < text.len() {
        at = line_end(text, at) + 1;
        let blank = is_blank_line(text, at);
        if blank && !was_blank {
            return Some(at);
        }
        was_blank = blank;
    }
    None
}

pub fn previous_paragraph(text: &str, from: usize) -> Option<usize> {
    let mut at = line_start(text, from);
    let mut was_blank = is_blank_line(text, at);
    while at > 0 {
        at = line_start(text, at - 1);
        let blank = is_blank_line(text, at);
        if blank && !was_blank {
            return Some(at);
        }
        was_blank = blank;
    }
    None
}

/// The lines around `at` that are all blank, or all not. Without the line break of the last one.
pub fn paragraph(text: &str, at: usize) -> std::ops::Range<usize> {
    let (mut start, mut end) = (line_start(text, at), line_end(text, at));
    let blank = is_blank_line(text, at);
    while start > 0 && is_blank_line(text, start - 1) == blank {
        start = line_start(text, start - 1);
    }
    while end < text.len() && is_blank_line(text, end + 1) == blank {
        end = line_end(text, end + 1);
    }
    start..end
}
