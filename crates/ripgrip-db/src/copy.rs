//! Copies a table into another schema, which can be in a database of another kind.

use std::time::Duration;

use jiff::{
    Timestamp,
    tz::{Offset, TimeZone},
};
use ripgrip_sql::{TokenKind, tokenize};
use tokio::{sync::mpsc, task::JoinHandle};

use crate::{
    Canceller, Collector, Column, ColumnInfo, DbError, Engine, ErrorKind, Finish, Flow, Outcome, Result, Session, Sink,
    Table, Value, Window, clickhouse,
    design::Design,
    edit::{self, EditTarget, literal, literal_of, overriding, qualified, quote},
    floats::{self, exactly, is_cut},
    import::{batch, is_flag},
    rounding::{self, Room},
};

/// How often work that waits for rows looks whether it should stop.
pub(crate) const PATIENCE: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableCopy {
    pub(crate) from: EditTarget,
    pub to: EditTarget,
    /// Makes the new table. Empty if the rows go into one that is there.
    pub create: Vec<String>,
    /// Those of the old table, each with the one that gets its values.
    pub(crate) columns: Vec<(ColumnInfo, ColumnInfo)>,
    pub with_rows: bool,
}

impl TableCopy {
    /// Copies into a new table.
    ///
    /// It gets the columns, the primary key, and the indexes and defaults that the other
    /// database can have too. Foreign keys, checks and triggers are left out: they are about
    /// other tables, or written in the language of one database.
    pub fn into_new(from: EditTarget, table: &Table, to: EditTarget, with_rows: bool) -> Result<Self, String> {
        let mut design = Design::of(&to.schema, table);
        design.name = to.table.clone();
        design.foreign_keys.clear();
        design.checks.clear();
        design.key_name.clear();
        let keys: Vec<String> =
            design.columns.iter().filter(|c| c.info.primary_key).map(|c| c.info.name.clone()).collect();
        let indexed: Vec<&String> = table.indexes.iter().flat_map(|index| &index.columns).collect();
        for column in &mut design.columns {
            column.origin = None;
            let is_only_key = keys == [column.info.name.as_str()];
            column.info =
                convert(from.engine, to.engine, &column.info, is_only_key, indexed.contains(&&column.info.name));
        }
        // The name of an index is taken if both tables are in one schema, and outside of
        // MySQL it has to differ from those of other tables.
        let same_names = (from.engine, &from.table) == (to.engine, &to.table) && from.schema != to.schema;
        let infos: Vec<ColumnInfo> = design.columns.iter().map(|column| column.info.clone()).collect();
        if !to.engine.has_indexes() {
            design.indexes.clear();
        }
        design.indexes.retain_mut(|index| {
            if !same_names {
                index.name.clear();
            }
            index.constraint = false;
            let fits = |name: &String| {
                let column = infos.iter().find(|info| info.name == *name);
                // MySQL only indexes the start of a long text, and wants to know how much.
                column.is_some_and(|info| to.engine != Engine::Mysql || !is_long(&info.type_name))
            };
            !index.partial && index.columns.iter().all(fits)
        });
        let create = design.create(to.engine)?;
        let columns = table.columns.iter().cloned().zip(infos).collect();
        Ok(Self { from, to, create, columns, with_rows })
    }

    /// Adds the rows to a table that is there. Columns with the same name belong together.
    pub fn into_existing(from: EditTarget, table: &Table, to: EditTarget, existing: &Table) -> Result<Self, String> {
        let free: Vec<&ColumnInfo> = existing.columns.iter().filter(|column| !column.generated).collect();
        let found = match_names(&names(&table.columns), &names(free.iter().copied()), false);
        let pairs = table.columns.iter().zip(found);
        let columns: Vec<_> =
            pairs.filter_map(|(column, place)| Some((column.clone(), free[place?].clone()))).collect();
        if columns.is_empty() {
            return Err(format!("{} has no column with the name of one in {}", to.table, from.table));
        }
        Ok(Self { from, to, create: Vec::new(), columns, with_rows: true })
    }

    /// The names of the columns that get values.
    pub fn filled(&self) -> Vec<&str> {
        self.columns.iter().map(|(_, column)| column.name.as_str()).collect()
    }

    pub(crate) fn select(&self) -> String {
        let engine = self.from.engine;
        let columns = self.columns.iter().map(|(column, _)| {
            let name = exactly(engine, column);
            // MySQL has no type for a time with its zone, so it gets the time in UTC.
            let has_zone = Family::of(engine, &column.type_name) == Family::Moment;
            if has_zone && self.to.engine == Engine::Mysql { format!("{name} AT TIME ZONE 'UTC'") } else { name }
        });
        let columns: Vec<String> = columns.collect();
        format!("SELECT {} FROM {}", columns.join(", "), qualified(engine, &self.from.schema, &self.from.table))
    }

    /// Whether the sessions of MySQL have to be in UTC, as in [`needs_utc`].
    pub(crate) fn is_in_utc(&self) -> bool {
        let (from, to) = (self.from.engine, self.to.engine);
        self.columns.iter().any(|(old, new)| needs_utc((from, &old.type_name), (to, &new.type_name)))
    }

    pub(crate) fn fits(&self) -> Vec<Fit> {
        let (from, to) = (self.from.engine, self.to.engine);
        let fit = |(old, new): &(ColumnInfo, ColumnInfo)| {
            let fit = Fit::new(from, to, new);
            Fit { is_float: fit.is_float || is_cut(from, old), ..fit }
        };
        self.columns.iter().map(fit).collect()
    }
}

/// Whether the values go from a `timestamp` of MySQL to a column that knows the zone of its times, or the other way
/// round. MySQL returns and takes them as a time in the zone of the session, and [`Fit`] as one in UTC.
pub(crate) fn needs_utc(from: (Engine, &str), to: (Engine, &str)) -> bool {
    let follows_session =
        |(engine, name): (Engine, &str)| engine == Engine::Mysql && name.to_ascii_lowercase().starts_with("timestamp");
    let has_zone = |(engine, name): (Engine, &str)| Family::of(engine, name) == Family::Moment;
    follows_session(from) && has_zone(to) || has_zone(from) && follows_session(to)
}

fn names<'a>(columns: impl IntoIterator<Item = &'a ColumnInfo>) -> Vec<&'a str> {
    columns.into_iter().map(|column| column.name.as_str()).collect()
}

/// Finds for each name the place of the other one that belongs to it.
///
/// PostgreSQL can have `name` and `Name` in one table. So the same spelling comes first, and nothing is taken twice.
/// `is_loose` also takes `User Id` for `user_id`, as the names in a file can be written for people.
pub fn match_names(names: &[&str], others: &[&str], is_loose: bool) -> Vec<Option<usize>> {
    let letters = |name: &str| name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    let spellings: [fn(&str) -> String; 3] = [str::to_owned, str::to_lowercase, letters];
    let (mut found, mut free) = (vec![None; names.len()], vec![true; others.len()]);
    for spelling in &spellings[..if is_loose { 3 } else { 2 }] {
        let others: Vec<String> = others.iter().map(|other| spelling(other)).collect();
        for (name, place) in names.iter().zip(&mut found).filter(|(_, place)| place.is_none()) {
            let name = spelling(name);
            *place = (0..others.len()).find(|&other| free[other] && !name.is_empty() && others[other] == name);
            if let Some(place) = *place {
                free[place] = false;
            }
        }
    }
    found
}

