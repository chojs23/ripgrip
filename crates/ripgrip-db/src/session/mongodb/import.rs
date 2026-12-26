//! Puts many documents into a collection: either all of them, or none.
//!
//! A server without others has no transactions, so this remembers what it has added.

use std::time::Duration;

use bson::{Bson, Document, doc, oid::ObjectId};

use super::{Connection, server::accepted, types::node};
use crate::{
    DbError, ErrorKind, Result,
    documents::{DocumentImport, Documents},
};

const BATCH_DOCUMENTS: usize = 1000;
/// A message can have 48 MB.
const BATCH_BYTES: usize = 4 << 20;
const LARGEST_DOCUMENT: usize = 16 << 20;

/// How long a stopped insert has to tell what it has done. The server stops it soon.
const PATIENCE: Duration = Duration::from_secs(5);

/// How often a second stop may hit what cleans up after the first one.
const TRIES: usize = 10;

/// What has to go again if the import does not come to its end.
#[derive(Default)]
struct Added {
    /// These are most of them, and need a tenth of the memory.
    ids: Vec<ObjectId>,
    others: Vec<Bson>,
}

#[derive(Default)]
struct Batch {
    documents: Vec<Bson>,
    ids: Vec<Bson>,
    /// The ids that the file has.
    given: Vec<Bson>,
    lines: Vec<usize>,
}

impl Connection {
    /// `progress` gets the number of documents so far, and stops this by returning `false`.
    pub async fn import(
        &mut self,
        import: &DocumentImport,
        progress: &mut (impl FnMut(usize) -> bool + Send),
    ) -> Result<usize> {
        if self.read_only {
            return Err(DbError::query("Nothing was imported, as this data source is read-only"));
        }
        let command = doc! {
            "listCollections": 1, "filter": { "name": &import.collection }, "nameOnly": true,
            "authorizedCollections": true,
        };
        let is_new = first_batch(&self.command(&import.database, command).await?).is_empty();
        let mut added = Added::default();
        let error = match self.add_all(import, is_new, &mut added, progress).await {
            Ok(count) => return Ok(count),
            Err(error) => error,
        };
        let message = match self.undo(import, is_new, &added).await {
            Ok(()) if error.kind == ErrorKind::Cancelled => "Stopped. Nothing was imported.".into(),
            Ok(()) => format!("Nothing was imported: {}", error.message),
            Err(undo) => format!(
                "Documents of the file are in {} now, as they could not be removed again: {}\n{}",
                import.collection, undo.message, error.message
            ),
        };
        Err(DbError { message, position: None, ..error })
    }

    async fn add_all(
        &mut self,
        import: &DocumentImport,
        is_new: bool,
        added: &mut Added,
        progress: &mut (impl FnMut(usize) -> bool + Send),
    ) -> Result<usize> {
        let mut documents = Documents::open(import)?;
        let mut count = 0;
        loop {
            let batch = Batch::read(&mut documents, import)?;
            if batch.documents.is_empty() {
                return Ok(count);
            }
            // Without this, nobody could tell a document that was there from one that has to go again.
            if !is_new && !batch.given.is_empty() {
                self.look_for(&batch, import).await?;
            }
            count += batch.documents.len();
            self.add(batch, import, added).await?;
            if !progress(count) {
                return Err(DbError::new(ErrorKind::Cancelled, "The import was stopped"));
            }
        }
    }

    /// Finds documents of the collection with the id of a new one.
    async fn look_for(&mut self, batch: &Batch, import: &DocumentImport) -> Result<()> {
        let command = doc! {
            "find": &import.collection, "filter": { "_id": { "$in": batch.given.clone() } },
            "projection": { "_id": 1 }, "limit": 1, "singleBatch": true,
        };
        let found = first_batch(&self.command(&import.database, command).await?);
        let Some(id) = found.first().and_then(|document| document.as_document()?.get("_id")) else { return Ok(()) };
        // The server also finds the number 1 with another type.
        let line = batch.ids.iter().position(|other| other == id).map(|index| import.place(batch.lines[index]));
        let problem = format!("There already is a document with the _id {}", node(id.clone()).to_shell());
        Err(DbError::query(line.map_or_else(|| problem.clone(), |line| format!("{line}: {problem}"))))
    }

