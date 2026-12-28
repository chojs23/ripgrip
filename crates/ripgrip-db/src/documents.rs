//! Makes documents for a collection of MongoDB out of the records of a file.

use std::{
    io::{self, BufRead, Read},
    path::{Path, PathBuf},
};

use bson::{Bson, DateTime, Document, oid::ObjectId};
use encoding_rs::UTF_8;
use serde::Deserialize as _;

use crate::{
    DbError, Engine, Result, csv,
    edit::qualified,
    records::{Layout, Record, Records},
    session::mongodb::types::node,
    shell::milliseconds,
};

/// How many documents somebody sees before the import.
const SHOWN: usize = 5;

#[derive(Debug, Clone)]
pub struct DocumentImport {
    pub path: PathBuf,
    pub database: String,
    /// It does not have to be there.
    pub collection: String,
    pub content: Content,
}

#[derive(Debug, Clone)]
pub enum Content {
    /// Documents one after another or in a list, as `mongoexport` writes them. What JSON has no type
    /// for is an object there, such as `{"$oid": "65a1b2c3d4e5f60718293a4b"}`.
    Json,
    Records {
        layout: Layout,
        /// All fields of the file, as they were when the user chose from them.
        names: Vec<String>,
        fields: Vec<Field>,
        empty: Empty,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// `address.city` is a field in the field `address`, as it is for `mongoimport`.
    pub name: String,
    /// One of [`crate::shell::FIELD_TYPES`].
    pub type_name: String,
    /// Where the values are in a record.
    pub position: usize,
}

/// What becomes of a field without a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Empty {
    /// The document does not get the field.
    LeftOut,
    Null,
    Text,
}

impl DocumentImport {
    /// Something for the log. The documents themselves would be too much for it.
    pub(crate) fn statement(&self) -> String {
        format!("{}.insertMany([…])", qualified(Engine::MongoDb, &self.database, &self.collection))
    }

    /// Where a document is in the file, for a message.
    pub(crate) fn place(&self, number: usize) -> String {
        match &self.content {
            Content::Json => format!("Line {number}"),
            Content::Records { layout, .. } => layout.place(number),
        }
    }
}

/// The first documents of a file with JSON, as the shell writes them. `None` if it has something else.
pub fn json_documents(path: &Path) -> Result<Option<Vec<String>>> {
    let mut reader = JsonReader::open(path)?;
    if !matches!(reader.input.next_byte()?, Some(b'{' | b'[')) {
        return Ok(None);
    }
    let mut documents = Vec::new();
    while documents.len() < SHOWN
        && let Some((_, document)) = reader.read()?
    {
        documents.push(node(document.into()).to_shell());
    }
    Ok(Some(documents))
}

/// What becomes of the first records of another file.
pub fn documents_of(records: &[Record], fields: &[Field], empty: Empty) -> Result<Vec<String>> {
    let shown = |record: &Record| Ok(node(document(record, fields, empty)?.into()).to_shell());
    records.iter().take(SHOWN).map(shown).collect()
}

/// All documents of a file, each with the line or row that it starts on.
pub(crate) enum Documents<'a> {
    Json(JsonReader),
    Records { records: Records, fields: &'a [Field], empty: Empty },
}

impl<'a> Documents<'a> {
    pub fn open(import: &'a DocumentImport) -> Result<Self> {
        Ok(match &import.content {
            Content::Json => Documents::Json(JsonReader::open(&import.path)?),
            Content::Records { layout, names, fields, empty } => {
                Documents::Records { records: Records::open_again(&import.path, layout, names)?, fields, empty: *empty }
            }
        })
    }

    pub fn read(&mut self, import: &DocumentImport) -> Result<Option<(usize, Document)>> {
        match self {
            Documents::Json(reader) => reader.read(),
            Documents::Records { records, fields, empty } => {
                let Some((number, record)) = records.read()? else { return Ok(None) };
                let document = document(&record, fields, *empty);
                document
                    .map(|document| Some((number, document)))
                    .map_err(|error| at(&import.place(number), &error.message))
            }
        }
    }
}

fn at(place: &str, problem: &str) -> DbError {
    DbError::query(format!("{place}: {problem}"))
}

// ----------------------------------------------------------------------------
// JSON
// ----------------------------------------------------------------------------

pub(crate) struct JsonReader {
    input: Counted,
    in_list: bool,
}

/// Knows the line, as the parser only knows the lines of a single document.
struct Counted {
    input: Box<dyn BufRead + Send>,
    line: usize,
}

impl Read for Counted {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let length = self.input.read(buffer)?;
        self.line += buffer[..length].iter().filter(|byte| **byte == b'\n').count();
        Ok(length)
    }
}

