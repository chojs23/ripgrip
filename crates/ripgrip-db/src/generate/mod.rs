//! Fills a table with made-up rows that look real.
//!
//! [`Session::learn`] finds out what fits into the table: the rows that others can refer to, the allowed values, and
//! what the rows that are there look like. The rest needs no server until [`Session::generate`] adds the rows, so a
//! preview shows the very rows that will be added.

mod fill;
mod learn;
mod maker;
mod rules;
mod words;

use std::{
    hash::{BuildHasher as _, RandomState},
    sync::Arc,
    time::SystemTime,
};

pub use maker::Maker;

use crate::{
    Engine, Language, Table, Value, calendar, copy::Family, related::mask::is_about_people,
    session::clickhouse::inner_type,
};
use rules::Bound;

/// The most rows of one go. All of them are in one transaction, and their keys are in memory.
pub const MOST_ROWS: usize = 1_000_000;

/// How the values of a column are made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The database takes its default, the next number or NULL.
    Default,
    /// From a row of the table that the column refers to.
    Reference,
    /// One of these values.
    List,
    /// Always the same.
    Fixed,
    /// One number after the other.
    Count,
    Number,
    Boolean,
    Date,
    Time,
    Uuid,
    Json,
    Binary,
    FullName,
    FirstName,
    LastName,
    Username,
    Email,
    Phone,
    Company,
    Country,
    City,
    Address,
    Postcode,
    Url,
    Title,
    Sentence,
    Code,
}

const TEXTS: [Kind; 15] = [
    Kind::FullName,
    Kind::FirstName,
    Kind::LastName,
    Kind::Username,
    Kind::Email,
    Kind::Phone,
    Kind::Company,
    Kind::Country,
    Kind::City,
    Kind::Address,
    Kind::Postcode,
    Kind::Url,
    Kind::Code,
    Kind::Uuid,
    Kind::Number,
];

impl Kind {
    /// Whether [`Filling::options`] says more about it.
    pub fn has_options(self) -> bool {
        matches!(self, Kind::List | Kind::Fixed | Kind::Count | Kind::Number | Kind::Date)
    }
}

/// What a column gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filling {
    pub kind: Kind,
    /// The values, separated by commas, the fixed value, the first number, or a range such as `1..100`.
    pub options: String,
    /// How many of a hundred rows get NULL instead.
    pub nulls: u8,
}

/// What has to be known about a table to make rows for it.
#[derive(Debug)]
pub struct Model {
    engine: Engine,
    schema: String,
    table: Table,
    facts: Vec<Facts>,
    pools: Vec<Pool>,
    /// The columns of each unique key.
    keys: Vec<Vec<usize>>,
    /// New rows can only clash with others if there are any.
    has_rows: bool,
}

/// What is known about a column.
#[derive(Debug, Clone)]
struct Facts {
    family: Family,
    /// All values that are allowed, or the few ones that the rows have.
    values: Vec<String>,
    /// The smallest and the largest value of the rows.
    range: Option<(String, String)>,
    /// What the table allows.
    from: Option<Bound>,
    to: Option<Bound>,
    /// The largest number of all rows, if new ones have to go on behind it.
    last: Option<i128>,
    /// How many of a hundred rows have NULL.
    nulls: u8,
}

/// Rows of another table that new rows can refer to.
#[derive(Debug)]
struct Pool {
    table: String,
    /// The columns of the foreign key.
    columns: Vec<usize>,
    /// What these columns can have together.
    rows: Vec<Vec<Value>>,
    /// Each of them can only be used once, as the columns are unique.
    is_once: bool,
}

/// Which rows to add.
#[derive(Debug, Clone)]
pub struct Generation {
    pub model: Arc<Model>,
    /// One for each column.
    pub fillings: Vec<Filling>,
    /// Of names and other words.
    pub language: Language,
    /// The same one makes the same rows.
    pub seed: u64,
    pub rows: usize,
}

impl Generation {
    /// With a guess for each column.
    pub fn new(model: Model, language: Language) -> Self {
        let fillings = (0..model.table.columns.len()).map(|column| model.guess(column)).collect();
        Self { model: Arc::new(model), fillings, language, seed: RandomState::new().hash_one(0), rows: 100 }
    }