// ----------------------------------------------------------------------------
// Moving the rows
// ----------------------------------------------------------------------------

/// A server undoes only what is in a transaction once a connection has ended.
const LOST: &str =
    "The connection was lost, so a new table, or the rows of a table without transactions, may have stayed.";

impl Session {
    /// Copies a table into this database: either everything, or nothing.
    ///
    /// `reader` is connected to the other database. There is none if both tables are in
    /// this one, as SQLite would wait for itself then. `progress` gets the number of rows
    /// so far, and stops the copy by returning `false`.
    pub async fn copy_table(
        &mut self,
        copy: &TableCopy,
        reader: Option<Session>,
        mut progress: impl FnMut(usize) -> bool,
    ) -> Result<Outcome> {
        self.keep_values().await?;
        let fill = async |session: &mut Session| session.copy_rows(copy, reader, &mut progress).await;
        self.make_and_fill(&copy.create, &target(&copy.to), fill).await
    }

    /// Runs `create` if there is a table to make, and then `fill`: either both, or nothing.
    pub(crate) async fn make_and_fill(
        &mut self,
        create: &[String],
        table: &str,
        fill: impl AsyncFnOnce(&mut Session) -> Result<Outcome>,
    ) -> Result<Outcome> {
        // Where that ends the transaction, creating a table has to come first.
        let comes_first = self.engine().commits_changes_of_structure() && !create.is_empty();
        if comes_first {
            self.execute(create).await?;
        }
        self.begin_if_manual().await?;
        let [begin, accept, undo] = self.step().await?;
        self.exec(&begin).await?;
        let mut created = Ok(());
        for sql in create.iter().filter(|_| !comes_first) {
            created = self.exec(sql).await;
            if created.is_err() {
                break;
            }
        }
        let filled = match created {
            Ok(()) => fill(self).await,
            Err(error) => Err(error),
        };
        let result = match filled {
            Ok(outcome) => self.accept_step(&accept, &undo).await.map(|()| outcome),
            Err(error) if comes_first => {
                let _ = self.exec(&undo).await;
                Err(error)
            }
            Err(error) => {
                let error = self.undo_step(&undo, error).await;
                if self.engine() == Engine::SqlServer {
                    // Undoing does not turn this off again.
                    let _ = self.exec(&format!("SET IDENTITY_INSERT {table} OFF")).await;
                }
                Err(error)
            }
        };
        if result.is_err() && comes_first {
            let _ = self.exec(&format!("DROP TABLE {table}")).await;
        }
        let can_leave_parts = comes_first || self.engine() == Engine::Mysql;
        match result {
            // The error can also be of the server that the rows come from. Then all of this was undone.
            Err(error) if can_leave_parts && error.kind == ErrorKind::Connection && self.ping().await.is_err() => {
                Err(DbError::new(ErrorKind::Partial, format!("{}\n{LOST}", error.message)))
            }
            result => result,
        }
    }

    async fn copy_rows(
        &mut self,
        copy: &TableCopy,
        reader: Option<Session>,
        progress: &mut impl FnMut(usize) -> bool,
    ) -> Result<Outcome> {
        if !copy.with_rows {
            return Ok(Outcome::default());
        }
        let head = insert_into(&copy.to, &copy.filled());
        self.take_numbers(&target(&copy.to), &copy.filled(), true).await?;
        let (count, rounded) = match reader {
            Some(mut reader) => {
                match copy.is_in_utc() {
                    true => self.use_utc_with(&mut reader).await?,
                    false => reader.use_time_zone_of(self).await?,
                }
                let fits: Vec<_> = copy.fits().into_iter().map(Some).collect();
                self.receive_rows(copy.select(), &head, &fits, reader, progress).await?
            }
            None => (self.insert_query(&head, &copy.select()).await?, 0),
        };
        let taken = self.pass_numbers(&target(&copy.to), &copy.filled()).await?;
        Ok(Outcome { count, warning: warnings([rounding::warning(rounded), taken]) })
    }

    /// Lets the database itself write the rows of a query.
    pub(crate) async fn insert_query(&mut self, head: &str, query: &str) -> Result<usize> {
        let sql = match self.engine() {
            Engine::SqlServer => ripgrip_sql::tsql::insert_rows_of(head, query),
            _ => format!("{head} {query}"),
        };
        match self.fetch(&sql, Window::ALL, &mut Collector::new(Window::ALL), false).await? {
            Finish::Affected(count) => Ok(count as usize),
            Finish::Rows | Finish::Done => Ok(0),
        }
    }

    /// Reads the rows of a query and writes them at the same time, with only a few batches in
    /// memory. `fits` has an entry for each column of the query, and `None` leaves it out. Returns how many rows
    /// there were, and how many numbers the server has rounded.
    pub(crate) async fn receive_rows(
        &mut self,
        query: String,
        head: &str,
        fits: &[Option<Fit>],
        reader: Session,
        progress: &mut impl FnMut(usize) -> bool,
    ) -> Result<(usize, usize)> {
        let mut reader = Reader::start(reader, query, batch(self.engine()));
        let (mut count, mut rounded) = (0, 0);
        let written = loop {
            match tokio::time::timeout(PATIENCE, reader.batches.recv()).await {
                Ok(None) => break Ok((count, rounded)),
                Ok(Some(batch)) => {
                    match self.insert_rows(head, fits, &batch).await {
                        Ok(more) => rounded += more,
                        Err(error) => break Err(error),
                    }
                    count += batch.len();
                }
                // The other database still looks for rows.
                Err(_) => {}
            }
            if !progress(count) {
                break Err(stopped());
            }
        };
        match written {
            Ok(counts) => reader.finish().await.map(|_| counts),
            Err(error) => {
                reader.stop().await;
                Err(error)
            }
        }
    }

    /// Returns how many numbers the server has rounded.
    pub(crate) async fn insert_rows(&mut self, head: &str, fits: &[Option<Fit>], rows: &[Vec<Value>]) -> Result<usize> {
        let engine = self.engine();
        let mut rounded = 0;
        let mut misfit = None;
        let mut row = |row: &Vec<Value>| {
            let used = row.iter().zip(fits).filter_map(|(value, fit)| Some((value, fit.as_ref()?)));
            let used = used.map(|(value, fit)| {
                let value = fit.apply(value.clone());
                rounded += usize::from(fit.room.rounds(&value));
                if engine == Engine::ClickHouse && misfit.is_none() {
                    misfit = clickhouse::misfit(&fit.name, &fit.type_name, &value);
                }
                literal_of(engine, &fit.type_name, &value)
            });
            format!("({})", used.collect::<Vec<_>>().join(", "))
        };
        let rows: Vec<String> = rows.iter().map(&mut row).collect();
        if let Some(problem) = misfit {
            return Err(DbError::query(problem));
        }
        self.add_rows(&format!("{head} VALUES "), &rows).await?;
        Ok(rounded)
    }

    /// MySQL takes the number 0 as a wish for the next free one otherwise. And its older servers have left dates
    /// such as 0000-00-00 in many tables, which are refused now.
    ///
    /// Without `STRICT_ALL_TABLES`, it would also cut long texts in tables that have no transactions.
    pub(crate) async fn keep_values(&mut self) -> Result<()> {
        match self.engine() {
            Engine::Mysql => {
                let mode = "REPLACE(REPLACE(@@sql_mode, 'NO_ZERO_IN_DATE', ''), 'NO_ZERO_DATE', '')";
                self.exec(&format!("SET SESSION sql_mode = CONCAT({mode}, ',NO_AUTO_VALUE_ON_ZERO,STRICT_ALL_TABLES')"))
                    .await
            }
            _ => Ok(()),
        }
    }

