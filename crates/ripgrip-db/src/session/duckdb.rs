//! DuckDB, a database in a file like SQLite, but made for counting over many rows.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, LazyLock, Mutex, Weak},
};

use duckdb::{
    AccessMode, Config, Error, InterruptHandle,
    arrow::{array::Array, datatypes::DataType},
    core::LogicalTypeId,
};
use ripgrip_sql::{Dialect, StatementKind, statement_kind, tokenize};
use uuid::Uuid;

use super::{
    Driver, Session, connection_error,
    origins::{Reading, Shown, catalog_of},
};
use crate::{
    Catalog, Column, DataSource, DbError, Engine, ErrorKind, Finish, Flow, Result, Sink, Value, ValueKind, Window, edit,
};

mod values;

use values::Type;

pub struct Connection {
    conn: duckdb::Connection,
    interrupt: Arc<InterruptHandle>,
    /// Keeps the file open for the other sessions, and lets go of it with the last one.
    open: Arc<Open>,
    read_only: bool,
    in_transaction: bool,
}

#[derive(Clone)]
pub struct Canceller(Arc<InterruptHandle>);

impl Canceller {
    pub fn cancel(&self) {
        self.0.interrupt();
    }
}

// ============================================================================
// One file is only open once
// ============================================================================

/// A database that is open in this program. All sessions are made from it.
struct Open {
    /// `None` once it is closed.
    first: Mutex<Option<duckdb::Connection>>,
    is_read_only: bool,
    /// What it is in [`OPEN`] under.
    place: Option<Place>,
    /// The startup SQL that has run for all sessions.
    started: Started,
}

pub type Started = Arc<tokio::sync::Mutex<HashSet<String>>>;

impl Open {
    fn another(&self) -> duckdb::Result<duckdb::Connection> {
        self.first.lock().unwrap().as_ref().expect("it is open").try_clone()
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        let Some(place) = self.place.take() else { return };
        // This still writes into the file, so others only find out afterwards that they can open it.
        drop(self.first.get_mut().unwrap().take());
        OPEN.lock().unwrap().remove(&place);
        CLOSED.notify_all();
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Place {
    File(PathBuf),
    /// In memory, for this data source.
    Memory(Uuid),
}

/// DuckDB keeps other programs away from a file, but not this one. Two databases over the same file would write over
/// each other, so all sessions share one. An entry that nobody uses any more is about to be closed.
static OPEN: LazyLock<Mutex<HashMap<Place, Weak<Open>>>> = LazyLock::new(Mutex::default);

static CLOSED: Condvar = Condvar::new();

/// What is in memory has to outlive its sessions, as they close when nobody uses them.
static IN_MEMORY: Mutex<Vec<Arc<Open>>> = Mutex::new(Vec::new());

fn open(source: &DataSource) -> Result<Arc<Open>> {
    let is_in_memory = matches!(source.database.as_str(), "" | ":memory:");
    let place = match is_in_memory {
        true => Place::Memory(source.id),
        false => Place::File(full_path(Path::new(&source.database))),
    };
    let mut all = OPEN.lock().unwrap();
    let known = loop {
        match all.get(&place).map(Weak::upgrade) {
            Some(None) => all = CLOSED.wait(all).unwrap(),
            known => break known.flatten(),
        }
    };
    if let Some(open) = known {
        // To close it takes the lock too.
        drop(all);
        if open.is_read_only && !source.read_only {
            let message = "A read-only data source has this file open. Disconnect it first.";
            return Err(DbError::new(ErrorKind::Connection, message));
        }
        return Ok(open);
    }
    // Other programs can also read a file that is only open for reading. But then nobody here can write to it, and who
    // borrows the data source must not be in the way of the user. Nor do they make a new file.
    let is_read_only = match &place {
        Place::Memory(_) => false,
        Place::File(path) => source.read_only && !(source.is_lent && path.exists()),
    };
    let first = match &place {
        Place::Memory(_) => duckdb::Connection::open_in_memory_with_flags(config()?),
        Place::File(path) => {
            let access = if is_read_only { AccessMode::ReadOnly } else { AccessMode::ReadWrite };
            duckdb::Connection::open_with_flags(path, config()?.access_mode(access).map_err(error)?)
        }
    };
    let first = Mutex::new(Some(first.map_err(connection_error)?));
    let open = Arc::new(Open { first, is_read_only, place: Some(place.clone()), started: Started::default() });
    if is_in_memory {
        IN_MEMORY.lock().unwrap().push(open.clone());
    }
    all.insert(place, Arc::downgrade(&open));
    Ok(open)
}

/// Whether this changes the open database itself, and so what all its sessions see. A second time, it would be an error:
/// `ATTACH 'b.duckdb' AS b`, `CREATE SECRET s (…)`
pub fn is_for_all(sql: &str) -> bool {
    let words = tokenize(sql, Dialect::DuckDb).into_iter().filter(|token| !token.is_trivia()).take(5);
    let words: Vec<String> = words.map(|token| sql[token.range()].to_ascii_uppercase()).collect();
    match words.first().map(String::as_str) {
        Some("ATTACH" | "INSTALL" | "LOAD") => true,
        Some("CREATE") => words.iter().any(|word| word == "SECRET"),
        _ => false,
    }
}

fn config() -> Result<Config> {
    Config::default()
        // Without this, some types lose what makes them different: `TIMETZ` its zone, and large numbers their sign.
        .with("arrow_lossless_conversion", "true")
        // A mistake in the SQL would end an open transaction.
        .and_then(|own| own.with("default_transaction_invalidation_policy", "SYNTACTIC_ERRORS_DO_NOT_INVALIDATE"))
        .map_err(error)
}

/// The same file always has the same path, also if it does not exist yet.
fn full_path(path: &Path) -> PathBuf {
    let parent = path.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new("."));
    path.canonicalize().unwrap_or_else(|_| match (parent.canonicalize(), path.file_name()) {
        (Ok(parent), Some(name)) => parent.join(name),
        _ => path.to_owned(),
    })
}

// ============================================================================
// Statements
// ============================================================================

impl Connection {
    /// A missing file is created, as `duckdb` does, unless the data source is read-only.
    pub fn open(source: &DataSource) -> Result<Self> {
        Self::over(open(source)?, source.read_only)
    }