    /// The first rows, with nothing for the columns that the database fills.
    pub fn preview(&self, rows: usize) -> crate::Result<Vec<Vec<Option<String>>>> {
        let mut maker = Maker::new(self)?;
        let made = (0..rows.min(self.rows)).map(|_| maker.row());
        made.map(|row| Ok(row?.iter().map(Value::display).collect())).collect()
    }
}

impl Model {
    pub fn table(&self) -> &Table {
        &self.table
    }

    /// Whether the user can say how a column is filled.
    pub fn can_fill(&self, column: usize) -> bool {
        let info = &self.table.columns[column];
        let is_version = matches!(info.type_name.as_str(), "rowversion" | "timestamp");
        !info.generated && !(self.engine == Engine::SqlServer && is_version)
    }

    /// What can be chosen for a column, the best first.
    pub fn kinds(&self, column: usize) -> Vec<Kind> {
        let info = &self.table.columns[column];
        let mut kinds = Vec::new();
        if self.pool_of(column).is_some() {
            kinds.push(Kind::Reference);
        }
        match self.facts[column].family {
            Family::Integer(_) => kinds.extend([Kind::Number, Kind::Count]),
            Family::Decimal(_) | Family::Float | Family::Double => kinds.push(Kind::Number),
            Family::Bool => kinds.push(Kind::Boolean),
            Family::Date | Family::Timestamp | Family::Moment => kinds.push(Kind::Date),
            Family::Time => kinds.push(Kind::Time),
            Family::Uuid => kinds.push(Kind::Uuid),
            Family::Json => kinds.push(Kind::Json),
            Family::Bytes if is_binary(&info.type_name) => kinds.push(Kind::Binary),
            Family::Char(_) | Family::Varchar(_) | Family::Text if is_text(self.engine, &info.type_name) => {
                kinds.extend([Kind::Title, Kind::Sentence]);
            }
            Family::Char(_) | Family::Varchar(_) | Family::Text | Family::Bytes => {}
        }
        kinds.extend([Kind::List, Kind::Fixed]);
        if self.has_default(column) {
            kinds.push(Kind::Default);
        }
        if kinds.contains(&Kind::Title) {
            kinds.extend(TEXTS);
        }
        kinds
    }

    /// The table that a column refers to.
    pub fn target(&self, column: usize) -> Option<&str> {
        self.pool_of(column).map(|pool| pool.table.as_str())
    }

    pub fn can_be_null(&self, column: usize) -> bool {
        let info = &self.table.columns[column];
        !info.not_null && !info.primary_key
    }

    /// Whether a column stays empty if nothing is written.
    pub fn is_null_by_default(&self, column: usize) -> bool {
        let info = &self.table.columns[column];
        // The others are 0 or an empty text there.
        let is_zero = self.engine == Engine::ClickHouse && info.not_null;
        info.default.is_none() && !is_zero && !info.identity && !self.table.is_row_id(self.engine, info)
    }

    /// A value comes from the database if a statement does not name the column.
    fn has_default(&self, column: usize) -> bool {
        !self.is_null_by_default(column) || self.can_be_null(column)
    }

    /// SQLite numbers such a column by itself.
    fn pool_of(&self, column: usize) -> Option<&Pool> {
        self.pools.iter().find(|pool| pool.columns.contains(&column))
    }

    /// The options that a kind starts with.
    pub fn options(&self, column: usize, kind: Kind) -> String {
        let facts = &self.facts[column];
        match kind {
            Kind::List if facts.values.is_empty() => self.usual_values(column).unwrap_or_default().to_owned(),
            Kind::List => join_list(&facts.values),
            Kind::Count => (facts.last.unwrap_or_default() + 1).to_string(),
            Kind::Number => self.numbers(column),
            Kind::Date => self.dates(column),
            Kind::Fixed => match self.table.columns[column].type_name.as_str() {
                "interval" => "1 day".to_owned(),
                name if name.ends_with("[]") => "{}".to_owned(),
                _ => String::new(),
            },
            _ => String::new(),
        }
    }

