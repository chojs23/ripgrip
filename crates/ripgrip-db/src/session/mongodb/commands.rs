//! Turns the calls of the shell into commands of the server.

use std::time::Duration;

use bson::{Bson, Document, doc};

use super::{Connection, Finish, Sink, server::accepted, types};
use crate::{
    DbError, ErrorKind, Result, Window,
    document::Node,
    shell::{Call, Chain},
};

/// The calls of collections that `explain` can go with.
const HAVE_PLANS: &[&str] = &[
    "find",
    "findOne",
    "aggregate",
    "count",
    "countDocuments",
    "estimatedDocumentCount",
    "distinct",
    "findOneAndUpdate",
    "findOneAndReplace",
    "findOneAndDelete",
    "findAndModify",
    "updateOne",
    "updateMany",
    "update",
    "replaceOne",
    "deleteOne",
    "deleteMany",
    "remove",
];

/// The arguments of one call, in their order.
struct Arguments {
    name: String,
    at: usize,
    left: std::vec::IntoIter<Node>,
}

impl Arguments {
    fn of(call: Call) -> Self {
        Self { name: call.name, at: call.at, left: call.arguments.into_iter() }
    }

    fn next(&mut self) -> Result<Option<Bson>> {
        self.left.next().map(types::bson).transpose()
    }

    /// The next one, which can be left out.
    fn document(&mut self) -> Result<Document> {
        match self.next()? {
            None | Some(Bson::Null) => Ok(Document::new()),
            Some(Bson::Document(document)) => Ok(document),
            Some(other) => Err(self.wrong("a document", &other)),
        }
    }

    fn needed(&mut self, what: &str) -> Result<Bson> {
        let missing = format!("{} needs {what}", self.name);
        self.next()?.ok_or_else(|| self.problem(missing))
    }

    fn needed_document(&mut self, what: &str) -> Result<Document> {
        match self.needed(what)? {
            Bson::Document(document) => Ok(document),
            other => Err(self.wrong("a document", &other)),
        }
    }

    fn text(&mut self, what: &str) -> Result<String> {
        match self.needed(what)? {
            Bson::String(text) => Ok(text),
            other => Err(self.wrong("a text", &other)),
        }
    }

    fn count(&mut self) -> Result<i64> {
        let given = self.needed("a number")?;
        whole(&given).ok_or_else(|| self.wrong("a whole number", &given))
    }

    fn wrong(&self, wanted: &str, given: &Bson) -> DbError {
        self.problem(format!("{} needs {wanted} in place of {}", self.name, types::node(given.clone()).to_shell()))
    }

    fn problem(&self, message: String) -> DbError {
        DbError { position: Some(self.at), ..DbError::query(message) }
    }
}

pub fn whole(value: &Bson) -> Option<i64> {
    match value {
        Bson::Int32(number) => Some((*number).into()),
        Bson::Int64(number) => Some(*number),
        #[expect(clippy::cast_possible_truncation, reason = "only whole numbers get here")]
        Bson::Double(number) if number.fract() == 0.0 => Some(*number as i64),
        _ => None,
    }
}

/// Whether an option is switched on. Many people write `{multi: 1}`, which is as good as `true` in the shell.
fn is_on(option: &Bson) -> bool {
    match option {
        Bson::Boolean(is_on) => *is_on,
        Bson::Null | Bson::Undefined => false,
        other => whole(other) != Some(0),
    }
}

/// The number type that the server has for this.
fn count(number: usize) -> i64 {
    i64::try_from(number).unwrap_or(i64::MAX)
}

/// Adds fields after others, and takes the place of those that are there.
fn with(mut command: Document, options: Document) -> Document {
    command.extend(options);
    command
}

/// The same for a write. No option can take the place of what the call itself says, such as its filter.
fn with_more(mut command: Document, options: Document) -> Document {
    let more: Document = options.into_iter().filter(|(name, _)| !command.contains_key(name)).collect();
    command.extend(more);
    command
}

/// What a write has done.
struct Written {
    /// Matched or added.
    count: u64,
    changed: Option<u64>,
    added: Vec<Bson>,
}

