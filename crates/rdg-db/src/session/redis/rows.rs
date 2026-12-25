//! Replies as tables.

use super::protocol::Reply;
use crate::{Column, Value, ValueKind};

pub fn column(name: &str, kind: ValueKind) -> Column {
    let type_name = match kind {
        ValueKind::Number => "number",
        ValueKind::Json => "json",
        _ => "string",
    };
    Column { name: name.to_owned(), type_name: type_name.to_owned(), kind, origin: None }
}

/// Lists and pairs become rows. What is in them gets a cell, as JSON if it has parts of its own.
pub fn table(reply: Reply) -> (Vec<Column>, Vec<Vec<Value>>) {
    let rows: Vec<Vec<Reply>> = match reply {
        Reply::Map(pairs) => {
            let rows = pairs.into_iter().map(|(field, value)| vec![field, value]).collect();
            return with_columns(&["field", "value"], rows);
        }
        Reply::Report(text) => text.lines().map(|line| vec![Reply::Status(line.to_owned())]).collect(),
        Reply::List(replies) => {
            // Such as the members of a sorted set with their scores.
            let first = replies.first().and_then(row_width);
            match first.filter(|_| replies.iter().all(|reply| row_width(reply) == first)) {
                Some(2) if replies.iter().all(has_score) => {
                    return with_columns(&["member", "score"], replies.into_iter().map(Reply::into_list).collect());
                }
                Some(width) => {
                    let names: Vec<String> = (1..=width).map(|number| format!("value {number}")).collect();
                    let names: Vec<&str> = names.iter().map(String::as_str).collect();
                    return with_columns(&names, replies.into_iter().map(Reply::into_list).collect());
                }
                None => replies.into_iter().map(|reply| vec![reply]).collect(),
            }
        }
        reply => vec![vec![reply]],
    };
    with_columns(&["value"], rows)
}

/// How many cells a reply fills as a row. `None` if it is better off as one cell.
fn row_width(reply: &Reply) -> Option<usize> {
    let Reply::List(cells) = reply else { return None };
    let is_flat = cells.iter().all(|cell| !matches!(cell, Reply::List(_) | Reply::Map(_)));
    Some(cells.len()).filter(|&width| is_flat && (1..=20).contains(&width))
}

fn has_score(row: &Reply) -> bool {
    matches!(row, Reply::List(cells) if matches!(cells.as_slice(), [Reply::Bytes(_), Reply::Number(_)]))
}

fn with_columns(names: &[&str], rows: Vec<Vec<Reply>>) -> (Vec<Column>, Vec<Vec<Value>>) {
    let kind = |index: usize| {
        let mut cells = rows.iter().filter_map(|row| row.get(index)).filter(|cell| **cell != Reply::Nil).peekable();
        cells.peek()?;
        let is_nested = |cell: &Reply| matches!(cell, Reply::List(_) | Reply::Map(_));
        Some(match cells.clone().all(|cell| matches!(cell, Reply::Number(_))) {
            true => ValueKind::Number,
            false if cells.any(is_nested) => ValueKind::Json,
            false => ValueKind::Text,
        })
    };
    let columns = names.iter().enumerate().map(|(at, name)| column(name, kind(at).unwrap_or(ValueKind::Text)));
    (columns.collect(), rows.into_iter().map(|row| row.into_iter().map(cell).collect()).collect())
}

pub fn cell(reply: Reply) -> Value {
    match reply {
        Reply::Nil => Value::Null,
        Reply::Number(text) => Value::Number(text),
        Reply::Bool(value) => Value::Text(value.to_string()),
        Reply::Status(text) | Reply::Report(text) => Value::Text(text),
        Reply::Bytes(bytes) => text(bytes),
        // Commands of a transaction fail on their own.
        Reply::Error(message) => Value::Text(format!("(error) {message}")),
        nested => Value::Text(json(nested).to_string()),
    }
}

/// Text if it is some, as Redis itself does not know.
pub fn text(bytes: Vec<u8>) -> Value {
    String::from_utf8(bytes).map_or_else(|error| Value::Bytes(error.into_bytes()), Value::Text)
}

pub fn json(reply: Reply) -> serde_json::Value {
    match reply {
        Reply::Number(text) => {
            let whole = text.parse::<i64>().map(serde_json::Value::from).ok();
            whole.or_else(|| Some(text.parse::<f64>().ok()?.into())).filter(|v| !v.is_null()).unwrap_or(text.into())
        }
        Reply::Bool(value) => value.into(),
        Reply::List(replies) => replies.into_iter().map(json).collect(),
        Reply::Map(pairs) => pairs.into_iter().map(|(key, value)| (key.into_text(), json(value))).collect(),
        reply => cell(reply).display().map_or(serde_json::Value::Null, serde_json::Value::from),
    }
}
