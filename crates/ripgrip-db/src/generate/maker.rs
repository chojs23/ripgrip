//! Makes rows, one after the other.

use std::collections::{HashMap, HashSet};

use super::{
    Generation, Kind, Model, Pool, Random, day_text, is_text, most_letters, read_day, read_list, scale_of, scaled,
    unscaled,
    words::{ENGLISH, KOREAN, Words},
};
use crate::{
    DbError, Engine, Language, Result, Value,
    copy::{Family, is_datetime, mssql_time},
};

/// So often, a row is made anew if another one has the same key.
const MOST_TRIES: usize = 1000;
/// After so many tries, a text gets a number, which makes it different.
const TRIES_WITHOUT_NUMBER: usize = 3;

pub struct Maker<'a> {
    model: &'a Model,
    columns: Vec<Column<'a>>,
    draws: Vec<Draw<'a>>,
    keys: Vec<Key<'a>>,
    random: Random,
    /// How many tries the row before took. The next one hardly needs fewer.
    tries: usize,
}

struct Column<'a> {
    source: Source,
    nulls: u8,
    /// How many characters it takes.
    most: Option<usize>,
    family: &'a Family,
    words: &'static Words,
}

enum Source {
    /// Nothing is written.
    Database,
    Reference,
    Fixed(Value),
    List(Vec<String>),
    /// The next number.
    Count(i128),
    /// In steps of the last digit.
    Number {
        from: i128,
        to: i128,
        scale: u32,
        is_word: bool,
    },
    Day {
        from: i64,
        to: i64,
    },
    Word(Kind),
}

/// Takes rows out of a pool.
struct Draw<'a> {
    pool: &'a Pool,
    /// The rows that are left, if each can only be used once.
    left: Option<Vec<usize>>,
    /// Columns of the key that already have a value from elsewhere, and the rows for each such value.
    given: Vec<usize>,
    fitting: HashMap<String, Vec<usize>>,
}

struct Key<'a> {
    columns: &'a [usize],
    seen: HashSet<String>,
}

/// No row of another table is left, or none fits.
struct NoRow<'a>(&'a Pool);

impl<'a> Maker<'a> {
    pub fn new(generation: &'a Generation) -> Result<Self> {
        let model = &*generation.model;
        let columns: Vec<_> =
            (0..model.table.columns.len()).map(|column| Column::new(generation, column)).collect::<Result<_>>()?;
        let has = |column: usize| !matches!(columns[column].source, Source::Database);
        if !(0..columns.len()).any(has) {
            return Err(DbError::query("Choose a value for at least one column"));
        }
        let mut given: HashSet<usize> =
            (0..columns.len()).filter(|&column| !matches!(columns[column].source, Source::Reference)).collect();
        let name = |column: usize| model.table.columns[column].name.as_str();
        // Foreign keys can share columns. Those that need a row choose first, and of them those that say the most. The
        // others take what fits, or stay empty.
        let is_optional = |pool: &Pool| pool.columns.iter().any(|&column| model.can_be_null(column));
        let mut pools: Vec<_> = model.pools.iter().collect();
        pools.sort_by_key(|pool| (is_optional(pool), std::cmp::Reverse(pool.columns.len())));
        let mut draws = Vec::new();
        for pool in pools {
            // If all columns have a value from elsewhere, nothing is left to choose.
            if pool.columns.iter().all(|column| given.contains(column)) {
                continue;
            }
            if pool.rows.is_empty() {
                if is_optional(pool) {
                    continue;
                }
                let (table, column) = (&pool.table, name(pool.columns[0]));
                return Err(DbError::query(format!("{column} needs a row of {table}, which is empty")));
            }
            draws.push(Draw::new(pool, &given));
            given.extend(&pool.columns);
        }
        if let Some(column) = (0..columns.len()).find(|column| !given.contains(column) && !model.can_be_null(*column)) {
            let table = model.target(column).unwrap_or_default();
            return Err(DbError::query(format!("{} needs a row of {table}, which is empty", name(column))));
        }
        // The database takes care of a key if it fills a part of it.
        let keys = model.keys.iter().filter(|key| key.iter().all(|&column| has(column)));
        let keys = keys.map(|columns| Key { columns, seen: HashSet::new() }).collect();
        Ok(Self { model, columns, draws, keys, random: Random(generation.seed), tries: 0 })
    }

