//! Describes what a name stands for, in Markdown.

use std::fmt::Write as _;

use ripgrip_sql::{
    Function,
    routine::{Variable, VariableKind},
};

use super::names::Field;
use crate::{ColumnInfo, Routine, Schema, Table, TableKind};

/// More columns than this do not fit next to the text.
const COLUMNS: usize = 24;

pub(crate) fn table(schema: &Schema, table: &Table) -> String {
    let kind = match table.kind {
        TableKind::Table => "Table",
        TableKind::View => "View",
        TableKind::MaterializedView => "Materialized view",
        TableKind::ForeignTable => "Foreign table",
    };
    let columns = table.columns.iter().map(|column| (column.name.as_str(), facts(table, column)));
    let title = format!("{kind} **{}** in {}", escaped(&table.name), escaped(&schema.name));
    titled(&title, table.comment.as_deref(), &listed(columns, table.columns.len()))
}

pub(crate) fn column(table: &Table, column: &ColumnInfo) -> String {
    let title = format!("Column **{}** of {}", escaped(&column.name), escaped(&table.name));
    titled(&title, column.comment.as_deref(), &facts(table, column))
}

/// The columns of a query, by the name that others use for it.
pub(crate) fn result(name: &str, fields: &[Field]) -> String {
    let columns = fields.iter().map(|field| {
        let type_name = field.info.map_or(String::new(), |info| info.type_name.clone());
        (field.name.as_deref().unwrap_or("?"), type_name)
    });
    titled(&format!("Columns of **{}**", escaped(name)), None, &listed(columns, fields.len()))
}

/// A name for the value of an expression.
pub(crate) fn named(name: &str, value: &str, info: Option<&ColumnInfo>) -> String {
    let title = format!("**{}** stands for", escaped(name));
    titled(&title, None, &info.map_or(value.to_owned(), |info| format!("{value}  {}", info.type_name)))
}

pub(crate) fn variable(variable: &Variable) -> String {
    let kind = match variable.kind {
        VariableKind::Parameter => "Parameter",
        VariableKind::Output => "Output",
        VariableKind::Cursor => "Cursor",
        VariableKind::Condition => "Condition",
        VariableKind::Local | VariableKind::Loop | VariableKind::Given => "Variable",
        VariableKind::Label => "Label",
    };
    let title = format!("{kind} **{}**", escaped(&variable.name));
    let has_type = !variable.type_name.is_empty() && variable.kind != VariableKind::Cursor;
    if has_type { titled(&title, None, &variable.type_name) } else { title }
}

pub(crate) fn function(function: &Function) -> String {
    code(&format!("{}({})", function.name, function.arguments))
}

pub(crate) fn routine(schema: &Schema, routine: &Routine) -> String {
    code(&format!("{}.{}({})", schema.name, routine.name, routine.arguments))
}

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

fn titled(title: &str, comment: Option<&str>, details: &str) -> String {
    let comment = comment.filter(|comment| !comment.is_empty()).map(|text| format!("{}\n\n", self::comment(text)));
    format!("{title}\n\n{}{}", comment.unwrap_or_default(), code(details))
}

fn code(text: &str) -> String {
    // A default can contain what ends such a block.
    format!("```text\n{}\n```", text.replace("```", "` ` `"))
}

fn listed<'a>(columns: impl Iterator<Item = (&'a str, String)>, count: usize) -> String {
    let columns: Vec<_> = columns.take(COLUMNS).collect();
    let width = columns.iter().map(|(name, _)| name.chars().count()).max().unwrap_or(0);
    let line = |(name, facts): &(&str, String)| format!("{name:width$}  {facts}").trim_end().to_owned();
    let mut lines: Vec<_> = columns.iter().map(line).collect();
    if count > COLUMNS {
        lines.push(format!("… and {} more", count - COLUMNS));
    }
    lines.join("\n")
}

/// The type of a column and what else decides which values it takes.
fn facts(table: &Table, column: &ColumnInfo) -> String {
    let mut facts = column.type_name.clone();
    if column.primary_key {
        facts.push_str(", primary key");
    } else if column.not_null {
        facts.push_str(", not null");
    }
    if column.generated {
        facts.push_str(", generated");
    } else if column.identity {
        facts.push_str(", numbered");
    } else if let Some(default) = &column.default {
        let _ = write!(facts, ", default {default}");
    }
    for key in &table.foreign_keys {
        let Some(position) = key.columns.iter().position(|own| own.eq_ignore_ascii_case(&column.name)) else {
            continue;
        };
        let _ = write!(facts, " → {}", key.target_table);
        if let Some(target) = key.target_columns.get(position) {
            let _ = write!(facts, ".{target}");
        }
    }
    facts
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
