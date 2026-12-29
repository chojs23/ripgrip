//! The structure and the rows as text for a model: short, as each character costs the user something.

use std::fmt::Write as _;

use ripgrip_db::{
    Catalog, Column, Engine, Flow, Plan, Result, Schema, Sink, Table, TableKind, Value, ValueKind, export::as_json,
};
use serde_json::json;

/// Claude Code puts longer answers into a file, which the model then reads in parts.
pub(crate) const MOST_TEXT: usize = 40_000;
const MOST_CELL: usize = 2_000;
const MOST_TABLES: usize = 300;

/// Turns rows into JSON as they come, and stops the server when there is enough.
pub(crate) struct Rows {
    most: usize,
    columns: Vec<Column>,
    rows: Vec<String>,
    length: usize,
    more: Option<&'static str>,
}

impl Rows {
    pub fn new(most: usize) -> Self {
        Self { most, columns: Vec::new(), rows: Vec::new(), length: 0, more: None }
    }

    pub fn into_text(self) -> String {
        let names: Vec<_> = self.columns.iter().map(|column| &column.name).collect();
        let mut text = format!("{{\"columns\":{},\"rows\":[", json!(names));
        for (index, row) in self.rows.iter().enumerate() {
            text.push_str(if index == 0 { "\n" } else { ",\n" });
            text.push_str(row);
        }
        let _ = write!(text, "\n],\"has_more\":{}", self.more.is_some());
        if let Some(more) = self.more {
            let _ = write!(text, ",\"note\":{}", json!(more));
        }
        text.push('}');
        text
    }
}

impl Sink for Rows {
    fn begin(&mut self, columns: Vec<Column>) -> Result<()> {
        // No statement that only reads has a second result.
        if self.columns.is_empty() {
            self.columns = columns;
        }
        Ok(())
    }

    fn row(&mut self, row: Vec<Value>) -> Result<Flow> {
        if self.rows.len() >= self.most {
            self.more = Some("There are more rows than were asked for.");
            return Ok(Flow::Stop);
        }
        // So that one row always fits.
        let most = MOST_CELL.min(MOST_TEXT / row.len().max(1));
        let kinds = self.columns.iter().map(|column| column.kind).chain(std::iter::repeat(ValueKind::Other));
        let cells: Vec<_> = row.iter().zip(kinds).map(|(value, kind)| cell(kind, value, most)).collect();
        let row = format!("[{}]", cells.join(","));
        if !self.rows.is_empty() && self.length + row.len() > MOST_TEXT {
            self.more = Some("The answer would be too long. Select fewer columns, or parts of long texts.");
            return Ok(Flow::Stop);
        }
        self.length += row.len();
        self.rows.push(row);
        Ok(Flow::Continue)
    }
}

fn cell(kind: ValueKind, value: &Value, most: usize) -> String {
    let length = match value {
        Value::Null => 0,
        Value::Number(text) | Value::Text(text) | Value::Document(text) => text.len(),
        Value::Bytes(bytes) => bytes.len() * 2,
    };
    if length <= most {
        return as_json(kind, value);
    }
    let start = match value {
        Value::Bytes(bytes) => Value::Bytes(bytes[..most / 2].to_vec()).display().unwrap_or_default(),
        _ => cut(&value.display().unwrap_or_default(), most).to_owned(),
    };
    json!(format!("{start}… (cut, {length} characters)")).to_string()
}

/// The start of a text, without half a character at the end.
pub(crate) fn cut(text: &str, most: usize) -> &str {
    &text[..text.floor_char_boundary(most)]
}