impl Connection {
    pub async fn run(&mut self, chain: Chain, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        let database = chain.database.unwrap_or_else(|| self.database.clone());
        let mut calls = chain.calls.into_iter();
        let Some(mut first) = calls.next() else {
            return Err(DbError::query("A call has to follow, such as find()"));
        };
        // `db.orders.explain("executionStats").find(…)`
        let mut explained = None;
        if first.name == "explain" && chain.collection.is_some() {
            explained = Some(Arguments::of(first).next()?.unwrap_or_else(|| "queryPlanner".into()));
            first = calls.next().ok_or_else(|| DbError::query("A call has to follow explain()"))?;
        }
        let mut rest = Vec::new();
        for call in calls {
            match call.name.as_str() {
                "explain" => explained = Some(Arguments::of(call).next()?.unwrap_or_else(|| "queryPlanner".into())),
                // A console shows all documents in this way already.
                "pretty" | "toArray" => {}
                _ => rest.push(call),
            }
        }
        if explained.is_some() && !HAVE_PLANS.contains(&first.name.as_str()) {
            // All others would simply run, such as `db.orders.explain().drop()`.
            let message = format!("{} has no plan to explain, so nothing was run", first.name);
            return Err(DbError { position: Some(first.at), ..DbError::query(message) });
        }
        let mut asked = Asked { database, explained, window };
        match chain.collection {
            Some(collection) if first.name == "find" => self.find(&mut asked, &collection, first, rest, sink).await,
            Some(collection) if first.name == "aggregate" => {
                self.aggregate(&asked, collection.into(), first, rest, sink).await
            }
            None if first.name == "aggregate" && !chain.of_replica_set => {
                self.aggregate(&asked, Bson::Int32(1), first, rest, sink).await
            }
            _ if !rest.is_empty() => {
                let at = Some(rest[0].at);
                let message = format!("{} cannot follow {}", rest[0].name, first.name);
                Err(DbError { position: at, ..DbError::query(message) })
            }
            Some(collection) => self.of_collection(&asked, &collection, first, sink).await,
            None if chain.of_replica_set => self.of_replica_set(&first, window, sink).await,
            None => self.of_database(&asked, first, sink).await,
        }
    }

    /// Runs a command, or only asks the server how it would do that.
    async fn ask(&mut self, asked: &Asked, command: Document) -> Result<Document> {
        let command = match &asked.explained {
            Some(verbosity) => doc! { "explain": command, "verbosity": verbosity.clone() },
            None => command,
        };
        self.command(&asked.database, command).await
    }

    async fn find(
        &mut self,
        asked: &mut Asked,
        collection: &str,
        call: Call,
        rest: Vec<Call>,
        sink: &mut dyn Sink,
    ) -> Result<Finish> {
        let mut arguments = Arguments::of(call);
        let (filter, projection) = (arguments.document()?, arguments.document()?);
        let mut command = doc! { "find": collection, "filter": filter };
        if !projection.is_empty() {
            command.insert("projection", projection);
        }
        command.extend(arguments.document()?);
        let mut counts = false;
        for call in rest {
            let mut arguments = Arguments::of(call);
            let (name, value) = match arguments.name.as_str() {
                "sort" => ("sort", arguments.needed_document("the fields to sort by")?.into()),
                "projection" | "project" => ("projection", arguments.needed_document("fields")?.into()),
                "limit" => ("limit", arguments.count()?.into()),
                "skip" => ("skip", arguments.count()?.into()),
                "batchSize" => ("batchSize", arguments.count()?.into()),
                "maxTimeMS" => ("maxTimeMS", arguments.count()?.into()),
                "hint" => ("hint", arguments.needed("an index")?),
                "comment" => ("comment", arguments.needed("a text")?),
                "collation" => ("collation", arguments.needed("a collation")?),
                "min" => ("min", arguments.needed("a document")?),
                "max" => ("max", arguments.needed("a document")?),
                "allowDiskUse" => ("allowDiskUse", arguments.next()?.unwrap_or(Bson::Boolean(true))),
                "count" | "size" | "itcount" => {
                    counts = true;
                    continue;
                }
                name => return Err(arguments.problem(format!("{name} cannot follow find"))),
            };
            command.insert(name, value);
        }
        if counts {
            let mut count = doc! { "count": collection, "query": command.remove("filter").unwrap_or_default() };
            for name in ["skip", "limit", "hint", "collation", "maxTimeMS"] {
                if let Some(value) = command.remove(name) {
                    count.insert(name, value);
                }
            }
            let found = self.ask(asked, count).await?;
            return self.show_answer(asked, found, "count", sink);
        }

        // Only what is about to be shown has to come over the network.
        let Window { offset, limit } = asked.window;
        let number = |name: &str| command.get(name).and_then(whole);
        // A limit of -5 is one of 5, but there is no such skip, which the server has to tell.
        let skipped = number("skip").unwrap_or_default();
        let wanted = number("limit").and_then(|n| usize::try_from(n.abs()).ok()).filter(|limit| *limit > 0);
        // One more tells whether there is another page.
        let most = [wanted.map(|wanted| wanted.saturating_sub(offset)), limit.map(|limit| limit + 1)];
        if asked.explained.is_none() {
            if wanted.is_some_and(|wanted| wanted <= offset) && offset > 0 {
                return self.show_all([], Window::ALL, sink);
            }
            command.insert("skip", skipped.saturating_add(count(offset)));
            if let Some(most) = most.into_iter().flatten().min() {
                command.insert("limit", count(most));
            }
        }
        let reply = self.ask(asked, command).await?;
        if asked.explained.is_some() {
            return self.show_all([plan(reply)], asked.window, sink);
        }
        self.show_cursor(reply, asked.window, offset, sink).await
    }