impl Counted {
    /// The first byte that is no space. It stays there.
    fn next_byte(&mut self) -> io::Result<Option<u8>> {
        loop {
            match self.input.fill_buf()?.first() {
                Some(byte) if byte.is_ascii_whitespace() => self.skip()?,
                byte => return Ok(byte.copied()),
            }
        }
    }

    fn skip(&mut self) -> io::Result<()> {
        self.read_exact(&mut [0])
    }
}

impl JsonReader {
    fn open(path: &Path) -> Result<Self> {
        Ok(Self { input: Counted { input: csv::decoded(path, UTF_8)?, line: 1 }, in_list: false })
    }

    fn read(&mut self) -> Result<Option<(usize, Document)>> {
        loop {
            match self.input.next_byte()? {
                None if self.in_list => return Err(at(&self.place(), "The file ends in the middle of a list")),
                None => return Ok(None),
                Some(b'[') if !self.in_list => self.in_list = true,
                Some(b']') if self.in_list => self.in_list = false,
                Some(b',') if self.in_list => {}
                Some(b'{') => break,
                Some(_) => return Err(at(&self.place(), "There should be a document, which starts with {")),
            }
            self.input.skip()?;
        }
        let line = self.input.line;
        // It reads up to the end of the document and no byte more.
        let mut parser = serde_json::Deserializer::from_reader(&mut self.input);
        let read = serde_json::Map::deserialize(&mut parser).map_err(|error| {
            let text = error.to_string();
            let problem = text.rsplit_once(" at line ").map_or(text.as_str(), |(problem, _)| problem);
            at(&format!("Line {}", line + error.line().saturating_sub(1)), problem)
        })?;
        let document = Document::try_from(read).map_err(|error| at(&format!("Line {line}"), &error.to_string()))?;
        Ok(Some((line, document)))
    }

    fn place(&self) -> String {
        format!("Line {}", self.input.line)
    }
}

// ----------------------------------------------------------------------------
// Records
// ----------------------------------------------------------------------------

fn document(record: &Record, fields: &[Field], empty: Empty) -> Result<Document> {
    let mut document = Document::new();
    for Field { name, type_name, position } in fields {
        let value = match (&record[*position], empty) {
            (Some(text), _) => typed(type_name, text).ok_or_else(|| {
                DbError::query(format!("The value {text} of {name} does not have the type {type_name}"))
            })?,
            (None, Empty::LeftOut) => continue,
            (None, Empty::Null) => Bson::Null,
            (None, Empty::Text) => Bson::String(String::new()),
        };
        // `Acme Inc.` is a single name.
        let is_path = name.split('.').all(|part| !part.is_empty());
        if !put(&mut document, name, value, is_path) {
            return Err(DbError::query(format!("The field {name} is in the way of another one")));
        }
    }
    Ok(document)
}

/// Returns `false` if there is something else already.
fn put(document: &mut Document, name: &str, value: Bson, is_path: bool) -> bool {
    let Some((first, rest)) = name.split_once('.').filter(|_| is_path) else {
        return document.insert(name, value).is_none();
    };
    match document.entry(first.to_owned()).or_insert_with(|| Document::new().into()) {
        Bson::Document(inner) => put(inner, rest, value, is_path),
        _ => false,
    }
}

fn typed(type_name: &str, text: &str) -> Option<Bson> {
    let json = || Bson::try_from(serde_json::from_str::<serde_json::Value>(text).ok()?).ok();
    Some(match type_name {
        "string" => Bson::String(text.to_owned()),
        "int" => Bson::Int32(text.parse().ok()?),
        "long" => Bson::Int64(text.parse().ok()?),
        "double" => Bson::Double(text.parse().ok()?),
        "decimal" => Bson::Decimal128(text.parse().ok()?),
        "bool" => match text.to_ascii_lowercase().as_str() {
            "true" | "1" => Bson::Boolean(true),
            "false" | "0" => Bson::Boolean(false),
            _ => return None,
        },
        "date" => Bson::DateTime(DateTime::from_millis(milliseconds(text)?)),
        "objectId" => Bson::ObjectId(ObjectId::parse_str(text).ok()?),
        "object" => json().filter(|value| matches!(value, Bson::Document(_)))?,
        "array" => json().filter(|value| matches!(value, Bson::Array(_)))?,
        "binary" => Bson::Binary(bson::Binary {
            subtype: bson::spec::BinarySubtype::Generic,
            bytes: crate::value::unhex(text.strip_prefix("0x").unwrap_or(text))?,
        }),
        _ => return None,
    })
}
