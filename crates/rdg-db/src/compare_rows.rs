//! Compares the rows of two tables, which can be in databases of different kinds.
//!
//! Both tables are read at the same time, in the order of their keys. Databases do not
//! agree on the order of texts, so the order only helps: a row waits in memory until the
//! one with the same key arrives from the other side. Most rows do not wait for long.

use std::{
    borrow::Cow,
    cmp::Ordering,
    collections::{BTreeSet, HashMap},
};

use crate::{
    Column, ColumnInfo, DbError, Engine, ErrorKind, Outcome, Result, Session, Table, Value,
    copy::{Family, Fit, PATIENCE, Reader, TableCopy},
    edit::{EditTarget, push_clauses, qualified, quote},
};

/// More differences than this are only counted. Nobody reads that many, and they have to
/// fit into memory.
const MAX_ROWS: usize = 10_000;
/// How many bytes of rows can wait for the other side.
const MAX_WAITING: usize = 1 << 30;

/// The positions of both tables in arrays.
const MODEL: usize = 0;
const TARGET: usize = 1;

/// What to compare. The changes are for the target, which is to become like the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowComparison {
    copy: TableCopy,
    /// Positions of the columns that tell which rows belong together.
    key: Vec<usize>,
    /// Columns that only one of the tables has, or that cannot be written.
    pub left_out: Vec<String>,
    /// Columns that may differ. New rows still get them.
    pub ignored: BTreeSet<String>,
    /// SQL that chooses the rows on both sides.
    pub filter: String,
}

/// How a row of the target differs from the model. Values of the model are written as the
/// target would.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowDifference {
    Missing(Vec<Value>),
    Changed {
        row: Vec<Value>,
        /// Positions in the row, with the values of the model.
        changes: Vec<(usize, Value)>,
    },
    Extra(Vec<Value>),
}

