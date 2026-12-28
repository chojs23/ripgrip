//! Changes whole lines, and other things that people do to a text without looking at the SQL.
//!
//! With several carets, a command does at each of them what it does at one. Those whose lines touch are a block, as
//! otherwise a line would move or go away twice.

use std::ops::Range;

use crate::{Dialect, Edit, Token, TokenKind, tokenize};

/// An edit, and what is selected after it, in the order of the selections before it.
pub type Change = (Edit, Vec<Range<usize>>);

/// What a command does at one place, as if nothing else would change.
struct Part {
    edit: Edit,
    /// Which selections it is about, and where they go.
    selected: Vec<(usize, Range<usize>)>,
}

/// Selections that are done together, with the part of the text that they are about.
struct Block {
    range: Range<usize>,
    members: Vec<usize>,
}

/// `reach` tells what a selection is about. Two of them belong together if there are at most `gap` bytes between.
fn blocks(selections: &[Range<usize>], reach: impl Fn(&Range<usize>) -> Range<usize>, gap: usize) -> Vec<Block> {
    let mut all: Vec<(Range<usize>, usize)> = selections.iter().map(reach).zip(0..).collect();
    all.sort_by_key(|(range, _)| (range.start, range.end));
    let mut blocks: Vec<Block> = Vec::new();
    for (range, member) in all {
        match blocks.last_mut().filter(|block| range.start <= block.range.end + gap) {
            Some(block) => {
                block.range.end = block.range.end.max(range.end);
                block.members.push(member);
            }
            None => blocks.push(Block { range, members: vec![member] }),
        }
    }
    blocks
}

/// Does the same in each block. `None` if there is no change at all.
fn in_blocks(
    text: &str,
    selections: &[Range<usize>],
    blocks: &[Block],
    change: impl Fn(&Block) -> Option<(Edit, Vec<Range<usize>>)>,
) -> Option<Change> {
    let part = |block: &Block| {
        let (edit, selected) = change(block)?;
        Some(Part { edit, selected: block.members.iter().copied().zip(selected).collect() })
    };
    together(text, selections, blocks.iter().filter_map(part).collect())
}

/// Does something at each selection by itself. What would be the same at several of them is only done once, as for two
/// carets in one line.
pub(crate) fn at_each(
    text: &str,
    selections: &[Range<usize>],
    change: impl Fn(Range<usize>) -> Option<(Edit, Range<usize>)>,
) -> Option<Change> {
    let mut parts: Vec<Part> = Vec::new();
    // What is selected at the end of a line is repeated in this line, and not behind the copy that a caret makes of it.
    let mut members: Vec<(usize, &Range<usize>)> = selections.iter().enumerate().collect();
    members.sort_by_key(|(_, selection)| selection.is_empty());
    for (member, selection) in members {
        let Some((edit, selected)) = change(selection.clone()) else { continue };
        match parts.iter_mut().find(|part| part.edit == edit) {
            Some(part) => part.selected.push((member, selected)),
            None => parts.push(Part { edit, selected: vec![(member, selected)] }),
        }
    }
    together(text, selections, parts)
}

/// Changes the parts of the text that the selections are about, each as a whole. `change` also returns what is selected
/// after it.
pub fn change_parts(
    text: &str,
    selections: &[Range<usize>],
    reach: impl Fn(&Range<usize>) -> Range<usize>,
    change: impl Fn(Range<usize>) -> Option<(Edit, Range<usize>)>,
) -> Option<Change> {
    in_blocks(text, selections, &blocks(selections, reach, 0), |block| {
        let (edit, selected) = change(block.range.clone())?;
        Some((edit, vec![selected; block.members.len()]))
    })
}

/// Makes one edit of all of them, so that one Undo takes everything back. Selections without a change stay with the text
/// around them.
fn together(text: &str, selections: &[Range<usize>], mut parts: Vec<Part>) -> Option<Change> {
    parts.sort_by_key(|part| (part.edit.range.start, part.edit.range.end));
    let start = parts.first()?.edit.range.start;
    let (mut merged, mut at) = (String::new(), start);
    let mut places = vec![None; selections.len()];
    let mut done: Vec<(Range<usize>, usize)> = Vec::new();
    for Part { edit, selected } in parts {
        // Of two that overlap, only one can be done.
        if edit.range.start < at {
            continue;
        }
        merged.push_str(&text[at..edit.range.start]);
        let moved = start + merged.len();
        merged.push_str(&edit.text);
        at = edit.range.end;
        for (member, place) in selected {
            // A caret can also go to a line before the edit, so the order of these two counts.
            let shift = |offset: usize| offset + moved - edit.range.start;
            places[member] = Some(shift(place.start)..shift(place.end));
        }
        done.push((edit.range, start + merged.len()));
    }
    let follow = |offset: usize| match done.iter().rfind(|(range, _)| range.start < offset) {
        Some((range, end)) => end + offset.saturating_sub(range.end),
        None => offset,
    };
    let places = places.into_iter().zip(selections);
    let places = places.map(|(place, before)| place.unwrap_or_else(|| follow(before.start)..follow(before.end)));
    Some((Edit { range: start..at, text: merged }, places.collect()))
}

