//! What goes over the wire to and from Redis, in both versions of its protocol.
//!
//! This is small enough to write down here, and the libraries for it are made for programs:
//! they turn replies into types, share a connection, and give up on slow commands. A console
//! wants none of that.

use std::pin::Pin;

use tokio::io::{AsyncBufRead, AsyncBufReadExt as _, AsyncReadExt as _};

use crate::{DbError, ErrorKind, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Nil,
    /// As the server wrote it: whole numbers of any size, `1.5`, `inf`.
    Number(String),
    Bool(bool),
    /// Such as `OK`.
    Status(String),
    Bytes(Vec<u8>),
    /// A report for people, such as that of `INFO`.
    Report(String),
    Error(String),
    List(Vec<Reply>),
    Map(Vec<(Reply, Reply)>),
}

/// A reply inside of a reply inside of … Real ones have a handful of levels.
const MAX_DEPTH: usize = 64;
/// Of everything that is not counted in bytes first: statuses, errors and numbers.
const MAX_LINE: u64 = 64 * 1024;

impl Reply {
    /// Fails if the server refused the command.
    pub fn accepted(self) -> Result<Self> {
        match self {
            Reply::Error(message) => {
                let is_login = message.starts_with("NOAUTH") || message.starts_with("WRONGPASS");
                Err(DbError::new(if is_login { ErrorKind::Auth } else { ErrorKind::Query }, message))
            }
            reply => Ok(reply),
        }
    }

    pub fn into_list(self) -> Vec<Reply> {
        match self {
            Reply::List(replies) => replies,
            Reply::Map(pairs) => pairs.into_iter().flat_map(|(key, value)| [key, value]).collect(),
            _ => Vec::new(),
        }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        match self {
            Reply::Bytes(bytes) => bytes,
            Reply::Number(text) | Reply::Status(text) | Reply::Report(text) => text.into_bytes(),
            _ => Vec::new(),
        }
    }

    pub fn into_text(self) -> String {
        String::from_utf8_lossy(&self.into_bytes()).into_owned()
    }
}

/// Appends a command to what is going to be sent.
pub fn write(out: &mut Vec<u8>, arguments: &[impl AsRef<[u8]>]) {
    out.extend_from_slice(format!("*{}\r\n", arguments.len()).as_bytes());
    for argument in arguments {
        let argument = argument.as_ref();
        out.extend_from_slice(format!("${}\r\n", argument.len()).as_bytes());
        out.extend_from_slice(argument);
        out.extend_from_slice(b"\r\n");
    }
}

/// Reads one reply, and skips what nobody has asked for.
pub async fn read(stream: &mut (impl AsyncBufRead + Unpin + Send)) -> Result<Reply> {
    read_nested(stream, 0).await
}

/// Reads the next thing that the server sends by itself, such as a message of a channel. The old
/// protocol has plain lists for them.
pub async fn read_push(stream: &mut (impl AsyncBufRead + Unpin + Send)) -> Result<Reply> {
    if stream.fill_buf().await.map_err(lost)?.first() != Some(&b'>') {
        return read(stream).await;
    }
    let line = read_line(stream).await?;
    let count = line[1..].parse().map_err(|_| not_redis())?;
    read_list(stream, count, 0).await.map(Reply::List)
}

type Reading<'a> = Pin<Box<dyn Future<Output = Result<Reply>> + Send + 'a>>;

fn read_nested<R: AsyncBufRead + Unpin + Send>(stream: &mut R, depth: usize) -> Reading<'_> {
    Box::pin(async move {
        if depth > MAX_DEPTH {
            return Err(not_redis());
        }
        loop {
            let line = read_line(stream).await?;
            let (kind, rest) = line.split_at_checked(1).ok_or_else(not_redis)?;
            let count = || rest.parse::<usize>().map_err(|_| not_redis());
            return Ok(match kind {
                "+" => Reply::Status(rest.to_owned()),
                "-" => Reply::Error(rest.to_owned()),
                ":" | "," | "(" => Reply::Number(rest.to_owned()),
                "#" => Reply::Bool(rest == "t"),
                "_" => Reply::Nil,
                "$" | "*" if rest == "-1" => Reply::Nil,
                "$" => Reply::Bytes(read_bytes(stream, count()?).await?),
                "!" => Reply::Error(lossy(read_bytes(stream, count()?).await?)),
                "=" => {
                    let text = lossy(read_bytes(stream, count()?).await?);
                    // Its format comes first, as in `txt:`.
                    Reply::Report(text.split_once(':').map_or_else(String::new, |(_, text)| text.to_owned()))
                }
                "*" | "~" => Reply::List(read_list(stream, count()?, depth).await?),
                "%" => Reply::Map(read_pairs(stream, count()?, depth).await?),
                // Remarks about the reply that follows, and messages that belong to no command.
                "|" => {
                    read_pairs(stream, count()?, depth).await?;
                    continue;
                }
                ">" => {
                    read_list(stream, count()?, depth).await?;
                    continue;
                }
                _ => return Err(not_redis()),
            });
        }
    })
}

async fn read_list<R: AsyncBufRead + Unpin + Send>(stream: &mut R, count: usize, depth: usize) -> Result<Vec<Reply>> {
    // The number comes from the server, so it must not decide how much memory is taken.
    let mut replies = Vec::with_capacity(count.min(1024));
    for _ in 0..count {
        replies.push(read_nested(stream, depth + 1).await?);
    }
    Ok(replies)
}

async fn read_pairs<R: AsyncBufRead + Unpin + Send>(
    stream: &mut R,
    count: usize,
    depth: usize,
) -> Result<Vec<(Reply, Reply)>> {
    let mut pairs = Vec::with_capacity(count.min(1024));
    for _ in 0..count {
        pairs.push((read_nested(stream, depth + 1).await?, read_nested(stream, depth + 1).await?));
    }
    Ok(pairs)
}

async fn read_line(stream: &mut (impl AsyncBufRead + Unpin + Send)) -> Result<String> {
    let mut line = Vec::new();
    stream.take(MAX_LINE).read_until(b'\n', &mut line).await.map_err(lost)?;
    if line.is_empty() {
        return Err(closed());
    }
    let line = line.strip_suffix(b"\r\n").ok_or_else(not_redis)?;
    Ok(String::from_utf8_lossy(line).into_owned())
}

/// Reads this many bytes, and the end of the line after them.
async fn read_bytes(stream: &mut (impl AsyncBufRead + Unpin + Send), count: usize) -> Result<Vec<u8>> {
    let (mut bytes, whole) = (Vec::new(), count.saturating_add(2));
    stream.take(whole as u64).read_to_end(&mut bytes).await.map_err(lost)?;
    if bytes.len() < whole {
        return Err(closed());
    }
    bytes.truncate(count);
    Ok(bytes)
}

fn lossy(bytes: Vec<u8>) -> String {
    String::from_utf8_lossy(&bytes).into_owned()
}

fn lost(error: std::io::Error) -> DbError {
    DbError::new(ErrorKind::Connection, error.to_string())
}

fn closed() -> DbError {
    DbError::new(ErrorKind::Connection, "The server closed the connection")
}

fn not_redis() -> DbError {
    DbError::new(ErrorKind::Connection, "The server does not answer like Redis")
}