    /// The columns that get a value.
    pub fn written(&self) -> Vec<usize> {
        let is_written = |&column: &usize| !matches!(self.columns[column].source, Source::Database);
        (0..self.columns.len()).filter(is_written).collect()
    }

    /// The columns of the unique keys that are filled here.
    pub(super) fn keys(&self) -> Vec<&'a [usize]> {
        self.keys.iter().map(|key| key.columns).collect()
    }

    /// The next row, which has no key of one before it. Columns that the database fills are NULL.
    pub fn row(&mut self) -> Result<Vec<Value>> {
        self.settle(None)
    }

    /// Another row in place of one whose key is in the table already.
    pub(super) fn instead_of(&mut self, row: Vec<Value>, key: usize) -> Result<Vec<Value>> {
        self.settle(Some((row, key)))
    }

    fn settle(&mut self, mut clash: Option<(Vec<Value>, usize)>) -> Result<Vec<Value>> {
        let start = self.tries.saturating_sub(1);
        for attempt in start..start + MOST_TRIES {
            let row = match self.make(attempt, clash.as_ref()) {
                Ok(row) => row,
                // Another row can fit if a part of the key is different.
                Err(NoRow(pool)) if pool.columns.len() > 1 => continue,
                Err(NoRow(pool)) => return Err(self.no_row(pool)),
            };
            let names: Vec<_> = self.keys.iter().map(|key| key_name(self.model.engine, key.columns, &row)).collect();
            let mut names_and_keys = names.iter().zip(&self.keys);
            let same = names_and_keys.position(|(name, key)| name.as_ref().is_some_and(|name| key.seen.contains(name)));
            if let Some(key) = same {
                clash = Some((row, key));
                continue;
            }
            for (name, key) in names.into_iter().zip(&mut self.keys) {
                key.seen.extend(name);
            }
            self.tries = attempt;
            return Ok(row);
        }
        let Some((_, key)) = clash else {
            let pool = self.draws.iter().map(|draw| draw.pool).find(|pool| pool.columns.len() > 1);
            return Err(pool.map_or_else(|| DbError::query("No row fits"), |pool| self.no_row(pool)));
        };
        let columns: Vec<_> =
            self.keys[key].columns.iter().map(|&column| self.model.table.columns[column].name.as_str()).collect();
        Err(DbError::query(format!("There are not enough different values for {}", columns.join(", "))))
    }

    fn no_row(&self, pool: &Pool) -> DbError {
        let columns: Vec<_> =
            pool.columns.iter().map(|&column| self.model.table.columns[column].name.as_str()).collect();
        let (columns, table) = (columns.join(", "), &pool.table);
        DbError::query(format!("There are not enough rows in {table} for {columns}"))
    }

    fn make(&mut self, attempt: usize, clash: Option<&(Vec<Value>, usize)>) -> Result<Vec<Value>, NoRow<'a>> {
        let Self { model, columns, draws, keys, random, .. } = self;
        let mut row = vec![Value::Null; columns.len()];
        for (index, column) in columns.iter_mut().enumerate() {
            row[index] = match (&mut column.source, clash) {
                // No number is left out because of a key that does not have it.
                (Source::Count(_), Some((old, key))) if !keys[*key].columns.contains(&index) => old[index].clone(),
                _ if random.below(100) < u64::from(column.nulls) => Value::Null,
                _ => column.make(model, index, random, attempt),
            };
        }
        for draw in draws {
            let pool = draw.pool;
            // What has a value from elsewhere keeps it.
            let is_free = |column: &&usize| model.can_be_null(**column) && !draw.given.contains(column);
            let free: Vec<usize> = pool.columns.iter().filter(is_free).copied().collect();
            let can_be_empty = free.len() == pool.columns.len() - draw.given.len();
            let share = free.iter().map(|&column| columns[column].nulls).max().unwrap_or(0);
            let is_null = random.below(100) < u64::from(share);
            let found = draw.take(&row, random);
            if found.is_none() && !can_be_empty {
                return Err(NoRow(pool));
            }
            for (&column, value) in found.iter().flat_map(|&found| pool.columns.iter().zip(&pool.rows[found])) {
                if !(is_null && free.contains(&column)) {
                    row[column] = value.clone();
                }
            }
        }
        Ok(row)
    }
}

