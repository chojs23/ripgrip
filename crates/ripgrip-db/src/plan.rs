//! Execution plans. Each engine describes a plan in its own way. Here they all become
//! the same list of steps.

use std::{collections::HashMap, fmt};

use quick_xml::{Reader, events::Event};
use serde::{
    Deserialize, Deserializer,
    de::{MapAccess, SeqAccess, Visitor},
};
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
    pub rows: Option<f64>,
    pub loops: Option<f64>,
    /// For all loops together, with the steps below it.
    pub milliseconds: f64,
}

impl Plan {
    /// The share of the whole work that each step needs by itself, from 0 to 1. It is
    /// based on the measured time or else on the estimated cost.
    pub fn shares(&self) -> Vec<f64> {
        // SQL Server only counts whole milliseconds, and a fast statement needs less.
        let measured = self.steps.iter().any(|step| step.actual.is_some_and(|actual| actual.milliseconds > 0.));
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
            rows: Some(rows),
            loops: Some(loops),
            milliseconds: number("Actual Total Time").unwrap_or(0.) * loops,
        }),
    });
    for child in node.get("Plans").and_then(Json::as_array).into_iter().flatten().filter_map(Json::as_object) {
        postgres_step(child, depth + 1, steps);
    }
}

// ----------------------------------------------------------------------------
// DuckDB: one JSON document, and another one with what was measured
// ----------------------------------------------------------------------------

pub(crate) fn duckdb(text: String, is_analyzed: bool) -> Result<Plan> {
    let parsed: Json = serde_json::from_str(&text).map_err(|e| DbError::query(format!("Unknown plan format: {e}")))?;
    let roots = if is_analyzed { &parsed["operator"] } else { &parsed };
    let mut steps = Vec::new();
    for root in roots.as_array().into_iter().flatten() {
        duckdb_step(root, 0, &mut steps);
    }
    Ok(Plan { steps, text })
}

/// Returns the milliseconds of the step with those below it. DuckDB only counts its own.
fn duckdb_step(node: &Json, depth: usize, steps: &mut Vec<Step>) -> f64 {
    let name = node["name"].as_str().or_else(|| node["type"].as_str()).unwrap_or("?").trim();
    let children = node["children"].as_array().into_iter().flatten();
    // These only collect what the plan itself has done.
    if matches!(name, "RESULT_COLLECTOR" | "EXECUTE" | "EXPLAIN_ANALYZE" | "QUERY_ROOT") {
        return children.map(|child| duckdb_step(child, depth, steps)).sum();
    }
    let facts = node["extra_info"].as_object();
    let fact = |key: &str| match facts?.get(key)? {
        Json::String(text) => Some(text.clone()),
        Json::Array(parts) => Some(parts.iter().filter_map(Json::as_str).collect::<Vec<_>>().join(", ")),
        _ => None,
    };
    let mut details: Vec<String> = fact("Table").map(|table| format!("on {table}")).into_iter().collect();
    for key in
        ["Function", "Join Type", "Conditions", "Filters", "Expression", "Groups", "Aggregates", "Order By", "Top"]
    {
        details.extend(fact(key).filter(|text| !text.is_empty()).map(|text| format!("{key}: {text}")));
    }
    let place = steps.len();
    steps.push(Step {
        depth,
        operation: name.to_owned(),
        details: details.join("  "),
        rows: fact("Estimated Cardinality").and_then(|rows| rows.parse().ok()),
        cost: None,
        actual: None,
    });
    let below: f64 = children.map(|child| duckdb_step(child, depth + 1, steps)).sum();
    let milliseconds = below + node["timing"].as_f64().unwrap_or_default() * 1000.;
    steps[place].actual =
        node["timing"].as_f64().map(|_| Actual { rows: node["intermediate_rows"].as_f64(), loops: None, milliseconds });
    milliseconds
}

// ----------------------------------------------------------------------------
// ClickHouse: JSON, with the steps of its pipeline
// ----------------------------------------------------------------------------

pub(crate) fn clickhouse(text: String) -> Result<Plan> {
    let parsed: Json = serde_json::from_str(&text).map_err(|e| DbError::query(format!("Unknown plan format: {e}")))?;
    let mut steps = Vec::new();
    for root in parsed.as_array().into_iter().flatten() {
        clickhouse_step(&root["Plan"], 0, &mut steps);
    }
    Ok(Plan { steps, text })
}