    async fn aggregate(
        &mut self,
        asked: &Asked,
        collection: Bson,
        call: Call,
        rest: Vec<Call>,
        sink: &mut dyn Sink,
    ) -> Result<Finish> {
        let mut arguments = Arguments::of(call);
        // The stages can also come without a list around them.
        let (mut stages, mut options) = (Vec::new(), Document::new());
        match arguments.next()? {
            Some(Bson::Array(found)) => (stages, options) = (found, arguments.document()?),
            Some(first) => {
                stages.push(first);
                while let Some(stage) = arguments.next()? {
                    stages.push(stage);
                }
            }
            None => {}
        }
        for call in rest {
            let mut arguments = Arguments::of(call);
            let stage = match arguments.name.as_str() {
                "sort" => doc! { "$sort": arguments.needed_document("the fields to sort by")? },
                "limit" => doc! { "$limit": arguments.count()? },
                "skip" => doc! { "$skip": arguments.count()? },
                "match" => doc! { "$match": arguments.document()? },
                "project" | "projection" => doc! { "$project": arguments.needed_document("fields")? },
                "allowDiskUse" | "hint" | "maxTimeMS" | "comment" | "collation" => {
                    let value = arguments.next()?.unwrap_or(Bson::Boolean(true));
                    options.insert(arguments.name.clone(), value);
                    continue;
                }
                "itcount" => doc! { "$count": "count" },
                name => return Err(arguments.problem(format!("{name} cannot follow aggregate"))),
            };
            stages.push(stage.into());
        }
        let is_output = |stage: &Bson| {
            stage.as_document().is_some_and(|stage| stage.contains_key("$out") || stage.contains_key("$merge"))
        };
        let writes = stages.iter().any(is_output);
        let Window { offset, limit } = asked.window;
        let is_page = !writes && asked.explained.is_none();
        if is_page && offset > 0 {
            stages.push(doc! { "$skip": count(offset) }.into());
        }
        if let Some(limit) = limit.filter(|_| is_page) {
            stages.push(doc! { "$limit": count(limit + 1) }.into());
        }
        let command = with(doc! { "aggregate": collection, "pipeline": stages, "cursor": {} }, options);
        let reply = self.ask(asked, command).await?;
        if asked.explained.is_some() {
            return self.show_all([plan(reply)], asked.window, sink);
        }
        if writes {
            return Ok(Finish::Done);
        }
        self.show_cursor(reply, asked.window, offset, sink).await
    }

