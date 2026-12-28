//! Finds out what the fields of a file hold, to make a table for them.
//!
//! This reads the whole file. A guess from its start could be wrong for a later record, and
//! then the import would fail at the very end.

use std::path::Path;

use uuid::Uuid;

use crate::{
    Engine, Result,
    copy::Family,
    excel,
    records::{Layout, Records},
};

/// A row of MySQL has room for 65535 bytes, and a `varchar(255)` can take 1020 of them.
const MANY_FIELDS: usize = 60;

/// What a single value looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Bool,
    /// With the number of bytes.
    Integer(u8),
    Decimal,
    Double,
    Date,
    Time,
    Timestamp,
    /// A time with its zone.
    Moment,
    Uuid,
    /// What MongoDB finds a document by.
    ObjectId,
    Text,
}

impl Kind {
    fn of(text: &str) -> Self {
        if text.eq_ignore_ascii_case("true") || text.eq_ignore_ascii_case("false") {
            return Kind::Bool;
        }
        if text.len() == 36 && Uuid::try_parse(text).is_ok() {
            return Kind::Uuid;
        }
        if text.len() == 24 && text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Kind::ObjectId;
        }
        number(text).or_else(|| time(text)).unwrap_or(Kind::Text)
    }

    /// What holds both.
    fn and(self, other: Self) -> Self {
        use Kind::*;
        match (self, other) {
            (a, b) if a == b => a,
            (Integer(a), Integer(b)) => Integer(a.max(b)),
            (Integer(_) | Decimal, Integer(_) | Decimal) => Decimal,
            (Integer(_) | Decimal | Double, Integer(_) | Decimal | Double) => Double,
            (Date | Timestamp, Date | Timestamp) => Timestamp,
            _ => Text,
        }
    }
}

/// Whether a text is more likely a value than the name of a field.
pub fn is_value(text: &str) -> bool {
    Kind::of(text) != Kind::Text
}

fn number(text: &str) -> Option<Kind> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let is_number = digits.starts_with(|c: char| c.is_ascii_digit())
        && digits.ends_with(|c: char| c.is_ascii_digit())
        && digits.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-'))
        && text.parse::<f64>().is_ok_and(f64::is_finite);
    // The zeros at the start of a postal code or a phone number belong to it.
    let has_extra_zero = digits.len() > 1 && digits.starts_with('0') && !digits.starts_with("0.");
    if !is_number || has_extra_zero {
        return None;
    }
    if digits.contains(['e', 'E']) {
        return Some(Kind::Double);
    }
    if digits.contains('.') {
        return Some(Kind::Decimal);
    }
    // Longer ones are identifiers most of the time, and stay as they are in a text.
    let number = text.parse::<i64>().ok()?;
    Some(Kind::Integer(if i32::try_from(number).is_ok() { 4 } else { 8 }))
}

/// Reads `2024-02-29`, `12:30`, and both together with a `T` or a space in between.
fn time(text: &str) -> Option<Kind> {
    let Some((_, rest)) = text.split_at_checked(10).filter(|(date, _)| is_date(date)) else {
        return is_time(text).then_some(Kind::Time);
    };
    if rest.is_empty() {
        return Some(Kind::Date);
    }
    let clock = rest.strip_prefix(['T', ' '])?;
    let end = clock.find(['Z', '+', '-']).unwrap_or(clock.len());
    let (clock, zone) = clock.split_at(end);
    if !is_time(clock.trim_end()) {
        return None;
    }
    match zone {
        "" => Some(Kind::Timestamp),
        "Z" => Some(Kind::Moment),
        _ => {
            let zone = zone[1..].replace(':', "");
            let is_offset = matches!(zone.len(), 2 | 4) && zone.bytes().all(|byte| byte.is_ascii_digit());
            is_offset.then_some(Kind::Moment)
        }
    }
}

/// Two digits that are smaller than `end`.
fn pair(text: &str, end: u32) -> Option<u32> {
    let is_pair = text.len() == 2 && text.bytes().all(|byte| byte.is_ascii_digit());
    text.parse().ok().filter(|number| is_pair && *number < end)
}