fn clickhouse_step(node: &Json, depth: usize, steps: &mut Vec<Step>) {
    let mut details: Vec<String> = Vec::new();
    let description = node["Description"].as_str().unwrap_or_default();
    // The others only name the parts of the query again that the server has put together here.
    if description.contains('.') && !description.starts_with('(') {
        details.push(format!("on {description}"));
    }
    let names = |list: &Json, of: fn(&Json) -> Option<String>| {
        let names: Vec<String> = list.as_array().into_iter().flatten().filter_map(of).collect();
        (!names.is_empty()).then(|| names.join(", "))
    };
    let plain = |item: &Json| item.as_str().map(str::to_owned);
    let sorted = |item: &Json| {
        let direction = if item["Ascending"].as_bool() == Some(false) { " DESC" } else { "" };
        Some(format!("{}{direction}", item["Column"].as_str()?))
    };
    let named = |item: &Json| item["Name"].as_str().map(str::to_owned);
    let text_of = |key: &str| node[key].as_str().map(str::to_owned);
    let facts = [
        ("Type", text_of("Type")),
        ("Clauses", text_of("Clauses")),
        ("Algorithm", text_of("Algorithm")),
        ("Filter", text_of("Filter Column")),
        ("Filter", node["Prewhere info"]["Prewhere filter"]["Prewhere filter column"].as_str().map(str::to_owned)),
        ("Keys", names(&node["Keys"], plain)),
        ("Aggregates", names(&node["Aggregates"], named)),
        ("Order", names(&node["Sort Description"], sorted)),
        ("Columns", names(&node["Columns"], plain)),
        ("Limit", node["Limit"].as_u64().map(|limit| limit.to_string())),
    ];
    details.extend(facts.into_iter().filter_map(|(name, text)| Some(format!("{name}: {}", text?))));
    // How much of the table the indexes leave to read. A granule has 8192 rows, if nobody has changed that.
    let mut indexes = node["Indexes"].as_array().into_iter().flatten();
    let first = indexes.next();
    let last = indexes.next_back().or(first);
    if let (Some(first), Some(last)) = (first, last)
        && let (Some(all), Some(left)) = (first["Initial Granules"].as_u64(), last["Selected Granules"].as_u64())
    {
        details.push(format!("Granules: {left}/{all}"));
    }
    steps.push(Step {
        depth,
        operation: node["Node Type"].as_str().unwrap_or("?").to_owned(),
        details: without_tables(&details.join("  ")),
        rows: None,
        cost: None,
        actual: None,
    });
    for child in node["Plans"].as_array().into_iter().flatten() {
        clickhouse_step(child, depth + 1, steps);
    }
}

/// The server writes `__table1.id` for a column of the first table in the query.
fn without_tables(text: &str) -> String {
    let mut shown = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("__table") {
        let after = rest[start + 7..].trim_start_matches(|digit: char| digit.is_ascii_digit());
        shown += &rest[..start];
        rest = after.strip_prefix('.').unwrap_or(after);
    }
    shown + rest
}

// ----------------------------------------------------------------------------
// CockroachDB: a drawing of a tree, with facts below the name of each step
// ----------------------------------------------------------------------------

pub(crate) fn cockroach(text: String) -> Plan {
    let mut steps: Vec<Step> = Vec::new();
    for line in text.lines() {
        if let Some((branches, operation)) = line.split_once("• ") {
            // Each level is four signs wide, such as `├── `.
            let depth = branches.chars().count() / 4;
            steps.push(Step { depth, operation: operation.trim().to_owned(), ..Step::default() });
            continue;
        }
        let fact = line.trim_start_matches(['│', ' ']);
        // What stands below the tree has no line of it, and starts at the edge.
        let is_below = !line.starts_with([' ', '│']);
        if let (Some(step), Some((name, value)), false) = (steps.last_mut(), fact.split_once(": "), is_below) {
            cockroach_fact(step, name, value);
        }
    }
    // Each step only has the time of its own.
    for index in (0..steps.len()).rev() {
        let below = steps[index + 1..].iter().take_while(|other| other.depth > steps[index].depth);
        let below = below.filter(|other| other.depth == steps[index].depth + 1).filter_map(|other| other.actual);
        let below: f64 = below.map(|actual| actual.milliseconds).sum();
        if let Some(actual) = &mut steps[index].actual {
            actual.milliseconds += below;
        } else if below > 0. {
            steps[index].actual = Some(Actual { rows: None, loops: None, milliseconds: below });
        }
    }
    Plan { steps, text }
}