    /// Makes the one of both that is MySQL return and take a `timestamp` in UTC.
    pub(crate) async fn use_utc_with(&mut self, other: &mut Session) -> Result<()> {
        for session in [self, other] {
            if session.engine() == Engine::Mysql {
                session.use_time_zone(UTC).await?;
            }
        }
        Ok(())
    }

    /// The zone that MySQL returns a `timestamp` in.
    pub(crate) async fn own_time_zone(&mut self) -> Result<TimeZone> {
        let name = self.rows("SELECT @@session.time_zone").await?[0][0].display().unwrap_or_default();
        if let Ok(zone) = TimeZone::get(&name) {
            return Ok(zone);
        }
        let differences = self.rows(DIFFERENCES).await?;
        let [winter, summer] = [0, 1].map(|column| differences[0][column].display().unwrap_or_default());
        let minutes = |difference: &str| -> Option<i32> {
            let (hours, minutes) = difference.trim_start_matches('-').split_once(':')?;
            let minutes = hours.parse::<i32>().ok()? * 60 + minutes.parse::<i32>().ok()?;
            Some(if difference.starts_with('-') { -minutes } else { minutes })
        };
        let offset = minutes(&winter).filter(|_| winter == summer);
        let offset = offset.and_then(|minutes| Offset::from_seconds(minutes * 60).ok());
        offset.map(TimeZone::fixed).ok_or_else(|| DbError::query(DIFFERENT_ZONES))
    }

    /// Makes MySQL return a `timestamp`, and ClickHouse a `DateTime`, as the other session would, which can be on a
    /// server in another time zone. The other databases name the zone in the value.
    ///
    /// Without the name of the zone, only its difference is left. That is not enough where the
    /// clocks change in summer: half of the times would be wrong by an hour.
    pub(crate) async fn use_time_zone_of(&mut self, other: &mut Session) -> Result<()> {
        const ZONE: &str = "SELECT @@session.time_zone, @@system_time_zone";
        match (self.engine(), other.engine()) {
            (Engine::Mysql, Engine::Mysql) => {}
            (Engine::ClickHouse, Engine::ClickHouse) => {
                let (own, others) = (self.zones().await?, other.zones().await?);
                if !own.can_change && own.of_tables != others.of_tables {
                    return Err(DbError::query(ONLY_ONE_ZONE));
                }
                // Some servers before 26.4 already read the times of an insert in the zone of the session.
                if others.of_session != others.of_tables {
                    other.use_time_zone(&others.of_tables).await?;
                }
                return self.use_time_zone(&others.of_tables).await;
            }
            _ => return Ok(()),
        }
        let (own, others) = (self.rows(ZONE).await?, other.rows(ZONE).await?);
        if own == others {
            return Ok(());
        }
        if let Some(name) = others[0][0].display().filter(|name| name != "SYSTEM") {
            // Not every server knows the names of the zones.
            let named = format!("SET SESSION time_zone = {}", literal(Engine::Mysql, &Value::Text(name)));
            match self.exec(&named).await {
                Err(error) if error.kind != ErrorKind::Connection => {}
                done => return done,
            }
        }
        let differences = other.rows(DIFFERENCES).await?;
        let [Some(winter), Some(summer)] = [0, 1].map(|column| differences[0][column].display()) else {
            return Ok(());
        };
        if winter != summer {
            return Err(DbError::query(DIFFERENT_ZONES));
        }
        let sign = if winter.starts_with('-') { "" } else { "+" };
        self.exec(&format!("SET SESSION time_zone = '{sign}{winter}'")).await
    }
}

pub(crate) const UTC: &str = "+00:00";

/// How far the zone of a session of MySQL is from UTC on the first days of January and July 2026.
const DIFFERENCES: &str = "SELECT
    TIME_FORMAT(TIMEDIFF(FROM_UNIXTIME(1767225600), '2026-01-01 00:00:00'), '%H:%i'),
    TIME_FORMAT(TIMEDIFF(FROM_UNIXTIME(1782864000), '2026-07-01 00:00:00'), '%H:%i')";

const DIFFERENT_ZONES: &str =
    "The servers are in different time zones. Choose the same one in the properties of both data sources";

const ONLY_ONE_ZONE: &str =
    "Times cannot be copied between two time zones with this version of ClickHouse. It takes 26.4 or newer";

/// The time zones of a session of ClickHouse.
struct Zones {
    of_session: String,
    of_tables: String,
    /// Before 26.4, the times of a table stay in the zone of the server, and only calculated ones follow the session.
    can_change: bool,
}

impl Session {
    async fn zones(&mut self) -> Result<Zones> {
        let row = self.rows("SELECT timeZone(), serverTimezone(), version()").await?.swap_remove(0);
        let [of_session, of_server, version] = [0, 1, 2].map(|column| row[column].display().unwrap_or_default());
        let mut parts = version.split('.').map(|part| part.parse().unwrap_or(0));
        let can_change = (parts.next(), parts.next()) >= (Some(26), Some(4));
        let of_tables = if can_change { of_session.clone() } else { of_server };
        Ok(Zones { of_session, of_tables, can_change })
    }

    /// Rows that are already loaded no longer tell which of their times were calculated.
    pub(crate) async fn check_zone_of_loaded_rows(&mut self) -> Result<()> {
        if self.engine() != Engine::ClickHouse {
            return Ok(());
        }
        let zones = self.zones().await?;
        if zones.of_session == zones.of_tables { Ok(()) } else { Err(DbError::query(ONLY_ONE_ZONE)) }
    }
}

/// Reads rows in a task of its own, a few batches ahead.
pub(crate) struct Reader {
    /// Ends after the last row, and also after an error. [`Self::finish`] tells which.
    pub batches: mpsc::Receiver<Batch>,
    canceller: Canceller,
    task: JoinHandle<Result<Vec<Column>>>,
}

impl Reader {
    /// `most` is how many rows and bytes are in each batch.
    pub fn start(mut session: Session, sql: String, most: (usize, usize)) -> Self {
        let (sender, batches) = mpsc::channel(4);
        let canceller = session.canceller();
        let task = tokio::spawn(async move {
            let mut sink = Batches { sender, columns: Vec::new(), batch: Vec::new(), size: 0, most };
            session.run(&sql, Window::ALL, &mut sink).await?;
            sink.send();
            Ok(sink.columns)
        });
        Self { batches, canceller, task }
    }

    pub async fn finish(self) -> Result<Vec<Column>> {
        self.task.await.unwrap_or_else(|error| Err(DbError::new(ErrorKind::Io, error.to_string())))
    }

    pub async fn stop(self) {
        drop(self.batches);
        let _ = self.canceller.cancel().await;
        let _ = self.task.await;
    }
}

type Batch = Vec<Vec<Value>>;

/// Hands the rows over in groups, and waits while the writer is behind.
struct Batches {
    sender: mpsc::Sender<Batch>,
    columns: Vec<Column>,
    batch: Batch,
    size: usize,
    most: (usize, usize),
}

impl Batches {
    fn send(&mut self) -> Flow {
        self.size = 0;
        let batch = std::mem::take(&mut self.batch);
        // A sink cannot await. The runtime moves its other tasks to another thread.
        let sent = batch.is_empty() || tokio::task::block_in_place(|| self.sender.blocking_send(batch)).is_ok();
        if sent { Flow::Continue } else { Flow::Stop }
    }
}