impl RowDifference {
    fn row(&self) -> &[Value] {
        match self {
            RowDifference::Missing(row) | RowDifference::Extra(row) | RowDifference::Changed { row, .. } => row,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RowDifferences {
    /// As the target returns them.
    pub columns: Vec<Column>,
    /// In the order of the keys. There can be fewer than the numbers below say.
    pub rows: Vec<RowDifference>,
    pub missing: usize,
    pub changed: usize,
    pub extra: usize,
    pub same: usize,
}

impl RowDifferences {
    pub fn count(&self) -> usize {
        self.missing + self.changed + self.extra
    }
}

impl RowComparison {
    /// Columns with the same name belong together.
    pub fn new(model: EditTarget, table: &Table, target: EditTarget, changed: &Table) -> Result<Self, String> {
        let copy = TableCopy::into_existing(model, table, target, changed)?;
        let positions = |names: &[&str]| -> Option<Vec<usize>> {
            names.iter().map(|name| copy.columns.iter().position(|(_, column)| column.name == *name)).collect()
        };
        let primary: Vec<&str> = changed.columns.iter().filter(|c| c.primary_key).map(|c| c.name.as_str()).collect();
        let is_filled = |name: &String| changed.columns.iter().any(|c| c.name == *name && c.not_null);
        let unique = changed.indexes.iter().filter(|i| i.unique && !i.partial && i.columns.iter().all(is_filled));
        let keys = [primary].into_iter().chain(unique.map(|i| i.columns.iter().map(String::as_str).collect()));
        let key = keys.filter(|names| !names.is_empty()).find_map(|names| positions(&names)).ok_or_else(|| {
            format!("{} needs a primary key or a unique index with columns that both tables have", changed.name)
        })?;
        let is_known = |column: &&ColumnInfo| {
            copy.columns.iter().any(|(a, b)| [&a.name, &b.name].iter().any(|n| n.eq_ignore_ascii_case(&column.name)))
        };
        let names = table.columns.iter().chain(&changed.columns).filter(|column| !is_known(column));
        let left_out: BTreeSet<String> = names.map(|column| column.name.clone()).collect();
        let left_out = left_out.into_iter().collect();
        Ok(Self { copy, key, left_out, ignored: BTreeSet::new(), filter: String::new() })
    }

    /// The columns of the target that are compared. Those of the key are marked as the
    /// primary key, because they find the row again.
    pub fn columns(&self) -> Vec<ColumnInfo> {
        let columns = self.copy.columns.iter().enumerate();
        let mark = |(index, (_, column)): (usize, &(ColumnInfo, ColumnInfo))| ColumnInfo {
            primary_key: self.key.contains(&index),
            ..column.clone()
        };
        columns.map(mark).collect()
    }

    pub fn target(&self) -> &EditTarget {
        &self.copy.to
    }

    fn queries(&self) -> [String; 2] {
        let TableCopy { from, to, columns, .. } = &self.copy;
        let target: Vec<String> = columns.iter().map(|(_, column)| quote(to.engine, &column.name)).collect();
        let target = format!("SELECT {} FROM {}", target.join(", "), qualified(to.engine, &to.schema, &to.table));
        let order = |engine: Engine, names: fn(&(ColumnInfo, ColumnInfo)) -> &ColumnInfo| {
            let names = self.key.iter().map(|&index| quote(engine, &names(&columns[index]).name));
            names.collect::<Vec<_>>().join(", ")
        };
        let mut queries = [self.copy.select(), target];
        push_clauses(&mut queries[MODEL], &self.filter, &order(from.engine, |(column, _)| column));
        push_clauses(&mut queries[TARGET], &self.filter, &order(to.engine, |(_, column)| column));
        queries
    }
}

/// Finds the rows that differ. `progress` gets the number of rows read so far from both
/// tables, and stops by returning `false`.
pub async fn compare_rows(
    comparison: &RowComparison,
    mut model: Session,
    mut target: Session,
    mut progress: impl FnMut(usize) -> bool,
) -> Result<RowDifferences> {
    model.use_time_zone_of(&mut target).await?;
    let [from, to] = comparison.queries();
    let mut readers = [Some(Reader::start(model, from)), Some(Reader::start(target, to))];
    let result = read_both(comparison, &mut readers, &mut progress).await;
    for reader in readers.into_iter().flatten() {
        reader.stop().await;
    }
    result
}

async fn read_both(
    comparison: &RowComparison,
    readers: &mut [Option<Reader>; 2],
    progress: &mut impl FnMut(usize) -> bool,
) -> Result<RowDifferences> {
    let mut matcher = Matcher::new(comparison);
    // The key of the last row of each side.
    let mut last: [Option<Vec<Value>>; 2] = [None, None];
    let mut count = 0;
    loop {
        // The side that is behind goes on, so that few rows have to wait.
        let side = match (&last[MODEL], &last[TARGET]) {
            _ if readers[MODEL].is_none() => TARGET,
            _ if readers[TARGET].is_none() => MODEL,
            (None, _) => MODEL,
            (_, None) => TARGET,
            (Some(model), Some(target)) => usize::from(order(model, target).is_gt()),
        };
        let Some(reader) = &mut readers[side] else { break };
        match tokio::time::timeout(PATIENCE, reader.batches.recv()).await {
            Ok(Some(batch)) => {
                count += batch.len();
                last[side] = batch.last().map(|row| comparison.key.iter().map(|&index| row[index].clone()).collect());
                for row in batch {
                    matcher.add(side, row)?;
                }
            }
            Ok(None) => {
                let columns = readers[side].take().expect("it was there above").finish().await?;
                if side == TARGET {
                    matcher.found.columns = columns;
                }
                matcher.finish(side);
            }
            // The database still looks for rows.
            Err(_) => {}
        }
        if !progress(count) {
            return Err(DbError::new(ErrorKind::Cancelled, "The comparison was stopped"));
        }
    }
    let mut found = matcher.found;
    let key = |difference: &RowDifference| -> Vec<Value> {
        comparison.key.iter().map(|&index| difference.row()[index].clone()).collect()
    };
    found.rows.sort_by_cached_key(|difference| Key(key(difference)));
    Ok(found)
}

/// Statements that make one table like another. Each of them is about one row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowChanges {
    pub statements: Vec<String>,
    pub target: EditTarget,
    /// Those that new rows get a value for.
    pub columns: Vec<String>,
}

impl Session {
    /// Makes all changes, or none if one fails. `progress` gets the number of changes so
    /// far, and stops by returning `false`.
    pub async fn change_rows(
        &mut self,
        changes: &RowChanges,
        mut progress: impl FnMut(usize) -> bool,
    ) -> Result<Outcome> {
        self.keep_zeros().await?;
        let [begin, accept, undo] = self.step();
        self.exec(begin).await?;
        match self.change_each(changes, &mut progress).await {
            Ok(outcome) => self.exec(accept).await.map(|()| outcome),
            Err(error) => {
                let _ = self.exec(undo).await;
                Err(error)
            }
        }
    }

    async fn change_each(&mut self, changes: &RowChanges, progress: &mut impl FnMut(usize) -> bool) -> Result<Outcome> {
        for (index, sql) in changes.statements.iter().enumerate() {
            self.run_each(std::slice::from_ref(sql), true).await?;
            if !progress(index + 1) {
                return Err(DbError::new(ErrorKind::Cancelled, "Stopped"));
            }
        }
        let EditTarget { engine, schema, table } = &changes.target;
        let columns: Vec<&str> = changes.columns.iter().map(String::as_str).collect();
        let warning = self.pass_numbers(&qualified(*engine, schema, table), &columns).await?;
        Ok(Outcome { count: changes.statements.len(), warning })
    }
}

// ----------------------------------------------------------------------------
// Finding the pairs
// ----------------------------------------------------------------------------

struct Matcher<'a> {
    comparison: &'a RowComparison,
    fits: Vec<Fit>,
    readings: Vec<Reading>,
    is_ignored: Vec<bool>,
    /// Rows without a partner so far, packed, by their key.
    waiting: [HashMap<Vec<u8>, Vec<u8>>; 2],
    /// Bytes in `waiting`.
    size: usize,
    is_finished: [bool; 2],
    found: RowDifferences,
}

impl<'a> Matcher<'a> {
    fn new(comparison: &'a RowComparison) -> Self {
        let TableCopy { from, to, columns, .. } = &comparison.copy;
        let reading = |(model, target): &(ColumnInfo, ColumnInfo)| {
            Reading::of([Family::of(from.engine, &model.type_name), Family::of(to.engine, &target.type_name)])
        };
        Self {
            comparison,
            fits: comparison.copy.fits(),
            readings: columns.iter().map(reading).collect(),
            is_ignored: columns.iter().map(|(_, column)| comparison.ignored.contains(&column.name)).collect(),
            waiting: [HashMap::new(), HashMap::new()],
            size: 0,
            is_finished: [false; 2],
            found: RowDifferences::default(),
        }
    }