    fn guess(&self, column: usize) -> Filling {
        let kind = self.guess_kind(column);
        let nulls = if self.can_be_null(column) { self.facts[column].nulls } else { 0 };
        Filling { kind, options: self.options(column, kind), nulls }
    }

    fn guess_kind(&self, column: usize) -> Kind {
        let (info, facts) = (&self.table.columns[column], &self.facts[column]);
        if let Some(pool) = self.pool_of(column) {
            return if pool.rows.is_empty() && self.can_be_null(column) { Kind::Default } else { Kind::Reference };
        }
        if self.table.makes_up(self.engine, info) {
            return Kind::Default;
        }
        if !facts.values.is_empty() || self.usual_values(column).is_some() {
            return Kind::List;
        }
        let words = words_of(&info.name);
        let mut keys = self.keys.iter().filter(|key| key.contains(&column));
        // It has no keys that would tell.
        let is_number_of_row = self.engine == Engine::ClickHouse && words == ["id"];
        match self.kinds(column)[0] {
            Kind::Number
                if is_number_of_row
                    || keys.any(|key| key.len() == 1 || words.last().is_some_and(|word| word == "id")) =>
            {
                Kind::Count
            }
            Kind::Title => match most_letters(self.engine, &facts.family, &info.type_name) {
                Some(36) => Kind::Uuid,
                most => match guess_text(&words, &self.table.name) {
                    // Hardly a word fits there.
                    Kind::Title | Kind::Sentence | Kind::Country if most.is_some_and(|most| most < 10) => Kind::Code,
                    kind => kind,
                },
            },
            // Nothing is known about the type.
            Kind::List | Kind::Fixed if self.has_default(column) => Kind::Default,
            Kind::List => Kind::Fixed,
            kind => kind,
        }
    }

    /// Values for a text whose name says that it only has a few.
    fn usual_values(&self, column: usize) -> Option<&'static str> {
        let info = &self.table.columns[column];
        let words = words_of(&info.name);
        let has = |names: &[&str]| words.iter().any(|word| names.contains(&word.as_str()));
        let most = most_letters(self.engine, &self.facts[column].family, &info.type_name).unwrap_or(usize::MAX);
        let is_key = self.keys.iter().any(|key| key == &[column]);
        if is_key || !is_text(self.engine, &info.type_name) {
            return None;
        }
        let values = match () {
            () if has(&["currency"]) => "USD, EUR, GBP, JPY, KRW",
            () if has(&["country", "nation"]) && most <= 3 => "US, GB, DE, JP, KR",
            () if has(&["language", "locale", "lang"]) => "en, de, fr, ja, ko",
            () if has(&["gender", "sex"]) => ["male, female", "M, F"][usize::from(most < 6)],
            () if has(&["status", "state"]) => "new, active, done",
            () if has(&["role"]) => "admin, editor, viewer",
            () if has(&["type", "kind", "category", "grade", "tier", "level", "plan"]) => "basic, standard, premium",
            () => return None,
        };
        values.split(", ").all(|value| value.len() <= most).then_some(values)
    }

    /// A range of numbers that fits the name, the rows and the rules of the column.
    fn numbers(&self, column: usize) -> String {
        let (info, facts) = (&self.table.columns[column], &self.facts[column]);
        let words = words_of(&info.name);
        let has = |names: &[&str]| words.iter().any(|word| names.contains(&word.as_str()));
        let (from, to) = match () {
            () if facts.range.is_some() => facts.range.clone().unwrap_or_default(),
            () if info.type_name.to_ascii_lowercase().starts_with("year") || has(&["year"]) => {
                ("2000".to_owned(), calendar::date(today()).0.to_string())
            }
            () => {
                let (from, to) = match () {
                    () if has(&["age"]) => ("18", "80"),
                    () if has(&["rating", "stars", "score"]) => ("1", "5"),
                    () if has(&["percent", "percentage", "rate", "ratio", "discount"]) => ("0", "100"),
                    () if has(&["quantity", "qty", "count", "stock"]) => ("1", "100"),
                    () if has(&["status", "state", "type", "kind", "level", "priority"]) => ("1", "3"),
                    () if has(&["lat", "latitude"]) => ("-90", "90"),
                    () if has(&["lng", "lon", "longitude"]) => ("-180", "180"),
                    () => ("1", "1000"),
                };
                (from.to_owned(), to.to_owned())
            }
        };
        let scale = scale_of(&facts.family);
        let read = |text: &str| scaled(text, scale).unwrap_or_default();
        // The smallest step away from a number that is not allowed itself.
        let from_rule = facts.from.as_ref().and_then(|b| Some(scaled(&b.number, scale)? + i128::from(b.is_excluded)));
        let to_rule = facts.to.as_ref().and_then(|b| Some(scaled(&b.number, scale)? - i128::from(b.is_excluded)));
        let most = most_of(&facts.family, &info.type_name);
        let to_rule = to_rule.unwrap_or(i128::MAX).min(most.map_or(i128::MAX, |most| read(&most.to_string())));
        let from = read(&from).max(from_rule.unwrap_or(i128::MIN)).min(to_rule);
        let wide = from + 999 * 10_i128.pow(scale);
        let to = read(&to);
        // New rows need keys that are not there yet.
        let is_key = self.keys.iter().any(|key| key.contains(&column));
        let to = if to <= from || is_key { to.max(wide) } else { to }.min(to_rule);
        format!("{}..{}", unscaled(from, scale), unscaled(to, scale))
    }

    /// The days of the rows, or some that fit the name.
    fn dates(&self, column: usize) -> String {
        if let Some((from, to)) = &self.facts[column].range {
            return format!("{from}..{to}");
        }
        let info = &self.table.columns[column];
        let words = words_of(&info.name);
        let has = |names: &[&str]| words.iter().any(|word| names.contains(&word.as_str()));
        let today = today();
        // These types start in 1970, and the server makes that day of everything before it.
        let is_short = self.engine == Engine::ClickHouse
            && matches!(inner_type(&info.type_name).split('(').next(), Some("Date" | "DateTime"));
        let (from, to) = match () {
            () if has(&["birth", "birthday", "birthdate", "dob", "born"]) => (today - 75 * 365, today - 18 * 365),
            () if has(&["expires", "expiry", "due", "until", "ends", "end"]) => (today, today + 365),
            () => (today - 365, today),
        };
        let from = if is_short { day_text(from).max("1970-01-01".into()) } else { day_text(from) };
        format!("{from}..{}", day_text(to))
    }
}