    /// An empty database in memory for SQL of somebody else. Nothing in it can reach a file or the network.
    pub fn apart() -> Result<Self> {
        let config = config()?.enable_external_access(false).map_err(error)?;
        let first = duckdb::Connection::open_in_memory_with_flags(config).map_err(connection_error)?;
        Self::over(
            Arc::new(Open {
                first: Mutex::new(Some(first)),
                is_read_only: false,
                place: None,
                started: Started::default(),
            }),
            false,
        )
    }

    fn over(open: Arc<Open>, read_only: bool) -> Result<Self> {
        let conn = open.another().map_err(connection_error)?;
        let interrupt = conn.interrupt_handle();
        Ok(Self { conn, interrupt, open, read_only, in_transaction: false })
    }

    pub fn canceller(&self) -> Canceller {
        Canceller(self.interrupt.clone())
    }

    pub fn started(&self) -> Started {
        self.open.started.clone()
    }

    /// Runs startup SQL that [is for all sessions](is_for_all), if no other one has. The user has written it for this
    /// data source, so it also runs if that is read-only.
    pub fn start_all(&self, sql: &str, done: &mut HashSet<String>) -> Result<()> {
        if !done.contains(sql) {
            tokio::task::block_in_place(|| self.conn.execute_batch(sql)).map_err(error)?;
            done.insert(sql.to_owned());
        }
        Ok(())
    }

    pub fn in_transaction(&self) -> bool {
        self.in_transaction
    }

    /// The driver does not tell. Each transaction has a number, and without one each statement is its own.
    fn is_transaction_open(&self) -> bool {
        let number = || self.conn.query_row("SELECT txid_current()", [], |row| row.get::<_, u64>(0));
        match (number(), number()) {
            (Ok(first), Ok(second)) => first == second,
            // After an error in a transaction, it takes nothing more.
            _ => true,
        }
    }

    /// Whether an error has left the transaction with nothing to do but to end.
    pub fn is_broken(&self) -> bool {
        self.in_transaction && self.conn.execute_batch("SELECT 1").is_err()
    }