impl Sink for Batches {
    fn begin(&mut self, columns: Vec<Column>) -> Result<()> {
        self.columns = columns;
        Ok(())
    }

    fn row(&mut self, row: Vec<Value>) -> Result<Flow> {
        self.size += size(&row);
        self.batch.push(row);
        let is_full = self.batch.len() >= self.most.0 || self.size >= self.most.1;
        Ok(if is_full { self.send() } else { Flow::Continue })
    }
}

/// How long a row is as SQL, more or less.
pub(crate) fn size(row: &[Value]) -> usize {
    let size = |value: &Value| match value {
        Value::Null => 4,
        Value::Number(text) | Value::Text(text) | Value::Document(text) => text.len() + 4,
        Value::Bytes(bytes) => bytes.len() * 2 + 4,
    };
    row.iter().map(size).sum()
}

/// What is said if one of several copies fails. Those before it stay.
pub fn stopped_at(copies: &[TableCopy], failed: usize, error: DbError) -> DbError {
    if failed == 0 {
        return error;
    }
    let names: Vec<&str> = copies[..failed].iter().map(|copy| copy.to.table.as_str()).collect();
    let (name, names) = (&copies[failed].to.table, names.join(", "));
    DbError::new(ErrorKind::Partial, format!("{}\nStopped at {name}. Copied before it: {names}", error.message))
}

/// The outcomes of several copies as one.
pub fn together(outcomes: Vec<Outcome>) -> Outcome {
    let count = outcomes.iter().map(|outcome| outcome.count).sum();
    Outcome { count, warning: warnings(outcomes.into_iter().map(|outcome| outcome.warning)) }
}

/// Below each other, as each is translated on its own.
pub(crate) fn warnings(all: impl IntoIterator<Item = Option<String>>) -> Option<String> {
    let all: Vec<String> = all.into_iter().flatten().collect();
    (!all.is_empty()).then(|| all.join("\n"))
}

pub(crate) fn stopped() -> DbError {
    DbError::new(ErrorKind::Cancelled, "The copy was stopped")
}

pub(crate) fn target(to: &EditTarget) -> String {
    qualified(to.engine, &to.schema, &to.table)
}

/// The start of an `INSERT`, up to the rows or the query that returns them.
pub(crate) fn insert_into(to: &EditTarget, columns: &[&str]) -> String {
    let names: Vec<String> = columns.iter().map(|name| quote(to.engine, name)).collect();
    let overriding = overriding(to.engine);
    format!("INSERT INTO {} ({}){overriding}", target(to), names.join(", "))
}

/// Turns a value into what the type of the new column wants.
pub(crate) struct Fit {
    from: Engine,
    to: Engine,
    name: String,
    type_name: String,
    family: Family,
    is_flag: bool,
    is_datetime: bool,
    /// It comes with the digits of a `double`, or goes into a `float` of MySQL.
    is_float: bool,
    room: Room,
}

impl Fit {
    pub fn new(from: Engine, to: Engine, column: &ColumnInfo) -> Self {
        let family = Family::of(to, &column.type_name);
        let is_flag = family == Family::Bool || is_flag(to, &column.type_name);
        let is_datetime = is_datetime(&column.type_name);
        let (is_float, room) = (is_cut(to, column), Room::of(to, &family));
        let (name, type_name) = (column.name.clone(), column.type_name.clone());
        Self { from, to, name, type_name, family, is_flag, is_datetime, is_float, room }
    }

    pub fn apply(&self, mut value: Value) -> Value {
        if self.is_float {
            floats::shorten(&mut value);
        }
        if self.type_name == edit::VARIANT {
            return value;
        }
        let is_postgres = self.to.is_postgres_like();
        let yes_or_no = |yes: bool| match is_postgres {
            true => Value::Text(yes.to_string()),
            false => Value::Number(u8::from(yes).to_string()),
        };
        let is_foreign = self.from == Engine::SqlServer && (is_postgres || self.to == Engine::Mysql);
        let value = match value {
            Value::Text(text) if is_foreign && self.family.is_time() => Value::Text(time_of_mssql(&text)),
            value => value,
        };
        match value {
            Value::Text(text) if self.is_flag && (text == "true" || text == "false") => yes_or_no(text == "true"),
            Value::Number(text) if self.is_flag && self.to != Engine::Mysql && flag(&text).is_some() => {
                yes_or_no(flag(&text) == Some(true))
            }
            Value::Bytes(bytes) if self.is_flag && self.from != self.to => {
                yes_or_no(bytes.iter().any(|byte| *byte != 0))
            }
            // SQL Server makes a 1 of any other number. With a text that is none, it stops as PostgreSQL does.
            Value::Number(text) if self.to == Engine::SqlServer && self.is_flag => {
                Value::Text(format!("{text} is not 0 or 1"))
            }
            // It takes all rows of a statement together, and one number in a column of texts would make
            // it look for numbers in all of them.
            Value::Number(text)
                if matches!(self.to, Engine::SqlServer | Engine::ClickHouse)
                    && !self.is_flag
                    && !self.family.is_number() =>
            {
                Value::Text(text)
            }
            value if self.to == Engine::Redshift && self.family == Family::Json => edit::super_value("super", value),
            value if self.to == Engine::ClickHouse && edit::is_map(&self.type_name) => edit::map_value(value),
            // PostgreSQL takes a text for any type, but not a number for a text or a boolean.
            Value::Number(text) if is_postgres && !self.family.is_number() => Value::Text(text),
            // The others store UTC when they get a time from PostgreSQL, so this is the way back.
            Value::Text(text) if is_postgres && self.family == Family::Moment && self.from != self.to => {
                let has_zone = text.split_once(':').is_none_or(|(_, rest)| rest.contains(['+', '-', 'Z']));
                Value::Text(if has_zone { text } else { text + "+00" })
            }
            // MySQL has no type for a time with its zone, and may not even read one. SQL Server would
            // only leave the zone out.
            Value::Text(text)
                if matches!(self.to, Engine::Mysql | Engine::SqlServer | Engine::ClickHouse)
                    && self.family == Family::Timestamp =>
            {
                let utc = |time: Timestamp| time.to_zoned_datetime(TimeZone::UTC).strftime("%Y-%m-%d %H:%M:%S%.f");
                let text = match text.parse::<Timestamp>() {
                    Ok(time) if self.to == Engine::ClickHouse => {
                        clickhouse::moment(&self.type_name, time).unwrap_or_else(|| utc(time).to_string())
                    }
                    Ok(time) => utc(time).to_string(),
                    Err(_) => text,
                };
                Value::Text(if self.to == Engine::SqlServer { mssql_time(&text, self.is_datetime) } else { text })
            }
            Value::Text(text) if self.to == Engine::SqlServer && self.family.is_time() => {
                Value::Text(mssql_time(&text, self.is_datetime))
            }
            value => value,
        }
    }
}

/// Yes or no, if a number stands for that. A `numeric(3, 2)` has `1.00` for 1.
fn flag(number: &str) -> Option<bool> {
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    let is_whole = fraction.bytes().all(|digit| digit == b'0');
    ["0", "1"].iter().position(|flag| is_whole && *flag == whole).map(|flag| flag == 1)
}