fn guess_text(words: &[String], table: &str) -> Kind {
    let has = |names: &[&str]| words.iter().any(|word| names.contains(&word.as_str()));
    let joined = words.concat();
    let is_person = is_about_people(table);
    match () {
        () if joined.contains("email") || has(&["mail"]) => Kind::Email,
        () if has(&["phone", "mobile", "tel", "telephone", "fax", "cell"]) || joined.contains("phone") => Kind::Phone,
        () if matches!(joined.as_str(), "firstname" | "givenname") => Kind::FirstName,
        () if matches!(joined.as_str(), "lastname" | "surname" | "familyname") => Kind::LastName,
        () if has(&["username", "login", "nickname", "nick", "handle"]) || joined == "username" => Kind::Username,
        () if matches!(joined.as_str(), "fullname" | "realname" | "displayname") => Kind::FullName,
        () if joined == "name" && is_person => Kind::FullName,
        () if has(&["company", "organization", "employer", "vendor", "supplier", "brand"]) => Kind::Company,
        () if has(&["country", "nation"]) => Kind::Country,
        () if has(&["city", "town"]) => Kind::City,
        () if has(&["zip", "zipcode", "postcode", "postal"]) => Kind::Postcode,
        () if has(&["address", "street", "addr"]) => Kind::Address,
        () if has(&["url", "uri", "link", "website", "homepage", "image", "avatar", "photo"]) => Kind::Url,
        () if has(&["uuid", "guid"]) => Kind::Uuid,
        () if has(&["code", "sku", "number", "no", "serial", "key", "token", "hash"]) => Kind::Code,
        () if has(&[
            "description",
            "comment",
            "comments",
            "note",
            "notes",
            "memo",
            "content",
            "body",
            "message",
            "text",
            "summary",
            "bio",
            "reason",
            "remark",
        ]) =>
        {
            Kind::Sentence
        }
        () => Kind::Title,
    }
}