fn is_date(text: &str) -> bool {
    let mut parts = text.split('-');
    let (Some(year), Some(month), Some(day), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let (Some(month), Some(day)) = (pair(month, 13), pair(day, 32)) else { return false };
    // Databases disagree about older years.
    let Some(year) = year.parse::<u32>().ok().filter(|number| year.len() == 4 && *number >= 1000) else {
        return false;
    };
    let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 => 28 + u32::from(is_leap),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    month > 0 && (1..=days).contains(&day)
}

fn is_time(text: &str) -> bool {
    let mut parts = text.splitn(3, ':');
    let (Some(hour), Some(minute)) = (parts.next(), parts.next()) else { return false };
    let seconds = parts.next().is_none_or(|seconds| {
        let (seconds, fraction) = seconds.split_once('.').unwrap_or((seconds, "0"));
        pair(seconds, 60).is_some() && (1..=6).contains(&fraction.len()) && fraction.parse::<u32>().is_ok()
    });
    pair(hour, 24).is_some() && pair(minute, 60).is_some() && seconds
}

/// What all the values of a field have in common.
#[derive(Debug, Clone, Default)]
pub struct FieldGuess {
    /// `None` as long as there is no value.
    kind: Option<Kind>,
    has_empty: bool,
    /// The largest number of characters.
    length: usize,
    /// The largest number of digits before and after the point.
    digits: (usize, usize),
    /// One of the numbers would lose digits as a `double`.
    has_long_number: bool,
    /// The last value, as long as each one is larger than the one before.
    last: Option<i64>,
    is_unsorted: bool,
    is_one_of_many: bool,
}

impl FieldGuess {
    fn add(&mut self, value: Option<&str>) {
        let Some(text) = value else {
            self.has_empty = true;
            return;
        };
        self.length = self.length.max(text.chars().count());
        if self.kind == Some(Kind::Text) {
            return;
        }
        let kind = Kind::of(text);
        self.kind = Some(self.kind.map_or(kind, |known| known.and(kind)));
        match kind {
            Kind::Integer(_) => {
                self.add_digits(text);
                let number = text.parse().ok();
                self.is_unsorted |= number <= self.last;
                self.last = number;
            }
            Kind::Decimal => self.add_digits(text),
            _ => {}
        }
    }

    fn add_digits(&mut self, text: &str) {
        self.has_long_number |= excel::number(text).is_none();
        let (whole, fraction) = text.trim_start_matches('-').split_once('.').unwrap_or((text, ""));
        self.digits = (self.digits.0.max(whole.len()), self.digits.1.max(fraction.len()));
    }

    /// Whether each record has another number here, in rising order. That is how the keys of
    /// a table look that somebody has exported.
    pub fn counts_up(&self) -> bool {
        matches!(self.kind, Some(Kind::Integer(_))) && !self.has_empty && !self.is_unsorted
    }

    /// The type of a field in MongoDB that can take all the values.
    pub fn field_type(&self) -> &'static str {
        match self.kind.unwrap_or(Kind::Text) {
            Kind::Bool => "bool",
            Kind::Integer(8) => "long",
            Kind::Integer(_) => "int",
            // `mongoimport` does the same, and few programs expect a decimal. It is only for numbers
            // that would change.
            Kind::Decimal if self.digits.0 + self.digits.1 > 15 => "decimal",
            Kind::Double if self.has_long_number => "decimal",
            Kind::Decimal | Kind::Double => "double",
            Kind::Date | Kind::Timestamp | Kind::Moment => "date",
            Kind::ObjectId => "objectId",
            Kind::Time | Kind::Uuid | Kind::Text => "string",
        }
    }

    /// The type of a column that can take all the values.
    pub fn type_name(&self, engine: Engine, empty_is_null: bool, is_key: bool) -> String {
        // An empty text is no number.
        let kind = self.kind.filter(|_| empty_is_null || !self.has_empty).unwrap_or(Kind::Text);
        // SQLite makes a `double` of every number with a point.
        let is_double = kind == Kind::Double || kind == Kind::Decimal && engine == Engine::Sqlite;
        let kind = if is_double && self.has_long_number { Kind::Text } else { kind };
        let (whole, fraction) = self.digits;
        let most = if engine == Engine::Mysql { 65 } else { 38 };
        let family = match kind {
            Kind::Bool => Family::Bool,
            Kind::Integer(bytes) => Family::Integer(bytes),
            // These have to know the digits, and have a limit for them.
            Kind::Decimal if !matches!(engine, Engine::Mysql | Engine::SqlServer | Engine::Redshift) => {
                Family::Decimal(None)
            }
            Kind::Decimal if whole + fraction <= most && fraction <= 30 => {
                Family::Decimal(Some(format!("{},{fraction}", (whole + fraction).max(10 + fraction).min(most))))
            }
            Kind::Double => Family::Double,
            Kind::Date => Family::Date,
            Kind::Time => Family::Time,
            Kind::Timestamp => Family::Timestamp,
            // Not every version of MySQL can read a zone.
            Kind::Moment if engine != Engine::Mysql => Family::Moment,
            Kind::Uuid => Family::Uuid,
            // An index cannot have a long text there.
            Kind::Decimal | Kind::Moment | Kind::ObjectId | Kind::Text
                if engine == Engine::Mysql && self.length <= 255 && !self.is_one_of_many =>
            {
                Family::Varchar(255)
            }
            Kind::Decimal | Kind::Moment | Kind::ObjectId | Kind::Text => Family::Text,
        };
        family.name(engine, is_key)
    }
}