fn cockroach_fact(step: &mut Step, name: &str, value: &str) {
    // Such as `3,000 (100% of the table; stats collected 2 hours ago)`.
    let number = || value.split(' ').next()?.replace(',', "").parse::<f64>().ok();
    let detail = match name {
        "estimated row count" => return step.rows = number(),
        "actual row count" => return step.actual.get_or_insert(NOT_MEASURED).rows = number(),
        "execution time" | "KV time" => {
            return step.actual.get_or_insert(NOT_MEASURED).milliseconds += milliseconds(value);
        }
        "table" => match value.split_once('@') {
            Some((table, index)) => format!("on {table}  using {index}"),
            None => format!("on {value}"),
        },
        "filter" | "pred" => format!("Filter: {value}"),
        "equality" | "spans" | "order" | "group by" | "lookup condition" | "key columns" | "into" | "set"
        | "original sql" => format!("{}{}: {value}", name[..1].to_uppercase(), &name[1..]),
        _ => return,
    };
    add_detail(step, &detail);
}

fn add_detail(step: &mut Step, detail: &str) {
    if !step.details.is_empty() {
        step.details.push_str("  ");
    }
    step.details.push_str(detail);
}

const NOT_MEASURED: Actual = Actual { rows: None, loops: None, milliseconds: 0. };

/// Reads a time such as `1m2.5s` or `161µs`.
fn milliseconds(text: &str) -> f64 {
    let (mut sum, mut left) = (0., text.trim());
    while let Some(end) = left.find(|letter: char| !letter.is_ascii_digit() && letter != '.') {
        let (number, rest) = left.split_at(end);
        let unit_end = rest.find(|letter: char| letter.is_ascii_digit()).unwrap_or(rest.len());
        let (unit, rest) = rest.split_at(unit_end);
        let factor = match unit {
            "h" => 3_600_000.,
            "m" => 60_000.,
            "s" => 1000.,
            "ms" => 1.,
            "ns" => 1e-6,
            // There are two signs that look like this letter.
            _ => 1e-3,
        };
        sum += number.parse::<f64>().unwrap_or_default() * factor;
        left = rest;
    }
    sum
}

// ----------------------------------------------------------------------------
// Redshift: the text of PostgreSQL, where an arrow is in front of each step
// ----------------------------------------------------------------------------

pub(crate) fn redshift(text: String) -> Plan {
    let mut steps: Vec<Step> = Vec::new();
    // How far the steps above the current one are from the edge.
    let mut above: Vec<usize> = Vec::new();
    for line in text.lines() {
        let fact = line.trim();
        let arrow = fact.strip_prefix("->");
        if arrow.is_none() && !steps.is_empty() {
            // What follows the plan are hints about missing statistics, between rows of dashes.
            let is_hint = fact.is_empty() || fact.starts_with("---");
            steps.last_mut().filter(|_| !is_hint).into_iter().for_each(|step| add_detail(step, fact));
            continue;
        }
        let distance = line.len() - line.trim_start().len();
        above.retain(|other| *other < distance);
        steps.push(redshift_step(above.len(), arrow.unwrap_or(fact).trim_start()));
        above.push(distance);
    }
    Plan { steps, text }
}

/// Such as `XN Hash Join DS_BCAST_INNER  (cost=0.14..6600286.07 rows=8712 width=84)`.
fn redshift_step(depth: usize, line: &str) -> Step {
    let (name, estimate) = line.split_once("  (cost=").unwrap_or((line, ""));
    // This tells where the step runs: on the nodes with the data, or on the leader.
    let name = ["XN ", "LD ", "DN "].iter().find_map(|place| name.strip_prefix(place)).unwrap_or(name);
    let number = |text: &str| text.split([' ', ')']).next()?.parse::<f64>().ok();
    let mut step = Step {
        depth,
        cost: estimate.split_once("..").and_then(|(_, total)| number(total)),
        rows: estimate.split_once("rows=").and_then(|(_, rows)| number(rows)),
        ..Step::default()
    };
    let (operation, table) = name.split_once(" on ").unwrap_or((name, ""));
    // How the rows of a join get to each other is what most often makes it slow.
    let (operation, distribution) = operation.split_once(" DS_").unwrap_or((operation, ""));
    step.operation = operation.trim().to_owned();
    if !table.is_empty() {
        add_detail(&mut step, &format!("on {}", table.trim()));
    }
    if !distribution.is_empty() {
        add_detail(&mut step, &format!("DS_{}", distribution.trim()));
    }
    step
}