/// The parts of a name such as `first_name` or `firstName`, in small letters.
pub(crate) fn words_of(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut was_small = false;
    for letter in name.chars() {
        if !letter.is_alphanumeric() || letter.is_uppercase() && was_small {
            words.push(String::new());
        }
        if letter.is_alphanumeric()
            && let Some(word) = words.last_mut()
        {
            word.extend(letter.to_lowercase());
        }
        was_small = letter.is_lowercase();
    }
    words.retain(|word| !word.is_empty());
    words
}

/// Types such as `inet` or an enum only look like a text in a result.
pub(crate) fn is_text(engine: Engine, type_name: &str) -> bool {
    if engine == Engine::ClickHouse {
        let inner = inner_type(type_name);
        return inner == "String" || inner.starts_with("FixedString(");
    }
    let name = type_name.to_ascii_lowercase();
    let base = name.split(['(', ' ']).next().unwrap_or_default();
    let is_known = matches!(
        base,
        "char" | "character" | "varchar" | "text" | "citext" | "string" | "name" | "bpchar" | "nchar" | "nvarchar"
    );
    if engine == Engine::Oracle {
        return matches!(base, "char" | "nchar" | "varchar2" | "nvarchar2" | "clob" | "nclob");
    }
    let is_long = matches!(base, "tinytext" | "mediumtext" | "longtext" | "ntext" | "sysname");
    !name.ends_with("[]") && (is_known || is_long || engine == Engine::Sqlite)
}

/// Others, such as `geometry`, do not take any bytes.
fn is_binary(type_name: &str) -> bool {
    let name = type_name.to_ascii_lowercase();
    let base = name.split('(').next().unwrap_or_default();
    base.ends_with("blob") || matches!(base, "bytea" | "binary" | "varbinary" | "image" | "raw")
}

/// How many characters a type takes.
fn most_letters(engine: Engine, family: &Family, type_name: &str) -> Option<usize> {
    match family {
        // SQLite does not look at the length.
        _ if engine == Engine::Sqlite => None,
        // It counts bytes.
        _ if engine == Engine::ClickHouse => {
            let length = inner_type(type_name).strip_prefix("FixedString(")?.strip_suffix(')')?;
            Some((length.parse::<usize>().ok()? / 3).max(1))
        }
        Family::Char(length) | Family::Varchar(length) => usize::try_from(*length).ok(),
        _ if type_name.eq_ignore_ascii_case("tinytext") => Some(60),
        _ => None,
    }
}

/// How many digits after the point are made.
fn scale_of(family: &Family) -> u32 {
    match family {
        Family::Decimal(Some(digits)) => {
            digits.split_once(',').and_then(|(_, scale)| scale.trim().parse().ok()).unwrap_or(0_u32).min(6)
        }
        Family::Decimal(None) | Family::Float | Family::Double => 2,
        _ => 0,
    }
}

/// The largest whole number that surely fits.
fn most_of(family: &Family, type_name: &str) -> Option<i128> {
    let name = type_name.to_ascii_lowercase();
    if let Some(bits) = name.strip_prefix("bit(").and_then(|rest| rest.strip_suffix(')')) {
        return Some((1 << bits.parse::<u32>().ok()?.min(64)) - 1);
    }
    // Of Oracle, where a whole number is as long as its type says.
    if let Some(digits) = name.strip_prefix("number(").and_then(|rest| rest.split([',', ')']).next()) {
        let scale = name.split_once(',').and_then(|(_, rest)| rest.trim_end_matches(')').trim().parse::<i32>().ok());
        let whole = digits.trim().parse::<i32>().ok()? - scale.unwrap_or(0);
        return Some(10_i128.pow(whole.clamp(0, 18) as u32) - 1);
    }
    match family {
        _ if name.starts_with("tinyint") => Some(127),
        Family::Integer(2) if name.contains("int8") => Some(i8::MAX.into()),
        Family::Integer(2) => Some(i16::MAX.into()),
        Family::Integer(4) => Some(i32::MAX.into()),
        Family::Decimal(Some(digits)) => {
            let (all, scale) = digits.split_once(',').unwrap_or((digits, "0"));
            let whole = all.trim().parse::<u32>().ok()?.saturating_sub(scale.trim().parse().ok()?);
            Some(10_i128.pow(whole.min(18)) - 1)
        }
        _ => None,
    }
}

