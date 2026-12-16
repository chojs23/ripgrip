//! Execution plans. Each engine describes a plan in its own way. Here they all become
//! the same list of steps.

use std::collections::HashMap;

use serde_json::{Map, Value as Json};

use crate::{DbError, Result, ResultSet, Value};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    /// Each step is followed by the steps that deliver its rows, one level deeper.
    pub steps: Vec<Step>,
    /// The plan as the server wrote it.
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Step {
    pub depth: usize,
    pub operation: String,
    pub details: String,
    /// Estimated rows each time the step runs.
    pub rows: Option<f64>,
    /// Estimated cost, with that of the steps below it. The unit differs per engine.
    pub cost: Option<f64>,
    pub actual: Option<Actual>,
}

/// What was measured while the statement ran.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Actual {
    /// Average rows each time the step ran.
    pub rows: f64,
    pub loops: f64,
    /// For all loops together, with the steps below it.
    pub milliseconds: f64,
}

impl Plan {
    /// The share of the whole work that each step needs by itself, from 0 to 1. It is
    /// based on the measured time or else on the estimated cost.
    pub fn shares(&self) -> Vec<f64> {
        let measured = self.steps.iter().any(|step| step.actual.is_some());
        let mut total = vec![0.; self.steps.len()];
        let mut own = vec![0.; self.steps.len()];
        // From the last step up, so that the steps below one are always done before it.
        for (index, step) in self.steps.iter().enumerate().rev() {
            let below = self.steps[index + 1..].iter().take_while(|other| other.depth > step.depth);
            let below = below.enumerate().filter(|(_, other)| other.depth == step.depth + 1);
            let below: f64 = below.map(|(offset, _)| total[index + 1 + offset]).sum();
            let value = if measured { step.actual.map(|actual| actual.milliseconds) } else { step.cost };
            // MySQL does not know the cost of every step.
            total[index] = value.unwrap_or(below);
            own[index] = (total[index] - below).max(0.);
        }
        let sum: f64 = own.iter().sum();
        own.iter().map(|own| if sum > 0. { own / sum } else { 0. }).collect()
    }
}

// ----------------------------------------------------------------------------
// PostgreSQL: one JSON document
// ----------------------------------------------------------------------------

pub(crate) fn postgres(text: String) -> Result<Plan> {
    let parsed: Json = serde_json::from_str(&text).map_err(|e| DbError::query(format!("Unknown plan format: {e}")))?;
    let mut steps = Vec::new();
    if let Some(root) = parsed.get(0).and_then(|plan| plan.get("Plan")).and_then(Json::as_object) {
        postgres_step(root, 0, &mut steps);
    }
    Ok(Plan { steps, text })
}

fn postgres_step(node: &Map<String, Json>, depth: usize, steps: &mut Vec<Step>) {
    let text = |key: &str| node.get(key).and_then(Json::as_str);
    let number = |key: &str| node.get(key).and_then(Json::as_f64);

    let kind = text("Node Type").unwrap_or("?");
    let mut operation = match (kind, text("Strategy"), text("Join Type")) {
        ("ModifyTable", ..) => text("Operation").unwrap_or(kind).to_owned(),
        ("Aggregate", Some("Hashed"), _) => "Hash Aggregate".to_owned(),
        ("Aggregate", Some("Sorted"), _) => "Group Aggregate".to_owned(),
        (_, _, Some(join)) if join != "Inner" => format!("{} {join} Join", kind.trim_end_matches(" Join")),
        _ => kind.to_owned(),
    };
    if node.get("Parallel Aware").and_then(Json::as_bool) == Some(true) {
        operation.insert_str(0, "Parallel ");
    }

    let mut details = Vec::new();
    details.extend(text("Subplan Name").map(|name| format!("{name}:")));
    if let Some(relation) = ["Relation Name", "Function Name", "CTE Name"].into_iter().find_map(text) {
        let alias = text("Alias").filter(|alias| *alias != relation);
        details.push(format!("on {relation}{}", alias.map(|alias| format!(" {alias}")).unwrap_or_default()));
    }
    details.extend(text("Index Name").map(|index| format!("using {index}")));
    let conditions =
        ["Index Cond", "Recheck Cond", "Hash Cond", "Merge Cond", "Join Filter", "Filter", "Sort Key", "Group Key"];
    for key in conditions {
        let value = match node.get(key) {
            Some(Json::String(text)) => text.clone(),
            Some(Json::Array(parts)) => parts.iter().filter_map(Json::as_str).collect::<Vec<_>>().join(", "),
            _ => continue,
        };
        details.push(format!("{key}: {value}"));
    }

    let loops = number("Actual Loops").unwrap_or(0.);
    steps.push(Step {
        depth,
        operation,
        details: details.join("  "),
        rows: number("Plan Rows"),
        cost: number("Total Cost"),
        actual: number("Actual Rows").map(|rows| Actual {
            rows,
            loops,
            milliseconds: number("Actual Total Time").unwrap_or(0.) * loops,
        }),
    });
    for child in node.get("Plans").and_then(Json::as_array).into_iter().flatten().filter_map(Json::as_object) {
        postgres_step(child, depth + 1, steps);
    }
}

