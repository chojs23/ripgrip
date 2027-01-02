use std::{sync::Arc, time::Duration};

use rusqlite::{InterruptHandle, OpenFlags, types::ValueRef};

use super::connection_error;
use crate::{Column, DataSource, DbError, ErrorKind, Finish, Flow, Origin, Result, Sink, Value, ValueKind, Window};

pub struct Connection {
    conn: rusqlite::Connection,
    interrupt: Arc<InterruptHandle>,
}

#[derive(Clone)]
pub struct Canceller(Arc<InterruptHandle>);

impl Canceller {
    pub fn cancel(&self) {
        self.0.interrupt();
    }
}

impl Connection {
    /// A missing file is created, as `sqlite3` and DataGrip do, unless the data
    /// source is read-only.
    pub fn open(source: &DataSource) -> Result<Self> {
        let access = if source.read_only {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        } else {
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
        };
        let flags = access | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = rusqlite::Connection::open_with_flags(&source.database, flags).map_err(connection_error)?;
        conn.busy_timeout(Duration::from_secs(5)).map_err(connection_error)?;
        let interrupt = Arc::new(conn.get_interrupt_handle());
        Ok(Self { conn, interrupt })
    }

    pub fn canceller(&self) -> Canceller {
        Canceller(self.interrupt.clone())
    }

    pub fn in_transaction(&self) -> bool {
        !self.conn.is_autocommit()
    }

    /// SQLite works inside our process and blocks, so the runtime is told to move
    /// its other tasks to another thread meanwhile.
    pub fn fetch(&mut self, sql: &str, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        tokio::task::block_in_place(|| self.fetch_blocking(sql, window, sink))
    }

    fn fetch_blocking(&mut self, sql: &str, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        let mut statement = self.conn.prepare(sql).map_err(error)?;
        if statement.column_count() == 0 {
            let changed = statement.execute([]).map_err(error)?;
            return Ok(Finish::Affected(changed as u64));
        }

        let mut rows = statement.query([]).map_err(error)?;
        let mut skip = window.offset;
        let mut count = None;
        while let Some(row) = rows.next().map_err(error)? {
            // Only the first row tells for sure which columns there are, as others may have changed the table since.
            let count = match count {
                Some(count) => count,
                None => {
                    let columns = columns(row.as_ref());
                    let found = *count.insert(columns.len());
                    sink.begin(columns)?;
                    found
                }
            };
            if skip > 0 {
                skip -= 1;
                continue;
            }
            let values = (0..count).map(|i| row.get_ref(i).map(value)).collect::<Result<_, _>>().map_err(error)?;
            if sink.row(values)? == Flow::Stop {
                break;
            }
        }
        drop(rows);
        if count.is_none() {
            sink.begin(columns(&statement))?;
        }
        Ok(Finish::Rows)
    }
}

fn columns(statement: &rusqlite::Statement<'_>) -> Vec<Column> {
    let columns = statement.columns().zip(statement.columns_with_metadata());
    let column = |(column, metadata): (rusqlite::Column<'_>, rusqlite::ColumnMetadata<'_>)| {
        let type_name = column.decl_type().unwrap_or_default().to_owned();
        let names = (metadata.database_name(), metadata.table_name(), metadata.origin_name());
        let origin = match names {
            (Some(schema), Some(table), Some(column)) => {
                Some(Origin { schema: schema.into(), table: table.into(), column: column.into() })
            }
            _ => None,
        };
        Column { name: column.name().to_owned(), kind: value_kind(&type_name), type_name, origin }
    };
    columns.map(column).collect()
}

/// In SQLite each value has its own type, whatever the column declares.
fn value(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(n) => Value::Number(n.to_string()),
        // `{:?}` keeps `1.0` apart from the integer `1` and reads back exactly.
        ValueRef::Real(n) => Value::Number(format!("{n:?}")),
        ValueRef::Text(bytes) => match std::str::from_utf8(bytes) {
            Ok(text) => Value::Text(text.to_owned()),
            Err(_) => Value::Bytes(bytes.to_vec()),
        },
        ValueRef::Blob(bytes) => Value::Bytes(bytes.to_vec()),
    }
}

/// Follows the column affinity rules of SQLite, plus the common names for dates
/// and JSON that SQLite itself treats as numbers or text.
fn value_kind(declared: &str) -> ValueKind {
    let declared = declared.to_ascii_uppercase();
    let has = |parts: &[&str]| parts.iter().any(|part| declared.contains(part));
    if has(&["JSON"]) {
        ValueKind::Json
    } else if has(&["DATE", "TIME"]) {
        ValueKind::DateTime
    } else if has(&["INT", "REAL", "FLOA", "DOUB", "NUMERIC", "DECIMAL", "BOOL"]) {
        ValueKind::Number
    } else if has(&["CHAR", "CLOB", "TEXT"]) {
        ValueKind::Text
    } else if has(&["BLOB"]) {
        ValueKind::Binary
    } else {
        ValueKind::Other
    }
}

fn error(error: rusqlite::Error) -> DbError {
    use rusqlite::{Error, ErrorCode};
    match error {
        Error::SqlInputError { msg, offset, .. } => {
            DbError { position: usize::try_from(offset).ok(), ..DbError::query(msg) }
        }
        Error::SqliteFailure(code, _) if code.code == ErrorCode::OperationInterrupted => {
            DbError::new(ErrorKind::Cancelled, "Cancelled")
        }
        other => DbError::query(other.to_string()),
    }
}
