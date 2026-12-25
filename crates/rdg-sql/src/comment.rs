use std::ops::Range;

use crate::{Dialect, Edit};

/// Puts a comment sign before the lines that the selection touches, or takes it away again when
/// all of them have it. Blank lines stay as they are.
pub fn toggle_comment(text: &str, selection: Range<usize>, dialect: Dialect) -> Edit {
    let sign = if dialect == Dialect::Redis { "#" } else { "--" };
    let start = text[..selection.start].rfind('\n').map_or(0, |n| n + 1);
    // A selection that ends at the start of a line does not include this line.
    let whole_lines = !selection.is_empty() && text[..selection.end].ends_with('\n');
    let last = if whole_lines { selection.end - 1 } else { selection.end };
    let end = text[last..].find('\n').map_or(text.len(), |n| last + n);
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