    async fn of_collection(
        &mut self,
        asked: &Asked,
        collection: &str,
        call: Call,
        sink: &mut dyn Sink,
    ) -> Result<Finish> {
        let (database, window) = (asked.database.as_str(), asked.window);
        let mut arguments = Arguments::of(call);
        let name = arguments.name.clone();
        match name.as_str() {
            "findOne" => {
                let (filter, projection) = (arguments.document()?, arguments.document()?);
                let mut command = doc! { "find": collection, "filter": filter, "limit": 1 };
                if !projection.is_empty() {
                    command.insert("projection", projection);
                }
                let reply = self.ask(asked, with(command, arguments.document()?)).await?;
                if asked.explained.is_some() {
                    return self.show_all([plan(reply)], window, sink);
                }
                self.show_cursor(reply, window, 0, sink).await
            }
            "countDocuments" => {
                let (filter, mut options) = (arguments.document()?, arguments.document()?);
                let mut stages = vec![doc! { "$match": filter }];
                for (option, stage) in [("skip", "$skip"), ("limit", "$limit")] {
                    stages.extend(options.remove(option).map(|value| doc! { stage: value }));
                }
                stages.push(doc! { "$group": { "_id": Bson::Null, "count": { "$sum": 1 } } });
                let command = with(doc! { "aggregate": collection, "pipeline": stages, "cursor": {} }, options);
                let reply = self.ask(asked, command).await?;
                if asked.explained.is_some() {
                    return self.show_all([plan(reply)], window, sink);
                }
                let found = self.all(reply).await?.pop();
                let count = found.and_then(|mut found| found.remove("count")).unwrap_or(Bson::Int32(0));
                self.show_all([doc! { "count": count }], window, sink)
            }
            "count" | "estimatedDocumentCount" => {
                let mut command = doc! { "count": collection };
                // The other one takes no filter.
                if name == "count" {
                    command.insert("query", arguments.document()?);
                }
                let found = self.ask(asked, with(command, arguments.document()?)).await?;
                self.show_answer(asked, found, "count", sink)
            }
            "distinct" => {
                let field = arguments.text("the name of a field")?;
                let command = doc! { "distinct": collection, "key": &field, "query": arguments.document()? };
                let found = self.ask(asked, with(command, arguments.document()?)).await?;
                if asked.explained.is_some() {
                    return self.show_all([plan(found)], window, sink);
                }
                let values = found.get_array("values").cloned().unwrap_or_default();
                self.show_all(values.into_iter().map(|value| doc! { field.clone(): value }), window, sink)
            }
            "getIndexes" | "getIndices" => {
                let reply = self.command(database, doc! { "listIndexes": collection }).await?;
                let found = self.all(reply).await?;
                self.show_all(found, window, sink)
            }
            "stats" => {
                let command = with(doc! { "collStats": collection }, arguments.document()?);
                let found = self.command(database, command).await?;
                self.show_all([plan(found)], window, sink)
            }
            "validate" => {
                let command = with(doc! { "validate": collection }, arguments.document()?);
                let found = self.command(database, command).await?;
                self.show_all([plan(found)], window, sink)
            }

            "createIndex" => {
                let key = arguments.needed_document("the fields of the index")?;
                let options = arguments.document()?;
                let named = doc! { "key": key.clone(), "name": index_name(&key) };
                let index = with(named, options);
                let shown = index.get_str("name").unwrap_or_default().to_owned();
                self.command(database, doc! { "createIndexes": collection, "indexes": [index] }).await?;
                self.notices.push(format!("Created the index {shown}"));
                Ok(Finish::Done)
            }
            "dropIndex" | "dropIndexes" => {
                let index = arguments.next()?;
                if name == "dropIndex" && index.is_none() {
                    return Err(arguments.problem("dropIndex needs the name of an index".into()));
                }
                let index = index.unwrap_or_else(|| "*".into());
                self.command(database, doc! { "dropIndexes": collection, "index": index }).await?;
                Ok(Finish::Done)
            }
            "drop" => {
                self.command(database, doc! { "drop": collection }).await?;
                Ok(Finish::Done)
            }
            "renameCollection" => {
                let to = arguments.text("the new name")?;
                let replaces = arguments.next()?.unwrap_or(Bson::Boolean(false));
                let command = doc! {
                    "renameCollection": format!("{database}.{collection}"),
                    "to": format!("{database}.{to}"),
                    "dropTarget": replaces,
                };
                self.command("admin", command).await?;
                Ok(Finish::Done)
            }

            "findOneAndUpdate" | "findOneAndReplace" | "findOneAndDelete" | "findAndModify" => {
                let command = find_and_modify(collection, &mut arguments)?;
                let mut found = self.ask(asked, command).await?;
                if asked.explained.is_some() {
                    return self.show_all([plan(found)], window, sink);
                }
                let document = found.remove("value").and_then(|value| value.as_document().cloned());
                self.show_all(document, window, sink)
            }
            "bulkWrite" => {
                let Bson::Array(operations) = arguments.needed("a list of operations")? else {
                    return Err(arguments.problem("bulkWrite needs a list of operations".into()));
                };
                let options = arguments.document()?;
                let in_order = options.get("ordered").is_none_or(is_on);
                let concern = options.get("writeConcern");
                let commands = operations.iter().map(|operation| {
                    let mut command = operation_of_bulk(collection, &arguments, operation)?;
                    command.extend(concern.map(|concern| ("writeConcern".to_owned(), concern.clone())));
                    Ok(command)
                });
                // If one of them is written wrongly, none of them runs.
                let commands = commands.collect::<Result<Vec<_>>>()?;
                let (mut count, mut saved, mut problem) = (0, 0_usize, None);
                for (index, command) in commands.into_iter().enumerate() {
                    match self.write(database, command).await {
                        Ok(written) => (count, saved) = (count + written.count, saved + 1),
                        Err(error) if !in_order && error.kind == ErrorKind::Query => problem = problem.or(Some(error)),
                        Err(error) => return Err(after(index, error)),
                    }
                }
                problem.map_or(Ok(Finish::Affected(count)), |error| Err(besides(saved, error)))
            }
            _ => {
                let command = writing(collection, &mut arguments)?
                    .ok_or_else(|| arguments.problem(format!("Collections have no {name} here")))?;
                if asked.explained.is_some() {
                    let found = self.ask(asked, command).await?;
                    return self.show_all([plan(found)], window, sink);
                }
                let written = self.write(database, command).await?;
                if let [id] = written.added.as_slice() {
                    self.notices.push(format!("Added _id {}", types::node(id.clone()).to_shell()));
                }
                if let Some(changed) = written.changed.filter(|changed| *changed < written.count) {
                    self.notices.push(format!("{} of {} are different now", changed, written.count));
                }
                Ok(Finish::Affected(written.count))
            }
        }
    }

