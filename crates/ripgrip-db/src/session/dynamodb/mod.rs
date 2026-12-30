//! DynamoDB, which takes a part of SQL that it calls PartiQL.

mod attributes;
mod changes;
mod status;

use std::{
    collections::{HashMap, VecDeque},
    error::Error,
    sync::Arc,
};

use aws_sdk_dynamodb::{
    Client,
    config::{
        Builder,
        interceptors::InterceptorContext,
        retry::{ClassifyRetry, RetryAction},
    },
    error::{ProvideErrorMetadata, SdkError},
    operation::execute_statement::{ExecuteStatementOutput, builders::ExecuteStatementFluentBuilder},
    types::{
        AttributeDefinition, AttributeValue, KeySchemaElement, KeyType, Projection, ProjectionType,
        ReturnConsumedCapacity, ScalarAttributeType, TableDescription,
    },
};
use futures_util::{StreamExt as _, stream};
use ripgrip_sql::{Dialect, StatementKind, partiql, statement_kind};
use serde_json::{Map, json};
use tokio::sync::Notify;

use self::{attributes::cells, changes::with_parameters};
use super::{
    Finish, Sink,
    items::{Cell, DYNAMODB, Items},
    maybe_saved, patience,
};
use crate::{
    Catalog, ColumnInfo, DataSource, DbError, ErrorKind, Index, IndexDetails, ProxyLogin, Result, Schema, Table,
    TableKind, Window,
    aws::{self, failed},
};

const SERVICE: &str = "DynamoDB";

/// Why DynamoDB did not do it.
fn refused<E: ProvideErrorMetadata + Error + 'static, R: std::fmt::Debug + 'static>(error: SdkError<E, R>) -> DbError {
    aws::refused(SERVICE, &error)
}

/// How many tables are looked at together.
const TABLES_AT_ONCE: usize = 8;

pub struct Connection {
    client: Client,
    /// Sends each statement that changes something.
    writer: Client,
    /// What there is in place of a schema.
    region: String,
    read_only: bool,
    cancelled: Arc<Notify>,
    /// Where the last page ended.
    reader: Option<Reader>,
    /// The next items have to show what was written. DynamoDB may send older ones otherwise, as
    /// that costs half as much.
    has_written: bool,
    /// The key of each table that was read.
    keys: HashMap<String, Vec<String>>,
    /// What the statement has cost so far.
    units: f64,
    notices: Vec<String>,
}

/// The library sends a request again if its answer gets lost. A statement such as `SET n = n + 1` would then count
/// twice, and an item that is saved by now would be refused as a duplicate. So this only allows it after DynamoDB has
/// said no, as it does when there is too much to do.
#[derive(Debug)]
struct OnlyRefused;

impl ClassifyRetry for OnlyRefused {
    fn classify_retry(&self, context: &InterceptorContext) -> RetryAction {
        match context.response().map(|response| response.status().as_u16()) {
            Some(400) => RetryAction::NoActionIndicated,
            _ => RetryAction::RetryForbidden,
        }
    }

    fn name(&self) -> &'static str {
        "only what was refused"
    }
}

/// Goes through the items of a statement. It stays where a page has ended, as DynamoDB can only
/// go on from there: to find a place by its number, everything before it is read and paid again.
struct Reader {
    statement: String,
    /// What is sent for it.
    request: (String, Option<Vec<AttributeValue>>),
    /// How many items DynamoDB looks at in one step. `None` for as many as it can.
    step: Option<i32>,
    /// Reads what was written last, for twice the price.
    is_consistent: bool,
    /// How many items came before those that are left.
    position: usize,
    left: VecDeque<Vec<Cell>>,
    next: Next,
}

enum Next {
    Start,
    Token(String),
    End,
}

impl Reader {
    fn is_done(&self) -> bool {
        self.left.is_empty() && matches!(self.next, Next::End)
    }
}

#[derive(Clone)]
pub struct Canceller(Arc<Notify>);

impl Canceller {
    pub fn cancel(&self) {
        self.0.notify_waiters();
    }
}

