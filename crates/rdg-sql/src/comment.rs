use std::ops::Range;

use crate::{Dialect, Edit, lines::touched_lines};

/// Puts a comment sign before the lines that the selection touches, or takes it away again when
/// all of them have it. Blank lines stay as they are.
pub fn toggle_comment(text: &str, selection: Range<usize>, dialect: Dialect) -> Edit {
    let sign = if dialect == Dialect::Redis { "#" } else { "--" };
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