    fn add(&mut self, side: usize, mut row: Vec<Value>) -> Result<()> {
        if side == MODEL {
            row = row.into_iter().zip(&self.fits).map(|(value, fit)| fit.apply(value)).collect();
        }
        let mut key = Vec::new();
        for &index in &self.comparison.key {
            let text = self.readings[index].read(&row[index]);
            push(&mut key, u8::from(text.is_some()), &text.unwrap_or_default());
        }
        let other = 1 - side;
        if let Some(packed) = self.waiting[other].remove(&key) {
            self.size -= key.len() + packed.len();
            let partner = unpack(&packed);
            match side {
                MODEL => self.pair(row, partner),
                _ => self.pair(partner, row),
            }
        } else if self.is_finished[other] {
            self.alone(side, row);
        } else {
            let packed = pack(&row);
            self.size += key.len() + packed.len();
            if self.size > MAX_WAITING {
                return Err(DbError::query(
                    "The tables have too many rows without a partner. Compare a part of them with WHERE.",
                ));
            }
            if self.waiting[side].insert(key, packed).is_some() {
                let TableCopy { from, to, .. } = &self.comparison.copy;
                let table = if side == MODEL { &from.table } else { &to.table };
                let names = self.comparison.columns().into_iter().filter(|column| column.primary_key);
                let names: Vec<String> = names.map(|column| column.name).collect();
                return Err(DbError::query(format!("{table} has several rows with the same {}", names.join(", "))));
            }
        }
        Ok(())
    }

    fn pair(&mut self, model: Vec<Value>, target: Vec<Value>) {
        let is_same = |index: usize| {
            let (model, target, reading) = (&model[index], &target[index], self.readings[index]);
            self.is_ignored[index] || model == target || reading.read(model) == reading.read(target)
        };
        let differs: Vec<bool> = (0..target.len()).map(|index| !is_same(index)).collect();
        if !differs.contains(&true) {
            return self.found.same += 1;
        }
        self.found.changed += 1;
        let changes = model.into_iter().enumerate().filter(|(index, _)| differs[*index]).collect();
        self.keep(RowDifference::Changed { row: target, changes });
    }

    fn alone(&mut self, side: usize, row: Vec<Value>) {
        if side == MODEL {
            self.found.missing += 1;
            self.keep(RowDifference::Missing(row));
        } else {
            self.found.extra += 1;
            self.keep(RowDifference::Extra(row));
        }
    }