// ----------------------------------------------------------------------------
// SQL Server: XML
// ----------------------------------------------------------------------------

/// What is known of a step while its element is open.
#[derive(Default)]
struct OpenStep {
    index: usize,
    /// Added up over all threads, except for the time.
    rows: f64,
    runs: f64,
    milliseconds: f64,
    was_measured: bool,
    /// The columns and values that an index is searched for.
    seek: Vec<String>,
}

pub(crate) fn mssql(text: String) -> Result<Plan> {
    let failed = |error: &dyn fmt::Display| DbError::query(format!("Unknown plan format: {error}"));
    let mut reader = Reader::from_str(&text);
    let mut steps: Vec<Step> = Vec::new();
    let mut open: Vec<OpenStep> = Vec::new();
    // The elements around the current one.
    let mut path: Vec<String> = Vec::new();
    loop {
        let event = reader.read_event().map_err(|error| failed(&error))?;
        let (element, is_empty) = match &event {
            Event::Start(element) => (element, false),
            Event::Empty(element) => (element, true),
            Event::End(_) => {
                if path.pop().as_deref() == Some("RelOp") {
                    close(open.pop().unwrap_or_default(), &mut steps);
                }
                continue;
            }
            Event::Eof => break,
            _ => continue,
        };
        let name = element.local_name().as_ref().to_owned();
        let mut attributes = HashMap::new();
        for attribute in element.attributes().flatten() {
            let key = attribute.key.local_name().as_ref().to_owned();
            let value = attribute.value.into_owned();
            attributes.insert(key, quick_xml::escape::unescape(&value).map(|text| text.into_owned()).unwrap_or(value));
        }
        let attribute = |name: &str| attributes.get(name).cloned();
        let number = |name: &str| attribute(name).and_then(|text| text.parse::<f64>().ok());
        let parent = path.last().map(String::as_str).unwrap_or_default();
        let is_inside = |name: &str| {
            path.iter().rev().take_while(|element| *element != "RelOp").any(|element| element.starts_with(name))
        };
        match (name.as_str(), open.last_mut()) {
            ("RelOp", _) => {
                let (physical, logical) = (attribute("PhysicalOp"), attribute("LogicalOp"));
                let physical = physical.unwrap_or_else(|| "?".into());
                let operation = match logical.filter(|logical| *logical != physical) {
                    Some(logical) if physical != "Compute Scalar" => format!("{physical} ({logical})"),
                    _ => physical,
                };
                open.push(OpenStep { index: steps.len(), ..OpenStep::default() });
                steps.push(Step {
                    depth: open.len() - 1,
                    operation,
                    rows: number("EstimateRows"),
                    cost: number("EstimatedTotalSubtreeCost"),
                    ..Step::default()
                });
            }
            ("Object", Some(step)) if !is_inside("Predicate") => {
                let plain = |name: &str| attribute(name).map(|name| name.trim_matches(['[', ']']).to_owned());
                let details = &mut steps[step.index].details;
                if let Some(table) = plain("Table").filter(|_| details.is_empty()) {
                    *details = format!("on {table}");
                    let alias = plain("Alias").filter(|alias| *alias != table);
                    details.extend(alias.map(|alias| format!(" {alias}")));
                    details.extend(plain("Index").map(|index| format!("  using {index}")));
                }
            }
            ("ScalarOperator", Some(step)) if is_inside("SeekPredicate") => {
                step.seek.extend(attribute("ScalarString").map(|value| short(&value)));
            }
            ("ScalarOperator", Some(step)) if matches!(parent, "Predicate" | "ProbeResidual" | "BuildResidual") => {
                if let Some(condition) = attribute("ScalarString") {
                    let details = &mut steps[step.index].details;
                    let space = if details.is_empty() { "" } else { "  " };
                    details.push_str(&format!("{space}Filter: {}", short(&condition)));
                }
            }
            ("ColumnReference", Some(step)) if is_inside("SeekPredicate") && parent == "RangeColumns" => {
                step.seek.extend(attribute("Column").map(|column| format!("{column} =")));
            }
            ("RunTimeCountersPerThread", Some(step)) => {
                step.was_measured = true;
                step.rows += number("ActualRows").unwrap_or_default();
                step.runs += number("ActualExecutions").unwrap_or_default();
                step.milliseconds = step.milliseconds.max(number("ActualElapsedms").unwrap_or_default());
            }
            _ => {}
        }
        if !is_empty {
            path.push(name);
        }
    }
    Ok(Plan { steps, text })
}