/// Reads a number such as `-1.5` as a count of its smallest steps.
fn scaled(text: &str, scale: u32) -> Option<i128> {
    let text = text.trim();
    let (whole, rest) = text.split_once('.').unwrap_or((text, ""));
    let is_plain = |digits: &str| digits.bytes().all(|digit| digit.is_ascii_digit());
    let digits = whole.trim_start_matches('-');
    // More digits than these cannot be calculated with.
    if !is_plain(digits) || !is_plain(rest) || digits.is_empty() || digits.len() > 18 {
        return None;
    }
    let rest: String = rest.chars().chain(std::iter::repeat('0')).take(scale as usize).collect();
    let steps: i128 = format!("{digits}{rest}").parse().ok()?;
    Some(if text.starts_with('-') { -steps } else { steps })
}

fn unscaled(steps: i128, scale: u32) -> String {
    let sign = if steps < 0 { "-" } else { "" };
    let (steps, one) = (steps.unsigned_abs(), 10_u128.pow(scale));
    match scale {
        0 => format!("{sign}{steps}"),
        _ => format!("{sign}{}.{:0width$}", steps / one, steps % one, width = scale as usize),
    }
}

fn today() -> i64 {
    let seconds = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |time| time.as_secs());
    calendar::days(1970, 1, 1) + (seconds / 86_400) as i64
}

fn day_text(day: i64) -> String {
    let (year, month, day) = calendar::date(day);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Reads the day of a date or of a time.
fn read_day(text: &str) -> Option<i64> {
    let mut parts = text.trim().get(..10)?.splitn(3, '-').map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    let read = calendar::days(year, month, day);
    (calendar::date(read) == (year, month, day)).then_some(read)
}

/// Texts that hold a comma are in quotes.
fn join_list(values: &[String]) -> String {
    let quoted = |value: &String| match value.contains([',', '"']) || value.trim() != value || value.is_empty() {
        true => format!("\"{}\"", value.replace('"', "\"\"")),
        false => value.clone(),
    };
    values.iter().map(quoted).collect::<Vec<_>>().join(", ")
}

fn read_list(text: &str) -> Vec<String> {
    let (mut values, mut rest) = (Vec::new(), text.trim_start());
    while !rest.is_empty() {
        if let Some(inside) = rest.strip_prefix('"') {
            // Two quotes stand for one, so they are never the end.
            let marked = inside.replace("\"\"", "\0\0");
            let end = marked.find('"').unwrap_or(inside.len());
            values.push(inside[..end].replace("\"\"", "\""));
            let after = inside.get(end + 1..).unwrap_or_default();
            rest = after.split_once(',').map_or("", |(_, rest)| rest).trim_start();
        } else {
            let (value, after) = rest.split_once(',').unwrap_or((rest, ""));
            values.extend(Some(value.trim().to_owned()).filter(|value| !value.is_empty()));
            rest = after.trim_start();
        }
    }
    values
}

/// Numbers that look random. A seed always leads to the same ones.
struct Random(u64);

impl Random {
    /// SplitMix64
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    /// A number from 0 up to, but without `end`.
    fn below(&mut self, end: u64) -> u64 {
        ((u128::from(self.next()) * u128::from(end)) >> 64) as u64
    }

    fn one_of<'a>(&mut self, words: &'a str) -> &'a str {
        let count = words.split('|').count();
        words.split('|').nth(self.below(count as u64) as usize).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn made_up_numbers_fit_into_the_bits_of_mysql() {
        assert_eq!(most_of(&Family::Integer(8), "bit(3)"), Some(7));
    }

    #[test]
    fn a_list_can_hold_any_text() {
        let values = ["new", "it's, well", "say \"hi\"", " x"].map(str::to_owned);
        assert_eq!(join_list(&values), r#"new, "it's, well", "say ""hi""", " x""#);
        assert_eq!(read_list(&join_list(&values)), values);
        assert_eq!(read_list("a,b , c,"), ["a", "b", "c"]);
    }
}