    async fn add(&mut self, batch: Batch, import: &DocumentImport, added: &mut Added) -> Result<()> {
        let Batch { documents, ids, lines, .. } = batch;
        let command = doc! { "insert": &import.collection, "documents": documents };
        let reply = self.send(&import.database, command, PATIENCE).await;
        let counted =
            reply.as_ref().ok().filter(|reply| accepted_at_all(reply)).and_then(|reply| reply.get_i32("n").ok());
        // Without an answer, all of them can be there.
        added.extend(ids, counted.map_or(usize::MAX, |count| usize::try_from(count).unwrap_or_default()));
        let reply = reply?;
        let problem = reply.get_array("writeErrors").ok().and_then(|errors| errors.first()?.as_document());
        let line =
            problem.and_then(|problem| lines.get(usize::try_from(problem.get_i32("index").ok()?).ok()?).copied());
        accepted(reply).map(|_| ()).map_err(|error| match line {
            Some(line) => DbError { message: format!("{}: {}", import.place(line), error.message), ..error },
            None => error,
        })
    }

    async fn undo(&mut self, import: &DocumentImport, is_new: bool, added: &Added) -> Result<()> {
        if added.ids.is_empty() && added.others.is_empty() {
            return Ok(());
        }
        let collection = &import.collection;
        if is_new {
            return match self.insist(&import.database, doc! { "drop": collection }).await {
                // Older servers say this if not even the first document was good.
                Err(error) if !error.message.contains("ns not found") => Err(error),
                _ => Ok(()),
            };
        }
        let ids = added.ids.chunks(10_000).map(|ids| ids.iter().copied().map(Bson::ObjectId).collect::<Vec<_>>());
        for ids in ids.chain(added.others.chunks(BATCH_DOCUMENTS).map(<[Bson]>::to_vec)) {
            let these = doc! { "q": { "_id": { "$in": ids } }, "limit": 0 };
            self.insist(&import.database, doc! { "delete": collection, "deletes": [these] }).await?;
        }
        Ok(())
    }

    /// Runs a command that a stop is not meant for.
    async fn insist(&mut self, database: &str, command: Document) -> Result<Document> {
        for _ in 0..TRIES {
            match self.command(database, command.clone()).await {
                Err(error) if error.kind == ErrorKind::Cancelled => {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
                done => return done,
            }
        }
        self.command(database, command).await
    }
}

impl Batch {
    fn read(documents: &mut Documents, import: &DocumentImport) -> Result<Self> {
        let (mut batch, mut size) = (Self::default(), 0);
        while batch.documents.len() < BATCH_DOCUMENTS
            && size < BATCH_BYTES
            && let Some((line, mut document)) = documents.read(import)?
        {
            let refused = |problem: String| DbError::query(format!("{}: {problem}", import.place(line)));
            let length = document.to_vec().map_err(|error| refused(error.to_string()))?.len();
            if length > LARGEST_DOCUMENT {
                return Err(refused("The document has more than 16 MB".into()));
            }
            size += length;
            let id = match document.get("_id").cloned() {
                Some(id) => {
                    batch.given.push(id.clone());
                    id
                }
                // The server would add one as well, but would not tell it.
                None => {
                    let id = Bson::ObjectId(ObjectId::new());
                    let mut with_id = doc! { "_id": id.clone() };
                    with_id.extend(document);
                    document = with_id;
                    id
                }
            };
            batch.ids.push(id);
            batch.documents.push(document.into());
            batch.lines.push(line);
        }
        Ok(batch)
    }
}

impl Added {
    fn extend(&mut self, ids: Vec<Bson>, count: usize) {
        for id in ids.into_iter().take(count) {
            match id {
                Bson::ObjectId(id) => self.ids.push(id),
                other => self.others.push(other),
            }
        }
    }
}

/// Whether the server got as far as writing. Then it tells how much of it is done.
fn accepted_at_all(reply: &Document) -> bool {
    matches!(reply.get("ok"), Some(Bson::Double(1.0) | Bson::Int32(1)))
}

fn first_batch(reply: &Document) -> Vec<Bson> {
    let batch = reply.get_document("cursor").ok().and_then(|cursor| cursor.get_array("firstBatch").ok());
    batch.cloned().unwrap_or_default()
}