    fn keep(&mut self, difference: RowDifference) {
        if self.found.rows.len() < MAX_ROWS {
            self.found.rows.push(difference);
        }
    }

    /// There are no more rows on this side, so those that wait for one are alone.
    fn finish(&mut self, side: usize) {
        self.is_finished[side] = true;
        for packed in std::mem::take(&mut self.waiting[1 - side]).into_values() {
            self.alone(1 - side, unpack(&packed));
        }
    }
}

/// A row with a dozen values would take a dozen allocations otherwise, and there can be
/// millions that wait.
fn pack(row: &[Value]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for value in row {
        match value {
            Value::Null => push(&mut bytes, 0, &[]),
            Value::Number(text) => push(&mut bytes, 1, text.as_bytes()),
            Value::Text(text) => push(&mut bytes, 2, text.as_bytes()),
            Value::Bytes(value) => push(&mut bytes, 3, value),
            Value::Document(text) => push(&mut bytes, 4, text.as_bytes()),
        }
    }
    bytes.shrink_to_fit();
    bytes
}

fn push(bytes: &mut Vec<u8>, kind: u8, value: &[u8]) {
    bytes.push(kind);
    bytes.extend((value.len() as u64).to_le_bytes());
    bytes.extend(value);
}

fn unpack(mut bytes: &[u8]) -> Vec<Value> {
    let mut row = Vec::new();
    while let Some((kind, rest)) = bytes.split_first() {
        let (length, rest) = rest.split_first_chunk::<8>().expect("each value has a length");
        let (value, rest) = rest.split_at(u64::from_le_bytes(*length) as usize);
        let text = || String::from_utf8_lossy(value).into_owned();
        row.push(match kind {
            0 => Value::Null,
            1 => Value::Number(text()),
            2 => Value::Text(text()),
            3 => Value::Bytes(value.to_vec()),
            _ => Value::Document(text()),
        });
        bytes = rest;
    }
    row
}

/// Roughly as a database sorts them. Only speed and the order on the screen depend on it.
fn order(a: &[Value], b: &[Value]) -> Ordering {
    let number = |value: &Value| match value {
        Value::Number(text) => text.parse::<f64>().ok(),
        _ => None,
    };
    let orders = a.iter().zip(b).map(|(a, b)| match (number(a), number(b)) {
        (Some(a), Some(b)) => a.total_cmp(&b),
        _ => a.display().cmp(&b.display()),
    });
    orders.fold(Ordering::Equal, Ordering::then)
}

struct Key(Vec<Value>);

impl Ord for Key {
    fn cmp(&self, other: &Self) -> Ordering {
        order(&self.0, &other.0)
    }
}

impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Key {}

// ----------------------------------------------------------------------------
// Seeing that two values are the same
// ----------------------------------------------------------------------------

/// Databases write the same value in different ways, such as `1.50` and `1.5`. This is how
/// to look through that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reading {
    Flag,
    Number,
    Time,
    Json,
    /// Spaces at the end only fill up the column.
    Padded,
    Text,
}

impl Reading {
    fn of(families: [Family; 2]) -> Self {
        let has = |test: fn(&Family) -> bool| families.iter().any(test);
        match () {
            () if has(|family| *family == Family::Bool) => Reading::Flag,
            () if has(Family::is_number) => Reading::Number,
            () if has(|family| matches!(family, Family::Time | Family::Timestamp | Family::Moment)) => Reading::Time,
            () if has(|family| *family == Family::Json) => Reading::Json,
            () if has(|family| matches!(family, Family::Char(_))) => Reading::Padded,
            () => Reading::Text,
        }
    }

    /// The same bytes for the same value. `None` for NULL.
    fn read(self, value: &Value) -> Option<Cow<'_, [u8]>> {
        let text = match value {
            Value::Null => return None,
            // As MySQL returns `BIT(1)`.
            Value::Bytes(bytes) if self == Reading::Flag => {
                let is_on = bytes.iter().any(|byte| *byte != 0);
                return Some(Cow::Borrowed(if is_on { b"1" } else { b"0" }));
            }
            Value::Bytes(bytes) => return Some(Cow::Borrowed(bytes)),
            Value::Number(text) | Value::Text(text) | Value::Document(text) => text.as_str(),
        };
        let read = match self {
            Reading::Flag => match text {
                "true" | "t" => Some("1".to_owned()),
                "false" | "f" => Some("0".to_owned()),
                _ => None,
            },
            Reading::Number => plain_number(text),
            Reading::Time => plain_time(text),
            Reading::Json => Some(dense_json(text)),
            Reading::Padded => return Some(Cow::Borrowed(text.trim_end_matches(' ').as_bytes())),
            Reading::Text => None,
        };
        Some(read.map_or(Cow::Borrowed(text.as_bytes()), |read| Cow::Owned(read.into_bytes())))
    }
}