    /// It works inside our process and blocks, see [`super::sqlite::Connection::fetch`].
    pub fn fetch(&mut self, sql: &str, of_user: bool, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        const READING: &str = "BEGIN TRANSACTION READ ONLY";
        tokio::task::block_in_place(|| {
            let word = super::first_word(sql, Engine::DuckDb);
            let begins = matches!(&*word, "BEGIN" | "START");
            if begins || matches!(&*word, "COMMIT" | "END" | "ROLLBACK" | "ABORT") {
                let sql = if begins && self.read_only { READING } else { sql };
                let done = self.fetch_all(sql, false, window, sink);
                self.in_transaction = self.is_transaction_open();
                return done;
            }
            // The file can be open for others who may write, so that it does not refuse a change by itself.
            let is_guarded = self.read_only && !self.in_transaction;
            if is_guarded {
                self.conn.execute_batch(READING).map_err(error)?;
            }
            let done = self.fetch_all(sql, of_user, window, sink);
            if is_guarded {
                self.conn.execute_batch(if done.is_ok() { "COMMIT" } else { "ROLLBACK" }).map_err(error)?;
            }
            done
        })
    }

    fn fetch_all(&self, sql: &str, of_user: bool, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        let kind = statement_kind(sql, Dialect::DuckDb);
        match self.run(sql, kind, None, of_user, window, sink)? {
            Ran::Finished(finish) => Ok(finish),
            Ran::NeedsText => {
                let types = self.types(sql)?;
                // The places of errors would be those of another statement.
                let ran = self.run(&as_text(sql, &types), kind, Some(&types), false, window, sink);
                ran.map(|_| Finish::Rows).map_err(|error| DbError { position: None, ..error })
            }
        }
    }

    fn run(
        &self,
        sql: &str,
        kind: StatementKind,
        shown: Option<&[(String, String)]>,
        of_user: bool,
        window: Window,
        sink: &mut dyn Sink,
    ) -> Result<Ran> {
        let error = |error| error_in(error, sql);
        let can_repeat = kind == StatementKind::Query && shown.is_none();
        // The connection answers nothing else while it still has rows of a result.
        let known = (kind == StatementKind::Query && of_user).then(|| self.origins(sql)).flatten().unwrap_or_default();
        let mut statement = self.conn.prepare(sql).map_err(error)?;
        let schema = match statement.stream_arrow([]) {
            Err(Error::FromSqlConversionFailure(_, duckdb::types::Type::Variant, _)) if can_repeat => {
                return Ok(Ran::NeedsText);
            }
            stream => stream.map_err(error)?.get_schema(),
        };

        // What changes rows or the structure answers with a made-up column.
        if kind != StatementKind::Query
            && let [only] = schema.fields().as_ref()
            && matches!(
                (only.name().as_str(), only.data_type()),
                ("Count" | "count_star()", DataType::Int64) | ("Success", DataType::Boolean | DataType::Int8)
            )
        {
            let mut count = None;
            while let Some(batch) = statement.step().map_err(error)? {
                let counted = (only.data_type() == &DataType::Int64 && !batch.is_empty())
                    .then(|| values::whole_number(batch.column(0), 0));
                count = counted.flatten().or(count);
            }
            return Ok(Ran::Finished(count.map_or(Finish::Done, |count| Finish::Affected(count as u64))));
        }

        let names: Vec<String> = schema.fields().iter().map(|field| field.name().clone()).collect();
        let types: Vec<Type> = (0..names.len()).map(|index| Type::new(&statement.column_logical_type(index))).collect();
        if can_repeat && types.iter().any(|own| own.has(LogicalTypeId::Geometry)) {
            return Ok(Ran::NeedsText);
        }
        let column = |(index, name): (usize, String)| match shown.and_then(|shown| shown.get(index)) {
            Some((_, type_name)) => {
                Column { name, kind: value_kind(type_name), type_name: type_name.clone(), origin: None }
            }
            None => {
                let type_name = types[index].name();
                Column { name, kind: value_kind(&type_name), type_name, origin: None }
            }
        };
        let fits = known.len() == names.len();
        let mut origins = known.into_iter().filter(|_| fits);
        let with_origin = |column: Column| {
            let origin =
                origins.next().and_then(|(name, origin)| origin.filter(|_| name.as_ref() == Some(&column.name)));
            Column { origin, ..column }
        };
        sink.begin(names.into_iter().enumerate().map(column).map(with_origin).collect())?;

        let mut skip = window.offset;
        let mut is_enough = false;
        while let Some(batch) = statement.step().map_err(error)? {
            if is_enough {
                continue;
            }
            let rows = batch.len();
            let start = skip.min(rows);
            skip -= start;
            for row in start..rows {
                let values = types.iter().zip(batch.columns()).map(|(own, column)| own.value(column, row)).collect();
                if sink.row(values)? == Flow::Stop {
                    if kind == StatementKind::Query {
                        return Ok(Ran::Finished(Finish::Rows));
                    }
                    // DuckDB undoes a change whose rows are not read to their end.
                    is_enough = true;
                    break;
                }
            }
        }
        Ok(Ran::Finished(Finish::Rows))
    }
}

// ============================================================================
// Where the values come from
// ============================================================================

impl Connection {
    /// The names of the columns that a query shows, and the columns of tables that they come from. DuckDB does not tell,
    /// so this reads the query itself.
    fn origins(&self, sql: &str) -> Option<Shown> {
        let reading = Reading::new(sql, Engine::DuckDb)?;
        let literal = |name: &String| edit::literal(Engine::DuckDb, &Value::Text(name.to_lowercase()));
        let tables: Vec<String> = reading.tables.iter().map(|(_, name)| literal(name)).collect();
        reading.origins(&self.catalog_of(&tables).ok()??)
    }