    /// Runs `insert`, `update` or `delete`.
    async fn write(&mut self, database: &str, command: Document) -> Result<Written> {
        let id = |document: &Bson| document.as_document()?.get("_id").cloned();
        let documents = command.get_array("documents").map(|documents| documents.iter().filter_map(id).collect());
        let in_order = command.get_bool("ordered").unwrap_or(true);
        let reply = self.send(database, command, Duration::ZERO).await?;
        let saved = reply.get("n").and_then(whole).filter(|_| reply.contains_key("writeErrors")).unwrap_or_default();
        let reply = accepted(reply).map_err(|error| match usize::try_from(saved).unwrap_or_default() {
            saved if in_order => after(saved, error),
            saved => besides(saved, error),
        })?;
        let number = |name: &str| reply.get(name).and_then(whole).and_then(|number| u64::try_from(number).ok());
        let upserted = reply.get_array("upserted").cloned().unwrap_or_default();
        let is_update = reply.contains_key("nModified");
        Ok(Written {
            count: number("n").unwrap_or_default(),
            changed: is_update.then(|| number("nModified").unwrap_or_default() + upserted.len() as u64),
            added: documents.unwrap_or_else(|_| upserted.iter().filter_map(id).collect()),
        })
    }

    async fn of_database(&mut self, asked: &Asked, call: Call, sink: &mut dyn Sink) -> Result<Finish> {
        let (database, window) = (asked.database.as_str(), asked.window);
        let mut arguments = Arguments::of(call);
        let name = arguments.name.clone();
        // The users of a database, as commands take them: `{createUser: "ada", pwd: …}`
        let about = |command: &str, name: String, more: Document| with(doc! { command: name }, more);
        let command = match name.as_str() {
            "runCommand" | "adminCommand" => {
                let command = match arguments.needed("a command")? {
                    Bson::Document(command) => command,
                    Bson::String(name) => doc! { name: 1 },
                    other => return Err(arguments.wrong("a command", &other)),
                };
                let database = if name == "adminCommand" { "admin" } else { database };
                let reply = self.command(database, command).await?;
                // Other commands also have something of this name.
                if reply.get_document("cursor").is_ok_and(|cursor| cursor.contains_key("firstBatch")) {
                    return self.show_cursor(reply, window, 0, sink).await;
                }
                return self.show_all([plan(reply)], window, sink);
            }
            "getCollectionNames" => return self.show_collections(database, window, sink).await,
            "getCollectionInfos" => {
                let command = doc! { "listCollections": 1, "filter": arguments.document()? };
                let reply = self.command(database, command).await?;
                return self.show_cursor(reply, window, 0, sink).await;
            }
            "currentOp" => {
                let stages = [doc! { "$currentOp": { "allUsers": true } }, doc! { "$match": arguments.document()? }];
                let command = doc! { "aggregate": 1, "pipeline": stages, "cursor": {} };
                let reply = self.command("admin", command).await?;
                return self.show_cursor(reply, window, 0, sink).await;
            }
            "getUsers" | "getRoles" => {
                let (command, list) = if name == "getUsers" { ("usersInfo", "users") } else { ("rolesInfo", "roles") };
                let found = self.command(database, with(doc! { command: 1 }, arguments.document()?)).await?;
                let found = found.get_array(list).cloned().unwrap_or_default();
                return self.show_all(found.iter().filter_map(|user| user.as_document().cloned()), window, sink);
            }
            "getName" => return self.show_all([doc! { "name": database }], window, sink),
            "version" => {
                let found = self.command("admin", doc! { "buildInfo": 1 }).await?;
                return self.show_answer(asked, found, "version", sink);
            }
            "stats" | "serverStatus" | "hello" | "isMaster" | "hostInfo" => {
                let command = if name == "stats" { "dbStats" } else { name.as_str() };
                let mut command = doc! { command: 1 };
                match arguments.next()? {
                    Some(Bson::Document(options)) => command.extend(options),
                    Some(scale) => drop(command.insert("scale", scale)),
                    None => {}
                }
                let found = self.command(database, command).await?;
                return self.show_all([plan(found)], window, sink);
            }

            "createCollection" => about("create", arguments.text("a name")?, arguments.document()?),
            "createView" => {
                let (view, source) = (arguments.text("a name")?, arguments.text("the name of a collection")?);
                let stages = match arguments.next()? {
                    Some(Bson::Array(stages)) => stages,
                    Some(stage) => vec![stage],
                    None => Vec::new(),
                };
                let command = doc! { "create": view, "viewOn": source, "pipeline": stages };
                with(command, arguments.document()?)
            }
            "dropDatabase" => doc! { "dropDatabase": 1 },
            "createUser" | "createRole" => {
                let mut user = arguments.needed_document("a document")?;
                let field = if name == "createUser" { "user" } else { "role" };
                let Some(Bson::String(who)) = user.remove(field) else {
                    return Err(arguments.problem(format!("{name} needs the field {field}")));
                };
                about(&name, who, user)
            }
            "updateUser" => about(&name, arguments.text("a name")?, arguments.needed_document("a document")?),
            "changeUserPassword" => {
                about("updateUser", arguments.text("a name")?, doc! { "pwd": arguments.text("a password")? })
            }
            "grantRolesToUser" | "revokeRolesFromUser" => {
                about(&name, arguments.text("a name")?, doc! { "roles": arguments.needed("a list of roles")? })
            }
            "dropUser" | "dropRole" => doc! { &name: arguments.text("a name")? },
            "killOp" => {
                let command = doc! { "killOp": 1, "op": arguments.needed("the opid of an operation")? };
                self.command("admin", command).await?;
                return Ok(Finish::Done);
            }
            _ => {
                let hint = "Collections come first, as in db.orders.find()";
                return Err(arguments.problem(format!("db has no {name} here. {hint}")));
            }
        };
        self.command(database, command).await?;
        Ok(Finish::Done)
    }