/// The lines that the selection touches, without the last line break.
pub(crate) fn touched_lines(text: &str, selection: Range<usize>) -> Range<usize> {
    let start = text[..selection.start].rfind('\n').map_or(0, |n| n + 1);
    // A selection that ends at the start of a line does not include this line.
    let whole_lines = !selection.is_empty() && text[..selection.end].ends_with('\n');
    let last = if whole_lines { selection.end - 1 } else { selection.end };
    let end = text[last..].find('\n').map_or(text.len(), |n| last + n);
    start..end
}

fn lines_in<'a>(text: &'a str) -> impl Fn(&Range<usize>) -> Range<usize> + use<'a> {
    |selection| touched_lines(text, selection.clone())
}

/// Repeats what is selected, or the line at the caret.
pub fn duplicate(text: &str, selections: &[Range<usize>]) -> Option<Change> {
    at_each(text, selections, |selection| {
        if selection.is_empty() {
            let lines = touched_lines(text, selection.clone());
            let copy = format!("\n{}", &text[lines.clone()]);
            let caret = selection.start + copy.len();
            return Some((Edit { range: lines.end..lines.end, text: copy }, caret..caret));
        }
        let copy = text[selection.clone()].to_owned();
        let copied = selection.end..selection.end + copy.len();
        Some((Edit { range: selection.end..selection.end, text: copy }, copied))
    })
}

/// Takes the lines away. The caret goes to the same column of the next one.
pub fn delete_lines(text: &str, selections: &[Range<usize>]) -> Option<Change> {
    in_blocks(text, selections, &blocks(selections, lines_in(text), 1), |Block { range: lines, members }| {
        // The first selection is the one that the editor follows.
        let from = selections[*members.iter().min()?].start;
        let column = text[touched_lines(text, from..from).start..from].chars().count();
        let (range, next) = if lines.end < text.len() {
            (lines.start..lines.end + 1, lines.end + 1)
        } else {
            // The last line takes the line break before it along.
            let start = lines.start.saturating_sub(1);
            (start..lines.end, text[..start].rfind('\n').map_or(0, |n| n + 1))
        };
        let line = text[next..].split('\n').next().unwrap_or_default();
        let inside = line.char_indices().nth(column).map_or(line.len(), |(offset, _)| offset);
        let start = if next > range.start { range.start } else { next };
        // Without another line there is nothing left to stand on.
        let caret = if range.start == 0 && range.end == text.len() { 0 } else { start + inside };
        Some((Edit { range, text: String::new() }, vec![caret..caret; members.len()]))
    })
}

/// Changes places with the line above or below. `None` if there is none.
pub fn move_lines(text: &str, selections: &[Range<usize>], down: bool) -> Option<Change> {
    in_blocks(text, selections, &blocks(selections, lines_in(text), 1), |Block { range: lines, members }| {
        let own = &text[lines.clone()];
        let members = members.iter().map(|&member| selections[member].clone());
        if down {
            let start = (lines.end < text.len()).then_some(lines.end + 1)?;
            let other = text[start..].split('\n').next().unwrap_or_default();
            let by = other.len() + 1;
            let edit = Edit { range: lines.start..start + other.len(), text: format!("{other}\n{own}") };
            // The end of the text has no line break that a selection could reach behind.
            let most = edit.range.end;
            return Some((edit, members.map(|own| own.start + by..(own.end + by).min(most)).collect()));
        }
        let end = lines.start.checked_sub(1)?;
        let start = text[..end].rfind('\n').map_or(0, |n| n + 1);
        let other = &text[start..end];
        let by = other.len() + 1;
        let edit = Edit { range: start..lines.end, text: format!("{own}\n{other}") };
        Some((edit, members.map(|own| own.start - by..own.end - by).collect()))
    })
}

/// Whether this line is not for the server, but tells the client where a statement ends. It only
/// counts on a line of its own.
fn is_for_client(line: &str, dialect: Dialect) -> bool {
    let word = line.split_whitespace().next().unwrap_or("").trim_end_matches(';');
    match dialect {
        Dialect::Mysql => word.eq_ignore_ascii_case("DELIMITER"),
        Dialect::TSql => word.eq_ignore_ascii_case("GO"),
        _ => dialect.is_postgres_like() && word.starts_with('\\'),
    }
}