fn close(open: OpenStep, steps: &mut [Step]) {
    let Some(step) = steps.get_mut(open.index) else { return };
    if !open.seek.is_empty() {
        let space = if step.details.is_empty() { "" } else { "  " };
        step.details.push_str(&format!("{space}Seek: {}", open.seek.join(" ")));
    }
    step.actual = open.was_measured.then(|| Actual {
        rows: Some(open.rows / open.runs.max(1.)),
        loops: Some(open.runs),
        milliseconds: open.milliseconds,
    });
}

/// The server writes `[shop].[dbo].[orders].[total] as [o].[total]` for each column.
fn short(condition: &str) -> String {
    let mut words = condition.to_owned();
    while let Some(at) = words.find(" as [") {
        let start =
            words[..at].rfind(|letter: char| letter.is_whitespace() || letter == '(').map_or(0, |space| space + 1);
        words.replace_range(start..at + 4, "");
    }
    words.replace(['[', ']'], "")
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
            rows: Some(rows),
            loops: Some(loops),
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
// MariaDB: one JSON document, in which the name of an object is the kind of step
// ----------------------------------------------------------------------------

/// JSON that keeps every entry with the same name. Before version 11, MariaDB writes the
/// tables of a join as several entries with the name `table`.
enum Node {
    Value(Json),
    List(Vec<Node>),
    Object(Vec<(String, Node)>),
}

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        deserializer.deserialize_any(NodeVisitor)
    }
}

struct NodeVisitor;

impl<'de> Visitor<'de> for NodeVisitor {
    type Value = Node;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a part of a plan")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<Node, A::Error> {
        let mut entries = Vec::new();
        while let Some(entry) = map.next_entry()? {
            entries.push(entry);
        }
        Ok(Node::Object(entries))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> std::result::Result<Node, A::Error> {
        let mut parts = Vec::new();
        while let Some(part) = list.next_element()? {
            parts.push(part);
        }
        Ok(Node::List(parts))
    }

    fn visit_str<E>(self, text: &str) -> std::result::Result<Node, E> {
        Ok(Node::Value(text.into()))
    }

    fn visit_bool<E>(self, value: bool) -> std::result::Result<Node, E> {
        Ok(Node::Value(value.into()))
    }

    fn visit_u64<E>(self, number: u64) -> std::result::Result<Node, E> {
        Ok(Node::Value(number.into()))
    }

    fn visit_i64<E>(self, number: i64) -> std::result::Result<Node, E> {
        Ok(Node::Value(number.into()))
    }

    fn visit_f64<E>(self, number: f64) -> std::result::Result<Node, E> {
        Ok(Node::Value(number.into()))
    }

    fn visit_unit<E>(self) -> std::result::Result<Node, E> {
        Ok(Node::Value(Json::Null))
    }
}

impl Node {
    fn get(&self, name: &str) -> Option<&Node> {
        let Node::Object(entries) = self else { return None };
        entries.iter().find(|(key, _)| key == name).map(|(_, node)| node)
    }

    fn text(&self, name: &str) -> Option<&str> {
        if let Some(Node::Value(value)) = self.get(name) { value.as_str() } else { None }
    }

    fn number(&self, name: &str) -> Option<f64> {
        if let Some(Node::Value(value)) = self.get(name) { value.as_f64() } else { None }
    }
}

