//! Runs SQL files of any size, such as a dump.

use std::{
    collections::VecDeque,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

use encoding_rs_io::DecodeReaderBytesBuilder;
use ripgrip_sql::{Dialect, Splitter, tokenize};

use crate::{
    Column, DbError, Engine, ErrorKind, Flow, Outcome, Result, Session, Sink, Value, session::can_commit,
    structure::enter,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    /// One after the other.
    pub paths: Vec<PathBuf>,
    /// Where names without a schema belong. Without it, the connection decides.
    pub schema: Option<String>,
    /// Goes on after a statement that has failed, as `psql` does.
    pub keep_going: bool,
}

/// The first lines, to show what is in a file.
pub fn start(path: &Path) -> Result<String> {
    let mut reader = Reader::open(path, Dialect::Postgres)?;
    reader.read(START)?;
    // The last line can be cut in two.
    let end = if reader.is_end { reader.text.len() } else { reader.text.rfind('\n').unwrap_or(START / 4) };
    Ok(reader.text.chars().take(end).collect())
}

/// How many bytes are enough to recognize a file.
const START: usize = 8 << 10;

const DEADLOCK: &str = "[1213]";

/// How many errors a script shows. The rest only counts.
const SHOWN_ERRORS: usize = 5;

impl Session {
    /// Runs each statement of the files. The count is that of the statements.
    ///
    /// A file decides about its transactions. If it leaves one open, or fails within
    /// one, that is undone. `progress` gets the number of lines so far, and stops the
    /// script by returning `false`.
    pub async fn run_script(
        &mut self,
        script: &Script,
        mut progress: impl FnMut(usize) -> bool + Send,
    ) -> Result<Outcome> {
        let (mut count, mut lines, mut warnings) = (0, 0, Vec::new());
        for path in &script.paths {
            let place = match script.paths.as_slice() {
                [_] => String::new(),
                _ => format!("In {}: ", path.file_name().unwrap_or(path.as_os_str()).to_string_lossy()),
            };
            let mut last = lines;
            let progress = |line| {
                last = lines + line;
                progress(last)
            };
            let warning = self.run_file(path, script, &mut count, progress).await;
            let warning = warning.map_err(|error| DbError { message: format!("{place}{}", error.message), ..error })?;
            lines = last;
            warnings.extend(warning.into_iter().map(|warning| format!("{place}{warning}")));
        }
        Ok(Outcome { count, warning: (!warnings.is_empty()).then(|| warnings.join("\n")) })
    }

    /// Adds to the number of statements, and returns what the user should know.
    async fn run_file(
        &mut self,
        path: &Path,
        script: &Script,
        count: &mut usize,
        mut progress: impl FnMut(usize) -> bool + Send,
    ) -> Result<Vec<String>> {
        // The last file can have gone into another one.
        if let Some(enter) = script.schema.as_ref().and_then(|schema| enter(self.engine(), schema)) {
            self.exec(&enter).await?;
        }
        let mut reader = Reader::open(path, self.engine().dialect())?;
        let (mut errors, mut flaws) = (Vec::new(), Vec::new());
        let mut is_undone = false;
        let result = loop {
            let (line, sql) = match reader.next() {
                Ok(Some(statement)) => statement,
                Ok(None) => break Ok(()),
                Err(error) => break Err(error),
            };
            let was_open = self.in_transaction();
            match self.run_statement(&sql, &mut reader, &mut progress).await {
                Ok(()) => *count += 1,
                Err(error) => {
                    is_undone = was_open && self.has_undone_all(&sql, &error);
                    let line = line + error.position.map_or(0, |position| line_breaks(&sql[..position]));
                    let error = DbError { message: format!("Line {line}: {}", error.message), position: None, ..error };
                    // Oracle keeps a procedure that has errors. It may only need something that follows in the file.
                    if error.kind == ErrorKind::Partial {
                        *count += 1;
                        flaws.push(error.message);
                        continue;
                    }
                    if !script.keep_going || error.kind != ErrorKind::Query {
                        break Err(error);
                    }
                    errors.push(error.message);
                }
            }
            if !progress(reader.line) {
                break Err(DbError::new(ErrorKind::Cancelled, "Stopped."));
            }
        };

        // MySQL ends a transaction before it changes the structure, also if that fails.
        let _ = self.look_for_transaction().await;
        let was_open = self.in_transaction();
        let _ = self.rollback().await;
        match result {
            Ok(()) => {
                let mut warnings = Vec::new();
                if was_open {
                    warnings.push("The file does not end its transaction, so that was undone.".to_owned());
                }
                if !errors.is_empty() {
                    warnings.push(format!("{} statements failed.", errors.len()));
                    warnings.extend(errors.into_iter().take(SHOWN_ERRORS));
                }
                warnings.extend(flaws.into_iter().take(SHOWN_ERRORS));
                Ok(warnings)
            }
            Err(error) => {
                let left = match (was_open || is_undone, *count) {
                    (true, _) => "The open transaction was undone.".to_owned(),
                    (false, 0) => "Nothing was run before that.".to_owned(),
                    (false, count) => format!("What the {count} statements before that did stays."),
                };
                Err(DbError { message: format!("{}\n{left}", error.message), ..error })
            }
        }
    }

    /// Whether the server has undone the whole transaction because of this error.
    fn has_undone_all(&self, sql: &str, error: &DbError) -> bool {
        match self.engine() {
            // With `XACT_ABORT`, any error does it. A `COMMIT` before the error would leave no transaction either.
            Engine::SqlServer => !self.in_transaction() && !can_commit(sql),
            Engine::Mysql => error.message.contains(DEADLOCK),
            _ => false,
        }
    }

    async fn run_statement(
        &mut self,
        sql: &str,
        reader: &mut Reader,
        progress: &mut (impl FnMut(usize) -> bool + Send),
    ) -> Result<()> {
        if sql.starts_with('\\') {
            return Err(DbError::query("Commands of psql, such as \\connect, cannot be run"));
        }
        if self.engine().is_postgres_like() && copies(sql, "from", "stdin") {
            let data = || match progress(reader.line) {
                true => reader.data(),
                false => Err(DbError::new(ErrorKind::Cancelled, "Stopped.")),
            };
            return self.copy_in(sql, data).await;
        }
        self.run_quietly(sql).await
    }
}

/// Takes the rows that nobody asked to see.
pub(crate) struct Ignore;

impl Sink for Ignore {
    fn begin(&mut self, _: Vec<Column>) -> Result<()> {
        Ok(())
    }

    fn row(&mut self, _: Vec<Value>) -> Result<Flow> {
        Ok(Flow::Continue)
    }
}

/// `COPY … FROM stdin` is how `pg_dump` writes rows: the lines behind the statement are its data.
fn copies(sql: &str, direction: &str, place: &str) -> bool {
    let tokens = tokenize(sql, Dialect::Postgres).into_iter().filter(|token| !token.is_trivia());
    let mut words = tokens.map(|token| &sql[token.range()]);
    if !words.next().is_some_and(|word| word.eq_ignore_ascii_case("copy")) {
        return false;
    }
    let words: Vec<&str> = words.collect();
    words.windows(2).any(|pair| pair[0].eq_ignore_ascii_case(direction) && pair[1].eq_ignore_ascii_case(place))
}

/// Outside of a file, a `COPY` with the client has no data to read and no place to write to. The server would go on
/// waiting for the other side, and the session would be lost with its transaction.
pub(crate) fn refused_copy(sql: &str) -> Option<DbError> {
    if copies(sql, "from", "stdin") {
        return Some(DbError::query("COPY … FROM STDIN only works in a file. Use Import or Run SQL File"));
    }
    copies(sql, "to", "stdout").then(|| DbError::query("COPY … TO STDOUT cannot be run here. Use Export"))
}

fn line_breaks(text: &str) -> usize {
    text.bytes().filter(|byte| *byte == b'\n').count()
}

// ----------------------------------------------------------------------------
// Reading the file
// ----------------------------------------------------------------------------

/// How much is read at first. If it holds no whole statement, twice as much follows.
const CHUNK: usize = 64 << 10;

/// Hands out one statement after the other, with only a part of the file in memory.
struct Reader {
    input: Box<dyn Read + Send>,
    is_end: bool,
    splitter: Splitter,
    /// Bytes that are no character yet.
    bytes: Vec<u8>,
    /// What was read and is not in `ready` yet.
    text: String,
    /// There is no whole statement in `text`.
    needs_more: bool,
    /// `text` starts with the rest of the line of a `COPY` statement.
    before_data: bool,
    /// Statements, with the lines that they start in.
    ready: VecDeque<(usize, String)>,
    /// The line that `text` starts in.
    line: usize,
}

impl Reader {
    fn open(path: &Path, dialect: Dialect) -> Result<Self> {
        // Windows PowerShell writes UTF-16, and its byte order mark says so.
        let input = DecodeReaderBytesBuilder::new()
            .utf8_passthru(true)
            .strip_bom(true)
            .bom_override(true)
            .build(File::open(path)?);
        Ok(Self {
            input: Box::new(input),
            is_end: false,
            splitter: Splitter::new(dialect),
            bytes: Vec::new(),
            text: String::new(),
            needs_more: true,
            before_data: false,
            ready: VecDeque::new(),
            line: 1,
        })
    }

    fn next(&mut self) -> Result<Option<(usize, String)>> {
        let mut size = CHUNK;
        loop {
            if let Some(statement) = self.ready.pop_front() {
                return Ok(Some(statement));
            }
            if self.needs_more && !self.is_end {
                self.read(size)?;
                size *= 2;
            }
            if self.is_end && self.text.is_empty() {
                return Ok(None);
            }
            let (statements, mut rest) = self.splitter.split(&self.text, self.is_end);
            self.needs_more = true;
            let mut seen = 0;
            for range in statements.into_iter().map(|statement| statement.range) {
                self.line += line_breaks(&self.text[seen..range.start]);
                seen = range.start;
                let sql = self.text[range.clone()].to_owned();
                let has_data = copies(&sql, "from", "stdin");
                self.ready.push_back((self.line, sql));
                if has_data {
                    // What looked like statements behind it is data.
                    (rest, self.needs_more, self.before_data) = (range.end, false, true);
                    break;
                }
            }
            self.line += line_breaks(&self.text[seen..rest]);
            self.text.drain(..rest);
        }
    }

    /// The next lines of the data behind a `COPY` statement, up to the line `\.`.
    fn data(&mut self) -> Result<Option<Vec<u8>>> {
        loop {
            if self.before_data
                && let Some(end) = self.text.find('\n')
            {
                self.take(end + 1);
                self.before_data = false;
            }
            if !self.before_data {
                let mut end = 0;
                for line in self.text.split_inclusive('\n') {
                    if line.trim_end_matches(['\r', '\n']) == "\\." && (line.ends_with('\n') || self.is_end) {
                        if end == 0 {
                            self.take(line.len());
                            return Ok(None);
                        }
                        return Ok(Some(self.take(end)));
                    }
                    if line.ends_with('\n') || self.is_end {
                        end += line.len();
                    }
                }
                if end > 0 {
                    return Ok(Some(self.take(end)));
                }
            }
            if self.is_end {
                return Ok(None);
            }
            self.read(CHUNK)?;
        }
    }

    fn take(&mut self, end: usize) -> Vec<u8> {
        let taken: String = self.text.drain(..end).collect();
        self.line += line_breaks(&taken);
        taken.into_bytes()
    }

    fn read(&mut self, size: usize) -> Result<()> {
        let count = self.input.by_ref().take(size as u64).read_to_end(&mut self.bytes)?;
        self.is_end = count < size;
        let valid = match std::str::from_utf8(&self.bytes) {
            Ok(text) => text.len(),
            // The rest of the last character comes with the next bytes.
            Err(error) if error.error_len().is_none() && !self.is_end => error.valid_up_to(),
            Err(error) => {
                let before = self.bytes[..error.valid_up_to()].iter().filter(|byte| **byte == b'\n').count();
                let line = self.line + line_breaks(&self.text) + before;
                let message =
                    format!("Line {line} is not UTF-8 text. `mysqldump` needs --hex-blob for binary columns.");
                return Err(DbError::new(ErrorKind::Io, message));
            }
        };
        let rest = self.bytes.split_off(valid);
        let text = String::from_utf8(std::mem::replace(&mut self.bytes, rest));
        self.text.push_str(&text.expect("checked above"));
        Ok(())
    }
}
