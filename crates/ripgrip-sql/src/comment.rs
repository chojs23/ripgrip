use std::ops::Range;

use crate::{Dialect, Edit, TokenKind, lines::Change, lines::touched_lines, tokenize};

/// Puts a comment sign before the lines that the selection touches, or takes it away again when
/// all of them have it. Blank lines stay as they are.
pub fn toggle_comment(text: &str, selection: Range<usize>, dialect: Dialect) -> Edit {
    let sign = match dialect {
        Dialect::Redis => "#",
        Dialect::Mongo => "//",
        _ => "--",
    };
    let Range { start, end } = touched_lines(text, selection);
    let lines: Vec<&str> = text[start..end].split('\n').collect();

    let used = || lines.iter().filter(|line| !line.trim().is_empty());
    let indent = |line: &str| line.len() - line.trim_start_matches([' ', '\t']).len();
    let commented = used().next().is_some() && used().all(|line| line[indent(line)..].starts_with(sign));
    let column = used().map(|line| indent(line)).min().unwrap_or(0);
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
    Edit { range: start..end, text: lines.iter().map(change).collect::<Vec<_>>().join("\n") }
}

/// Puts the selection between `/*` and `*/`, or takes these signs away from a comment that has
/// them. `None` where that is not possible.
pub fn toggle_block_comment(text: &str, selection: Range<usize>, dialect: Dialect) -> Option<Change> {
    if dialect == Dialect::Redis {
        return None;
    }
    let is_around = |comment: &Range<usize>| comment.start <= selection.start && selection.end <= comment.end;
    let mut comments = tokenize(text, dialect).into_iter().filter(|token| token.kind == TokenKind::Comment);
    let comment = comments.find(|token| is_around(&token.range()) && text[token.range()].starts_with("/*"));
    if let Some(range) = comment.map(|token| token.range()) {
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
    let is_nested = dialect.is_postgres_like() || dialect == Dialect::TSql;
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