    /// Only these tables, with nothing but the names of their columns. `None` if one of them is temporary, as it would
    /// hide another one with its name.
    fn catalog_of(&self, tables: &[String]) -> duckdb::Result<Option<Catalog>> {
        let sql = format!(
            "SELECT schema_name, table_name, column_name, database_name = 'temp', current_schema() FROM duckdb_columns()
             WHERE database_name IN (current_database(), 'temp') AND lower(table_name) IN ({})
             ORDER BY schema_name <> 'main', schema_name, table_name, column_index",
            tables.join(", ")
        );
        let mut statement = self.conn.prepare(&sql)?;
        let mut rows = statement.query([])?;
        let (mut columns, mut schema) = (Vec::new(), None);
        while let Some(row) = rows.next()? {
            if row.get(3)? {
                return Ok(None);
            }
            columns.push([row.get(0)?, row.get(1)?, row.get(2)?]);
            schema = Some(row.get(4)?);
        }
        Ok(Some(catalog_of(schema, columns)))
    }
}

// ============================================================================
// What others may read
// ============================================================================

/// Functions in `FROM` that only tell something about this database, or make up rows. Others read files, or run the SQL
/// in a text.
const HARMLESS: &[&str] = &[
    "generate_series",
    "json_each",
    "json_tree",
    "pg_timezone_names",
    "pragma_database_size",
    "pragma_show",
    "pragma_storage_info",
    "pragma_table_info",
    "pragma_version",
    "range",
    "repeat",
    "repeat_row",
    "summary",
    "unnest",
];

impl Connection {
    /// Refuses a query that reads a file of the user, as an AI tool may only see what is in the database. DuckDB itself
    /// says what the query is made of, so nothing gets past by being written in another way.
    pub fn refuse_files(&self, sql: &str) -> Result<()> {
        let ask = |question: &str, about: &str| self.conn.query_row(question, [about], |row| row.get::<_, String>(0));
        let parsed = ask("SELECT json_serialize_sql(?)", sql).map_err(error)?;
        let parsed: serde_json::Value =
            serde_json::from_str(&parsed).map_err(|error| DbError::query(error.to_string()))?;
        if parsed["error"] != false {
            return Err(DbError::query(parsed["error_message"].as_str().unwrap_or("This is no query")));
        }
        let mut parts = Parts::default();
        parts.take(&parsed["statements"]);
        if let Some(other) = parts.others.iter().next() {
            return Err(DbError::query(format!("Only statements that read run here, and not a {other}")));
        }
        let is_harmless =
            |name: &str| HARMLESS.contains(&name) || name.starts_with("duckdb_") && name != "duckdb_secrets";
        let own = "SELECT count(*)::VARCHAR FROM duckdb_functions() WHERE NOT internal AND lower(function_name) = ?";
        // DuckDB takes `"/a/b".csv` for the file, unless a table has exactly this name.
        let known = "SELECT count(*)::VARCHAR FROM (
                         SELECT database_name AS db, schema_name AS own, view_name AS name FROM duckdb_views()
                         UNION ALL SELECT database_name, schema_name, table_name FROM duckdb_tables()
                     ), (SELECT ?::VARCHAR[] AS path)
                     WHERE lower(name) = path[-1] AND (len(path) = 1 OR lower(own) = path[-2] AND len(path) = 2
                         OR lower(db) = path[-2] AND own = 'main' AND len(path) = 2
                         OR lower(own) = path[-2] AND lower(db) = path[-3] AND len(path) = 3)";
        for name in parts.functions.iter().filter(|name| !is_harmless(name)) {
            if ask(own, name).map_err(error)? == "0" {
                return Err(DbError::query(format!("Only the user can run {name}")));
            }
        }
        let is_cte = |path: &[String]| matches!(path, [name] if parts.ctes.contains(name));
        for path in parts.tables.iter().filter(|path| !is_cte(path)) {
            let list = serde_json::json!(path).to_string();
            if ask(known, &list).map_err(error)? == "0" {
                let name = path.join(".");
                return Err(DbError::query(format!("There is no table {name}, and only the user can read files")));
            }
        }
        Ok(())
    }
}