impl Connection {
    /// `secret` is the secret access key, if the data source has the id of one.
    pub async fn open(source: &DataSource, secret: Option<&str>, proxy: Option<&ProxyLogin>) -> Result<Self> {
        let settings = aws::log_in(source, secret, proxy).await?;
        let region = settings.region().map(ToString::to_string).unwrap_or_default();
        let client = Client::new(&settings);
        let writer = Client::from_conf(Builder::from(&settings).retry_classifier(OnlyRefused).build());
        // This is the first time that DynamoDB sees the key.
        let time = source.times.to_connect(patience::LOGIN_TIME);
        if let Err(error) = patience::log_in(time, async { Ok(client.list_tables().limit(1).send().await) }).await? {
            let error = failed(SERVICE, &error, source);
            // To read a table, nobody has to know what else there is.
            if !error.message.starts_with("AccessDenied") {
                return Err(error);
            }
        }
        Ok(Self {
            client,
            writer,
            region,
            read_only: source.read_only,
            cancelled: Arc::default(),
            reader: None,
            has_written: false,
            keys: HashMap::new(),
            units: 0.0,
            notices: Vec::new(),
        })
    }

    pub fn canceller(&self) -> Canceller {
        Canceller(self.cancelled.clone())
    }

    pub fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    pub async fn fetch(&mut self, statement: &str, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        let statement = partiql::without_comments(statement);
        self.units = 0.0;
        let result = if statement_kind(&statement, Dialect::PartiQl) == StatementKind::Query {
            self.read(&statement, window, sink).await
        } else {
            self.write(&statement, sink).await
        };
        if self.units > 0.0 {
            self.notices.push(format!("Used {} capacity units", self.units));
        }
        result
    }

    /// The next statement has to find what others have just written.
    pub fn want_newest(&mut self) {
        self.has_written = true;
    }

    async fn write(&mut self, statement: &str, sink: &mut dyn Sink) -> Result<Finish> {
        if self.read_only {
            return Err(DbError::query("Only SELECT runs here, as this data source is read-only"));
        }
        self.reader = None;
        self.has_written = true;
        let (sql, values) = with_parameters(statement)?;
        let request = self.writer.execute_statement().statement(sql).set_parameters(values);
        let output = self.execute(request).await.map_err(maybe_saved)?;
        // `RETURNING` shows the item.
        let Some(found) = output.items.filter(|found| !found.is_empty()) else { return Ok(Finish::Done) };
        let mut items = Items::in_memory(DYNAMODB);
        found.into_iter().try_for_each(|item| items.push(cells(item)))?;
        items.pass(&[], sink)?;
        Ok(Finish::Rows)
    }

    async fn read(&mut self, statement: &str, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        let reading = partiql::reading(statement);
        let left_here =
            |reader: &Reader| reader.statement == statement && reader.position == window.offset && !reader.is_done();
        let request = with_parameters(statement)?;
        let mut reader = self.reader.take().filter(left_here).unwrap_or_else(|| Reader {
            statement: statement.to_owned(),
            request,
            // With a condition, most of what it looks at may not fit. Otherwise more than the
            // page would only cost. One more tells whether there is another page.
            step: window
                .limit
                .filter(|_| reading.as_ref().is_some_and(|reading| !reading.has_condition))
                .and_then(|limit| i32::try_from(window.offset + limit + 1).ok()),
            // An index can only be read the other way.
            is_consistent: self.has_written && reading.as_ref().is_some_and(|reading| reading.index.is_none()),
            position: 0,
            left: VecDeque::new(),
            next: Next::Start,
        });
        self.has_written = false;

        // The columns are only known at the end, as every item can have others.
        let mut items = if window.limit.is_some() { Items::in_memory(DYNAMODB) } else { Items::in_file(DYNAMODB)? };
        while window.limit.is_none_or(|limit| items.count < limit) && !reader.is_done() {
            let Some(item) = reader.left.pop_front() else {
                self.step(&mut reader).await?;
                continue;
            };
            if reader.position >= window.offset {
                items.push(item)?;
            }
            reader.position += 1;
        }
        let first = match reading {
            Some(reading) if reading.names.is_empty() => self.key(&reading.table).await,
            Some(reading) => reading.names,
            None => Vec::new(),
        };
        items.pass(&first, sink)?;
        if !reader.is_done() {
            // Its place is after the page, so this only says that there is more.
            sink.row(Vec::new())?;
        }
        self.reader = Some(reader);
        Ok(Finish::Rows)
    }

