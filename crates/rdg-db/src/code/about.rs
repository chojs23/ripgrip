//! Describes what a name stands for, in Markdown.

use crate::Table;

/// More columns than this do not fit next to the text.
const COLUMNS: usize = 24;

/// In one paragraph, for a place with little room.
pub(crate) fn table_in_short(table: &Table) -> String {
    let mut text = table.comment.as_deref().filter(|text| !text.is_empty()).map(comment).unwrap_or_default();
    if !text.is_empty() {
        text.push_str(" · ");
    }
    let columns = table.columns.iter().take(COLUMNS);
    let columns = columns.map(|column| format!("**{}** {}", escaped(&column.name), escaped(&column.type_name)));
    text.push_str(&columns.collect::<Vec<_>>().join(", "));
    if table.columns.len() > COLUMNS {
        text.push_str(", …");
    }
    text
}

pub(crate) fn comment(comment: &str) -> String {
    escaped(&comment.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Names and comments can contain what means something in Markdown.
fn escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for letter in text.chars() {
        if letter.is_ascii_punctuation() {
            escaped.push('\\');
        }
        escaped.push(letter);
    }
    escaped
}
