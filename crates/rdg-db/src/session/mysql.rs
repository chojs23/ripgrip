use mysql_async::{
    Conn, Opts, OptsBuilder, Row, SslOpts,
    consts::{ColumnFlags, ColumnType},
    prelude::Queryable,
};

use super::connection_error;
use crate::{
    Column, DataSource, DbError, ErrorKind, Finish, Flow, Origin, Result, Sink, TlsMode, Value, ValueKind, Window,
};

const ER_ACCESS_DENIED: u16 = 1045;
const ER_QUERY_INTERRUPTED: u16 = 1317;
/// The character set number MySQL uses for bytes that are not text.
const BINARY_CHARSET: u16 = 63;

pub struct Connection {
    conn: Conn,
    opts: Opts,
}

#[derive(Clone)]
pub struct Canceller {
    opts: Opts,
    connection_id: u32,
}

impl Canceller {
    /// MySQL has no cancel message. A second connection has to kill the query.
    pub async fn cancel(&self) -> Result<()> {
        let mut conn = Conn::new(self.opts.clone()).await.map_err(error)?;
        conn.query_drop(format!("KILL QUERY {}", self.connection_id)).await.map_err(error)?;
        conn.disconnect().await.map_err(error)
    }
}

impl Connection {
    /// `tunnel` is the local port that leads to the server, if there is one.
    pub async fn open(source: &DataSource, password: Option<&str>, tunnel: Option<u16>) -> Result<Self> {
        let (host, port) = tunnel.map_or((source.host.as_str(), source.port), |port| ("127.0.0.1", port));
        let opts = |tls: bool| -> Opts {
            let ssl = SslOpts::default()
                .with_danger_tls_hostname_override(tunnel.map(|_| source.host.clone()))
                .with_danger_accept_invalid_certs(!source.tls.verifies())
                .with_danger_skip_domain_validation(!source.tls.verifies());
            OptsBuilder::default()
                .ip_or_hostname(host)
                .tcp_port(port)
                .user(Some(&source.user).filter(|u| !u.is_empty()))
                .pass(password)
                .db_name(Some(&source.database).filter(|d| !d.is_empty()))
                .prefer_socket(false)
                // Report rows that an UPDATE matched, not only those whose values
                // differ. Otherwise saving an unchanged value looks like a lost row.
                .client_found_rows(true)
                .ssl_opts(tls.then_some(ssl))
                .into()
        };
        let timeout = std::time::Duration::from_secs(10);
        let connect = async |opts: Opts| {
            tokio::time::timeout(timeout, Conn::new(opts))
                .await
                .map_err(|_| connection_error("Connection timed out after 10 seconds"))?
                .map_err(error)
        };

        let wants_tls = source.tls != TlsMode::Disable;
        let (mut conn, opts) = match connect(opts(wants_tls)).await {
            Ok(conn) => (conn, opts(wants_tls)),
            // `Prefer` falls back to plain text, but not when the login was refused.
            Err(error) if source.tls == TlsMode::Prefer && error.kind == ErrorKind::Connection => {
                (connect(opts(false)).await?, opts(false))
            }
            Err(error) => return Err(error),
        };
        if source.read_only {
            conn.query_drop("SET SESSION TRANSACTION READ ONLY").await.map_err(error)?;
        }
        Ok(Self { conn, opts })
    }

    pub fn canceller(&self) -> Canceller {
        Canceller { opts: self.opts.clone(), connection_id: self.conn.id() }
    }

    pub async fn fetch(&mut self, sql: &str, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        let canceller = self.canceller();
        let mut result = self.conn.query_iter(sql).await.map_err(error)?;
        let mut finish = None;
        loop {
            let columns: Vec<Column> = result.columns_ref().iter().map(column).collect();
            if columns.is_empty() {
                finish.get_or_insert(Finish::Affected(result.affected_rows()));
                if result.is_empty() {
                    break;
                }
                // Moves on to the next result set of a `CALL`.
                result.next().await.map_err(error)?;
                continue;
            }

            finish = Some(Finish::Rows);
            let kinds: Vec<ValueKind> = columns.iter().map(|c| c.kind).collect();
            sink.begin(columns)?;
            let mut skip = window.offset;
            while let Some(row) = result.next().await.map_err(error)? {
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                if sink.row(values(row, &kinds))? == Flow::Stop {
                    // Unread rows would still be sent before the next statement can
                    // run. Killing the query is much faster for a large table.
                    canceller.cancel().await?;
                    return match result.drop_result().await {
                        Err(mysql_async::Error::Server(e)) if e.code == ER_QUERY_INTERRUPTED => Ok(Finish::Rows),
                        other => other.map(|()| Finish::Rows).map_err(error),
                    };
                }
            }
            if result.is_empty() {
                break;
            }
        }
        Ok(finish.unwrap_or(Finish::Done))
    }
}