/// A time of SQL Server for the others. They have six digits behind the point, and round. So
/// `9999-12-31 23:59:59.9999999`, which says that something never ends, would be in a year that they do not have.
/// And there may be no space before the zone.
fn time_of_mssql(text: &str) -> String {
    let mut time = text.replace(" +", "+").replace(" -", "-");
    cut_fraction(&mut time, 6);
    time
}

fn cut_fraction(time: &mut String, digits: usize) {
    if let Some(point) = time.find('.') {
        let end = time[point + 1..].find(|letter: char| !letter.is_ascii_digit()).map_or(time.len(), |n| point + 1 + n);
        time.replace_range((point + 1 + digits).min(end)..end, "");
    }
}

/// The old type of SQL Server for a time, which only has milliseconds.
pub(crate) fn is_datetime(type_name: &str) -> bool {
    type_name.eq_ignore_ascii_case("datetime")
}

/// Writes a time as SQL Server reads it. With a `T`, it wants seconds, and a zone always needs its
/// minutes. More digits than the old type has are an error.
pub(crate) fn mssql_time(text: &str, is_datetime: bool) -> String {
    let bytes = text.as_bytes();
    let mut time = text.to_owned();
    if bytes.get(4) == Some(&b'-') && matches!(bytes.get(10), Some(b'T' | b't')) {
        time.replace_range(10..11, " ");
    }
    // Behind the date, only a zone has these signs.
    let zone = time.char_indices().skip(11).find(|(_, letter)| matches!(letter, '+' | '-')).map(|(place, _)| place);
    match zone.map(|zone| (zone, time.len() - zone)) {
        Some((_, 3)) => time.push_str(":00"),
        Some((zone, 5)) => time.insert(zone + 3, ':'),
        _ => {}
    }
    if is_datetime {
        cut_fraction(&mut time, 3);
    }
    time
}

// ----------------------------------------------------------------------------
// Columns in another database
// ----------------------------------------------------------------------------

/// What a type holds, whatever its name is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Family {
    Bool,
    /// With the number of bytes.
    Integer(u8),
    /// With digits and scale, as in `12,2`.
    Decimal(Option<String>),
    Float,
    Double,
    /// With the largest number of characters.
    Char(u32),
    Varchar(u32),
    Text,
    Bytes,
    Date,
    Time,
    Timestamp,
    /// In PostgreSQL, the time knows its zone.
    Moment,
    Json,
    Uuid,
}

impl Family {
    pub fn is_number(&self) -> bool {
        matches!(self, Family::Integer(_) | Family::Decimal(_) | Family::Float | Family::Double)
    }

    pub fn is_time(&self) -> bool {
        matches!(self, Family::Date | Family::Time | Family::Timestamp | Family::Moment)
    }

    pub fn of(engine: Engine, type_name: &str) -> Self {
        let name = type_name.to_ascii_lowercase();
        let (base, rest) = name.split_once('(').unwrap_or((&name, ""));
        let (arguments, tail) = rest.split_once(')').unwrap_or(("", ""));
        let length = arguments.parse::<u32>().ok();
        let digits = (!arguments.is_empty()).then(|| match arguments.split_once(",-") {
            // As in `numeric(5,-2)`, which has seven digits and two of them are always zero.
            Some((all, zeros)) => {
                let [all, zeros] = [all, zeros].map(|number| number.trim().parse().unwrap_or(0));
                format!("{},0", u32::saturating_add(all, zeros))
            }
            None => arguments.to_owned(),
        });
        if name.ends_with("[]") {
            return Family::Text;
        }
        if engine == Engine::Sqlite {
            return Self::of_sqlite(base, digits);
        }
        if engine == Engine::DuckDb {
            match base.trim() {
                "integer" | "int" => return Family::Integer(4),
                "utinyint" => return Family::Integer(2),
                "usmallint" | "smallint" => return Family::Integer(if base.starts_with('u') { 4 } else { 2 }),
                "uinteger" => return Family::Integer(8),
                "ubigint" => return Family::Decimal(Some("20,0".into())),
                // These have up to 39 digits, and no other database but PostgreSQL has room for that.
                "hugeint" | "uhugeint" | "bignum" => return Family::Decimal(None),
                // It says 18 and 3 itself.
                "decimal" => return Family::Decimal(digits.or(Some("18,3".into()))),
                // It is only a remark there, so longer texts can be in the column.
                "varchar" => return Family::Text,
                "timestamp_s" | "timestamp_ms" | "timestamp_ns" => return Family::Timestamp,
                "time_ns" => return Family::Time,
                "bit" => return Family::Text,
                _ => {}
            }
        }
        if engine == Engine::ClickHouse {
            return Self::of_clickhouse(&name);
        }
        if engine == Engine::Oracle {
            return Self::of_oracle(&name, length, digits);
        }
        if engine == Engine::SqlServer {
            match base.trim() {
                "bit" => return Family::Bool,
                "money" => return Family::Decimal(Some("19,4".into())),
                "smallmoney" => return Family::Decimal(Some("10,4".into())),
                "float" => return Family::Double,
                "nchar" => return Family::Char(length.unwrap_or(1)),
                "nvarchar" => return length.map_or(Family::Text, Family::Varchar),
                "datetime2" | "smalldatetime" => return Family::Timestamp,
                "datetimeoffset" => return Family::Moment,
                "uniqueidentifier" => return Family::Uuid,
                "rowversion" | "timestamp" | "image" | "geography" | "geometry" | "hierarchyid" => {
                    return Family::Bytes;
                }
                _ => {}
            }
        }
        if engine == Engine::Redshift && matches!(base.trim(), "super" | "hllsketch") {
            return Family::Json;
        }
        // MySQL sends its shapes as bytes. As a text, they would be letters that nobody has written.
        const SHAPES: [&str; 5] = ["geom", "point", "linestring", "polygon", "vector"];
        if engine == Engine::Mysql && SHAPES.iter().any(|shape| base.contains(shape)) {
            return Family::Bytes;
        }
        let is_unsigned = name.contains("unsigned");
        match base.trim().trim_end_matches(" unsigned") {
            "boolean" | "bool" => Family::Bool,
            "tinyint" | "bit" if length == Some(1) && engine == Engine::Mysql => Family::Bool,
            // PostgreSQL has these short names in its results.
            "int2" => Family::Integer(2),
            "int4" => Family::Integer(4),
            "int8" => Family::Integer(8),
            "float4" => Family::Float,
            "float8" => Family::Double,
            "timestamptz" => Family::Moment,
            "tinyint" | "year" => Family::Integer(2),
            "smallint" if !is_unsigned => Family::Integer(2),
            "int" if is_unsigned => Family::Integer(8),
            "smallint" | "mediumint" | "int" | "integer" => Family::Integer(4),
            "bigint" if is_unsigned => Family::Decimal(Some("20,0".into())),
            "bigint" => Family::Integer(8),
            "numeric" | "decimal" => Family::Decimal(digits),
            "real" | "float" => Family::Float,
            "double" | "double precision" => Family::Double,
            "character" | "char" => Family::Char(length.unwrap_or(1)),
            "character varying" | "varchar" | "string" => length.map_or(Family::Text, Family::Varchar),
            "bit" if engine == Engine::Mysql && length.is_some_and(|bits| bits < 64) => Family::Integer(8),
            "bit" if engine == Engine::Mysql => Family::Decimal(Some("20,0".into())),
            "bytea" | "varbyte" | "binary varying" | "binary" | "varbinary" | "tinyblob" | "blob" | "mediumblob"
            | "longblob" => Family::Bytes,
            "date" => Family::Date,
            // No other database has a time of day with a zone, so it stays a text there.
            "time" if tail.contains("with time zone") => Family::Text,
            "time" | "time without time zone" => Family::Time,
            "timestamp with time zone" => Family::Moment,
            "timestamp" if tail.contains("with time zone") => Family::Moment,
            "timestamp" | "timestamp without time zone" | "datetime" => Family::Timestamp,
            "json" | "jsonb" => Family::Json,
            "uuid" => Family::Uuid,
            _ => Family::Text,
        }
    }

