//! The values of DuckDB as it writes them itself, so that it can read them again.
//!
//! They come as columns of Arrow, and those have fewer types than DuckDB. So its own type always goes along.

use duckdb::{
    arrow::{
        array::{Array, ArrowPrimitiveType, AsArray, PrimitiveArray},
        datatypes::{
            ArrowDictionaryKeyType, ArrowNativeType, DataType, Date32Type, Decimal128Type, Float32Type, Float64Type,
            Int8Type, Int16Type, Int32Type, Int64Type, IntervalMonthDayNanoType, Time64MicrosecondType,
            Time64NanosecondType, TimeUnit, TimestampMicrosecondType, TimestampMillisecondType,
            TimestampNanosecondType, TimestampSecondType, UInt8Type, UInt16Type, UInt32Type, UInt64Type,
        },
    },
    core::{LogicalTypeHandle, LogicalTypeId},
};
use jiff::tz::TimeZone;

use crate::Value;

/// A type with all that it is made of.
pub struct Type {
    id: LogicalTypeId,
    alias: Option<String>,
    /// How many digits a `DECIMAL` has, and how many of them after the point.
    digits: (u8, u8),
    /// What is in a list, a record, a map or a union, with its name if it has one.
    inner: Vec<(String, Type)>,
}

impl Type {
    pub fn new(handle: &LogicalTypeHandle) -> Self {
        let id = handle.id();
        let digits = match id {
            LogicalTypeId::Decimal => (handle.decimal_width(), handle.decimal_scale()),
            _ => (0, 0),
        };
        let has_names = matches!(id, LogicalTypeId::Struct | LogicalTypeId::Union);
        let inner = match id {
            LogicalTypeId::List
            | LogicalTypeId::Array
            | LogicalTypeId::Struct
            | LogicalTypeId::Map
            | LogicalTypeId::Union => (0..handle.num_children())
                .map(|index| {
                    let name = if has_names { handle.child_name(index) } else { String::new() };
                    (name, Self::new(&handle.child(index)))
                })
                .collect(),
            _ => Vec::new(),
        };
        Self { id, alias: handle.get_alias().filter(|alias| !alias.is_empty()), digits, inner }
    }

    pub fn has(&self, id: LogicalTypeId) -> bool {
        self.id == id || self.inner.iter().any(|(_, inner)| inner.has(id))
    }

    /// As DuckDB writes it, but the labels of an `ENUM` and the length of an array are left out.
    pub fn name(&self) -> String {
        use LogicalTypeId::*;
        if let Some(alias) = &self.alias {
            return alias.clone();
        }
        let first = || self.inner.first().map(|(_, inner)| inner.name()).unwrap_or_default();
        let named = |(name, inner): &(String, Type)| format!("{} {}", super::quoted(name), inner.name());
        let list = |of: &dyn Fn(&(String, Type)) -> String| self.inner.iter().map(of).collect::<Vec<_>>().join(", ");
        match self.id {
            Decimal => format!("DECIMAL({},{})", self.digits.0, self.digits.1),
            List | Array => format!("{}[]", first()),
            Struct if self.inner.iter().all(|(name, _)| name.is_empty()) => {
                format!("TUPLE({})", list(&|(_, inner)| inner.name()))
            }
            Struct => format!("STRUCT({})", list(&named)),
            Union => format!("UNION({})", list(&named)),
            Map => format!("MAP({})", list(&|(_, inner)| inner.name())),
            TimestampTZ => "TIMESTAMP WITH TIME ZONE".into(),
            TimeTZ => "TIME WITH TIME ZONE".into(),
            TimestampS => "TIMESTAMP_S".into(),
            TimestampMs => "TIMESTAMP_MS".into(),
            TimestampNs => "TIMESTAMP_NS".into(),
            TimeNs => "TIME_NS".into(),
            // The driver does not know this one yet.
            Unsupported => "TIMESTAMPTZ_NS".into(),
            SqlNull => String::new(),
            id => format!("{id:?}").to_uppercase(),
        }
    }