    async fn of_replica_set(&mut self, call: &Call, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        let found = match call.name.as_str() {
            "status" => self.command("admin", doc! { "replSetGetStatus": 1 }).await?,
            "conf" | "config" => {
                let found = self.command("admin", doc! { "replSetGetConfig": 1 }).await?;
                found.get_document("config").cloned().unwrap_or(found)
            }
            "hello" | "isMaster" => self.command("admin", doc! { "hello": 1 }).await?,
            name => {
                return Err(DbError { position: Some(call.at), ..DbError::query(format!("rs has no {name} here")) });
            }
        };
        self.show_all([plan(found)], window, sink)
    }

    pub async fn show(&mut self, what: &str, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        let database = self.database.clone();
        match what {
            "dbs" | "databases" => {
                let found = self.command("admin", doc! { "listDatabases": 1 }).await?;
                let found = found.get_array("databases").cloned().unwrap_or_default();
                self.show_all(found.iter().filter_map(|found| found.as_document().cloned()), window, sink)
            }
            "collections" | "tables" => self.show_collections(&database, window, sink).await,
            "users" | "roles" => {
                let (command, list) = if what == "users" { ("usersInfo", "users") } else { ("rolesInfo", "roles") };
                let found = self.command(&database, doc! { command: 1 }).await?;
                let found = found.get_array(list).cloned().unwrap_or_default();
                self.show_all(found.iter().filter_map(|found| found.as_document().cloned()), window, sink)
            }
            _ => Err(DbError::query(format!("show has no {what} here. There are dbs, collections, users and roles"))),
        }
    }

    async fn show_collections(&mut self, database: &str, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        let mut names = self.collections(database).await?;
        names.sort_by(|a, b| a.name.cmp(&b.name));
        self.show_all(names.into_iter().map(|found| doc! { "name": found.name, "type": found.kind }), window, sink)
    }

