use std::ops::Range;

use crate::{
    Dialect, Edit, TokenKind,
    lines::{Change, at_each, change_parts, touched_lines},
    tokenize,
};

/// Puts a comment sign before the lines that the selections touch, or takes it away again when
/// all of them have it. Blank lines stay as they are. Without a selection the caret goes to the next line, ready for
/// the next press.
pub fn toggle_comment(text: &str, selections: &[Range<usize>], dialect: Dialect) -> Option<Change> {
    let sign = match dialect {
        Dialect::Redis => "#",
        Dialect::Mongo => "//",
        _ => "--",
    };
    let touched = |selection: &Range<usize>| touched_lines(text, selection.clone());
    let indent = |line: &str| line.len() - line.trim_start_matches([' ', '\t']).len();
    let is_used = |line: &&str| !line.trim().is_empty();
    let mut used =
        selections.iter().flat_map(|selection| text[touched(selection)].split('\n')).filter(is_used).peekable();
    let commented = used.peek().is_some() && used.all(|line| line[indent(line)..].starts_with(sign));
    let (edit, mut selected) = change_parts(text, selections, touched, |Range { start, end }| {
        let lines: Vec<&str> = text[start..end].split('\n').collect();
        let column = lines.iter().copied().filter(is_used).map(indent).min().unwrap_or(0);
        let change = |line: &&str| {
            if line.trim().is_empty() {
                return (*line).to_owned();
            }
            let (before, rest) = line.split_at(if commented { indent(line) } else { column });
            match rest.strip_prefix(sign).filter(|_| commented) {
                Some(rest) => format!("{before}{}", rest.strip_prefix(' ').unwrap_or(rest)),
                None => format!("{before}{sign} {rest}"),
            }
        };
        let changed = lines.iter().map(change).collect::<Vec<_>>().join("\n");
        let selected = start..start + changed.len();
        Some((Edit { range: start..end, text: changed }, selected))
    })?;
    let length = text.len() - edit.range.len() + edit.text.len();
    for (selected, _) in selected.iter_mut().zip(selections).filter(|(_, before)| before.is_empty()) {
        let next = (selected.end + 1).min(length);
        *selected = next..next;
    }
    Some((edit, selected))
}

/// Puts each selection between `/*` and `*/`, or takes these signs away from a comment that has
/// them. `None` where that is not possible.
pub fn toggle_block_comment(text: &str, selections: &[Range<usize>], dialect: Dialect) -> Option<Change> {
    if dialect == Dialect::Redis {
        return None;
    }
    let comments = tokenize(text, dialect).into_iter().filter(|token| token.kind == TokenKind::Comment);
    let comments: Vec<Range<usize>> = comments.map(|token| token.range()).collect();
    at_each(text, selections, |selection| toggle_block(text, selection, &comments, dialect))
}

fn toggle_block(
    text: &str,
    selection: Range<usize>,
    comments: &[Range<usize>],
    dialect: Dialect,
) -> Option<(Edit, Range<usize>)> {
    let is_around = |comment: &Range<usize>| comment.start <= selection.start && selection.end <= comment.end;
    let mut comments = comments.iter().cloned();
    if let Some(range) = comments.find(|range| is_around(range) && text[range.clone()].starts_with("/*")) {
        let inside = text[range.clone()].strip_prefix("/*")?.strip_suffix("*/")?;
        let left = inside.strip_prefix(' ').unwrap_or(inside);
        let removed = inside.len() - left.len() + 2;
        let left = left.strip_suffix(' ').unwrap_or(left);
        let place = |offset: usize| range.start + (offset - range.start).saturating_sub(removed).min(left.len());
        let selected = place(selection.start)..place(selection.end);
        return Some((Edit { range, text: left.to_owned() }, selected));
    }
    let inside = &text[selection.clone()];
    // Only these know a comment inside of another one. Signs in a text count as well, so with `'/*'` the
    // comment would go on to the end of the script.
    let is_nested =
        dialect.is_postgres_like() || matches!(dialect, Dialect::TSql | Dialect::DuckDb | Dialect::ClickHouse);
    let ends_with_part = if is_nested { is_balanced(inside) } else { !inside.contains("*/") };
    if !ends_with_part {
        return None;
    }
    let commented = format!("/* {inside} */");
    let selected = selection.start + 3..selection.start + 3 + inside.len();
    Some((Edit { range: selection, text: commented }, selected))
}

/// Whether every `/*` has a `*/` behind it.
fn is_balanced(text: &str) -> bool {
    let (mut rest, mut depth) = (text, 0_usize);
    while let Some(at) = rest.find(['/', '*']) {
        rest = &rest[at..];
        let step = if rest.starts_with("/*") {
            depth += 1;
            2
        } else if rest.starts_with("*/") {
            let Some(left) = depth.checked_sub(1) else { return false };
            depth = left;
            2
        } else {
            1
        };
        rest = &rest[step..];
    }
    depth == 0
}

/// The comment in the line above a statement, or before it in the same line, if it is short enough
/// to be a title.
pub fn title_before(text: &str, start: usize) -> Option<&str> {
    const LONGEST: usize = 60;
    let before = text[..start].trim_end_matches([' ', '\t']);
    let before = before.strip_suffix('\n').unwrap_or(before).trim_end();
    let line = before[before.rfind('\n').map_or(0, |end| end + 1)..].trim_start();
    let inside = match line.strip_prefix("/*") {
        Some(rest) => rest.strip_suffix("*/")?,
        None => ["--", "#", "//"].iter().find_map(|sign| line.strip_prefix(sign))?,
    };
    let title = inside.trim_matches(|letter: char| letter.is_whitespace() || "-=*#+".contains(letter));
    (!title.is_empty() && title.chars().count() <= LONGEST).then_some(title)
}
