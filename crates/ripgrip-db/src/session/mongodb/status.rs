//! How the server is doing, and what runs on it.

use bson::{Bson, Document, doc};

use super::{Connection, commands::whole, types};
use crate::{
    Column, DbError, Result, ResultSet, Value, ValueKind,
    status::{Fact, Measure, ServerStatus, StatusList, Stop, fact, share},
};

/// A part of a document, such as `connections.current`.
fn part<'a>(document: &'a Document, path: &str) -> Option<&'a Bson> {
    let (first, rest) = path.split_once('.').map_or((path, None), |(first, rest)| (first, Some(rest)));
    match (document.get(first)?, rest) {
        (Bson::Document(inner), Some(rest)) => part(inner, rest),
        (value, None) => Some(value),
        _ => None,
    }
}

fn number(document: &Document, path: &str) -> u64 {
    part(document, path).and_then(whole).and_then(|number| u64::try_from(number).ok()).unwrap_or_default()
}

fn text(document: &Document, path: &str) -> Value {
    part(document, path).and_then(Bson::as_str).map_or(Value::Null, |text| Value::Text(text.to_owned()))
}

fn count(document: &Document, path: &str) -> Value {
    let found = part(document, path).and_then(whole);
    found.map_or(Value::Null, |number| Value::Number(number.to_string()))
}

impl Connection {
    /// Everybody may ask this, unlike for the status.
    pub async fn version(&mut self) -> Result<String> {
        let found = self.command("admin", doc! { "buildInfo": 1 }).await?;
        Ok(found.get_str("version").unwrap_or_default().to_owned())
    }

    pub async fn status(&mut self) -> Result<ServerStatus> {
        let facts = match self.command("admin", doc! { "serverStatus": 1 }).await {
            // Most users only have rights in their own databases, but there is something to tell them too.
            Err(error) if is_refused(&error) => vec![fact("Version", Measure::Text(self.version().await?))],
            found => facts(&found?),
        };
        let lists = vec![
            StatusList { name: "Operations", rows: self.operations().await, stops: &[Stop::Query] },
            StatusList { name: "Databases", rows: self.sizes().await, stops: &[] },
        ];
        Ok(ServerStatus { facts, lists })
    }

    /// What clients run now.
    pub async fn operations(&mut self) -> Result<ResultSet> {
        let stages = [
            doc! { "$currentOp": { "allUsers": true } },
            // Threads of the server itself have no client.
            doc! { "$match": { "client": { "$exists": true }, "op": { "$ne": "none" } } },
        ];
        let found = self.command("admin", doc! { "aggregate": 1, "pipeline": stages.to_vec(), "cursor": {} }).await;
        let found = match found {
            // Without the right to see all of them, everybody sees their own.
            Err(error) if is_refused(&error) => {
                let own = doc! { "aggregate": 1, "pipeline": [{ "$currentOp": {} }], "cursor": {} };
                self.command("admin", own).await?
            }
            found => found?,
        };
        let own = Bson::from(self.session);
        let mut rows = Vec::new();
        for operation in self.all(found).await? {
            // This question is one too.
            if part(&operation, "lsid.id") == Some(&own) {
                continue;
            }
            let user = operation.get_array("effectiveUsers").ok().and_then(|users| users.first()?.as_document());
            let milliseconds = part(&operation, "microsecs_running").and_then(whole).unwrap_or_default() / 1000;
            let command = operation.get_document("command").ok().map(|command| {
                let own = |name: &str| !name.starts_with('$') && !matches!(name, "lsid" | "txnNumber");
                let command = command.iter().filter(|(name, _)| own(name));
                let command: Document = command.map(|(name, value)| (name.clone(), value.clone())).collect();
                Value::Text(types::node(command.into()).to_shell())
            });
            rows.push(vec![
                part(&operation, "opid").map_or(Value::Null, |id| match whole(id) {
                    Some(id) => Value::Number(id.to_string()),
                    // A router names the shard as well.
                    None => Value::Text(id.as_str().unwrap_or_default().to_owned()),
                }),
                user.map_or(Value::Null, |user| text(user, "user")),
                text(&operation, "client"),
                text(&operation, "appName"),
                text(&operation, "op"),
                text(&operation, "ns"),
                Value::Text(if operation.get_bool("active").unwrap_or_default() { "active" } else { "idle" }.into()),
                Value::Number(milliseconds.to_string()),
                command.unwrap_or(Value::Null),
                text(&operation, "planSummary"),
            ]);
        }
        let columns = [
            ("id", ValueKind::Number),
            ("user", ValueKind::Text),
            ("client", ValueKind::Text),
            ("application", ValueKind::Text),
            ("kind", ValueKind::Text),
            ("collection", ValueKind::Text),
            ("state", ValueKind::Text),
            ("ms", ValueKind::Number),
            ("query", ValueKind::Text),
            ("plan", ValueKind::Text),
        ];
        Ok(result(&columns, rows))
    }