/// `measured` says that the statement did run.
pub(crate) fn mariadb(text: String, measured: bool) -> Result<Plan> {
    let root: Node = serde_json::from_str(&text).map_err(|e| DbError::query(format!("Unknown plan format: {e}")))?;
    let mut steps = Vec::new();
    mariadb_steps(&root, 0, measured, &mut steps);
    Ok(Plan { steps, text })
}

/// Adds the steps inside of a node. Returns the milliseconds that they took together.
fn mariadb_steps(node: &Node, depth: usize, measured: bool, steps: &mut Vec<Step>) -> f64 {
    let Node::Object(entries) = node else { return 0. };
    let mut milliseconds = 0.;
    for (name, child) in entries {
        milliseconds += match (name.as_str(), child) {
            ("query_optimization" | "r_engine_stats", _) | (_, Node::Value(_)) => 0.,
            // These hold steps, but do nothing by themselves.
            ("read_sorted_file" | "sorts", Node::Object(_)) => mariadb_steps(child, depth, measured, steps),
            (name, Node::List(parts)) if name != "nested_loop" || parts.len() < 2 => {
                parts.iter().map(|part| mariadb_steps(part, depth, measured, steps)).sum()
            }
            _ => mariadb_step(name, child, depth, measured, steps),
        };
    }
    milliseconds
}

fn mariadb_step(name: &str, node: &Node, depth: usize, measured: bool, steps: &mut Vec<Step>) -> f64 {
    let index = steps.len();
    steps.push(Step {
        depth,
        operation: mariadb_operation(name, node),
        details: mariadb_details(node),
        rows: node.number("rows"),
        cost: node.number("cost"),
        actual: None,
    });
    let below: f64 = match node {
        Node::List(parts) => parts.iter().map(|part| mariadb_steps(part, depth + 1, measured, steps)).sum(),
        _ => mariadb_steps(node, depth + 1, measured, steps),
    };
    let milliseconds = match node.number("r_total_time_ms") {
        // The time of a sort has that of the table which it reads, but not of any other step.
        Some(own) if name == "filesort" && node.get("table").is_none() => own + below,
        Some(total) => total,
        None => {
            let parts = ["r_table_time_ms", "r_other_time_ms", "r_unpack_time_ms"];
            parts.into_iter().filter_map(|part| node.number(part)).sum::<f64>() + below
        }
    };
    steps[index].actual = measured.then(|| Actual {
        rows: node.number("r_rows").or_else(|| node.number("r_output_rows")),
        loops: node.number("r_loops"),
        milliseconds,
    });
    milliseconds
}

fn mariadb_operation(name: &str, node: &Node) -> String {
    let words = match (name, node.text("access_type")) {
        ("table", _) if node.get("update").is_some() => "Update",
        ("table", _) if node.get("delete").is_some() => "Delete",
        ("table", Some("ALL")) => "Table scan",
        ("table", Some("index")) => "Index scan",
        ("table", Some("range" | "index_merge")) => "Index range scan",
        ("table", Some("ref" | "eq_ref" | "ref_or_null" | "fulltext")) => "Index lookup",
        ("table", Some("const" | "system")) => "Single row",
        // Only `INSERT` names a table without reading it.
        ("table", None) if node.get("table_name").is_some() => "Insert",
        ("query_block", _) => "Query",
        ("block-nl-join", _) => "Block nested loop join",
        ("nested_loop", _) => "Nested loop join",
        _ => name,
    };
    let words = words.replace(['_', '-'], " ");
    words[..1].to_uppercase() + &words[1..]
}

