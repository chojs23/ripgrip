use std::{
    collections::HashSet,
    iter::Peekable,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use mysql_async::{
    Conn, Opts, OptsBuilder, Row,
    consts::{ColumnFlags, ColumnType, StatusFlags},
    prelude::Queryable,
};
use ripgrip_sql::{Dialect, StatementKind, Token, TokenKind, statement_kind, tokenize, unquote};
use tokio::{sync::Notify, time::timeout};

use super::{
    connection_error, first_word,
    patience::{self, ANSWER_TIME, SILENCE},
};
use crate::{
    Column, DataSource, DbError, Engine, ErrorKind, Finish, Flow, Origin, Result, Sink, TlsMode, Value, ValueKind,
    Window, tls::Tls,
};

const ER_ACCESS_DENIED: u16 = 1045;
const ER_NO_SUCH_THREAD: u16 = 1094;
const ER_KILL_DENIED: u16 = 1095;
const ER_QUERY_INTERRUPTED: u16 = 1317;
/// The character set number MySQL uses for bytes that are not text.
const BINARY_CHARSET: u16 = 63;

/// How long to look for the server of a statement, one connection per second. An address of
/// several servers leads to the same one for a few seconds.
const SEARCHES: usize = 5;

pub struct Connection {
    /// `None` once it was given up.
    conn: Option<Conn>,
    canceller: Canceller,
    /// The rows that the server returns at most. `None` for all.
    row_limit: Option<usize>,
    /// The names of the temporary tables, in lower case. Only this session sees them, in place of others with their
    /// name. One that is dropped stays in here, which only costs the way to edit such a result.
    temporary: HashSet<String>,
}

/// MySQL has no cancel message. A second connection has to kill the query.
#[derive(Clone)]
pub struct Canceller {
    opts: Opts,
    connection_id: u64,
    server: Server,
    running: Arc<Running>,
}

/// What tells servers apart: host name, port and number.
type Server = (Option<String>, u64, u64);

#[derive(Default)]
struct Running {
    /// Changes whenever a statement starts or ends.
    statement: AtomicU64,
    /// Only counts for a statement that runs.
    given_up: Notify,
    /// The address leads to other servers than the one with the statement.
    is_elsewhere: AtomicBool,
}

impl Canceller {
    pub async fn cancel(&self) -> Result<()> {
        let statement = self.running.statement.load(Ordering::Relaxed);
        let search = async {
            for search in 0..SEARCHES {
                if search > 0 {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                if self.running.statement.load(Ordering::Relaxed) != statement || self.kill().await.unwrap_or(false) {
                    return true;
                }
            }
            false
        };
        if !timeout(ANSWER_TIME, search).await.unwrap_or(false) {
            self.give_up();
        }
        Ok(())
    }

    /// Without its client, the statement ends as soon as it has a row to send.
    pub fn give_up(&self) {
        self.running.given_up.notify_waiters();
    }

    /// Returns `false` if the new connection leads to another server, as with the address for all
    /// readers of a cluster. The same number can belong to a statement of someone else there.
    async fn kill(&self) -> Result<bool> {
        let mut conn = Conn::new(self.opts.clone()).await.map_err(error)?;
        let is_here = identify(&mut conn).await?.1 == self.server;
        self.running.is_elsewhere.store(!is_here, Ordering::Relaxed);
        if is_here {
            conn.query_drop(format!("KILL QUERY {}", self.connection_id)).await.map_err(error)?;
        }
        conn.disconnect().await.map_err(error)?;
        Ok(is_here)
    }
}

async fn identify(conn: &mut Conn) -> Result<(u64, Server)> {
    let row = conn.query_first("SELECT CONNECTION_ID(), @@hostname, @@port, @@server_id").await.map_err(error)?;
    let (id, host, port, number) = row.ok_or_else(|| connection_error("The server does not say who it is"))?;
    Ok((id, (host, port, number)))
}

impl Connection {
    /// `tunnel` is the local port that leads to the server, if there is one.
    pub async fn open(source: &DataSource, password: Option<&str>, tunnel: Option<u16>) -> Result<Self> {
        let (host, port) = tunnel.map_or((source.host.as_str(), source.port), |port| ("127.0.0.1", port));
        let tls = Tls::load(source).await?.for_mysql(&source.host);
        let opts = |with_tls: bool| -> Opts {
            OptsBuilder::default()
                .ip_or_hostname(host)
                .tcp_port(port)
                .user(Some(&source.user).filter(|u| !u.is_empty()))
                .pass(password)
                .db_name(Some(&source.database).filter(|d| !d.is_empty()))
                .prefer_socket(false)
                .socket(source.socket())
                .tcp_keepalive(Some(SILENCE))
                // Report rows that an UPDATE matched, not only those whose values
                // differ. Otherwise saving an unchanged value looks like a lost row.
                .client_found_rows(true)
                .ssl_opts(with_tls.then(|| tls.clone()))
                .into()
        };
        let connect = async |opts: Opts| {
            let login = async { Ok(Conn::new(opts).await.map_err(error)) };
            patience::log_in(source.times.to_connect(ANSWER_TIME), login).await
        };

        let wants_tls = source.tls != TlsMode::Disable;
        let (mut conn, opts) = match connect(opts(wants_tls)).await? {
            Ok(conn) => (conn, opts(wants_tls)),
            // `Prefer` falls back to plain text, but not when the login was refused.
            Err(error) if source.tls == TlsMode::Prefer && error.kind == ErrorKind::Connection => {
                (connect(opts(false)).await??, opts(false))
            }
            Err(error) => return Err(error),
        };
        if source.read_only {
            conn.query_drop("SET SESSION TRANSACTION READ ONLY").await.map_err(error)?;
        }
        let (connection_id, server) = identify(&mut conn).await?;
        let canceller = Canceller { opts, connection_id, server, running: Arc::default() };
        Ok(Self { conn: Some(conn), canceller, row_limit: None, temporary: HashSet::new() })
    }

    pub fn canceller(&self) -> Canceller {
        self.canceller.clone()
    }

    pub async fn ping(&mut self) -> Result<()> {
        let Some(conn) = &mut self.conn else { return Err(connection_error("The connection was closed")) };
        conn.ping().await.map_err(error)
    }

    /// Whether a transaction is open. Many statements start or end one without saying so, such as those after
    /// `SET autocommit = 0`, or a change of the structure.
    pub async fn in_transaction(&mut self) -> Result<bool> {
        let Some(conn) = &mut self.conn else { return Err(connection_error("The connection was closed")) };
        if conn.last_ok_packet().is_none() {
            // Only an error does not tell it.
            conn.ping().await.map_err(error)?;
        }
        let answer = conn.last_ok_packet();
        Ok(answer.is_some_and(|answer| answer.status_flags().contains(StatusFlags::SERVER_STATUS_IN_TRANS)))
    }

    /// Whether no transaction is open and none starts by itself. Starting one would commit it.
    pub async fn is_free(&mut self) -> Result<bool> {
        let Some(conn) = &mut self.conn else { return Err(connection_error("The connection was closed")) };
        // Each answer without rows tells it.
        let mut done = conn.query_iter("DO 0").await.map_err(error)?;
        let stream = done.stream::<mysql_async::Row>().await.map_err(error)?;
        let status = stream.as_ref().and_then(|stream| stream.ok_packet()).map(|answer| answer.status_flags());
        drop(stream);
        done.drop_result().await.map_err(error)?;
        let is_free = |status: StatusFlags| {
            status.contains(StatusFlags::SERVER_STATUS_AUTOCOMMIT)
                && !status.contains(StatusFlags::SERVER_STATUS_IN_TRANS)
        };
        Ok(status.is_some_and(is_free))
    }

    /// Fails if this is not exactly one statement that the server understands. It does not run.
    pub async fn prepare(&mut self, sql: &str) -> Result<()> {
        let Some(conn) = &mut self.conn else { return Err(connection_error("The connection was closed")) };
        let statement = conn.prep(sql).await.map_err(error)?;
        conn.close(statement).await.map_err(error)
    }

    /// Runs a `KILL` for another session. Returns `false` if there is no such session any more.
    pub async fn kill(&mut self, command: &str) -> Result<bool> {
        let Some(conn) = &mut self.conn else { return Err(connection_error("The connection was closed")) };
        let denied = match conn.query_drop(command).await {
            Ok(()) => return Ok(true),
            Err(mysql_async::Error::Server(e)) if e.code == ER_NO_SUCH_THREAD => return Ok(false),
            Err(mysql_async::Error::Server(e)) if e.code == ER_KILL_DENIED => e,
            Err(other) => return Err(error(other)),
        };
        // On older servers of AWS, not even the main user may do it, except through these.
        let wrapped = match command.rsplit_once(' ') {
            Some(("KILL QUERY", id)) => format!("CALL mysql.rds_kill_query({id})"),
            Some((_, id)) => format!("CALL mysql.rds_kill({id})"),
            None => return Err(error(denied.into())),
        };
        // Elsewhere there are none, and then the first answer is the one that helps.
        conn.query_drop(wrapped).await.map(|()| true).map_err(|_| error(denied.into()))
    }

    pub async fn fetch(&mut self, sql: &str, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        let running = self.canceller.running.clone();
        running.statement.fetch_add(1, Ordering::Relaxed);
        let result = tokio::select! {
            result = self.read(sql, window, sink) => result,
            () = running.given_up.notified() => {
                if let Some(conn) = self.conn.take() {
                    // It would first wait for the rest of the result. After the timeout it is
                    // dropped, which closes it at once.
                    let _ = timeout(Duration::from_millis(100), conn.disconnect()).await;
                }
                Err(connection_error(match running.is_elsewhere.load(Ordering::Relaxed) {
                    true => {
                        "Stopped by closing the connection, as its address leads to several servers and the one that \
                         runs the statement was not found again"
                    }
                    false => "Stopped by closing the connection, as the server did not answer",
                }))
            }
        };
        running.statement.fetch_add(1, Ordering::Relaxed);
        result
    }

    async fn read(&mut self, sql: &str, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        let Some(conn) = &mut self.conn else { return Err(connection_error("The connection was closed")) };
        // Lets the server stop after the page. This only counts for the outermost `SELECT`, so
        // `INSERT … SELECT` still writes all rows. A `SELECT … INTO OUTFILE` would not.
        let row_limit =
            window.limit.filter(|_| !selects_into(sql)).map(|limit| window.offset.saturating_add(limit) + 1);
        if self.row_limit != row_limit {
            let limit = row_limit.map_or("DEFAULT".into(), |limit| limit.to_string());
            conn.query_drop(format!("SET sql_select_limit = {limit}")).await.map_err(error)?;
            self.row_limit = row_limit;
        }
        let mut result = conn.query_iter(sql).await.map_err(error)?;
        let mut finish = None;
        loop {
            let mut columns: Vec<Column> = result.columns_ref().iter().map(column).collect();
            if columns.is_empty() {
                finish.get_or_insert(Finish::Affected(result.affected_rows()));
                if result.is_empty() {
                    break;
                }
                // Moves on to the next result set of a `CALL`.
                result.next().await.map_err(error)?;
                continue;
            }

            for column in &mut columns {
                column.origin.take_if(|origin| self.temporary.contains(&origin.table.to_lowercase()));
            }
            finish = Some(Finish::Rows);
            let kinds: Vec<(ValueKind, bool)> = columns.iter().map(|c| (c.kind, c.type_name == "bit")).collect();
            sink.begin(columns)?;
            let mut skip = window.offset;
            while let Some(row) = result.next().await.map_err(error)? {
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                if sink.row(values(row, &kinds))? == Flow::Stop {
                    // A `LIMIT` in the statement counts more than ours, and `SHOW` and `CALL` have
                    // none. Then there are unread rows, which would still be sent before the next
                    // statement can run. If the query cannot be killed, they have to be.
                    // Neither may be anything that can change rows, as it would stop in the middle: a procedure, or
                    // a `DELETE` with `RETURNING`.
                    let only_reads = statement_kind(sql, Dialect::Mysql) == StatementKind::Query
                        || first_word(sql, Engine::Mysql) == "SHOW";
                    if !only_reads {
                        while result.next().await.map_err(error)?.is_some() {}
                        break;
                    }
                    if result.next().await.map_err(error)?.is_some() {
                        let _ = self.canceller.kill().await;
                    }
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
        // An error after the first result waits here.
        result.drop_result().await.map_err(error)?;
        self.temporary.extend(new_temporary_table(sql));
        Ok(finish.unwrap_or(Finish::Done))
    }

    pub fn has_temporary(&self, table: &str) -> bool {
        self.temporary.contains(&table.to_lowercase())
    }

    /// The table that an edit is meant for, if a temporary one would get it instead.
    pub fn hidden_table(&self, edit: &str) -> Option<String> {
        changed_table(edit).filter(|table| self.has_temporary(table))
    }
}

/// The name in a `CREATE TEMPORARY TABLE`.
fn new_temporary_table(sql: &str) -> Option<String> {
    let start = start_of(sql);
    let tokens = tokenize(start, Dialect::Mysql);
    let mut words = words(start, &tokens).peekable();
    words.next_if(|word| is(word, &["CREATE"]))?;
    while words.next_if(|word| is(word, &["OR", "REPLACE"])).is_some() {}
    words.next_if(|word| is(word, &["TEMPORARY"]))?;
    words.next_if(|word| is(word, &["TABLE"]))?;
    while words.next_if(|word| is(word, &["IF", "NOT", "EXISTS"])).is_some() {}
    table_name(words).map(|name| name.to_lowercase())
}

/// The table that an `UPDATE`, `INSERT` or `DELETE` for a row changes.
fn changed_table(sql: &str) -> Option<String> {
    let start = start_of(sql);
    let tokens = tokenize(start, Dialect::Mysql);
    let mut words = words(start, &tokens).peekable();
    words.next_if(|word| is(word, &["DELETE", "INSERT", "UPDATE"]))?;
    words.next_if(|word| is(word, &["FROM", "INTO"]));
    table_name(words)
}

/// A name is near the start, and an `INSERT` can be very long.
fn start_of(sql: &str) -> &str {
    &sql[..sql.floor_char_boundary(4096)]
}

fn words<'a>(sql: &'a str, tokens: &'a [Token]) -> impl Iterator<Item = &'a str> {
    tokens.iter().filter(|token| !token.is_trivia()).map(|token| &sql[token.range()])
}

fn is(word: &str, known: &[&str]) -> bool {
    known.iter().any(|known| word.eq_ignore_ascii_case(known))
}

/// Without its database.
fn table_name<'a>(mut words: Peekable<impl Iterator<Item = &'a str>>) -> Option<String> {
    let name = words.next()?;
    let name = if words.next_if_eq(&".").is_some() { words.next()? } else { name };
    Some(unquote(name))
}

fn selects_into(sql: &str) -> bool {
    let tokens = tokenize(sql, Dialect::Mysql);
    let mut words = tokens.iter().filter(|t| t.kind == TokenKind::Keyword).map(|t| &sql[t.range()]);
    statement_kind(sql, Dialect::Mysql) == StatementKind::Query && words.any(|word| word.eq_ignore_ascii_case("INTO"))
}

/// `kinds` also says which columns are a `BIT`.
fn values(row: Row, kinds: &[(ValueKind, bool)]) -> Vec<Value> {
    row.unwrap()
        .into_iter()
        .zip(kinds)
        .map(|(value, (kind, is_bit))| match value {
            mysql_async::Value::NULL => Value::Null,
            // It has up to 64 of them, which only make sense as a number.
            mysql_async::Value::Bytes(bytes) if *is_bit => {
                Value::Number(bytes.iter().fold(0, |number: u64, byte| number << 8 | u64::from(*byte)).to_string())
            }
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
        MYSQL_TYPE_BIT => ("bit", ValueKind::Number),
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
        type_name: with_digits(column, name),
        kind,
        origin: Some(origin).filter(|o| !o.table.is_empty() && !o.column.is_empty()),
    }
}

/// Adds what a table with such a column has to know, or it would lose digits.
fn with_digits(column: &mysql_async::Column, name: &str) -> String {
    let is_unsigned = column.flags().contains(ColumnFlags::UNSIGNED_FLAG);
    if name == "decimal" {
        // The length counts the sign and the point too.
        let scale = u32::from(column.decimals());
        let signs = u32::from(!is_unsigned) + u32::from(scale > 0);
        let digits = column.column_length().saturating_sub(signs).clamp(scale.max(1), 65);
        return format!("decimal({digits},{scale})");
    }
    let is_whole = matches!(name, "tinyint" | "smallint" | "mediumint" | "int" | "bigint");
    if is_whole && is_unsigned { format!("{name} unsigned") } else { name.to_owned() }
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
        // The driver puts this in front of the actual message, sometimes twice.
        other => connection_error(other.to_string().replace("Input/output error: ", "")),
    }
}
