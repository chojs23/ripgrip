//! The databases, their collections, and what the documents in those look like.

use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use bson::{Bson, Document, doc};
use futures_util::{StreamExt as _, stream};

use super::{super::items::MOST_COLUMNS, Connection, is_internal, types};
use crate::{
    Catalog, ColumnInfo, DbError, Depth, Engine, Index, Result, Schema, Table, TableKind, Wanted,
    edit::collection_path, shell,
};

/// How many documents of a collection are looked at. Nothing says which fields the others have.
const SAMPLE: i32 = 100;
/// A view can take as long as any query.
const LONGEST_LOOK: i32 = 3000;
/// How many connections look at collections together.
const LANES: usize = 6;
/// With fewer collections, more connections would take longer than they save.
const COLLECTIONS_PER_LANE: usize = 8;

pub struct Collection {
    pub name: String,
    /// `collection`, `view` or `timeseries`
    pub kind: String,
    options: Document,
}

impl Collection {
    fn table_kind(&self) -> TableKind {
        if self.kind == "view" { TableKind::View } else { TableKind::Table }
    }

    /// Whether this field tells its documents apart. In a time series, several of them can have the same `_id`.
    fn is_key(&self, field: &str) -> bool {
        let series = self.options.get_document("timeseries");
        let is_part = |part| series.as_ref().is_ok_and(|series| series.get_str(part).is_ok_and(|name| name == field));
        self.table_kind() == TableKind::Table && (field == "_id" || is_part("timeField") || is_part("metaField"))
    }
}

impl Connection {
    pub async fn introspect(&mut self, wanted: &Wanted) -> Result<Catalog> {
        let all = match self.databases().await {
            Ok(databases) => databases,
            // To read a database, nobody has to know what else there is.
            Err(_) if self.only.is_some() => Vec::new(),
            Err(error) if error.message.contains("not authorized") => vec![self.database.clone()],
            Err(error) => return Err(error),
        };
        let only = self.only.clone();
        let is_own = |name: &String| only.as_ref().map_or(!is_internal(name), |only| only == name);
        let (mut databases, others): (Vec<_>, Vec<_>) = all.into_iter().partition(is_own);
        // One without a collection is not in the list yet.
        databases.extend(only.filter(|_| databases.is_empty()));
        let own = databases.into_iter().map(|name| (name, true));
        let all = own.chain(others.into_iter().map(|name| (name, false)));
        let (loaded, others): (Vec<_>, Vec<_>) = all.partition(|(name, is_own)| wanted.has(name, *is_own));
        let (hidden, left_out) = others.into_iter().partition(|(_, is_own)| *is_own);
        let [databases, hidden, mut left_out] = [loaded, hidden, left_out]
            .map(|all: Vec<(String, bool)>| all.into_iter().map(|(name, _)| name).collect::<Vec<_>>());
        left_out.sort_unstable();
        let mut places = Vec::new();
        for database in &databases {
            let collections = self.collections(database).await?;
            places.extend(collections.into_iter().map(|collection| (database.clone(), collection)));
        }

        let mut counts = BTreeMap::new();
        for (database, _) in &places {
            *counts.entry(database.clone()).or_default() += 1;
        }
        let full = wanted.in_full(&counts, Some(&self.database), Depth::limit(Engine::MongoDb));
        let is_wanted = |collection: &Collection| match &wanted.tables {
            Some(names) => names.contains(&collection.name),
            None => true,
        };
        places.retain(|(_, collection)| is_wanted(collection));
        let (places, brief): (Vec<_>, Vec<_>) =
            places.into_iter().enumerate().partition(|(_, (database, _))| full.contains(database));

        let lanes = places.len().div_ceil(COLLECTIONS_PER_LANE).clamp(1, LANES);
        let mut parts: Vec<Vec<_>> = (0..lanes).map(|_| Vec::new()).collect();
        for (lane, place) in places.into_iter().enumerate() {
            parts[lane % lanes].push(place);
        }
        let first = parts.remove(0);
        let others = stream::iter(parts).map(|part| {
            let mut lane = self.lane();
            async move { lane.tables(part).await }
        });
        let others = others.buffer_unordered(LANES).collect::<Vec<_>>();
        let others = others.await;
        let mut tables = self.tables(first).await?;
        tables.extend(brief.into_iter().map(|(index, (database, collection))| {
            let table = Table { is_brief: true, ..Table::new(&collection.name, collection.table_kind()) };
            (index, database, table)
        }));
        for part in others {
            tables.extend(part?);
        }
        tables.sort_by_key(|(index, ..)| *index);

        let mut schemas: Vec<Schema> = databases.into_iter().map(|name| Schema { name, ..Schema::default() }).collect();
        for (_, database, table) in tables {
            if let Some(schema) = schemas.iter_mut().find(|schema| schema.name == database) {
                schema.tables.push(table);
            }
        }
        schemas.iter_mut().for_each(|schema| schema.tables.sort_by(|a, b| a.name.cmp(&b.name)));
        Ok(Catalog { default_schema: Some(self.database.clone()), schemas, left_out, hidden, ..Catalog::default() })
    }