impl<'a> Draw<'a> {
    fn new(pool: &'a Pool, given: &HashSet<usize>) -> Self {
        let given: Vec<_> = pool.columns.iter().copied().filter(|column| given.contains(column)).collect();
        let mut fitting: HashMap<_, Vec<_>> = HashMap::new();
        if !given.is_empty() {
            for (index, values) in pool.rows.iter().enumerate() {
                let own = given.iter().filter_map(|column| pool.columns.iter().position(|own| own == column));
                fitting.entry(joined(own.map(|place| &values[place]))).or_default().push(index);
            }
        }
        let left = pool.is_once.then(|| (0..pool.rows.len()).collect());
        Self { pool, left, given, fitting }
    }

    fn take(&mut self, row: &[Value], random: &mut Random) -> Option<usize> {
        let any = |count: usize, random: &mut Random| (count > 0).then(|| random.below(count as u64) as usize);
        if !self.given.is_empty() {
            let fitting = self.fitting.get(&joined(self.given.iter().map(|&column| &row[column])))?;
            return any(fitting.len(), random).map(|place| fitting[place]);
        }
        match &mut self.left {
            Some(left) => any(left.len(), random).map(|place| left.swap_remove(place)),
            None => any(self.pool.rows.len(), random),
        }
    }
}

impl<'a> Column<'a> {
    fn new(generation: &'a Generation, index: usize) -> Result<Self> {
        let model = &*generation.model;
        let (info, family) = (&model.table.columns[index], &model.facts[index].family);
        let filling = &generation.fillings[index];
        let options = filling.options.trim();
        let wrong = |example: &str| DbError::query(format!("{} needs something like {example}", info.name));
        let range = || options.split_once("..").map(|(from, to)| (from.trim(), to.trim()));
        let source = match filling.kind {
            _ if !model.can_fill(index) => Source::Database,
            Kind::Default => Source::Database,
            Kind::Reference => Source::Reference,
            Kind::Fixed if options.is_empty() && !is_text(model.engine, &info.type_name) => {
                return Err(DbError::query(format!("{} needs a value", info.name)));
            }
            Kind::Fixed => Source::Fixed(Value::Text(filling.options.clone())),
            Kind::List => match read_list(options) {
                values if values.is_empty() => return Err(wrong("a, b, c")),
                values => Source::List(values),
            },
            Kind::Count => Source::Count(options.parse().map_err(|_| wrong("1"))?),
            Kind::Number => {
                let written = |text: &str| text.split_once('.').map_or(0, |(_, rest)| rest.len() as u32);
                let (from, to) = range().ok_or_else(|| wrong("1..100"))?;
                let scale = match family {
                    Family::Decimal(None) | Family::Float | Family::Double => {
                        written(from).max(written(to)).clamp(2, 9)
                    }
                    family => scale_of(family),
                };
                let read = |text| scaled(text, scale).ok_or_else(|| wrong("1..100"));
                let (from, to) = (read(from)?, read(to)?);
                if from > to {
                    return Err(wrong("1..100"));
                }
                Source::Number { from, to, scale, is_word: !family.is_number() }
            }
            Kind::Date => {
                let example = "2026-01-01..2026-12-31";
                let days = range().and_then(|(from, to)| Some((read_day(from)?, read_day(to)?)));
                match days.filter(|(from, to)| from <= to) {
                    Some((from, to)) => Source::Day { from, to },
                    None => return Err(wrong(example)),
                }
            }
            kind => Source::Word(kind),
        };
        // Other letters get lost there, unless the database keeps its texts as UTF-8.
        let is_narrow = model.engine == Engine::SqlServer && !info.type_name.to_ascii_lowercase().starts_with('n');
        Ok(Self {
            source,
            nulls: if model.can_be_null(index) { filling.nulls } else { 0 },
            most: most_letters(model.engine, family, &info.type_name),
            family,
            words: if generation.language == Language::Korean && !is_narrow { &KOREAN } else { &ENGLISH },
        })
    }