    async fn step(&mut self, reader: &mut Reader) -> Result<()> {
        let token = match std::mem::replace(&mut reader.next, Next::End) {
            Next::Start => None,
            Next::Token(token) => Some(token),
            Next::End => return Ok(()),
        };
        let (sql, values) = reader.request.clone();
        let request = self.client.execute_statement().statement(sql).set_parameters(values).set_limit(reader.step);
        let consistent = reader.is_consistent.then_some(true);
        let output = self.execute(request.set_next_token(token).set_consistent_read(consistent)).await?;
        reader.next = output.next_token.map_or(Next::End, Next::Token);
        reader.left.extend(output.items.unwrap_or_default().into_iter().map(cells));
        Ok(())
    }

    async fn execute(&mut self, request: ExecuteStatementFluentBuilder) -> Result<ExecuteStatementOutput> {
        let request = request.return_consumed_capacity(ReturnConsumedCapacity::Total);
        let output = tokio::select! {
            output = request.send() => output.map_err(refused)?,
            () = self.cancelled.notified() => return Err(DbError::new(ErrorKind::Cancelled, "Cancelled")),
        };
        self.units += output.consumed_capacity().and_then(|used| used.capacity_units()).unwrap_or_default();
        Ok(output)
    }

    /// The names of the key, to show them first. DynamoDB sends attributes in no order.
    async fn key(&mut self, table: &str) -> Vec<String> {
        if !self.keys.contains_key(table) {
            // Who may only read the items gets them without this.
            let Ok(description) = self.describe(table).await else { return Vec::new() };
            self.keys.insert(table.to_owned(), key_names(description.key_schema()));
        }
        self.keys[table].clone()
    }

    async fn describe(&self, table: &str) -> Result<TableDescription> {
        let output = self.client.describe_table().table_name(table).send().await.map_err(refused)?;
        output.table.ok_or_else(|| DbError::query(format!("{table} does not exist any more")))
    }

    /// All tables by name, with what DynamoDB says about them.
    async fn descriptions(&self) -> Result<Vec<(String, Result<TableDescription>)>> {
        let names: Vec<String> =
            self.client.list_tables().into_paginator().items().send().try_collect().await.map_err(refused)?;
        let tables = stream::iter(names).map(|name| async move {
            let found = self.describe(&name).await;
            (name, found)
        });
        Ok(tables.buffered(TABLES_AT_ONCE).collect().await)
    }

    pub async fn introspect(&mut self) -> Result<Catalog> {
        // Rights can be for some of the tables only.
        let tables = self
            .descriptions()
            .await?
            .into_iter()
            .map(|(name, found)| table(&name, &found.unwrap_or_else(|_| TableDescription::builder().build())));
        let schema = Schema { name: self.region.clone(), tables: tables.collect(), routines: Vec::new() };
        Ok(Catalog { default_schema: Some(schema.name.clone()), schemas: vec![schema], ..Catalog::default() })
    }