/// Puts the selected lines on one, or the line at the caret and the next one. `None` if they
/// have to stay apart, as after a comment.
pub fn join_lines(text: &str, selections: &[Range<usize>], dialect: Dialect) -> Option<Change> {
    let tokens = tokenize(text, dialect);
    let to_join = |selection: &Range<usize>| {
        let mut lines = touched_lines(text, selection.clone());
        if !text[lines.clone()].contains('\n') && lines.end < text.len() {
            let next = lines.end + 1;
            lines.end = text[next..].find('\n').map_or(text.len(), |n| next + n);
        }
        lines
    };
    change_parts(text, selections, to_join, |lines| join(text, lines, &tokens, dialect))
}

fn join(text: &str, lines: Range<usize>, tokens: &[Token], dialect: Dialect) -> Option<(Edit, Range<usize>)> {
    let mut joined = String::new();
    let mut caret = None;
    let mut before = None;
    for &token in tokens {
        let previous = before.replace(token);
        let (start, end) = (token.start.max(lines.start), token.end.min(lines.end));
        if start >= end {
            continue;
        }
        let part = &text[start..end];
        let ends_comment = previous
            .is_some_and(|previous| previous.kind == TokenKind::Comment && !text[previous.range()].starts_with("/*"));
        let is_break = token.kind == TokenKind::Whitespace && part.contains('\n') && !ends_comment;
        let is_beside_client_line = || {
            let before = text[..start].rfind('\n').map_or(0, |n| n + 1);
            let after = text[end..].find('\n').map_or(text.len(), |n| end + n);
            is_for_client(&text[before..start], dialect) || is_for_client(&text[end..after], dialect)
        };
        if is_break && !is_beside_client_line() {
            caret = Some(lines.start + joined.len());
            let needs_space = !joined.is_empty() && !joined.ends_with('(') && !text[end..].starts_with([')', ',', ';']);
            joined.push_str(if needs_space { " " } else { "" });
        } else {
            joined.push_str(part);
        }
    }
    let caret = caret?;
    Some((Edit { range: lines, text: joined }, caret..caret))
}

/// Makes the letters of the selections or of the words at the carets large, or small if they all
/// are large.
pub fn toggle_case(text: &str, selections: &[Range<usize>]) -> Option<Change> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let words = |selection: &Range<usize>| {
        if !selection.is_empty() {
            return selection.clone();
        }
        let before = text[..selection.start].trim_end_matches(is_word).len();
        let after = text[selection.start..].trim_start_matches(is_word).len();
        before..text.len() - after
    };
    let blocks = blocks(selections, words, 0);
    let is_small = blocks.iter().any(|block| text[block.range.clone()].contains(char::is_lowercase));
    let change = |part: &str| if is_small { part.to_uppercase() } else { part.to_lowercase() };
    in_blocks(text, selections, &blocks, |Block { range, members }| {
        // Some letters become two.
        let place = |offset: usize| range.start + change(&text[range.start..offset]).len();
        let selected = members.iter().map(|&member| place(selections[member].start)..place(selections[member].end));
        let selected = selected.collect();
        Some((Edit { range: range.clone(), text: change(&text[range.clone()]) }, selected))
    })
}

/// Puts the selected lines in the order of the alphabet, or that of the last line first. `None` if
/// there is only one.
pub fn sort_lines(text: &str, selections: &[Range<usize>]) -> Option<Change> {
    reorder(text, selections, |lines| lines.sort_by_cached_key(|line| (line.trim().to_lowercase(), line.to_string())))
}

pub fn reverse_lines(text: &str, selections: &[Range<usize>]) -> Option<Change> {
    reorder(text, selections, |lines| lines.reverse())
}

fn reorder(text: &str, selections: &[Range<usize>], order: impl Fn(&mut Vec<&str>)) -> Option<Change> {
    change_parts(text, selections, lines_in(text), |mut range| {
        range.end = range.start + text[range.clone()].trim_end_matches('\r').len();
        // Pasted text can have the line breaks of Windows.
        let line_break = if text[range.clone()].contains("\r\n") { "\r\n" } else { "\n" };
        let mut lines: Vec<&str> = text[range.clone()].split('\n').map(|line| line.trim_end_matches('\r')).collect();
        let last = lines.len().checked_sub(1).filter(|last| *last > 0)?;
        // The commas of a list stay between its lines, whichever line comes last.
        let is_list = lines[..last].iter().all(|line| line.ends_with(',')) && !lines[last].ends_with(',');
        if is_list {
            lines.iter_mut().for_each(|line| *line = line.strip_suffix(',').unwrap_or(line));
        }
        order(&mut lines);
        let sorted = lines.join(&format!("{}{line_break}", if is_list { "," } else { "" }));
        let selected = range.start..range.start + sorted.len();
        Some((Edit { range, text: sorted }, selected))
    })
}
