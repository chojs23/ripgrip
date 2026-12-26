//! DynamoDB, which takes a part of SQL that it calls PartiQL.

mod changes;
mod items;
mod status;

use std::{
    collections::{HashMap, VecDeque},
    error::Error,
    sync::Arc,
};

use aws_config::{
    BehaviorVersion, Region,
    meta::region::ProvideRegion as _,
    profile::{ProfileFileCredentialsProvider, ProfileFileRegionProvider},
    provider_config::ProviderConfig,
};
use aws_credential_types::provider::{ProvideCredentials as _, error::CredentialsError};
use aws_sdk_dynamodb::{
    Client,
    config::Credentials,
    error::{ProvideErrorMetadata, SdkError},
    operation::execute_statement::{ExecuteStatementOutput, builders::ExecuteStatementFluentBuilder},
    types::{
        AttributeDefinition, KeySchemaElement, KeyType, Projection, ProjectionType, ReturnConsumedCapacity,
        ScalarAttributeType, TableDescription,
    },
};
use aws_smithy_http_client::{
    Connector,
    tls::{Provider, rustls_provider::CryptoMode},
};
use futures_util::{StreamExt as _, stream};
use rdg_sql::{Dialect, StatementKind, partiql, statement_kind};
use serde_json::{Map, json};
use tokio::sync::Notify;

use self::items::{Cell, Items, cells};
use super::{Finish, Sink, connection_error};
use crate::{
    Catalog, ColumnInfo, DataSource, DbError, ErrorKind, Index, ProxyLogin, Result, Schema, Table, TableKind, Window,
};

/// How many tables are looked at together.
const TABLES_AT_ONCE: usize = 8;