fn mariadb_details(node: &Node) -> String {
    let mut details = Vec::new();
    // Other steps refer to this number, as in `<derived2>`.
    details.extend(node.number("select_id").map(|id| format!("#{id}")));
    details.extend(node.text("operation").map(str::to_owned));
    details.extend(node.text("message").map(str::to_owned));
    details.extend(node.text("table_name").map(|table| format!("on {table}")));
    details.extend(node.text("key").map(|key| format!("using {key}")));
    let conditions = [
        ("index_condition", "Index Cond"),
        ("attached_condition", "Filter"),
        ("having_condition", "Having"),
        ("sort_key", "Sort Key"),
    ];
    details.extend(conditions.iter().filter_map(|(key, label)| Some(format!("{label}: {}", node.text(key)?))));
    details.join("  ")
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

/// The steps of the plan that Oracle has explained last, for [`oracle`].
pub(crate) const ORACLE: &str = "SELECT depth, operation, options, object_name, object_alias, cardinality, cost,
       access_predicates, filter_predicates
FROM plan_table WHERE plan_id = (SELECT MAX(plan_id) FROM plan_table WHERE statement_id = 'ripgrip') ORDER BY id";

/// The same plan as the text that everybody there knows.
pub(crate) const ORACLE_TEXT: &str =
    "SELECT plan_table_output FROM TABLE(DBMS_XPLAN.DISPLAY('PLAN_TABLE', 'ripgrip', 'TYPICAL'))";

pub(crate) fn oracle(rows: &[Vec<Value>], lines: &[Vec<Value>]) -> Plan {
    let text = |row: &[Value], column: usize| row.get(column).and_then(Value::display).unwrap_or_default();
    let steps = rows.iter().map(|row| {
        let (name, alias) = (text(row, 3), text(row, 4));
        // The alias is as in `"O"@"SEL$1"`.
        let alias = alias.split('@').next().unwrap_or_default().trim_matches('"').to_owned();
        let mut details = match alias.is_empty() || alias == name {
            true => name,
            false => format!("{name} {alias}"),
        };
        for (word, column) in [("access", 7), ("filter", 8)] {
            let condition = text(row, column);
            if !condition.is_empty() {
                details += &format!("  {word}: {condition}");
            }
        }
        Step {
            depth: text(row, 0).parse().unwrap_or_default(),
            operation: format!("{} {}", text(row, 1), text(row, 2)).trim().to_owned(),
            details: details.trim().to_owned(),
            rows: text(row, 5).parse().ok(),
            cost: text(row, 6).parse().ok(),
            actual: None,
        }
    });
    Plan { steps: steps.collect(), text: lines.iter().map(|row| text(row, 0) + "\n").collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mariadb_10_names_every_table_of_a_join() {
        let text = r#"{"query_block": {
            "select_id": 1, "r_loops": 1, "r_total_time_ms": 4,
            "table": {"table_name": "c", "access_type": "ALL", "rows": 50, "r_loops": 1, "r_rows": 40,
                      "r_table_time_ms": 0.5, "r_other_time_ms": 0.5},
            "table": {"table_name": "o", "access_type": "ref", "key": "by_customer", "r_loops": 40, "r_rows": 2,
                      "r_table_time_ms": 3}
        }}"#;
        let plan = mariadb(text.into(), true).unwrap();
        let steps =
            plan.steps.iter().map(|step| format!("{}{} {}", "-".repeat(step.depth), step.operation, step.details));
        assert_eq!(
            steps.collect::<Vec<_>>(),
            ["Query #1", "-Table scan on c", "-Index lookup on o  using by_customer"]
        );
        assert_eq!(plan.shares(), [0., 0.25, 0.75]);
    }

    #[test]
    fn the_plan_of_redshift_shows_how_rows_travel() {
        let text = "XN Hash Join DS_BCAST_INNER  (cost=0.14..6600286.07 rows=8712 width=84)
  Hash Cond: (\"outer\".customer = \"inner\".id)
  ->  XN Seq Scan on orders o  (cost=0.00..87.98 rows=8798 width=57)
        Filter: (total > 3::numeric)
  ->  XN Hash  (cost=0.11..0.11 rows=11 width=31)
        ->  XN Seq Scan on customers  (cost=0.00..0.11 rows=11 width=31)
 ----- Tables missing statistics: orders -----
 ----- Update statistics by running the ANALYZE command on these tables -----";
        let plan = redshift(text.into());
        let steps =
            plan.steps.iter().map(|step| format!("{}{}: {}", "-".repeat(step.depth), step.operation, step.details));
        assert_eq!(
            steps.collect::<Vec<_>>(),
            [
                "Hash Join: DS_BCAST_INNER  Hash Cond: (\"outer\".customer = \"inner\".id)",
                "-Seq Scan: on orders o  Filter: (total > 3::numeric)",
                "-Hash: ",
                "--Seq Scan: on customers"
            ]
        );
        assert_eq!((plan.steps[0].cost, plan.steps[1].rows), (Some(6600286.07), Some(8798.)));
    }
}