/// Reads the file from start to end. `goes_on` is asked from time to time, and stops this by
/// returning `false`.
pub fn guess(path: &Path, layout: &Layout, goes_on: impl Fn() -> bool) -> Result<Vec<FieldGuess>> {
    let mut reader = Records::open(path, layout)?;
    let mut guesses: Vec<FieldGuess> = Vec::new();
    if let Some(header) = reader.header() {
        guesses.resize_with(header.len(), FieldGuess::default);
    }
    let mut count = 0_usize;
    while let Some((_, record)) = reader.read()? {
        guesses.resize_with(record.len(), FieldGuess::default);
        for (guess, value) in guesses.iter_mut().zip(&record) {
            guess.add(value.as_deref());
        }
        count += 1;
        if count.is_multiple_of(10_000) && !goes_on() {
            break;
        }
    }
    let is_one_of_many = guesses.len() > MANY_FIELDS;
    guesses.iter_mut().for_each(|guess| guess.is_one_of_many = is_one_of_many);
    Ok(guesses)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_fit_all_values_of_a_field() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let text = "id,zip,price,seen,day,at,open,ratio,note,nothing\n\
                    1,01234,1.50,2024-02-29,2024-01-01,2024-01-01T10:00:00Z,true,1e-3,5,\n\
                    2,99999,-1234,2024-02-29 08:30:00.5,2024-02-28,2024-01-01 10:00:00+09,FALSE,2.5,2024-02-30,\n\
                    3000000000,00001,,2024-03-01T00:00,2024-12-31,2024-01-01 10:00:00-0330,false,3,x,\n";
        std::fs::write(file.path(), text).unwrap();
        let layout = Layout::guess(file.path()).unwrap();
        let guesses = guess(file.path(), &layout, || true).unwrap();
        let types = |engine| guesses.iter().map(|guess| guess.type_name(engine, true, false)).collect::<Vec<_>>();
        let (timestamp, moment) = ("timestamp without time zone", "timestamp with time zone");
        assert_eq!(
            types(Engine::Postgres),
            ["bigint", "text", "numeric", timestamp, "date", moment, "boolean", "double precision", "text", "text"]
        );
        let text = "varchar(255)";
        assert_eq!(
            types(Engine::Mysql),
            ["bigint", text, "decimal(12,2)", "datetime(6)", "date", text, "tinyint(1)", "double", text, text]
        );
        assert!(guesses[0].counts_up());
        assert!(!guesses[1].counts_up());
    }

    #[test]
    fn numbers_keep_all_of_their_digits() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), "0.1234567890123456789,12345678901234567,0.1\n1.5,1e3,1e3\n").unwrap();
        let layout = Layout::guess(file.path()).unwrap().with_header(false);
        let guesses = guess(file.path(), &layout, || true).unwrap();
        let types = |engine| guesses.iter().map(|guess| guess.type_name(engine, true, false)).collect::<Vec<_>>();
        assert_eq!(types(Engine::Sqlite), ["TEXT", "TEXT", "REAL"]);
        assert_eq!(types(Engine::Postgres), ["numeric", "text", "double precision"]);
    }
}