    fn make(&mut self, model: &Model, index: usize, random: &mut Random, attempt: usize) -> Value {
        let type_name = &model.table.columns[index].type_name;
        match &mut self.source {
            Source::Database | Source::Reference => Value::Null,
            Source::Fixed(value) => value.clone(),
            Source::List(values) => Value::Text(values[random.below(values.len() as u64) as usize].clone()),
            Source::Count(next) => {
                *next += 1;
                Value::Number((*next - 1).to_string())
            }
            Source::Number { from, to, scale, is_word } => {
                let count = u64::try_from(*to - *from + 1).unwrap_or(u64::MAX);
                let number = unscaled(*from + i128::from(random.below(count)), *scale);
                if *is_word { Value::Text(number) } else { Value::Number(number) }
            }
            Source::Day { from, to } => {
                let day = day_text(*from + random.below((*to - *from + 1) as u64) as i64);
                if matches!(self.family, Family::Date) {
                    return Value::Text(day);
                }
                // At night, clocks are changed, and then an hour can be missing.
                let time = format!("{day} {}", time(random));
                Value::Text(if model.engine == Engine::SqlServer {
                    mssql_time(&time, is_datetime(type_name))
                } else {
                    time
                })
            }
            // A bit takes no words, and the others know no other numbers.
            Source::Word(Kind::Boolean) if model.engine.is_postgres_like() => {
                Value::Text(["false", "true"][random.below(2) as usize].to_owned())
            }
            Source::Word(Kind::Boolean) => Value::Number(random.below(2).to_string()),
            Source::Word(Kind::Binary) => {
                let length = most_bytes(type_name);
                Value::Bytes((0..length).map(|_| random.below(256) as u8).collect())
            }
            Source::Word(kind) => Value::Text(word(*kind, self.words, self.most, random, attempt)),
        }
    }
}

/// Few bytes are enough to be different.
fn most_bytes(type_name: &str) -> usize {
    let length = type_name.split_once('(').and_then(|(_, rest)| rest.split_once(')')?.0.parse().ok());
    length.unwrap_or(16).min(16)
}

fn time(random: &mut Random) -> String {
    format!("{:02}:{:02}:{:02}", 7 + random.below(16), random.below(60), random.below(60))
}

