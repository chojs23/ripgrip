//! Documents that come in several replies.

use std::collections::VecDeque;

use bson::{Bson, Document, doc};

use super::{
    super::items::{Items, MONGODB, MOST_COLUMNS},
    Connection, Finish, Sink,
    types::cells,
};
use crate::{DbError, Result, Window};

/// Where a server is in its answer.
pub struct Cursor {
    id: i64,
    database: String,
    collection: String,
    batch: VecDeque<Document>,
}

impl Cursor {
    pub fn read(mut reply: Document) -> Result<Self> {
        let missing = || DbError::query("The server has sent no documents");
        let Some(Bson::Document(mut cursor)) = reply.remove("cursor") else { return Err(missing()) };
        let place = cursor.get_str("ns").unwrap_or_default().to_owned();
        let (database, collection) = place.split_once('.').unwrap_or((&place, ""));
        let Some(Bson::Array(batch)) = cursor.remove("firstBatch") else { return Err(missing()) };
        Ok(Self {
            id: cursor.get_i64("id").unwrap_or_default(),
            database: database.to_owned(),
            collection: collection.to_owned(),
            batch: documents(batch),
        })
    }
}

fn documents(batch: Vec<Bson>) -> VecDeque<Document> {
    let document = |value| if let Bson::Document(document) = value { Some(document) } else { None };
    batch.into_iter().filter_map(document).collect()
}

impl Connection {
    pub async fn next(&mut self, cursor: &mut Cursor) -> Result<Option<Document>> {
        // A server can send an empty batch and still have more.
        while cursor.batch.is_empty() && cursor.id != 0 {
            let more = doc! { "getMore": cursor.id, "collection": &cursor.collection };
            let mut reply = self.command(&cursor.database.clone(), more).await?;
            let Some(Bson::Document(mut next)) = reply.remove("cursor") else { break };
            cursor.id = next.get_i64("id").unwrap_or_default();
            if let Some(Bson::Array(batch)) = next.remove("nextBatch") {
                cursor.batch = documents(batch);
            }
        }
        Ok(cursor.batch.pop_front())
    }

    pub async fn all(&mut self, reply: Document) -> Result<Vec<Document>> {
        let (mut cursor, mut found) = (Cursor::read(reply)?, Vec::new());
        while let Some(document) = self.next(&mut cursor).await? {
            found.push(document);
        }
        Ok(found)
    }

    /// Shows the documents of a window. `skipped` says how many of them the server has left out
    /// already.
    pub async fn show_cursor(
        &mut self,
        reply: Document,
        window: Window,
        skipped: usize,
        sink: &mut dyn Sink,
    ) -> Result<Finish> {
        let mut cursor = Cursor::read(reply)?;
        // The columns are only known at the end, as every document can have others.
        let mut items = if window.limit.is_some() { Items::of_page(MONGODB) } else { Items::in_file(MONGODB)? };
        let (mut position, mut has_more) = (skipped, false);
        while let Some(document) = self.next(&mut cursor).await? {
            position += 1;
            if position <= window.offset {
                continue;
            }
            if window.limit.is_some_and(|limit| items.count == limit) {
                has_more = true;
                break;
            }
            items.push(cells(document))?;
        }
        if cursor.id != 0 {
            let end = doc! { "killCursors": &cursor.collection, "cursors": [cursor.id] };
            self.command(&cursor.database.clone(), end).await?;
        }
        if items.has_left_out {
            self.notices.push(format!("Only the first {MOST_COLUMNS} fields are shown"));
        }
        finish(items, has_more, sink)
    }

    /// Shows documents that are all here.
    pub fn show_all(
        &self,
        documents: impl IntoIterator<Item = Document>,
        window: Window,
        sink: &mut dyn Sink,
    ) -> Result<Finish> {
        let mut items = Items::in_memory(MONGODB);
        let mut documents = documents.into_iter().skip(window.offset);
        while window.limit.is_none_or(|limit| items.count < limit)
            && let Some(document) = documents.next()
        {
            items.push(cells(document))?;
        }
        finish(items, documents.next().is_some(), sink)
    }
}

fn finish(items: Items, has_more: bool, sink: &mut dyn Sink) -> Result<Finish> {
    items.pass(&["_id".to_owned()], sink)?;
    if has_more {
        // Its place is after the page, so this only says that there is more.
        sink.row(Vec::new())?;
    }
    Ok(Finish::Rows)
}