fn values(row: Row, kinds: &[ValueKind]) -> Vec<Value> {
    row.unwrap()
        .into_iter()
        .zip(kinds)
        .map(|(value, kind)| match value {
            mysql_async::Value::NULL => Value::Null,
            mysql_async::Value::Bytes(bytes) if *kind == ValueKind::Binary => Value::Bytes(bytes),
            mysql_async::Value::Bytes(bytes) => match String::from_utf8(bytes) {
                Ok(text) if *kind == ValueKind::Number => Value::Number(text),
                Ok(text) => Value::Text(text),
                Err(error) => Value::Bytes(error.into_bytes()),
            },
            // Only prepared statements return typed values, and we use none.
            typed => Value::Text(typed.as_sql(true)),
        })
        .collect()
}

fn column(column: &mysql_async::Column) -> Column {
    use ColumnType::*;
    let binary = column.character_set() == BINARY_CHARSET;
    let (name, kind) = match column.column_type() {
        MYSQL_TYPE_TINY => ("tinyint", ValueKind::Number),
        MYSQL_TYPE_SHORT => ("smallint", ValueKind::Number),
        MYSQL_TYPE_INT24 => ("mediumint", ValueKind::Number),
        MYSQL_TYPE_LONG => ("int", ValueKind::Number),
        MYSQL_TYPE_LONGLONG => ("bigint", ValueKind::Number),
        MYSQL_TYPE_FLOAT => ("float", ValueKind::Number),
        MYSQL_TYPE_DOUBLE => ("double", ValueKind::Number),
        MYSQL_TYPE_DECIMAL | MYSQL_TYPE_NEWDECIMAL => ("decimal", ValueKind::Number),
        MYSQL_TYPE_YEAR => ("year", ValueKind::Number),
        MYSQL_TYPE_DATE | MYSQL_TYPE_NEWDATE => ("date", ValueKind::DateTime),
        MYSQL_TYPE_TIME | MYSQL_TYPE_TIME2 => ("time", ValueKind::DateTime),
        MYSQL_TYPE_DATETIME | MYSQL_TYPE_DATETIME2 => ("datetime", ValueKind::DateTime),
        MYSQL_TYPE_TIMESTAMP | MYSQL_TYPE_TIMESTAMP2 => ("timestamp", ValueKind::DateTime),
        MYSQL_TYPE_JSON => ("json", ValueKind::Json),
        MYSQL_TYPE_BIT => ("bit", ValueKind::Binary),
        MYSQL_TYPE_GEOMETRY => ("geometry", ValueKind::Binary),
        _ if column.flags().contains(ColumnFlags::ENUM_FLAG) => ("enum", ValueKind::Text),
        _ if column.flags().contains(ColumnFlags::SET_FLAG) => ("set", ValueKind::Text),
        MYSQL_TYPE_TINY_BLOB | MYSQL_TYPE_MEDIUM_BLOB | MYSQL_TYPE_LONG_BLOB | MYSQL_TYPE_BLOB if binary => {
            ("blob", ValueKind::Binary)
        }
        MYSQL_TYPE_TINY_BLOB | MYSQL_TYPE_MEDIUM_BLOB | MYSQL_TYPE_LONG_BLOB | MYSQL_TYPE_BLOB => {
            ("text", ValueKind::Text)
        }
        MYSQL_TYPE_VARCHAR | MYSQL_TYPE_VAR_STRING | MYSQL_TYPE_STRING if binary => ("binary", ValueKind::Binary),
        MYSQL_TYPE_STRING => ("char", ValueKind::Text),
        MYSQL_TYPE_VARCHAR | MYSQL_TYPE_VAR_STRING => ("varchar", ValueKind::Text),
        _ => ("unknown", ValueKind::Other),
    };
    let origin = Origin {
        schema: column.schema_str().into_owned(),
        table: column.org_table_str().into_owned(),
        column: column.org_name_str().into_owned(),
    };
    Column {
        name: column.name_str().into_owned(),
        type_name: name.to_owned(),
        kind,
        origin: Some(origin).filter(|o| !o.table.is_empty() && !o.column.is_empty()),
    }
}

fn error(error: mysql_async::Error) -> DbError {
    match error {
        mysql_async::Error::Server(e) => {
            let kind = match e.code {
                ER_ACCESS_DENIED => ErrorKind::Auth,
                ER_QUERY_INTERRUPTED => ErrorKind::Cancelled,
                _ => ErrorKind::Query,
            };
            DbError::new(kind, format!("[{}][{}] {}", e.state, e.code, e.message))
        }
        other => connection_error(other),
    }
}