    pub fn value(&self, array: &dyn Array, row: usize) -> Value {
        use LogicalTypeId::*;
        if self.id == Blob && !array.is_null(row) {
            return Value::Bytes(bytes(array, row).to_vec());
        }
        let Some(text) = self.text(array, row) else { return Value::Null };
        match self.id {
            Tinyint | Smallint | Integer | Bigint | Hugeint | UTinyint | USmallint | UInteger | UBigint | UHugeint
            | Bignum | Float | Double | Decimal => Value::Number(text),
            _ => Value::Text(text),
        }
    }

    /// The same as `CAST(… AS VARCHAR)`.
    fn text(&self, array: &dyn Array, row: usize) -> Option<String> {
        use LogicalTypeId::*;
        if array.is_null(row) || self.id == SqlNull {
            return None;
        }
        Some(match self.id {
            Boolean => match array.data_type() {
                DataType::Boolean => array.as_boolean().value(row),
                _ => whole_number(array, row) != Some(0),
            }
            .to_string(),
            Float => float(format!("{:e}", array.as_primitive::<Float32Type>().value(row))),
            Double => float(format!("{:e}", array.as_primitive::<Float64Type>().value(row))),
            Decimal => decimal(array.as_primitive::<Decimal128Type>().value(row), self.digits.1),
            Hugeint => match array.data_type() {
                DataType::FixedSizeBinary(_) => i128::from_le_bytes(fixed(array, row)).to_string(),
                _ => array.as_primitive::<Decimal128Type>().value(row).to_string(),
            },
            UHugeint => match array.data_type() {
                DataType::FixedSizeBinary(_) => u128::from_le_bytes(fixed(array, row)).to_string(),
                _ => (array.as_primitive::<Decimal128Type>().value(row) as u128).to_string(),
            },
            UBigint => array.as_primitive::<UInt64Type>().value(row).to_string(),
            Bignum => big_number(bytes(array, row)),
            Uuid => match array.data_type() {
                DataType::FixedSizeBinary(_) => uuid::Uuid::from_bytes(fixed(array, row)).to_string(),
                _ => string(array, row).to_owned(),
            },
            Blob => blob(bytes(array, row)),
            Bit => bits(bytes(array, row)),
            Enum => label(array, row)?,
            Date => date(array.as_primitive::<Date32Type>().value(row)),
            Time => time(whole::<Time64MicrosecondType>(array, row) * 1000),
            TimeNs => time(whole::<Time64NanosecondType>(array, row)),
            TimeTZ => match array.data_type() {
                DataType::FixedSizeBinary(_) => time_with_zone(u64::from_le_bytes(fixed(array, row))),
                _ => time(whole::<Time64MicrosecondType>(array, row) * 1000),
            },
            Timestamp | TimestampS | TimestampMs | TimestampNs | TimestampTZ => moment(array, row),
            Unsupported if matches!(array.data_type(), DataType::Timestamp(..)) => moment(array, row),
            Interval => {
                let interval = array.as_primitive::<IntervalMonthDayNanoType>().value(row);
                duration(interval.months, interval.days, interval.nanoseconds / 1000)
            }
            List | Array => {
                let (_, inner) = self.inner.first()?;
                let items = match array.data_type() {
                    DataType::FixedSizeList(..) => array.as_fixed_size_list().value(row),
                    DataType::LargeList(_) => array.as_list::<i64>().value(row),
                    _ => array.as_list::<i32>().value(row),
                };
                let items: Vec<String> = (0..items.len()).map(|index| inner.inside(&items, index)).collect();
                format!("[{}]", items.join(", "))
            }
            Struct => {
                let record = array.as_struct();
                let is_tuple = self.inner.iter().all(|(name, _)| name.is_empty());
                let part =
                    |((name, inner), column): (&(String, Type), &std::sync::Arc<dyn duckdb::arrow::array::Array>)| {
                        let value = inner.inside(column, row);
                        if is_tuple { value } else { format!("{}: {value}", in_quotes(name)) }
                    };
                let parts: Vec<String> = self.inner.iter().zip(record.columns()).map(part).collect();
                if is_tuple { format!("({})", parts.join(", ")) } else { format!("{{{}}}", parts.join(", ")) }
            }
            Map => {
                let entries = array.as_map().value(row);
                let ((_, key), (_, value)) = (self.inner.first()?, self.inner.get(1)?);
                let pair = |index| {
                    let (keys, values) = (entries.column(0), entries.column(1));
                    format!("{}={}", key.inside(keys, index), value.inside(values, index))
                };
                format!("{{{}}}", (0..entries.len()).map(pair).collect::<Vec<_>>().join(", "))
            }
            Union => {
                let union = array.as_union();
                let (_, inner) = self.inner.get(usize::try_from(union.type_id(row)).ok()?)?;
                return inner.text(&union.value(row), 0);
            }
            _ => match whole_number(array, row) {
                Some(number) => number.to_string(),
                None => string(array, row).to_owned(),
            },
        })
    }

