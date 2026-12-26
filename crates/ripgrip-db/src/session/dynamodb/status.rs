//! What DynamoDB tells about the tables of a region. How much of the capacity is in use is only
//! known to CloudWatch, which is another service with rights and costs of its own.

use aws_sdk_dynamodb::types::{
    IndexStatus, Projection, ProjectionType, ProvisionedThroughputDescription, TableDescription,
};

use super::{Connection, key_names};
use crate::{
    Column, Result, ResultSet, Value, ValueKind,
    status::{Measure, ServerStatus, StatusList, fact},
};

impl Connection {
    /// The region, which is what there is instead of a version. This asks AWS a small question, so
    /// that the time it takes means something.
    pub async fn place(&self) -> &str {
        // Without the right to list tables there is an answer as well.
        let _ = self.client.list_tables().limit(1).send().await;
        &self.region
    }

    pub async fn status(&self) -> Result<ServerStatus> {
        let tables = self.descriptions().await?;
        let (mut facts, mut problem) = (vec![fact("Region", Measure::Text(self.region.clone()))], None);
        let mut known = Vec::new();
        for (_, table) in tables {
            match table {
                Ok(table) => known.push(table),
                Err(error) => problem = Some(error),
            }
        }
        // Rights can be for some of the tables only. Without any, there is nothing to show.
        if let Some(error) = problem.filter(|_| known.is_empty()) {
            return Err(error);
        }
        let sum = |part: fn(&TableDescription) -> Option<i64>| known.iter().filter_map(part).map(count).sum::<u64>();
        facts.push(fact("Tables", Measure::Count(known.len() as u64)));
        facts.push(fact("Items", Measure::Count(sum(TableDescription::item_count))));
        facts.push(fact("Size", Measure::Bytes(sum(TableDescription::table_size_bytes))));
        // The indexes have a capacity of their own, and count for the limits too.
        let indexes = || known.iter().flat_map(|table| table.global_secondary_indexes());
        let provisioned = || {
            let tables = known.iter().filter_map(TableDescription::provisioned_throughput);
            tables.chain(indexes().filter_map(|index| index.provisioned_throughput()))
        };
        let read = provisioned().filter_map(|units| units.read_capacity_units()).map(count).sum();
        let write = provisioned().filter_map(|units| units.write_capacity_units()).map(count).sum();
        // These are the limits of the account in this region.
        let limits = self.client.describe_limits().send().await.ok();
        let measure = |units, most: Option<i64>| match most.map(count) {
            Some(most) if most > 0 => Measure::CountOf(units, most),
            _ => Measure::Count(units),
        };
        let most = limits.as_ref();
        let most_read = most.and_then(|limits| limits.account_max_read_capacity_units());
        let most_write = most.and_then(|limits| limits.account_max_write_capacity_units());
        facts.push(fact("Provisioned Read Units", measure(read, most_read)));
        facts.push(fact("Provisioned Write Units", measure(write, most_write)));
        let lists = [("Tables", list_tables(&known)), ("Indexes", list_indexes(&known))];
        let lists = lists.map(|(name, rows)| StatusList { name, rows: Ok(rows), stops: &[] });
        Ok(ServerStatus { facts, lists: lists.into() })
    }
}

/// Counts are never negative, but the library has no type for that.
fn count(number: i64) -> u64 {
    u64::try_from(number).unwrap_or_default()
}

fn is_on_demand(table: &TableDescription) -> bool {
    let mode = table.billing_mode_summary().and_then(|summary| summary.billing_mode());
    mode.is_some_and(|mode| mode.as_str() == "PAY_PER_REQUEST")
}