    /// Another connection of the same kind, which only connects when it has something to do.
    fn lane(&self) -> Self {
        Self {
            server: self.server.clone(),
            stream: None,
            writer: None,
            changed_at: None,
            at: Arc::default(),
            session: bson::Uuid::new(),
            transactions: 0,
            transaction: Document::new(),
            database: self.database.clone(),
            only: self.only.clone(),
            read_only: self.read_only,
            cancelled: self.cancelled.clone(),
            notices: Vec::new(),
        }
    }

    /// Everything in a database that has documents.
    pub async fn collections(&mut self, database: &str) -> Result<Vec<Collection>> {
        let reply = self.command(database, doc! { "listCollections": 1, "authorizedCollections": true }).await;
        let reply = match reply {
            // It only goes with this for users with few rights.
            Err(error) if error.message.contains("not authorized") => {
                self.command(database, doc! { "listCollections": 1, "authorizedCollections": true, "nameOnly": true })
                    .await?
            }
            reply => reply?,
        };
        let collection = |mut found: Document| {
            let name = found.get_str("name").ok()?.to_owned();
            let options = found.remove("options").and_then(|options| options.as_document().cloned());
            Some(Collection {
                kind: found.get_str("type").unwrap_or("collection").to_owned(),
                options: options.unwrap_or_default(),
                name,
            })
        };
        let found = self.all(reply).await?.into_iter().filter_map(collection);
        // The server keeps things of its own in these, such as the parts of time series.
        Ok(found.filter(|found| !found.name.starts_with("system.")).collect())
    }

    async fn tables(&mut self, places: Vec<(usize, (String, Collection))>) -> Result<Vec<(usize, String, Table)>> {
        let mut tables = Vec::with_capacity(places.len());
        for (index, (database, collection)) in places {
            let columns = self.columns(&database, &collection).await?;
            let indexes = match collection.table_kind() {
                TableKind::Table => self.indexes(&database, &collection.name).await?,
                _ => Vec::new(),
            };
            let indexes = indexes.iter().map(index_of).collect();
            let table = Table { columns, indexes, ..Table::new(&collection.name, collection.table_kind()) };
            tables.push((index, database, table));
        }
        Ok(tables)
    }