    /// The text inside of a list or a record. There it needs quotes if it could be read as something else.
    fn inside(&self, array: &dyn Array, row: usize) -> String {
        let Some(text) = self.text(array, row) else { return "NULL".into() };
        let is_clear = !self.inner.is_empty() || self.alias.as_deref() == Some("JSON");
        let is_special =
            |letter: char| matches!(letter, '"' | '\'' | '(' | ')' | ',' | ':' | '=' | '[' | '\\' | ']' | '{' | '}');
        let needs_quotes = text.is_empty()
            || text.eq_ignore_ascii_case("null")
            || text.starts_with(|letter: char| letter.is_ascii_whitespace())
            || text.ends_with(|letter: char| letter.is_ascii_whitespace())
            || text.contains(is_special);
        if !is_clear && needs_quotes { in_quotes(&text) } else { text }
    }
}

fn in_quotes(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

// ============================================================================
// What is in the arrays
// ============================================================================

/// `None` if these are no whole numbers.
pub fn whole_number(array: &dyn Array, row: usize) -> Option<i64> {
    Some(match array.data_type() {
        DataType::Int8 => array.as_primitive::<Int8Type>().value(row).into(),
        DataType::Int16 => array.as_primitive::<Int16Type>().value(row).into(),
        DataType::Int32 => array.as_primitive::<Int32Type>().value(row).into(),
        DataType::Int64 => array.as_primitive::<Int64Type>().value(row),
        DataType::UInt8 => array.as_primitive::<UInt8Type>().value(row).into(),
        DataType::UInt16 => array.as_primitive::<UInt16Type>().value(row).into(),
        DataType::UInt32 => array.as_primitive::<UInt32Type>().value(row).into(),
        _ => return None,
    })
}

/// The number behind a time.
fn whole<T: ArrowPrimitiveType<Native = i64>>(array: &dyn Array, row: usize) -> i64 {
    array.as_any().downcast_ref::<PrimitiveArray<T>>().map_or(0, |array| array.value(row))
}

fn string(array: &dyn Array, row: usize) -> &str {
    match array.data_type() {
        DataType::Utf8 => array.as_string::<i32>().value(row),
        DataType::LargeUtf8 => array.as_string::<i64>().value(row),
        DataType::Utf8View => array.as_string_view().value(row),
        _ => "",
    }
}

fn bytes(array: &dyn Array, row: usize) -> &[u8] {
    match array.data_type() {
        DataType::Binary => array.as_binary::<i32>().value(row),
        DataType::LargeBinary => array.as_binary::<i64>().value(row),
        DataType::BinaryView => array.as_binary_view().value(row),
        DataType::FixedSizeBinary(_) => array.as_fixed_size_binary().value(row),
        _ => &[],
    }
}

fn fixed<const SIZE: usize>(array: &dyn Array, row: usize) -> [u8; SIZE] {
    bytes(array, row).try_into().unwrap_or([0; SIZE])
}

/// The label of an `ENUM`. The column has the position of each, and the labels only once.
fn label(array: &dyn Array, row: usize) -> Option<String> {
    fn of<K: ArrowDictionaryKeyType>(array: &dyn Array, row: usize) -> Option<String> {
        let labels = array.as_dictionary::<K>();
        Some(string(labels.values(), labels.keys().value(row).as_usize()).to_owned())
    }
    match array.data_type() {
        DataType::Dictionary(key, _) => match **key {
            DataType::UInt8 => of::<UInt8Type>(array, row),
            DataType::UInt16 => of::<UInt16Type>(array, row),
            _ => of::<UInt32Type>(array, row),
        },
        _ => Some(string(array, row).to_owned()),
    }
}

// ============================================================================
// Numbers and bytes
// ============================================================================

/// From `1.5e-7`, which has all digits that count.
fn float(scientific: String) -> String {
    let Some((digits, exponent)) = scientific.split_once('e') else {
        return match scientific.as_str() {
            "NaN" => "nan".into(),
            other => other.to_lowercase(),
        };
    };
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if !(-4..16).contains(&exponent) {
        let sign = if exponent < 0 { '-' } else { '+' };
        return format!("{digits}e{sign}{:02}", exponent.abs());
    }
    let (sign, digits) = digits.strip_prefix('-').map_or(("", digits), |digits| ("-", digits));
    let digits = digits.replace('.', "");
    if exponent < 0 {
        return format!("{sign}0.{}{digits}", "0".repeat((-exponent - 1) as usize));
    }
    let whole = exponent as usize + 1;
    match digits.len() > whole {
        true => format!("{sign}{}.{}", &digits[..whole], &digits[whole..]),
        false => format!("{sign}{digits:0<whole$}.0"),
    }
}

fn decimal(number: i128, scale: u8) -> String {
    let scale = usize::from(scale);
    let sign = if number < 0 { "-" } else { "" };
    let digits = format!("{:0>1$}", number.unsigned_abs(), scale + 1);
    let (whole, rest) = digits.split_at(digits.len() - scale);
    if rest.is_empty() { format!("{sign}{whole}") } else { format!("{sign}{whole}.{rest}") }
}

/// Three bytes with the sign and the length, and then the number. A negative one has all its bits turned around.
fn big_number(bytes: &[u8]) -> String {
    let Some((head, number)) = bytes.split_at_checked(3) else { return String::new() };
    let is_negative = head[0] & 0x80 == 0;
    // Groups of nine digits, the last one first.
    let mut groups: Vec<u32> = vec![0];
    for byte in number {
        let mut carry = u64::from(if is_negative { !byte } else { *byte });
        for group in &mut groups {
            carry += u64::from(*group) << 8;
            *group = (carry % 1_000_000_000) as u32;
            carry /= 1_000_000_000;
        }
        if carry > 0 {
            groups.push(carry as u32);
        }
    }
    let mut text = if is_negative { "-".to_owned() } else { String::new() };
    for (index, group) in groups.iter().rev().enumerate() {
        text += &if index == 0 { group.to_string() } else { format!("{group:09}") };
    }
    text
}

fn blob(bytes: &[u8]) -> String {
    let letter = |byte: &u8| match byte {
        b'\\' | b'\'' | b'"' => format!("\\x{byte:02X}"),
        32..=126 => char::from(*byte).to_string(),
        _ => format!("\\x{byte:02X}"),
    };
    bytes.iter().map(letter).collect()
}

/// The first byte tells how many bits of the second one do not count.
fn bits(bytes: &[u8]) -> String {
    let Some((unused, bytes)) = bytes.split_first() else { return String::new() };
    bytes
        .iter()
        .map(|byte| format!("{byte:08b}"))
        .collect::<String>()
        .split_off(usize::from(*unused).min(8 * bytes.len()))
}

// ============================================================================
// Times
// ============================================================================

const SECOND: i64 = 1_000_000_000;
const DAY: i64 = 86_400;

/// The day with this number since 1970. DuckDB knows far more years than a calendar needs, so this is done by hand,
/// in spans of 400 years, after which everything repeats.
fn day(number: i64) -> (String, bool) {
    // From March on, so that the day of a leap year comes last.
    let days = number + 719_468;
    let (era, day) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    let is_before = year <= 0;
    let year = if is_before { 1 - year } else { year };
    (format!("{year:04}-{month:02}-{day:02}"), is_before)
}

fn date(number: i32) -> String {
    match number {
        i32::MAX => "infinity".into(),
        n if n == -i32::MAX => "-infinity".into(),
        _ => match day(number.into()) {
            (day, true) => format!("{day} (BC)"),
            (day, false) => day,
        },
    }
}

/// `nanos` since midnight.
fn time(nanos: i64) -> String {
    let (seconds, rest) = (nanos / SECOND, nanos % SECOND);
    let time = format!("{:02}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60);
    if rest == 0 { time } else { format!("{time}.{rest:09}").trim_end_matches('0').to_owned() }
}

/// As in `+09`, `+05:30` and `+08:27:52`.
fn difference(seconds: i64) -> String {
    let (sign, seconds) = (if seconds < 0 { '-' } else { '+' }, seconds.abs());
    let mut text = format!("{sign}{:02}", seconds / 3600);
    if seconds % 3600 != 0 {
        text += &format!(":{:02}", seconds / 60 % 60);
    }
    if seconds % 60 != 0 {
        text += &format!(":{:02}", seconds % 60);
    }
    text
}

/// The microseconds, and then how far the zone is from the one in the very east.
fn time_with_zone(bits: u64) -> String {
    const MOST_EAST: i64 = 16 * 3600 - 1;
    let (micros, zone) = ((bits >> 24) as i64, (bits & 0xFF_FFFF) as i64);
    time(micros * 1000) + &difference(MOST_EAST - zone)
}

fn moment(array: &dyn Array, row: usize) -> String {
    let DataType::Timestamp(unit, zone) = array.data_type() else { return String::new() };
    let (number, per_second) = match unit {
        TimeUnit::Second => (whole::<TimestampSecondType>(array, row), 1),
        TimeUnit::Millisecond => (whole::<TimestampMillisecondType>(array, row), 1_000),
        TimeUnit::Microsecond => (whole::<TimestampMicrosecondType>(array, row), 1_000_000),
        TimeUnit::Nanosecond => (whole::<TimestampNanosecondType>(array, row), SECOND),
    };
    match number {
        i64::MAX => return "infinity".into(),
        n if n == -i64::MAX => return "-infinity".into(),
        _ => {}
    }
    let (mut seconds, rest) = (number.div_euclid(per_second), number.rem_euclid(per_second));
    let mut zone_text = String::new();
    if let Some(zone) = zone {
        let offset = offset_at(zone, seconds);
        seconds += offset;
        zone_text = difference(offset);
    }
    let (day, is_before) = day(seconds.div_euclid(DAY));
    let time = time(seconds.rem_euclid(DAY) * SECOND + rest * (SECOND / per_second));
    format!("{day} {time}{}{zone_text}", if is_before { " (BC)" } else { "" })
}

/// How many seconds the clocks there are before those of Greenwich.
fn offset_at(zone: &str, seconds: i64) -> i64 {
    thread_local! {
        /// The last zone. All values of a column have the same.
        static LAST: std::cell::RefCell<Option<(String, TimeZone)>> = const { std::cell::RefCell::new(None) };
    }
    LAST.with_borrow_mut(|last| {
        if last.as_ref().is_none_or(|(name, _)| name != zone) {
            *last = Some((zone.to_owned(), TimeZone::get(zone).unwrap_or(TimeZone::UTC)));
        }
        let (_, known) = last.as_ref().expect("it was just set");
        let (least, most) = (jiff::Timestamp::MIN.as_second(), jiff::Timestamp::MAX.as_second());
        let at = jiff::Timestamp::from_second(seconds.clamp(least, most)).unwrap_or_default();
        known.to_offset(at).seconds().into()
    })
}

fn duration(months: i32, days: i32, micros: i64) -> String {
    let (years, months) = (months / 12, months % 12);
    let counted = |count: i32, unit: &str| {
        (count != 0).then(|| format!("{count} {unit}{}", if count.abs() == 1 { "" } else { "s" }))
    };
    let mut parts: Vec<String> =
        [counted(years, "year"), counted(months, "month"), counted(days, "day")].into_iter().flatten().collect();
    if micros != 0 || parts.is_empty() {
        let (sign, micros) = (if micros < 0 { "-" } else { "" }, micros.unsigned_abs());
        let (seconds, rest) = (micros / 1_000_000, micros % 1_000_000);
        let mut text = format!("{sign}{:02}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60);
        if rest != 0 {
            text = format!("{text}.{rest:06}").trim_end_matches('0').to_owned();
        }
        parts.push(text);
    }
    parts.join(" ")
}