    /// Shows one field of a reply.
    fn show_answer(&self, asked: &Asked, mut found: Document, name: &str, sink: &mut dyn Sink) -> Result<Finish> {
        if asked.explained.is_some() {
            return self.show_all([plan(found)], asked.window, sink);
        }
        let name = if found.contains_key(name) { name } else { "n" };
        let value = found.remove(name).unwrap_or_default();
        let shown = if name == "n" { "count" } else { name };
        self.show_all([doc! { shown: value }], asked.window, sink)
    }

    /// Runs one of the statements that [`crate::edit`] writes, and tells how many documents it was for.
    pub async fn write_one(&mut self, chain: Chain) -> Result<u64> {
        let database = chain.database.unwrap_or_else(|| self.database.clone());
        let (Some(collection), Some(call)) = (chain.collection, chain.calls.into_iter().next()) else {
            return Err(DbError::query("This does not write to a collection"));
        };
        let mut arguments = Arguments::of(call);
        let command = writing(&collection, &mut arguments)?;
        let command = command.ok_or_else(|| arguments.problem(format!("{} does not write", arguments.name)))?;
        Ok(self.write(&database, command).await?.count)
    }
}

/// What a statement is about, besides its calls.
struct Asked {
    database: String,
    /// How much the server should tell about its plan, in place of running it.
    explained: Option<Bson>,
    window: Window,
}

/// A reply without what every one of them has.
fn plan(mut reply: Document) -> Document {
    // Some have nothing else to say.
    if reply.keys().all(|name| matches!(name.as_str(), "ok" | "$clusterTime" | "operationTime")) {
        return doc! { "ok": reply.remove("ok").unwrap_or_default() };
    }
    for name in ["ok", "$clusterTime", "operationTime", "lastCommittedOpTime"] {
        reply.remove(name);
    }
    reply
}

/// As all tools name an index that got no name: `status_1_placed_-1`
fn index_name(key: &Document) -> String {
    let part = |(name, value): (&String, &Bson)| match value {
        Bson::String(kind) => format!("{name}_{kind}"),
        value => format!("{name}_{}", whole(value).unwrap_or(1)),
    };
    key.iter().map(part).collect::<Vec<_>>().join("_")
}

/// Whoever reads the error has to know what has happened already.
pub fn after(count: usize, error: DbError) -> DbError {
    match count {
        0 => error,
        _ => DbError {
            message: format!("{}\nThe {count} before it are saved, and the ones after it are not.", error.message),
            position: None,
            ..error
        },
    }
}

/// The same if a problem does not stop the others.
fn besides(saved: usize, error: DbError) -> DbError {
    match saved {
        0 => error,
        _ => DbError { message: format!("{}\nThe {saved} others are saved.", error.message), ..error },
    }
}

/// The command for a call that writes. `None` if it does not.
fn writing(collection: &str, arguments: &mut Arguments) -> Result<Option<Document>> {
    Ok(Some(match arguments.name.as_str() {
        "insertOne" | "insertMany" | "insert" => {
            let documents = match arguments.needed("a document")? {
                Bson::Array(documents) if arguments.name != "insertOne" => documents,
                Bson::Document(document) if arguments.name != "insertMany" => vec![document.into()],
                other => {
                    let wanted = if arguments.name == "insertMany" { "a list of documents" } else { "a document" };
                    return Err(arguments.wrong(wanted, &other));
                }
            };
            insert(collection, documents, arguments.document()?)
        }
        name @ ("updateOne" | "updateMany" | "update" | "replaceOne") => {
            let [is_replacement, is_many, takes_multi] = ["replaceOne", "updateMany", "update"].map(|one| one == name);
            let filter = arguments.needed_document("a filter")?;
            let change = arguments.needed("an update")?;
            let options = arguments.document()?;
            let is_for_all = is_many || takes_multi && options.get("multi").is_some_and(is_on);
            check_update(arguments, &change, is_replacement)?;
            update(collection, filter, change, is_for_all, options)
        }
        "deleteOne" => delete(collection, arguments.needed_document("a filter")?, 1, arguments.document()?),
        "deleteMany" => delete(collection, arguments.needed_document("a filter")?, 0, arguments.document()?),
        "remove" => {
            let filter = arguments.needed_document("a filter")?;
            let only_one = arguments.next()?.is_some_and(|only_one| match only_one {
                Bson::Document(options) => options.get("justOne").is_some_and(is_on),
                only_one => is_on(&only_one),
            });
            delete(collection, filter, i32::from(only_one), Document::new())
        }
        _ => return Ok(None),
    }))
}

