//! Changes whole lines, and other things that people do to a text without looking at the SQL.

use std::ops::Range;

use crate::{Dialect, Edit, TokenKind, tokenize};

/// An edit, and what is selected after it.
pub type Change = (Edit, Range<usize>);

/// The lines that the selection touches, without the last line break.
pub(crate) fn touched_lines(text: &str, selection: Range<usize>) -> Range<usize> {
    let start = text[..selection.start].rfind('\n').map_or(0, |n| n + 1);
    // A selection that ends at the start of a line does not include this line.
    let whole_lines = !selection.is_empty() && text[..selection.end].ends_with('\n');
    let last = if whole_lines { selection.end - 1 } else { selection.end };
    let end = text[last..].find('\n').map_or(text.len(), |n| last + n);
    start..end
}

/// Repeats what is selected, or the line at the caret.
pub fn duplicate(text: &str, selection: Range<usize>) -> Change {
    if selection.is_empty() {
        let lines = touched_lines(text, selection.clone());
        let copy = format!("\n{}", &text[lines.clone()]);
        let caret = selection.start + copy.len();
        return (Edit { range: lines.end..lines.end, text: copy }, caret..caret);
    }
    let copy = text[selection.clone()].to_owned();
    let copied = selection.end..selection.end + copy.len();
    (Edit { range: selection.end..selection.end, text: copy }, copied)
}

/// Takes the lines away. The caret goes to the same column of the next one.
pub fn delete_lines(text: &str, selection: Range<usize>) -> Change {
    let lines = touched_lines(text, selection.clone());
    let column = text[lines.start..selection.start].chars().count();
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
    (Edit { range, text: String::new() }, caret..caret)
}

/// Changes places with the line above or below. `None` if there is none.
pub fn move_lines(text: &str, selection: Range<usize>, down: bool) -> Option<Change> {
    let lines = touched_lines(text, selection.clone());
    let own = &text[lines.clone()];
    if down {
        let start = (lines.end < text.len()).then_some(lines.end + 1)?;
        let other = text[start..].split('\n').next().unwrap_or_default();
        let by = other.len() + 1;
        let edit = Edit { range: lines.start..start + other.len(), text: format!("{other}\n{own}") };
        // The end of the text has no line break that a selection could reach behind.
        let most = edit.range.end;
        return Some((edit, selection.start + by..(selection.end + by).min(most)));
    }
    let end = lines.start.checked_sub(1)?;
    let start = text[..end].rfind('\n').map_or(0, |n| n + 1);
    let other = &text[start..end];
    let by = other.len() + 1;
    let edit = Edit { range: start..lines.end, text: format!("{own}\n{other}") };
    Some((edit, selection.start - by..selection.end - by))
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
pub fn join_lines(text: &str, selection: Range<usize>, dialect: Dialect) -> Option<Change> {
    let mut lines = touched_lines(text, selection.clone());
    if !text[lines.clone()].contains('\n') {
        let next = (lines.end < text.len()).then_some(lines.end + 1)?;
        lines.end = text[next..].find('\n').map_or(text.len(), |n| next + n);
    }
    let mut joined = String::new();
    let mut caret = None;
    let mut before = None;
    for token in tokenize(text, dialect) {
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

/// Makes the letters of the selection or of the word at the caret large, or small if they all
/// are large.
pub fn toggle_case(text: &str, selection: Range<usize>) -> Change {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let range = if selection.is_empty() {
        let before = text[..selection.start].trim_end_matches(is_word).len();
        let after = text[selection.start..].trim_start_matches(is_word).len();
        before..text.len() - after
    } else {
        selection.clone()
    };
    let word = &text[range.clone()];
    let changed = if word.chars().any(char::is_lowercase) { word.to_uppercase() } else { word.to_lowercase() };
    let selected = if selection.is_empty() {
        let caret = selection.start.min(range.start + changed.len());
        caret..caret
    } else {
        range.start..range.start + changed.len()
    };
    (Edit { range, text: changed }, selected)
}

/// Puts the selected lines in the order of the alphabet, or that of the last line first. `None` if
/// there is only one.
pub fn sort_lines(text: &str, selection: Range<usize>) -> Option<Change> {
    reorder(text, selection, |lines| lines.sort_by_cached_key(|line| (line.trim().to_lowercase(), line.to_string())))
}

pub fn reverse_lines(text: &str, selection: Range<usize>) -> Option<Change> {
    reorder(text, selection, |lines| lines.reverse())
}

fn reorder(text: &str, selection: Range<usize>, order: impl FnOnce(&mut Vec<&str>)) -> Option<Change> {
    let mut range = touched_lines(text, selection);
    range.end = range.start + text[range.clone()].trim_end_matches('\r').len();
    // Pasted text can have the line breaks of Windows.
    let line_break = if text[range.clone()].contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<&str> = text[range.clone()].split('\n').map(|line| line.trim_end_matches('\r')).collect();
    let last = lines.len().checked_sub(1).filter(|last| *last > 0)?;
    // The commas of a list stay between its lines, whichever line comes last.
    let is_list = lines[..last].iter().all(|line| line.ends_with(',')) && !lines[last].ends_with(',');
    if is_list {
        lines.iter_mut().for_each(|line| *line = line.trim_end_matches(','));
    }
    order(&mut lines);
    let sorted = lines.join(&format!("{}{line_break}", if is_list { "," } else { "" }));
    let selected = range.start..range.start + sorted.len();
    Some((Edit { range, text: sorted }, selected))
}