    /// Some types only say how the values of another one are kept.
    fn of_clickhouse(name: &str) -> Self {
        for outer in ["nullable(", "lowcardinality("] {
            if let Some(inner) = name.strip_prefix(outer) {
                return Self::of_clickhouse(inner.strip_suffix(')').unwrap_or(inner));
            }
        }
        let (base, arguments) = name.split_once('(').unwrap_or((name, ""));
        match base {
            "bool" => Family::Bool,
            "int8" | "uint8" | "int16" => Family::Integer(2),
            "uint16" | "int32" => Family::Integer(4),
            "uint32" | "int64" => Family::Integer(8),
            "uint64" => Family::Decimal(Some("20,0".into())),
            "int128" | "uint128" | "int256" | "uint256" => Family::Decimal(None),
            "decimal" => Family::Decimal(Some(arguments.trim_end_matches(')').replace(' ', ""))),
            "float32" | "bfloat16" => Family::Float,
            "float64" => Family::Double,
            "date" | "date32" => Family::Date,
            "datetime" | "datetime64" => Family::Timestamp,
            "time" | "time64" => Family::Time,
            "json" | "object" => Family::Json,
            "uuid" => Family::Uuid,
            _ => Family::Text,
        }
    }

    /// Most numbers have one type there, and a day always has a time.
    fn of_oracle(name: &str, length: Option<u32>, digits: Option<String>) -> Self {
        let length = length.or_else(|| name.split(['(', ' ']).nth(1)?.parse().ok());
        match name.split('(').next().unwrap_or_default().trim_end() {
            "boolean" => Family::Bool,
            // Without digits, or with an open number of them, it takes what the others would cut.
            "number" => match digits.as_deref().map(|digits| digits.split_once(',').unwrap_or((digits, "0"))) {
                Some(("*", "0")) => Family::Decimal(Some("38,0".into())),
                None | Some(("*", _)) => Family::Decimal(None),
                Some((all, after)) => match all.parse::<u8>() {
                    Ok(1..=4) if after == "0" => Family::Integer(2),
                    Ok(5..=9) if after == "0" => Family::Integer(4),
                    Ok(10..=18) if after == "0" => Family::Integer(8),
                    // As in `NUMBER(2,4)`, where all digits come after two zeros.
                    Ok(all) => Family::Decimal(Some(format!("{},{after}", all.max(after.parse().unwrap_or(0))))),
                    Err(_) => Family::Decimal(None),
                },
            },
            "float" => Family::Decimal(None),
            "binary_float" => Family::Float,
            "binary_double" => Family::Double,
            "char" | "nchar" => Family::Char(length.unwrap_or(1)),
            "varchar2" | "nvarchar2" => length.map_or(Family::Text, Family::Varchar),
            "raw" | "blob" | "long raw" => Family::Bytes,
            "date" => Family::Timestamp,
            "timestamp" if name.ends_with("time zone") => Family::Moment,
            "timestamp" => Family::Timestamp,
            "json" => Family::Json,
            _ => Family::Text,
        }
    }

    /// Any name is allowed there. These are the rules by which SQLite itself reads them, and
    /// the common names for what it has no types for.
    fn of_sqlite(base: &str, digits: Option<String>) -> Self {
        let has = |words: &[&str]| words.iter().any(|word| base.contains(word));
        match () {
            () if has(&["bool"]) => Family::Bool,
            () if has(&["int"]) => Family::Integer(8),
            () if has(&["json"]) => Family::Json,
            () if has(&["uuid"]) => Family::Uuid,
            () if has(&["datetime", "timestamp"]) => Family::Timestamp,
            () if has(&["date"]) => Family::Date,
            () if has(&["time"]) => Family::Time,
            () if has(&["numeric", "decimal"]) => Family::Decimal(digits),
            () if has(&["real", "floa", "doub"]) => Family::Double,
            () if has(&["blob"]) => Family::Bytes,
            // The length in VARCHAR(20) is not checked, so longer texts can be in there.
            () => Family::Text,
        }
    }