    /// What `aws dynamodb create-table --cli-input-json` takes. There is no SQL for it.
    pub async fn definition(&self, table: &str) -> Result<String> {
        let found = self.describe(table).await?;
        let key = |key: &[KeySchemaElement]| -> serde_json::Value {
            let part = |part: &KeySchemaElement| json!({ "AttributeName": part.attribute_name(), "KeyType": part.key_type().as_str() });
            key.iter().map(part).collect()
        };
        let projection = |projection: Option<&Projection>| {
            let mut object = Map::new();
            if let Some(kind) = projection.and_then(Projection::projection_type) {
                object.insert("ProjectionType".into(), kind.as_str().into());
            }
            if let Some(names) = projection.map(Projection::non_key_attributes).filter(|names| !names.is_empty()) {
                object.insert("NonKeyAttributes".into(), names.into());
            }
            serde_json::Value::Object(object)
        };
        let throughput = |read: Option<i64>, write: Option<i64>| json!({ "ReadCapacityUnits": read.unwrap_or_default(), "WriteCapacityUnits": write.unwrap_or_default() });
        // Tables without the first field are from before there was a choice.
        let mode = found.billing_mode_summary().and_then(|summary| summary.billing_mode());
        let is_provisioned = mode.is_none_or(|mode| mode.as_str() == "PROVISIONED");
        let attributes = found.attribute_definitions().iter().map(|attribute| {
            json!({
                "AttributeName": attribute.attribute_name(),
                "AttributeType": attribute.attribute_type().as_str(),
            })
        });
        let mut definition = json!({
            "TableName": table,
            "AttributeDefinitions": attributes.collect::<Vec<_>>(),
            "KeySchema": key(found.key_schema()),
            "BillingMode": if is_provisioned { "PROVISIONED" } else { "PAY_PER_REQUEST" },
        });
        if let Some(units) = found.provisioned_throughput().filter(|_| is_provisioned) {
            definition["ProvisionedThroughput"] = throughput(units.read_capacity_units(), units.write_capacity_units());
        }
        let global = found.global_secondary_indexes().iter().map(|index| {
            let mut object = json!({
                "IndexName": index.index_name(),
                "KeySchema": key(index.key_schema()),
                "Projection": projection(index.projection()),
            });
            if let Some(units) = index.provisioned_throughput().filter(|_| is_provisioned) {
                object["ProvisionedThroughput"] = throughput(units.read_capacity_units(), units.write_capacity_units());
            }
            object
        });
        let local = found.local_secondary_indexes().iter().map(|index| {
            json!({
                "IndexName": index.index_name(),
                "KeySchema": key(index.key_schema()),
                "Projection": projection(index.projection()),
            })
        });
        for (name, indexes) in
            [("GlobalSecondaryIndexes", global.collect::<Vec<_>>()), ("LocalSecondaryIndexes", local.collect())]
        {
            if !indexes.is_empty() {
                definition[name] = indexes.into();
            }
        }
        if let Some(stream) = found.stream_specification().filter(|stream| stream.stream_enabled()) {
            let view = stream.stream_view_type().map(|view| view.as_str());
            definition["StreamSpecification"] = json!({ "StreamEnabled": true, "StreamViewType": view });
        }
        Ok(serde_json::to_string_pretty(&definition)? + "\n")
    }
}

/// The partition key comes before the sort key.
fn key_names(key: &[KeySchemaElement]) -> Vec<String> {
    let mut parts: Vec<_> = key.iter().collect();
    parts.sort_by_key(|part| *part.key_type() != KeyType::Hash);
    parts.into_iter().map(|part| part.attribute_name().to_owned()).collect()
}

/// DynamoDB only knows the attributes that are in some key. All others are up to each item.
fn table(name: &str, found: &TableDescription) -> Table {
    let key = key_names(found.key_schema());
    let column = |attribute: &AttributeDefinition| ColumnInfo {
        name: attribute.attribute_name().to_owned(),
        type_name: match attribute.attribute_type() {
            ScalarAttributeType::B => "binary".into(),
            ScalarAttributeType::N => "number".into(),
            _ => "string".into(),
        },
        not_null: key.iter().any(|part| part == attribute.attribute_name()),
        primary_key: key.iter().any(|part| part == attribute.attribute_name()),
        ..ColumnInfo::default()
    };
    let mut columns: Vec<ColumnInfo> = found.attribute_definitions().iter().map(column).collect();
    columns.sort_by_key(|column| key.iter().position(|part| *part == column.name).unwrap_or(key.len()));

    let index = |name: Option<&str>, key: &[KeySchemaElement], projection: Option<&Projection>| Index {
        name: name.unwrap_or_default().to_owned(),
        unique: false,
        constraint: false,
        partial: projection.and_then(Projection::projection_type).is_some_and(|kind| *kind != ProjectionType::All),
        columns: key_names(key),
        details: IndexDetails::default(),
    };
    let global = found.global_secondary_indexes().iter();
    let local = found.local_secondary_indexes().iter();
    Table {
        name: name.to_owned(),
        kind: TableKind::Table,
        comment: None,
        columns,
        indexes: global
            .map(|found| index(found.index_name(), found.key_schema(), found.projection()))
            .chain(local.map(|found| index(found.index_name(), found.key_schema(), found.projection())))
            .collect(),
        foreign_keys: Vec::new(),
        checks: Vec::new(),
        virtual_keys: Vec::new(),
    }
}