    /// The fields that some of the documents have. Only their names and types come over the network.
    async fn columns(&mut self, database: &str, collection: &Collection) -> Result<Vec<ColumnInfo>> {
        let is_table = collection.table_kind() == TableKind::Table;
        let some = if is_table {
            doc! { "$sample": { "size": SAMPLE } }
        } else {
            doc! { "$limit": SAMPLE }
        };
        let types = doc! { "$map": {
            "input": { "$objectToArray": "$$ROOT" },
            "in": { "k": "$$this.k", "t": { "$type": "$$this.v" } },
        } };
        let command = doc! {
            "aggregate": &collection.name,
            "pipeline": [some, { "$project": { "_id": 0, "fields": types } }],
            "cursor": {},
            "maxTimeMS": LONGEST_LOOK,
        };
        let found = match self.command(database, command).await {
            Ok(reply) => self.all(reply).await,
            Err(error) => Err(error),
        };
        // The collection is still there, only nobody knows what is in it.
        let found = match found {
            Err(error) if error.kind == crate::ErrorKind::Query => Vec::new(),
            found => found?,
        };
        let mut columns: Vec<(String, &'static str)> = vec![("_id".into(), "null")];
        let mut places = HashMap::from([("_id".to_owned(), 0)]);
        for document in &found {
            for field in document.get_array("fields").into_iter().flatten().filter_map(Bson::as_document) {
                let (Ok(name), Ok(type_name)) = (field.get_str("k"), field.get_str("t")) else { continue };
                let new = known_type(type_name);
                match places.get(name) {
                    Some(&place) => {
                        let (_, known) = &mut columns[place];
                        if !known.is_empty() {
                            *known = shell::common_type(known, new);
                        }
                    }
                    None if columns.len() == MOST_COLUMNS => {}
                    None => {
                        places.insert(name.to_owned(), columns.len());
                        columns.push((name.to_owned(), new));
                    }
                }
            }
        }
        let column = |(name, type_name): (String, &'static str)| ColumnInfo {
            primary_key: collection.is_key(&name),
            not_null: name == "_id",
            type_name: match type_name {
                "null" if name == "_id" => "objectId".into(),
                "" => "mixed".into(),
                known => known.to_owned(),
            },
            name,
            ..ColumnInfo::default()
        };
        Ok(columns.into_iter().map(column).collect())
    }

    async fn indexes(&mut self, database: &str, collection: &str) -> Result<Vec<Document>> {
        match self.command(database, doc! { "listIndexes": collection }).await {
            Ok(reply) => self.all(reply).await,
            // Users may not have the right to see them.
            Err(error) if error.kind == crate::ErrorKind::Query => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    /// The statements that make a collection again, without its documents.
    pub async fn definition(&mut self, database: &str, name: &str) -> Result<String> {
        let found = self.collections(database).await?.into_iter().find(|found| found.name == name);
        let mut found = found.ok_or_else(|| DbError::query(format!("{name} does not exist any more")))?;
        let text = |value: Bson| types::node(value).to_shell();
        let own = format!("db.getSiblingDB({})", text(database.into()));
        if found.kind == "view" {
            let source = found.options.remove("viewOn").unwrap_or_default();
            let stages = found.options.remove("pipeline").unwrap_or_default();
            let options =
                if found.options.is_empty() { String::new() } else { format!(", {}", text(found.options.into())) };
            return Ok(format!(
                "{own}.createView({}, {}, {}{options});\n",
                text(name.into()),
                text(source),
                text(stages)
            ));
        }
        let options =
            if found.options.is_empty() { String::new() } else { format!(", {}", text(found.options.into())) };
        let mut all = format!("{own}.createCollection({}{options});\n", text(name.into()));
        for mut index in self.indexes(database, name).await? {
            // Every collection has this one, and the others are told apart by their version.
            if index.get_str("name").is_ok_and(|name| name == "_id_") {
                continue;
            }
            index.remove("v");
            index.remove("ns");
            let key = index.remove("key").unwrap_or_default();
            all.push_str(&format!(
                "{}.createIndex({}, {});\n",
                collection_path(database, name),
                text(key),
                text(index.into())
            ));
        }
        Ok(all)
    }
}

/// The names that the server has for types, with those of the grid where it has only one for several.
fn known_type(name: &str) -> &'static str {
    const KNOWN: &[&str] = &[
        "array",
        "binData",
        "bool",
        "date",
        "decimal",
        "double",
        "int",
        "javascript",
        "long",
        "maxKey",
        "minKey",
        "null",
        "object",
        "objectId",
        "regex",
        "string",
        "timestamp",
    ];
    match name {
        "undefined" => "null",
        _ => KNOWN.iter().find(|known| **known == name).copied().unwrap_or(""),
    }
}

fn index_of(found: &Document) -> Index {
    let name = found.get_str("name").unwrap_or_default().to_owned();
    let is_id = name == "_id_";
    Index {
        unique: is_id || found.get_bool("unique").unwrap_or_default(),
        constraint: is_id,
        partial: found.contains_key("partialFilterExpression") || found.get_bool("sparse").unwrap_or_default(),
        columns: found.get_document("key").map(|key| key.keys().cloned().collect()).unwrap_or_default(),
        name,
        ..Index::default()
    }
}