    /// `is_indexed` says that the column is in a key or an index.
    pub fn name(&self, engine: Engine, is_indexed: bool) -> String {
        let with = |name: &str, arguments: &Option<String>| match arguments {
            Some(arguments) => format!("{name}({arguments})"),
            None => name.to_owned(),
        };
        match (engine, self) {
            (Engine::Postgres | Engine::Cockroach, family) => match family {
                Family::Bool => "boolean".into(),
                Family::Integer(2) => "smallint".into(),
                Family::Integer(4) => "integer".into(),
                Family::Integer(_) => "bigint".into(),
                Family::Decimal(digits) => with("numeric", digits),
                Family::Float => "real".into(),
                Family::Double => "double precision".into(),
                Family::Char(length) => format!("character({length})"),
                Family::Varchar(length) => format!("character varying({length})"),
                Family::Text => "text".into(),
                Family::Bytes => "bytea".into(),
                Family::Date => "date".into(),
                Family::Time => "time without time zone".into(),
                Family::Timestamp => "timestamp without time zone".into(),
                Family::Moment => "timestamp with time zone".into(),
                Family::Json => "jsonb".into(),
                Family::Uuid => "uuid".into(),
            },
            (Engine::Redshift, family) => match family {
                Family::Json => "super".into(),
                Family::Bytes => "varbyte(1024000)".into(),
                Family::Uuid => "character varying(36)".into(),
                // Without digits, it would keep none after the point.
                Family::Decimal(digits) => with("numeric", &digits.clone().or(Some("38,10".into()))),
                // It counts bytes and not letters, and `text` only has 256 of them.
                Family::Char(length) | Family::Varchar(length) if *length <= 65_535 / 4 => {
                    format!("character varying({})", length * 4)
                }
                Family::Char(_) | Family::Varchar(_) | Family::Text => "character varying(65535)".into(),
                family => family.name(Engine::Postgres, is_indexed),
            },
            (Engine::Mysql, family) => match family {
                Family::Bool => "tinyint(1)".into(),
                Family::Integer(2) => "smallint".into(),
                Family::Integer(4) => "int".into(),
                Family::Integer(_) => "bigint".into(),
                // Without digits, MySQL would keep none after the point.
                Family::Decimal(digits) => with("decimal", &digits.clone().or(Some("65,30".into()))),
                Family::Float => "float".into(),
                Family::Double => "double".into(),
                Family::Char(length) if *length <= 255 => format!("char({length})"),
                // A row has room for 65535 bytes, and an index for 3072.
                Family::Char(length) | Family::Varchar(length) if *length <= 4000 => format!("varchar({length})"),
                Family::Uuid => "char(36)".into(),
                Family::Char(_) | Family::Varchar(_) | Family::Text if is_indexed => "varchar(255)".into(),
                Family::Char(_) | Family::Varchar(_) | Family::Text => "longtext".into(),
                Family::Bytes if is_indexed => "varbinary(255)".into(),
                Family::Bytes => "longblob".into(),
                Family::Date => "date".into(),
                Family::Time => "time(6)".into(),
                Family::Timestamp | Family::Moment => "datetime(6)".into(),
                Family::Json => "json".into(),
            },
            (Engine::SqlServer, family) => match family {
                Family::Bool => "bit".into(),
                Family::Integer(2) => "smallint".into(),
                Family::Integer(4) => "int".into(),
                Family::Integer(_) => "bigint".into(),
                Family::Decimal(digits) => format!("decimal({})", mssql_digits(digits.as_deref())),
                Family::Float => "real".into(),
                Family::Double => "float".into(),
                Family::Char(length) if *length <= 4000 => format!("nchar({length})"),
                Family::Varchar(length) if *length <= 4000 => format!("nvarchar({length})"),
                // An index has room for 900 bytes.
                Family::Char(_) | Family::Varchar(_) | Family::Text if is_indexed => "nvarchar(450)".into(),
                Family::Char(_) | Family::Varchar(_) | Family::Text | Family::Json => "nvarchar(max)".into(),
                Family::Bytes if is_indexed => "varbinary(900)".into(),
                Family::Bytes => "varbinary(max)".into(),
                Family::Date => "date".into(),
                Family::Time => "time".into(),
                Family::Timestamp => "datetime2".into(),
                Family::Moment => "datetimeoffset".into(),
                Family::Uuid => "uniqueidentifier".into(),
            },
            (Engine::Oracle, family) => match family {
                // Only version 23 has a type for it.
                Family::Bool => "NUMBER(1)".into(),
                Family::Integer(2) => "NUMBER(5)".into(),
                Family::Integer(4) => "NUMBER(10)".into(),
                Family::Integer(_) => "NUMBER(19)".into(),
                Family::Decimal(digits) => {
                    let digits = digits.as_deref().filter(|digits| is_at_most(digits, 38));
                    digits.map_or("NUMBER".into(), |digits| format!("NUMBER({digits})"))
                }
                Family::Float => "BINARY_FLOAT".into(),
                Family::Double => "BINARY_DOUBLE".into(),
                // These 4000 are bytes, whatever the length says.
                Family::Char(length) if *length <= 500 => format!("CHAR({length} CHAR)"),
                Family::Char(length) | Family::Varchar(length) if (1..=1000).contains(length) => {
                    format!("VARCHAR2({length} CHAR)")
                }
                Family::Char(_) | Family::Varchar(_) | Family::Text if is_indexed => "VARCHAR2(1000 CHAR)".into(),
                Family::Char(_) | Family::Varchar(_) | Family::Text | Family::Json => "CLOB".into(),
                Family::Bytes if is_indexed => "RAW(2000)".into(),
                Family::Bytes => "BLOB".into(),
                Family::Date => "DATE".into(),
                // It has no time without a day.
                Family::Time => "VARCHAR2(20)".into(),
                Family::Timestamp => "TIMESTAMP(6)".into(),
                Family::Moment => "TIMESTAMP(6) WITH TIME ZONE".into(),
                Family::Uuid => "VARCHAR2(36)".into(),
            },
            (Engine::DuckDb, family) => match family {
                Family::Bool => "BOOLEAN".into(),
                Family::Integer(2) => "SMALLINT".into(),
                Family::Integer(4) => "INTEGER".into(),
                Family::Integer(_) => "BIGINT".into(),
                // Without digits, it would only keep three after the point.
                Family::Decimal(digits) => format!("DECIMAL({})", mssql_digits(digits.as_deref())),
                Family::Float => "FLOAT".into(),
                Family::Double => "DOUBLE".into(),
                Family::Char(_) | Family::Varchar(_) | Family::Text => "VARCHAR".into(),
                Family::Bytes => "BLOB".into(),
                Family::Date => "DATE".into(),
                Family::Time => "TIME".into(),
                Family::Timestamp => "TIMESTAMP".into(),
                Family::Moment => "TIMESTAMP WITH TIME ZONE".into(),
                Family::Json => "JSON".into(),
                Family::Uuid => "UUID".into(),
            },
            (Engine::ClickHouse, family) => match family {
                Family::Bool => "Bool".into(),
                Family::Integer(2) => "Int16".into(),
                Family::Integer(4) => "Int32".into(),
                Family::Integer(_) => "Int64".into(),
                Family::Decimal(digits) => {
                    let digits = digits.as_deref().filter(|digits| is_at_most(digits, 76)).unwrap_or("76,30");
                    format!("Decimal({digits})")
                }
                Family::Float => "Float32".into(),
                Family::Double => "Float64".into(),
                // A text can hold any bytes there.
                Family::Char(_) | Family::Varchar(_) | Family::Text | Family::Bytes => "String".into(),
                // The others begin in the year 1970.
                Family::Date => "Date32".into(),
                Family::Timestamp => "DateTime64(6)".into(),
                Family::Moment => "DateTime64(6, 'UTC')".into(),
                // Only newer servers have a type for it, and it has to be allowed first.
                Family::Time => "String".into(),
                Family::Json => "String".into(),
                Family::Uuid => "UUID".into(),
            },
            (Engine::Sqlite | Engine::Redis | Engine::DynamoDb | Engine::MongoDb, family) => match family {
                Family::Bool => "BOOLEAN".into(),
                Family::Integer(_) => "INTEGER".into(),
                Family::Decimal(digits) => with("DECIMAL", digits),
                Family::Float | Family::Double => "REAL".into(),
                Family::Char(length) | Family::Varchar(length) => format!("VARCHAR({length})"),
                Family::Text | Family::Uuid => "TEXT".into(),
                Family::Bytes => "BLOB".into(),
                Family::Date => "DATE".into(),
                Family::Time => "TIME".into(),
                Family::Timestamp | Family::Moment => "TIMESTAMP".into(),
                Family::Json => "JSON".into(),
            },
        }
    }
}

/// Whether a type such as `numeric(10, 2)` has no more digits than this.
fn is_at_most(digits: &str, most: u32) -> bool {
    digits.split(',').next().and_then(|all| all.trim().parse::<u32>().ok()).is_some_and(|all| all <= most)
}

/// SQL Server and DuckDB have room for 38 digits. Without an answer, the first keeps none after the point.
fn mssql_digits(digits: Option<&str>) -> String {
    let mut parts = digits.unwrap_or("38,10").split(',').map(|part| part.trim().parse::<u32>().unwrap_or_default());
    let (all, after) = (parts.next().unwrap_or(38), parts.next().unwrap_or(0));
    if all <= 38 { format!("{all},{after}") } else { format!("38,{}", after.min(18)) }
}

/// Types that MySQL cannot put into an index as a whole, and that have no plain default.
fn is_long(type_name: &str) -> bool {
    let name = type_name.to_ascii_lowercase();
    ["text", "blob", "json", "geometry"].iter().any(|word| name.contains(word))
}