/// The names in a query, in lower case.
#[derive(Default)]
struct Parts {
    /// Each with its schema and its database, if they are there.
    tables: HashSet<Vec<String>>,
    functions: HashSet<String>,
    ctes: HashSet<String>,
    /// Statements that do more than read.
    others: HashSet<String>,
}

impl Parts {
    fn take(&mut self, node: &serde_json::Value) {
        let path = |node: &serde_json::Value| {
            let parts = node["qualified_name"]["path"].as_array().into_iter().flatten();
            parts.filter_map(|part| Some(part.as_str()?.to_lowercase())).collect::<Vec<_>>()
        };
        match node {
            serde_json::Value::Array(nodes) => nodes.iter().for_each(|node| self.take(node)),
            serde_json::Value::Object(fields) => {
                match node["type"].as_str() {
                    Some("BASE_TABLE") => drop(self.tables.insert(path(node))),
                    Some("SHOW_REF") if node["show_type"] != "SHOW_SPECIAL" => {
                        // Without a name, it is about the query that it has.
                        self.tables.extend(Some(path(node)).filter(|path| !path.is_empty()));
                    }
                    Some("TABLE_FUNCTION") => self.functions.extend(path(&node["function"]).pop()),
                    Some("SELECT_NODE" | "SET_OPERATION_NODE" | "RECURSIVE_CTE_NODE" | "CTE_NODE") => {}
                    Some(other) => {
                        self.others.extend(other.strip_suffix("_NODE").map(|name| name.replace("_QUERY", "")));
                    }
                    None => {}
                }
                for cte in node["cte_map"]["map"].as_array().into_iter().flatten() {
                    // One with the name of a file would let the rest of the query read the file.
                    let is_plain = |name: &&str| name.chars().all(|own| own.is_alphanumeric() || " _$-".contains(own));
                    self.ctes.extend(cte["key"].as_str().filter(is_plain).map(str::to_lowercase));
                }
                fields.values().for_each(|node| self.take(node));
            }
            _ => {}
        }
    }
}

enum Ran {
    Finished(Finish),
    /// The driver cannot read a type, and nothing has been passed on yet.
    NeedsText,
}

impl Connection {
    /// The names and types of the columns that a query has.
    fn types(&self, sql: &str) -> Result<Vec<(String, String)>> {
        let mut statement = self.conn.prepare(&format!("DESCRIBE SELECT * FROM ({sql}\n)")).map_err(error)?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).map_err(error)?;
        rows.collect::<std::result::Result<_, _>>().map_err(error)
    }
}

impl Session {
    /// The parameters of each variant of a macro, with their default values. The catalog leaves those out, but DuckDB
    /// lists them when it refuses a call.
    pub(crate) fn macro_signatures(&self, wrong_call: &str) -> Vec<String> {
        let Driver::DuckDb(connection) = &self.driver else { return Vec::new() };
        // An error would end the transaction of this session.
        let Ok(other) = connection.open.another() else { return Vec::new() };
        let Err(Error::DuckDBFailure(_, Some(message))) = other.prepare(wrong_call).map(drop) else {
            return Vec::new();
        };
        let Some((_, listed)) = message.split_once("Candidate macros:\n") else { return Vec::new() };
        let signature = |line: &str| {
            let (_, parameters) = line.strip_prefix('\t')?.split_once('(')?;
            Some(parameters.strip_suffix(')')?.to_owned())
        };
        listed.lines().map_while(signature).collect()
    }
}