fn list_tables(tables: &[TableDescription]) -> ResultSet {
    let row = |table: &TableDescription| {
        let units = table.provisioned_throughput().filter(|_| !is_on_demand(table));
        let class = table.table_class_summary().and_then(|summary| summary.table_class());
        let stream = table.stream_specification().filter(|stream| stream.stream_enabled());
        let mut row = vec![
            text(table.table_name()),
            text(table.table_status().map(|status| status.as_str())),
            text(Some(&key_names(table.key_schema()).join(", "))),
            number(table.item_count()),
            number(table.table_size_bytes()),
            text(Some(if is_on_demand(table) { "on demand" } else { "provisioned" })),
        ];
        row.extend(capacity(units));
        row.push(text(Some(class.map_or("STANDARD", |class| class.as_str()))));
        row.push(text(stream.and_then(|stream| stream.stream_view_type()).map(|view| view.as_str())));
        row.push(Value::Text(table.deletion_protection_enabled().unwrap_or_default().to_string()));
        row
    };
    let columns = [
        ("table", ValueKind::Text),
        ("status", ValueKind::Text),
        ("key", ValueKind::Text),
        ("items", ValueKind::Number),
        ("bytes", ValueKind::Number),
        ("billing", ValueKind::Text),
        ("read units", ValueKind::Number),
        ("write units", ValueKind::Number),
        ("class", ValueKind::Text),
        ("stream", ValueKind::Text),
        ("protected", ValueKind::Bool),
    ];
    result(&columns, tables.iter().map(row).collect())
}

fn list_indexes(tables: &[TableDescription]) -> ResultSet {
    let mut rows = Vec::new();
    for table in tables {
        for index in table.global_secondary_indexes() {
            let units = index.provisioned_throughput().filter(|_| !is_on_demand(table));
            let mut row = vec![
                text(table.table_name()),
                text(index.index_name()),
                text(Some("global")),
                text(Some(&key_names(index.key_schema()).join(", "))),
                text(Some(&attributes(index.projection()))),
                text(index.index_status().map(IndexStatus::as_str)),
                number(index.item_count()),
                number(index.index_size_bytes()),
            ];
            row.extend(capacity(units));
            rows.push(row);
        }
        for index in table.local_secondary_indexes() {
            let mut row = vec![
                text(table.table_name()),
                text(index.index_name()),
                text(Some("local")),
                text(Some(&key_names(index.key_schema()).join(", "))),
                text(Some(&attributes(index.projection()))),
                // It lives and pays with its table.
                text(table.table_status().map(|status| status.as_str())),
                number(index.item_count()),
                number(index.index_size_bytes()),
            ];
            row.extend(capacity(None));
            rows.push(row);
        }
    }
    let columns = [
        ("table", ValueKind::Text),
        ("index", ValueKind::Text),
        ("kind", ValueKind::Text),
        ("key", ValueKind::Text),
        ("attributes", ValueKind::Text),
        ("status", ValueKind::Text),
        ("items", ValueKind::Number),
        ("bytes", ValueKind::Number),
        ("read units", ValueKind::Number),
        ("write units", ValueKind::Number),
    ];
    result(&columns, rows)
}

/// What an index has of each item.
fn attributes(projection: Option<&Projection>) -> String {
    match projection.and_then(Projection::projection_type) {
        Some(ProjectionType::All) => "all".into(),
        Some(ProjectionType::Include) => {
            let more = projection.map(Projection::non_key_attributes).unwrap_or_default();
            format!("keys, {}", more.join(", "))
        }
        _ => "keys".into(),
    }
}

fn capacity(units: Option<&ProvisionedThroughputDescription>) -> [Value; 2] {
    let units = |part: fn(&ProvisionedThroughputDescription) -> Option<i64>| number(units.and_then(part));
    [
        units(ProvisionedThroughputDescription::read_capacity_units),
        units(ProvisionedThroughputDescription::write_capacity_units),
    ]
}

fn text(text: Option<&str>) -> Value {
    text.map_or(Value::Null, |text| Value::Text(text.to_owned()))
}

fn number(number: Option<i64>) -> Value {
    number.map_or(Value::Null, |number| Value::Number(number.to_string()))
}

fn result(columns: &[(&str, ValueKind)], rows: Vec<Vec<Value>>) -> ResultSet {
    let column = |(name, kind): &(&str, ValueKind)| {
        let (name, type_name) = ((*name).to_owned(), String::new());
        Column { name, type_name, kind: *kind, origin: None }
    };
    ResultSet { columns: columns.iter().map(column).collect(), rows, ..ResultSet::default() }
}