// ----------------------------------------------------------------------------
// MySQL: an indented text, or a table for statements it cannot show as a tree
// ----------------------------------------------------------------------------

/// Reads `FORMAT=TREE`. `None` if the server did not make one for this statement.
pub(crate) fn mysql_tree(text: String) -> Option<Plan> {
    let mut steps: Vec<Step> = Vec::new();
    for line in text.lines() {
        match line.split_once("-> ") {
            Some((indent, step)) if indent.trim().is_empty() => steps.push(mysql_step(indent.len() / 4, step)),
            // A condition can hold a string with a line break.
            _ => {
                if let Some(step) = steps.last_mut() {
                    step.details.push_str(line);
                }
            }
        }
    }
    let made = steps.first().is_some_and(|step| !step.operation.starts_with("<not executable"));
    made.then_some(Plan { steps, text })
}

fn mysql_step(depth: usize, line: &str) -> Step {
    let start = ["  (cost=", "  (actual time=", "  (never executed)"].iter().filter_map(|part| line.find(part)).min();
    let (name, numbers) = line.split_at(start.unwrap_or(line.len()));
    let (estimated, measured) = numbers.split_at(numbers.find("(actual time=").unwrap_or(numbers.len()));
    // The name of the step ends where it names its table or condition.
    let end = [": ", " on ", " ("].iter().filter_map(|part| name.find(part)).min().unwrap_or(name.len());
    let (operation, details) = name.split_at(end);
    let loops = mysql_number(measured, "loops=").unwrap_or(0.);
    Step {
        depth,
        operation: operation.to_owned(),
        details: details.trim_start_matches(':').trim().to_owned(),
        rows: mysql_number(estimated, "rows="),
        cost: mysql_number(estimated, "cost="),
        actual: mysql_number(measured, "rows=").map(|rows| Actual {
            rows,
            loops,
            milliseconds: mysql_number(measured, "time=").unwrap_or(0.) * loops,
        }),
    }
}

/// The number after `key`. Of a range like `0.1..2.5`, the first row and the last row,
/// it is the last one.
fn mysql_number(text: &str, key: &str) -> Option<f64> {
    let value = &text[text.find(key)? + key.len()..];
    let value = &value[..value.find([' ', ')']).unwrap_or(value.len())];
    value.rsplit("..").next()?.parse().ok()
}

/// Reads the classic table: one row for each table that the statement touches.
pub(crate) fn mysql_table(result: &ResultSet) -> Plan {
    let column = |name: &str| result.columns.iter().position(|column| column.name.eq_ignore_ascii_case(name));
    let [kind, table, access, key, rows, extra] = ["select_type", "table", "type", "key", "rows", "Extra"].map(column);
    let steps = result.rows.iter().map(|row| {
        let text = |column: Option<usize>| column.and_then(|column| row[column].display());
        let mut details = Vec::new();
        details.extend(text(table).map(|table| format!("on {table}")));
        details.extend(text(access).map(|access| format!("access: {access}")));
        details.extend(text(key).map(|key| format!("using {key}")));
        details.extend(text(extra).filter(|extra| !extra.is_empty()));
        Step {
            operation: text(kind).unwrap_or_default(),
            details: details.join("  "),
            rows: text(rows).and_then(|rows| rows.parse().ok()),
            ..Step::default()
        }
    });
    let steps: Vec<Step> = steps.collect();
    let lines = steps.iter().map(|step| format!("{}  {}", step.operation, step.details));
    Plan { text: lines.collect::<Vec<_>>().join("\n"), steps }
}

// ----------------------------------------------------------------------------
// SQLite: a table of steps, each with the number of its parent
// ----------------------------------------------------------------------------

pub(crate) fn sqlite(rows: &[Vec<Value>]) -> Plan {
    let mut depths: HashMap<String, usize> = HashMap::new();
    let mut plan = Plan::default();
    for row in rows {
        let text = |column: usize| row.get(column).and_then(Value::display).unwrap_or_default();
        let (id, parent, line) = (text(0), text(1), text(3));
        let depth = depths.get(&parent).map_or(0, |depth| depth + 1);
        depths.insert(id, depth);
        plan.text.push_str(&format!("{}{line}\n", "  ".repeat(depth)));
        let (operation, details) = match line.split_once(' ') {
            Some((operation @ ("SCAN" | "SEARCH" | "MATERIALIZE" | "CO-ROUTINE"), details)) => (operation, details),
            _ => (line.as_str(), ""),
        };
        plan.steps.push(Step { depth, operation: operation.into(), details: details.into(), ..Step::default() });
    }
    plan
}