/// Digits without zeros at either end, and a power of ten. Going through a float would
/// lose the last digits of large decimals.
fn plain_number(text: &str) -> Option<String> {
    let (is_negative, unsigned) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let (digits, power) = unsigned.split_once(['e', 'E']).unwrap_or((unsigned, "0"));
    let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
    let digits = format!("{whole}{part}");
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let power = power.parse::<i64>().ok()? - part.len() as i64;
    let short = digits.trim_end_matches('0');
    let power = power + (digits.len() - short.len()) as i64;
    let short = short.trim_start_matches('0');
    if short.is_empty() {
        return Some("0".into());
    }
    Some(format!("{}{short}e{power}", if is_negative { "-" } else { "" }))
}

/// `2024-03-01 09:30:00.50+09` is `2024-03-01 00:30:00.5`, as a time without a zone counts
/// as UTC.
fn plain_time(text: &str) -> Option<String> {
    let start = text.find(':')?;
    let (clock, offset) = match text[start..].find(['+', '-', 'Z']) {
        Some(end) => text.split_at(start + end),
        None => (text, ""),
    };
    let (clock, part) = clock.split_once('.').unwrap_or((clock, ""));
    let (clock, part) = (clock.replacen('T', " ", 1), part.trim_end_matches('0'));
    let clock = match seconds(offset)? {
        0 => clock,
        offset => shift(&clock, -offset)?,
    };
    Some(if part.is_empty() { clock } else { format!("{clock}.{part}") })
}

/// Reads an offset such as `+09`, `-03:30` or `Z`.
fn seconds(offset: &str) -> Option<i64> {
    let (sign, rest) = match offset.split_at_checked(1) {
        None | Some(("Z", "")) => return Some(0),
        Some(("-", rest)) => (-1, rest),
        Some((_, rest)) => (1, rest),
    };
    let parts = rest.split(':').map(|part| part.parse::<i64>().ok()).collect::<Option<Vec<_>>>()?;
    Some(sign * parts.iter().zip([3600, 60, 1]).map(|(part, unit)| part * unit).sum::<i64>())
}

/// Moves a date and time by some seconds. `None` for what is not written as usual, such as
/// a year before Christ.
fn shift(text: &str, seconds: i64) -> Option<String> {
    let (date, clock) = text.split_once(' ')?;
    let numbers = |text: &str, separator| -> Option<[i64; 3]> {
        let numbers = text.split(separator).map(|part| part.parse().ok()).collect::<Option<Vec<_>>>()?;
        numbers.try_into().ok()
    };
    let ([year, month, day], [hour, minute, second]) = (numbers(date, '-')?, numbers(clock, ':')?);
    let all = days(year, month, day) * 86400 + hour * 3600 + minute * 60 + second + seconds;
    let (day, clock) = (all.div_euclid(86400), all.rem_euclid(86400));
    // An offset is less than a day, so the year is this one or one next to it.
    let year = (year - 1..=year + 1).rev().find(|year| days(*year, 1, 1) <= day)?;
    let month = (1..=12).rev().find(|month| days(year, *month, 1) <= day)?;
    let day = day - days(year, month, 1) + 1;
    let (hour, minute, second) = (clock / 3600, clock / 60 % 60, clock % 60);
    Some(format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}"))
}

/// Days since the start of the calendar. Years begin in March here, so that the day that
/// comes and goes is the last one.
fn days(year: i64, month: i64, day: i64) -> i64 {
    let (year, month) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let leaps = year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    year * 365 + leaps + (month * 153 + 2) / 5 + day
}

/// Without the spaces between the parts.
fn dense_json(text: &str) -> String {
    let (mut is_text, mut is_escaped) = (false, false);
    let keep = |character: &char| {
        if is_text {
            match character {
                _ if is_escaped => is_escaped = false,
                '\\' => is_escaped = true,
                '"' => is_text = false,
                _ => {}
            }
            return true;
        }
        is_text = *character == '"';
        !character.is_ascii_whitespace()
    };
    text.chars().filter(keep).collect()
}