pub(crate) fn convert(from: Engine, to: Engine, info: &ColumnInfo, is_only_key: bool, is_indexed: bool) -> ColumnInfo {
    let mut new = info.clone();
    // Its expression may read what is not there, so the new column keeps the values.
    if new.generated {
        (new.generated, new.default) = (false, None);
        if new.type_name == "rowversion" {
            new.type_name = "binary(8)".into();
        }
    }
    (new.default_name, new.default_is_named) = (None, false);
    let is_sequence = |sql: &String| sql.starts_with("nextval(") || from == Engine::Oracle && sql.ends_with(".nextval");
    if new.default.as_ref().is_some_and(is_sequence) {
        (new.identity, new.default) = (true, None);
    }
    if from == to {
        return new;
    }
    let family = Family::of(from, &info.type_name);
    // SQLite numbers such a column by itself.
    let is_row_id = from == Engine::Sqlite && is_only_key && info.type_name.eq_ignore_ascii_case("integer");
    let is_whole = |family: &Family| match family {
        Family::Integer(_) => true,
        // `NUMBER` is the usual type of a key there.
        Family::Decimal(digits) => {
            from == Engine::Oracle && digits.as_ref().is_none_or(|digits| digits.ends_with(",0"))
        }
        _ => false,
    };
    let numbers = new.identity || is_row_id;
    new.identity = numbers && is_whole(&family);
    let family = if new.identity && !matches!(family, Family::Integer(_)) { Family::Integer(8) } else { family };
    if to == Engine::Mysql {
        new.identity &= is_only_key;
    }
    new.type_name = family.name(to, is_indexed || info.primary_key);
    (new.attributes, new.check) = (None, None);
    let default = info.default.as_ref().filter(|_| !new.identity && !info.generated);
    new.default = default.and_then(|sql| convert_default(from, to, sql, &family));
    if to == Engine::Mysql && is_long(&new.type_name) {
        new.default = None;
    }
    new
}

/// Keeps a plain value and the current time. Anything else is an expression that the other
/// database may not know.
fn convert_default(from: Engine, to: Engine, sql: &str, family: &Family) -> Option<String> {
    let tokens: Vec<_> = tokenize(sql, from.dialect()).into_iter().filter(|token| !token.is_trivia()).collect();
    let words: Vec<&str> = tokens.iter().map(|token| &sql[token.range()]).collect();
    // As in 'new'::text
    let cast = words.iter().position(|word| matches!(*word, ":::" | "::" | ":")).unwrap_or(words.len());
    // CockroachDB also writes one in the middle of a calculation.
    if words[cast..].iter().any(|word| matches!(*word, "+" | "-" | "*" | "/" | "||")) {
        return None;
    }
    let (sign, words) = match &words[..cast] {
        ["-", rest @ ..] => ("-", rest),
        words => ("", words),
    };
    let first = words.first()?.to_ascii_lowercase();
    let is_now = match from {
        Engine::SqlServer => matches!(first.as_str(), "getdate" | "sysdatetime" | "sysdatetimeoffset"),
        Engine::Redshift => matches!(first.as_str(), "getdate" | "sysdate" | "now"),
        Engine::ClickHouse => matches!(first.as_str(), "now" | "now64"),
        Engine::Oracle => matches!(first.as_str(), "sysdate" | "systimestamp" | "localtimestamp"),
        _ => first == "now",
    };
    // `now() + '7 days'` is another time.
    let is_alone = match &words[1..] {
        [] => true,
        ["(", inside @ .., ")"] => !inside.contains(&")"),
        _ => false,
    };
    if is_now || first == "current_timestamp" {
        if !is_alone {
            return None;
        }
        return match (to, family) {
            (Engine::Mysql, Family::Timestamp | Family::Moment) => Some("CURRENT_TIMESTAMP(6)".into()),
            (Engine::SqlServer, Family::Moment) => Some("SYSDATETIMEOFFSET()".into()),
            (Engine::ClickHouse, Family::Timestamp | Family::Moment) => Some("now64(6)".into()),
            (Engine::Redshift, Family::Timestamp | Family::Moment) => Some("GETDATE()".into()),
            (_, Family::Timestamp | Family::Moment) => Some("CURRENT_TIMESTAMP".into()),
            _ => None,
        };
    }
    let &[word] = words else { return None };
    let word = if from == Engine::SqlServer { word.trim_start_matches(['N', 'n']) } else { word };
    let plain = word.trim_matches('\'');
    if *family == Family::Bool {
        return match (plain.to_ascii_lowercase().as_str(), to) {
            ("true" | "1" | "t", to) if to.is_postgres_like() => Some("true".into()),
            ("false" | "0" | "f", to) if to.is_postgres_like() => Some("false".into()),
            ("true" | "1" | "t", _) => Some("1".into()),
            ("false" | "0" | "f", _) => Some("0".into()),
            _ => None,
        };
    }
    match tokens[if sign.is_empty() { 0 } else { 1 }].kind {
        TokenKind::Number => Some(format!("{sign}{word}")),
        TokenKind::String => Some(literal(to, &Value::Text(string_value(from, word)?))),
        _ => None,
    }
}

/// The text behind a literal such as `'it''s'`.
pub(crate) fn string_value(engine: Engine, sql: &str) -> Option<String> {
    let sql = if engine == Engine::SqlServer { sql.strip_prefix(['N', 'n']).unwrap_or(sql) } else { sql };
    // As in e'it\'s', which is how CockroachDB writes a quote.
    let escaped = if engine.is_postgres_like() { sql.strip_prefix(['E', 'e']) } else { None };
    let has_escapes = matches!(engine, Engine::Mysql | Engine::Redshift | Engine::ClickHouse) || escaped.is_some();
    let sql = escaped.unwrap_or(sql);
    let mut left = sql.strip_prefix('\'')?.strip_suffix('\'')?.chars();
    let mut text = String::new();
    while let Some(character) = left.next() {
        match character {
            '\'' => text.extend(left.next()),
            '\\' if has_escapes => match left.next()? {
                'n' => text.push('\n'),
                'r' => text.push('\r'),
                't' => text.push('\t'),
                // The number of a character.
                'x' | 'u' | 'U' | '0'..='7' if engine != Engine::Mysql => return None,
                other => text.push(other),
            },
            _ => text.push(character),
        }
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_belongs_to_the_one_that_is_most_like_it() {
        let columns = ["Name", "name", "q11", "q1_1", "user_id"];
        let fields = ["q1_1", "q11", "User Id", "name", "Name"];
        assert_eq!(match_names(&columns, &fields, true), [4, 3, 1, 0, 2].map(Some));
        // Nothing of the other table is left for the second one.
        assert_eq!(match_names(&["a_b", "ab"], &["AB"], false), [None, Some(0)]);
    }

    #[test]
    fn only_the_current_time_stays_the_default() {
        let default = |from, sql| convert_default(from, Engine::Sqlite, sql, &Family::Timestamp);
        let now = Some("CURRENT_TIMESTAMP".to_owned());
        assert_eq!(default(Engine::SqlServer, "getdate()"), now);
        assert_eq!(default(Engine::Mysql, "CURRENT_TIMESTAMP(6)"), now);
        assert_eq!(default(Engine::Cockroach, "now():::TIMESTAMPTZ"), now);
        assert_eq!(default(Engine::SqlServer, "getdate()+(7)"), None);
        assert_eq!(default(Engine::Cockroach, "now():::TIMESTAMPTZ + '7 days':::INTERVAL"), None);
    }

    #[test]
    fn a_type_that_only_one_database_has_becomes_one_that_keeps_its_values() {
        let name = |from, type_name, to| Family::of(from, type_name).name(to, false);
        assert_eq!(name(Engine::Postgres, "time(3) with time zone", Engine::Cockroach), "text");
        assert_eq!(name(Engine::Mysql, "point", Engine::SqlServer), "varbinary(max)");
    }
}