pub(crate) fn tables(catalog: &Catalog, engine: Engine, schema: Option<&str>, search: Option<&str>) -> String {
    if engine == Engine::Redis {
        let counts: Vec<_> =
            catalog.key_counts.iter().map(|(name, count)| format!("database {name}: {count} keys")).collect();
        return format!(
            "Redis has keys and no tables. Look for them with SCAN, as in `SCAN 0 MATCH user:* COUNT 100`.\n{}",
            counts.join("\n")
        );
    }
    let search = search.unwrap_or_default().to_lowercase();
    let is_wanted = |table: &Table| {
        let comment = table.comment.as_deref().unwrap_or_default();
        table.name.to_lowercase().contains(&search) || comment.to_lowercase().contains(&search)
    };
    let schemas =
        catalog.schemas.iter().filter(|found| schema.is_none_or(|name| found.name.eq_ignore_ascii_case(name)));
    let found: Vec<(&Schema, &Table)> = schemas
        .flat_map(|schema| schema.tables.iter().filter(|table| is_wanted(table)).map(move |table| (schema, table)))
        .collect();
    let mut text = String::new();
    for (schema, table) in found.iter().take(MOST_TABLES) {
        let _ = write!(text, "{}{}", full_name(schema, table), kind(table));
        if let Some(comment) = &table.comment {
            let _ = write!(text, " -- {}", line(comment));
        }
        text.push('\n');
    }
    if found.is_empty() {
        text.push_str("No tables found.\n");
    } else if found.len() > MOST_TABLES {
        let _ = writeln!(text, "… and {} more. Use `search` or `schema`.", found.len() - MOST_TABLES);
    }
    if let Some(name) = &catalog.default_schema {
        let _ = writeln!(text, "Default schema: {name}");
    }
    let others = catalog.databases.iter().skip(1).filter(|name| !catalog.server_databases.contains(*name));
    let others: Vec<_> = others.map(String::as_str).collect();
    if !others.is_empty() {
        let _ = writeln!(text, "Other databases on this server: {}", others.join(", "));
    }
    text
}

pub(crate) fn table(schema: &Schema, table: &Table) -> String {
    let mut text = format!("{}{}", full_name(schema, table), kind(table));
    if let Some(comment) = &table.comment {
        let _ = write!(text, " -- {}", line(comment));
    }
    for column in &table.columns {
        let _ = write!(text, "\n  {} {}", column.name, column.type_name);
        if column.primary_key {
            text.push_str(", primary key");
        } else if column.not_null {
            text.push_str(", not null");
        }
        if column.identity {
            text.push_str(", numbered by the database");
        }
        if column.generated {
            text.push_str(", calculated by the database");
        }
        if let Some(default) = &column.default {
            let _ = write!(text, ", default {}", line(default));
        }
        if let Some(comment) = &column.comment {
            let _ = write!(text, " -- {}", line(comment));
        }
    }
    for index in &table.indexes {
        let unique = if index.unique { "unique index" } else { "index" };
        let partial = if index.partial { ", only for a part of the rows or texts" } else { "" };
        let _ = write!(text, "\n  {unique} {} ({}){partial}", index.name, index.columns.join(", "));
    }
    for key in &table.foreign_keys {
        let (own, target) = (key.columns.join(", "), key.target_columns.join(", "));
        let _ = write!(text, "\n  foreign key ({own}) -> {}.{} ({target})", key.target_schema, key.target_table);
    }
    text
}

/// The steps, each below the one that gets its rows. What a server writes itself can be many times as long.
pub(crate) fn plan(plan: &Plan) -> String {
    let mut text = String::new();
    for step in &plan.steps {
        let _ = write!(text, "{}{}", "  ".repeat(step.depth), step.operation);
        if !step.details.is_empty() {
            let _ = write!(text, ": {}", line(&step.details));
        }
        if let Some(rows) = step.rows {
            let _ = write!(text, " [rows {rows}]");
        }
        if let Some(cost) = step.cost {
            let _ = write!(text, " [cost {cost}]");
        }
        text.push('\n');
    }
    if text.is_empty() { plan.text.clone() } else { text }
}

fn full_name(schema: &Schema, table: &Table) -> String {
    if schema.name.is_empty() { table.name.clone() } else { format!("{}.{}", schema.name, table.name) }
}

fn kind(table: &Table) -> &'static str {
    match table.kind {
        TableKind::Table => "",
        TableKind::View => " (view)",
        TableKind::MaterializedView => " (materialized view)",
        TableKind::ForeignTable => " (foreign table)",
    }
}

/// Comments can have several lines and any length.
fn line(text: &str) -> String {
    cut(&text.split_whitespace().collect::<Vec<_>>().join(" "), 300).to_owned()
}