    async fn sizes(&mut self) -> Result<ResultSet> {
        let found = self.command("admin", doc! { "listDatabases": 1 }).await?;
        let mut rows = Vec::new();
        for database in found.get_array("databases").into_iter().flatten().filter_map(Bson::as_document) {
            let name = database.get_str("name").unwrap_or_default();
            // Not every user may see how many documents there are.
            let more = self.command(name, doc! { "dbStats": 1 }).await.unwrap_or_default();
            rows.push(vec![
                text(database, "name"),
                count(database, "sizeOnDisk"),
                count(&more, "collections"),
                count(&more, "objects"),
                count(&more, "dataSize"),
                count(&more, "indexSize"),
            ]);
        }
        let columns = [
            ("database", ValueKind::Text),
            ("bytes on disk", ValueKind::Number),
            ("collections", ValueKind::Number),
            ("documents", ValueKind::Number),
            ("bytes of data", ValueKind::Number),
            ("bytes of indexes", ValueKind::Number),
        ];
        Ok(result(&columns, rows))
    }

    /// Stops one operation. The server also says yes if there is no such one any more.
    pub async fn stop(&mut self, id: &str) -> Result<bool> {
        let Ok(id) = id.parse::<i64>() else { return Ok(false) };
        self.command("admin", doc! { "killOp": 1, "op": id }).await.map(|_| true)
    }
}

fn is_refused(error: &DbError) -> bool {
    error.message.contains("not authorized")
}

fn facts(found: &Document) -> Vec<Fact> {
    let shown = |path: &str| text(found, path).display().unwrap_or_default();
    let is_primary = part(found, "repl.isWritablePrimary").or_else(|| part(found, "repl.ismaster"));
    let role = match is_primary {
        _ if shown("process") == "mongos" => "Router",
        Some(Bson::Boolean(true)) => "Primary",
        Some(_) => "Secondary",
        None => "Alone",
    };
    let connections = number(found, "connections.current");
    let operations: u64 = ["insert", "query", "update", "delete", "getmore", "command"]
        .iter()
        .map(|name| number(found, &format!("opcounters.{name}")))
        .sum();
    let waiting = number(found, "globalLock.currentQueue.total");
    let mut facts = vec![
        fact("Version", Measure::Text(shown("version"))),
        fact("Running for", Measure::Seconds(number(found, "uptime"))),
        fact("Role", Measure::Text(role.into())),
        fact("Connections", Measure::CountOf(connections, connections + number(found, "connections.available"))),
        fact("Active Sessions", Measure::Count(number(found, "connections.active"))),
        fact("Waiting for Locks", Measure::Count(waiting)),
        fact("Operations per Second", Measure::Total(operations)),
        fact("Memory", Measure::Bytes(number(found, "mem.resident") << 20)),
    ];
    let cache = "wiredTiger.cache";
    let most = number(found, &format!("{cache}.maximum bytes configured"));
    if most > 0 {
        let used = number(found, &format!("{cache}.bytes currently in the cache"));
        facts.push(fact("Cache", Measure::BytesOf(used, most)));
        let wanted = number(found, &format!("{cache}.pages requested from the cache"));
        let read = number(found, &format!("{cache}.pages read into cache"));
        facts.extend(share(wanted.saturating_sub(read), read).map(|hits| fact("Cache Hits", hits)));
    }
    facts
}

fn result(columns: &[(&str, ValueKind)], rows: Vec<Vec<Value>>) -> ResultSet {
    let column = |(name, kind): &(&str, ValueKind)| {
        let (name, type_name) = ((*name).to_owned(), String::new());
        Column { name, type_name, kind: *kind, origin: None }
    };
    ResultSet { columns: columns.iter().map(column).collect(), rows, ..ResultSet::default() }
}