fn word(kind: Kind, words: &Words, most: Option<usize>, random: &mut Random, attempt: usize) -> String {
    let is_crowded = attempt >= TRIES_WITHOUT_NUMBER;
    let number = |random: &mut Random| match is_crowded {
        true => (random.below(10_u64.pow((attempt.min(9)) as u32)) + 1).to_string(),
        false => String::new(),
    };
    let ascii = |random: &mut Random, words: &str| random.one_of(words).to_lowercase().replace(' ', "");
    let text = match kind {
        Kind::Time => return time(random),
        Kind::Uuid => return uuid(random),
        Kind::Json => {
            let color = ["red", "green", "blue"][random.below(3) as usize];
            return format!("{{\"color\": \"{color}\", \"size\": {}}}", 1 + random.below(50));
        }
        Kind::Email => {
            let (first, last) = (ascii(random, ENGLISH.first_names), ascii(random, ENGLISH.last_names));
            let number = if attempt > 0 {
                (random.below(10_u64.pow(attempt.min(9) as u32 + 1))).to_string()
            } else {
                String::new()
            };
            // Nobody has an address there.
            let (name, host) =
                (fitted(&format!("{first}.{last}"), &number, most.map(|most| most.saturating_sub(12))), "@example.com");
            return fitted(&format!("{name}{host}"), "", most);
        }
        Kind::Username => format!("{}{}", ascii(random, ENGLISH.first_names), 10 + random.below(90)),
        Kind::Phone => return fitted(&(words.phone)(random, attempt > 20), "", most),
        Kind::Postcode => return fitted(&format!("{:05}", 1000 + random.below(98_000)), "", most),
        Kind::Code => {
            let letters: String = (0..2).map(|_| char::from(b'A' + random.below(26) as u8)).collect();
            format!("{letters}-{:04}", random.below(10_000))
        }
        Kind::Url => {
            let (one, two) = (ascii(random, ENGLISH.qualities), ascii(random, ENGLISH.things));
            format!("https://example.com/{one}-{two}")
        }
        Kind::FullName => (words.name)(random.one_of(words.first_names), random.one_of(words.last_names)),
        Kind::FirstName => random.one_of(words.first_names).to_owned(),
        Kind::LastName => random.one_of(words.last_names).to_owned(),
        Kind::Company => format!("{}{}", random.one_of(words.companies), random.one_of(words.branches)),
        Kind::Country => random.one_of(words.countries).to_owned(),
        Kind::City => random.one_of(words.cities).to_owned(),
        Kind::Address => {
            (words.address)(random.one_of(words.cities), random.one_of(words.streets), 1 + random.below(300))
        }
        Kind::Sentence => random.one_of(words.sentences).to_owned(),
        _ => format!("{} {}", random.one_of(words.qualities), random.one_of(words.things)),
    };
    let number = number(random);
    let number = if number.is_empty() || kind == Kind::Username { number } else { format!(" {number}") };
    let number = if matches!(kind, Kind::Url | Kind::Code) { number.replace(' ', "-") } else { number };
    fitted(&text, &number, most)
}

/// Cuts a text, so that it fits together with the number behind it.
fn fitted(text: &str, number: &str, most: Option<usize>) -> String {
    let Some(most) = most else { return format!("{text}{number}") };
    let number: String = number.chars().take(most).collect();
    let text: String = text.chars().take(most - number.chars().count()).collect();
    format!("{}{number}", if number.is_empty() { text.trim_end() } else { &text })
}

/// Of version 4, which consists of random digits.
fn uuid(random: &mut Random) -> String {
    let (high, low) = (random.next(), random.next());
    let (high, low) = ((high & !0xF000) | 0x4000, (low & !(0b11 << 62)) | (0b10 << 62));
    let digits = format!("{high:016x}{low:016x}");
    format!("{}-{}-{}-{}-{}", &digits[..8], &digits[8..12], &digits[12..16], &digits[16..20], &digits[20..])
}

/// The same for rows with the same key. Most databases allow any number of rows without one.
fn key_name(engine: Engine, columns: &[usize], row: &[Value]) -> Option<String> {
    let is_free = engine != Engine::SqlServer && columns.iter().any(|&column| row[column] == Value::Null);
    // Upper and lower case can be the same.
    (!is_free).then(|| joined(columns.iter().map(|&column| &row[column])).to_lowercase())
}

fn joined<'a>(values: impl Iterator<Item = &'a Value>) -> String {
    values.map(|value| value.display().unwrap_or_default()).collect::<Vec<_>>().join("\u{1f}")
}