/// Types that the driver does not read at all, or only as bytes.
fn needs_text(type_name: &str) -> bool {
    ["GEOMETRY", "VARIANT"].iter().any(|own| type_name.contains(own))
}

/// The same query, with such columns as DuckDB writes them.
fn as_text(sql: &str, types: &[(String, String)]) -> String {
    let column = |(index, (name, type_name)): (usize, &(String, String))| {
        let value =
            if needs_text(type_name) { format!("CAST(#{} AS VARCHAR)", index + 1) } else { format!("#{}", index + 1) };
        format!("{value} AS {}", edit::quote(Engine::DuckDb, name))
    };
    format!("SELECT {} FROM ({sql}\n)", types.iter().enumerate().map(column).collect::<Vec<_>>().join(", "))
}

/// The name of a part of a type. Only some need quotes.
fn quoted(name: &str) -> String {
    let is_plain = name.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        && !name.starts_with(|letter: char| letter.is_ascii_digit())
        && !ripgrip_sql::duckdb::needs_quotes(name);
    if is_plain { name.to_owned() } else { edit::quote(Engine::DuckDb, name) }
}

pub(crate) fn value_kind(type_name: &str) -> ValueKind {
    let base = type_name.split('(').next().unwrap_or_default();
    if type_name.ends_with(']') {
        return ValueKind::Other;
    }
    match base {
        "TINYINT" | "SMALLINT" | "INTEGER" | "BIGINT" | "HUGEINT" | "UTINYINT" | "USMALLINT" | "UINTEGER"
        | "UBIGINT" | "UHUGEINT" | "BIGNUM" | "FLOAT" | "DOUBLE" | "DECIMAL" => ValueKind::Number,
        "BOOLEAN" => ValueKind::Bool,
        "VARCHAR" => ValueKind::Text,
        "JSON" => ValueKind::Json,
        "BLOB" => ValueKind::Binary,
        "ENUM" => ValueKind::Enum,
        "INTERVAL" => ValueKind::DateTime,
        base if base.starts_with("DATE") || base.starts_with("TIME") => ValueKind::DateTime,
        _ => ValueKind::Other,
    }
}

// ============================================================================
// Errors
// ============================================================================

fn error(error: Error) -> DbError {
    let message = match error {
        Error::DuckDBFailure(_, Some(message)) => message,
        other => other.to_string(),
    };
    match message.starts_with("INTERRUPT Error") {
        true => DbError::new(ErrorKind::Cancelled, "Cancelled"),
        false => DbError::query(message),
    }
}

/// Like [`error`], with the place in the statement. DuckDB only draws it below the message.
fn error_in(source: Error, sql: &str) -> DbError {
    let found = error(source);
    let Some((message, drawing)) = found.message.split_once("\n\nLINE ") else { return found };
    DbError { position: place(drawing, sql), message: message.to_owned(), ..found }
}

/// Finds the `^` below the line in `2: … FROM nope\n       ^`. A long line is cut at both sides and has dots there.
fn place(drawing: &str, sql: &str) -> Option<usize> {
    let (number, rest) = drawing.split_once(": ")?;
    let (shown, marks) = rest.split_once('\n')?;
    let line: usize = number.parse().ok()?;
    let start = sql.split_inclusive('\n').take(line.checked_sub(1)?).map(str::len).sum::<usize>();
    let text = sql.get(start..)?.lines().next()?;
    // The marks also stand below the words `LINE 2: `.
    let column = marks.find('^')?.checked_sub("LINE : ".len() + number.len())?;
    let (shown, column) = match shown.strip_prefix("...") {
        Some(shown) => (shown, column.checked_sub(3)?),
        None => (shown, column),
    };
    let shown = shown.strip_suffix("...").unwrap_or(shown);
    let cut = text.find(shown)?;
    let inside = shown.char_indices().nth(column).map_or(shown.len(), |(byte, _)| byte);
    Some(start + cut + inside)
}