pub struct Connection {
    client: Client,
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

/// Goes through the items of a statement. It stays where a page has ended, as DynamoDB can only
/// go on from there: to find a place by its number, everything before it is read and paid again.
struct Reader {
    statement: String,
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
        let proxy = proxy.map(ProxyLogin::for_aws).transpose()?;
        let http = aws_smithy_http_client::Builder::new().build_with_connector_fn(move |settings, components| {
            let mut connector = Connector::builder().tls_provider(Provider::Rustls(CryptoMode::Ring));
            connector.set_connector_settings(settings.cloned());
            connector.set_sleep_impl(components.and_then(|components| components.sleep_impl()));
            connector.set_proxy_config(proxy.clone());
            connector.build()
        });
        let mut settings = aws_config::defaults(BehaviorVersion::latest()).http_client(http.clone());
        let mut region = Some(source.database.clone()).filter(|name| !name.is_empty()).map(Region::new);
        if !source.host.is_empty() {
            settings = settings.endpoint_url(&source.host);
        }
        if !source.user.is_empty() {
            let Some(secret) = secret.filter(|secret| !secret.is_empty()) else {
                return Err(DbError::new(ErrorKind::Auth, "The access key needs its secret"));
            };
            settings = settings.credentials_provider(Credentials::new(&source.user, secret, None, None, "ripgrip"));
        } else if !source.aws_profile.is_empty() {
            // The library prefers the keys and the region in the environment to those of a
            // profile, which could open another account than the one that was chosen.
            let profile = &source.aws_profile;
            if region.is_none() {
                region = ProfileFileRegionProvider::builder().profile_name(profile).build().region().await;
            }
            let config = ProviderConfig::without_region().with_http_client(http).with_region(region.clone());
            let provider = ProfileFileCredentialsProvider::builder().profile_name(profile).configure(&config).build();
            settings = settings.profile_name(profile).credentials_provider(provider);
        } else if !source.host.is_empty() {
            // DynamoDB on this computer takes any key, but it has to have one.
            settings = settings.credentials_provider(Credentials::new("local", "local", None, None, "ripgrip"));
        }
        if let Some(region) = region {
            settings = settings.region(region);
        }
        let settings = settings.load().await;
        if let Some(provider) = settings.credentials_provider() {
            provider.provide_credentials().await.map_err(|error| no_credentials(&error, source))?;
        }
        let Some(region) = settings.region().map(ToString::to_string) else {
            return Err(connection_error("There is no region, neither here nor in the AWS profile"));
        };
        let client = Client::new(&settings);
        // This is the first time that DynamoDB sees the key.
        if let Err(error) = client.list_tables().limit(1).send().await {
            let error = failed(error, source);
            // To read a table, nobody has to know what else there is.
            if !error.message.starts_with("AccessDenied") {
                return Err(error);
            }
        }
        Ok(Self {
            client,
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

    async fn write(&mut self, statement: &str, sink: &mut dyn Sink) -> Result<Finish> {
        if self.read_only {
            return Err(DbError::query("Only SELECT runs here, as this data source is read-only"));
        }
        self.reader = None;
        self.has_written = true;
        let output = self.execute(self.client.execute_statement().statement(statement)).await?;
        // `RETURNING` shows the item.
        let Some(found) = output.items.filter(|found| !found.is_empty()) else { return Ok(Finish::Done) };
        let mut items = Items::in_memory();
        found.into_iter().try_for_each(|item| items.push(cells(item)))?;
        items.pass(&[], sink)?;
        Ok(Finish::Rows)
    }

    async fn read(&mut self, statement: &str, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        let reading = partiql::reading(statement);
        let left_here =
            |reader: &Reader| reader.statement == statement && reader.position == window.offset && !reader.is_done();
        let mut reader = self.reader.take().filter(left_here).unwrap_or_else(|| Reader {
            statement: statement.to_owned(),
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
        let mut items = if window.limit.is_some() { Items::in_memory() } else { Items::in_file()? };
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
        let request = self.client.execute_statement().statement(&reader.statement).set_limit(reader.step);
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
    }
}

/// Why DynamoDB did not do it.
fn refused<E: ProvideErrorMetadata + Error + 'static, R: std::fmt::Debug + 'static>(error: SdkError<E, R>) -> DbError {
    let Some(service) = error.as_service_error() else {
        return connection_error(format!("Cannot reach DynamoDB: {}", reason(&error)));
    };
    let message = service.message().unwrap_or_default();
    match service.code() {
        // The others say what the message says too.
        Some("ValidationException") | None if !message.is_empty() => DbError::query(message),
        Some(code) => DbError::query(format!("{}: {message}", code.trim_end_matches("Exception"))),
        None => DbError::query(reason(&error)),
    }
}

/// The same while logging in, where the key can be the problem.
fn failed<E: ProvideErrorMetadata + Error + 'static, R: std::fmt::Debug + 'static>(
    error: SdkError<E, R>,
    source: &DataSource,
) -> DbError {
    let code = error.as_service_error().and_then(|error| error.code()).unwrap_or_default().to_owned();
    let is_key = ["UnrecognizedClient", "InvalidSignature", "IncompleteSignature", "ExpiredToken"];
    let error = refused(error);
    if !is_key.iter().any(|start| code.starts_with(start)) {
        return error;
    }
    // A new secret only helps if it is one of ours.
    let kind = if source.user.is_empty() { ErrorKind::Connection } else { ErrorKind::Auth };
    DbError { kind, ..error }
}

/// Why there are no credentials to log in with.
fn no_credentials(error: &CredentialsError, source: &DataSource) -> DbError {
    let profile = Some(source.aws_profile.as_str()).filter(|name| !name.is_empty());
    if profile.is_none() && matches!(error, CredentialsError::CredentialsNotLoaded(_)) {
        return connection_error("This computer has no AWS credentials. Choose a profile, or give an access key");
    }
    let reason = reason(error);
    let hint = if reason.to_ascii_lowercase().contains("sso") {
        format!("\nLog in with: aws sso login --profile {}", profile.unwrap_or("default"))
    } else {
        String::new()
    };
    connection_error(format!("The AWS profile gives no credentials: {reason}{hint}"))
}

/// What everything else follows from. The outer errors only say that something failed.
fn reason(mut error: &dyn Error) -> String {
    while let Some(source) = error.source() {
        error = source;
    }
    error.to_string()
}