/// The server would replace the whole document if somebody forgets `$set`.
fn check_update(arguments: &Arguments, change: &Bson, is_replacement: bool) -> Result<()> {
    let has_operators = match change {
        Bson::Document(change) => change.keys().next().is_none_or(|name| name.starts_with('$')),
        _ => !is_replacement,
    };
    if has_operators == is_replacement && !change.as_document().is_some_and(Document::is_empty) {
        let message = if is_replacement {
            "replaceOne needs a whole document, and no operators such as $set"
        } else {
            "An update needs operators, as in {$set: {status: \"new\"}}"
        };
        return Err(arguments.problem(message.into()));
    }
    Ok(())
}

fn insert(collection: &str, documents: Vec<Bson>, options: Document) -> Document {
    // The server would add the id as well, but would not tell it.
    let named = documents.into_iter().map(|document| match document {
        Bson::Document(document) if !document.contains_key("_id") => {
            with(doc! { "_id": bson::oid::ObjectId::new() }, document).into()
        }
        other => other,
    });
    with_more(doc! { "insert": collection, "documents": named.collect::<Vec<Bson>>() }, options)
}

fn update(collection: &str, filter: Document, change: Bson, is_for_all: bool, options: Document) -> Document {
    let (options, of_command) = split_options(options);
    let one = with_more(doc! { "q": filter, "u": change, "multi": is_for_all }, options);
    with_more(doc! { "update": collection, "updates": [one] }, of_command)
}

/// Takes out those options that are for the whole command, and not for one of its changes.
fn split_options(options: Document) -> (Document, Document) {
    const OF_COMMAND: [&str; 5] = ["bypassDocumentValidation", "comment", "let", "maxTimeMS", "writeConcern"];
    options.into_iter().partition(|(name, _)| !OF_COMMAND.contains(&name.as_str()))
}

/// With a limit of 0 there is none.
fn delete(collection: &str, filter: Document, limit: i32, options: Document) -> Document {
    let (options, of_command) = split_options(options);
    let one = with_more(doc! { "q": filter, "limit": limit }, options);
    with_more(doc! { "delete": collection, "deletes": [one] }, of_command)
}

fn find_and_modify(collection: &str, arguments: &mut Arguments) -> Result<Document> {
    let mut command = doc! { "findAndModify": collection };
    if arguments.name == "findAndModify" {
        return Ok(with_more(command, arguments.needed_document("a document")?));
    }
    command.insert("query", arguments.needed_document("a filter")?);
    if arguments.name == "findOneAndDelete" {
        command.insert("remove", true);
    } else {
        let change = arguments.needed("an update")?;
        check_update(arguments, &change, arguments.name == "findOneAndReplace")?;
        command.insert("update", change);
    }
    let mut options = arguments.document()?;
    let after = options.remove("returnDocument").is_some_and(|which| which.as_str() == Some("after"));
    let after = after | options.remove("returnNewDocument").is_some_and(|new| is_on(&new));
    if after {
        command.insert("new", true);
    }
    if let Some(projection) = options.remove("projection") {
        command.insert("fields", projection);
    }
    Ok(with_more(command, options))
}

/// One part of `bulkWrite([{insertOne: {document: …}}, …])`.
fn operation_of_bulk(collection: &str, arguments: &Arguments, operation: &Bson) -> Result<Document> {
    let wrong = || arguments.wrong("operations such as {insertOne: {document: …}}", operation);
    let (name, parts) = operation.as_document().and_then(|operation| operation.iter().next()).ok_or_else(wrong)?;
    let mut parts = parts.as_document().cloned().ok_or_else(wrong)?;
    let mut part = |name: &str| parts.remove(name);
    let filter = part("filter").and_then(|filter| filter.as_document().cloned());
    Ok(match name.as_str() {
        "insertOne" => insert(collection, vec![part("document").ok_or_else(wrong)?], Document::new()),
        "updateOne" | "updateMany" | "replaceOne" => {
            let change = part("update").or_else(|| part("replacement")).ok_or_else(wrong)?;
            check_update(arguments, &change, name == "replaceOne")?;
            update(collection, filter.ok_or_else(wrong)?, change, name == "updateMany", parts)
        }
        "deleteOne" => delete(collection, filter.ok_or_else(wrong)?, 1, parts),
        "deleteMany" => delete(collection, filter.ok_or_else(wrong)?, 0, parts),
        _ => return Err(wrong()),
    })
}
