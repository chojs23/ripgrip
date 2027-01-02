//! Values of Oracle as the app shows them.

use oracledb::{
    DbObject, DbObjectType, DbType, Error, ErrorKind, FromDbValue, JsonValue, Lob, Metadata, NestedTable,
    OracleIntervalDS, OracleIntervalYM, OracleNumber, OracleTimestamp, Row, Varray, Vector, VectorData,
};

use crate::{Engine, Value, ValueKind, complete::identifier, edit, value::hex};

/// How the server writes a column that the driver cannot read, or not as it is. `None` for the others.
///
/// The driver loses the zone of a time and the order of the fields in JSON, and it does not know XML.
pub fn as_text(own: &DbType, name: &str) -> Option<String> {
    const TIME: &str = "YYYY-MM-DD HH24:MI:SS.FF";
    match own.name() {
        "DB_TYPE_XMLTYPE" => Some(format!("XMLSERIALIZE(CONTENT {name} AS CLOB NO INDENT)")),
        "DB_TYPE_JSON" => Some(format!("JSON_SERIALIZE({name} RETURNING CLOB)")),
        // In autumn, an hour comes twice. Without the name of summer time, the server takes the other one.
        "DB_TYPE_TIMESTAMP_TZ" => Some(format!(
            "TO_CHAR({name}, '{TIME} TZR')
                || CASE WHEN FROM_TZ(CAST({name} AS TIMESTAMP(9)), TO_CHAR({name}, 'TZR')) <> {name}
                        THEN TO_CHAR({name}, ' TZD') END"
        )),
        // It is in the zone of the session.
        "DB_TYPE_TIMESTAMP_LTZ" => Some(format!("TO_CHAR(CAST({name} AS TIMESTAMP WITH TIME ZONE), '{TIME} TZH:TZM')")),
        _ => None,
    }
}

/// A single value of these can be huge, so only a few rows come at once.
pub fn is_large(own: &DbType) -> bool {
    matches!(
        own.name(),
        "DB_TYPE_BLOB"
            | "DB_TYPE_CLOB"
            | "DB_TYPE_NCLOB"
            | "DB_TYPE_LONG"
            | "DB_TYPE_LONG_NVARCHAR"
            | "DB_TYPE_LONG_RAW"
            | "DB_TYPE_JSON"
            | "DB_TYPE_XMLTYPE"
    )
}

pub fn type_name(metadata: &Metadata) -> String {
    match metadata.db_object_type() {
        Some(own) => own.name().to_owned(),
        None => metadata.data_type(),
    }
}

/// `type_name` is as in [`type_name`], or as in the structure of a table.
pub(crate) fn value_kind(type_name: &str) -> ValueKind {
    let capitals = type_name.to_ascii_uppercase();
    match capitals.split(['(', ' ']).next().unwrap_or_default() {
        "NUMBER" | "FLOAT" | "BINARY_FLOAT" | "BINARY_DOUBLE" | "BINARY_INTEGER" => ValueKind::Number,
        "LONG" if capitals == "LONG RAW" => ValueKind::Binary,
        "CHAR" | "NCHAR" | "VARCHAR2" | "NVARCHAR2" | "CLOB" | "NCLOB" | "LONG" => ValueKind::Text,
        "RAW" | "BLOB" => ValueKind::Binary,
        "BOOLEAN" => ValueKind::Bool,
        "JSON" => ValueKind::Json,
        "DATE" | "TIMESTAMP" | "INTERVAL" => ValueKind::DateTime,
        _ => ValueKind::Other,
    }
}

/// Where a value can come from: a row, or an object or a list in one of its columns.
trait Holder {
    fn read<'a, T: FromDbValue<'a>>(&'a self, index: usize) -> Result<Option<T>, Error>;
}

impl Holder for Row {
    fn read<'a, T: FromDbValue<'a>>(&'a self, index: usize) -> Result<Option<T>, Error> {
        self.get(index)
    }
}

impl Holder for DbObject {
    fn read<'a, T: FromDbValue<'a>>(&'a self, index: usize) -> Result<Option<T>, Error> {
        self.get(self.db_object_type().attributes()[index].name())
    }
}

impl Holder for NestedTable {
    fn read<'a, T: FromDbValue<'a>>(&'a self, index: usize) -> Result<Option<T>, Error> {
        self.get(index)
    }
}

impl Holder for Varray {
    fn read<'a, T: FromDbValue<'a>>(&'a self, index: usize) -> Result<Option<T>, Error> {
        self.get(index)
    }
}

/// Objects and lists can only be moved out of a row.
pub fn value(row: &mut Row, index: usize, metadata: &Metadata) -> Result<Value, Error> {
    let sql = match metadata.db_object_type() {
        None => return plain(row, index, metadata.db_type()),
        Some(own) if own.is_object() => row.take::<Option<DbObject>>(index)?.map(object).transpose()?,
        Some(own) if own.is_varray() => row.take::<Option<Varray>>(index)?.map(varray).transpose()?,
        Some(_) => row.take::<Option<NestedTable>>(index)?.map(nested_table).transpose()?,
    };
    Ok(sql.map_or(Value::Null, Value::Text))
}

fn plain(holder: &impl Holder, index: usize, own: &DbType) -> Result<Value, Error> {
    let text = |text: Option<String>| text.map_or(Value::Null, Value::Text);
    Ok(match own.name() {
        "DB_TYPE_NUMBER" | "DB_TYPE_BINARY_INTEGER" => {
            holder.read::<OracleNumber>(index)?.map_or(Value::Null, |number| Value::Number(number.to_string()))
        }
        "DB_TYPE_BINARY_FLOAT" => holder.read::<f32>(index)?.map_or(Value::Null, |number| float(number, number.into())),
        "DB_TYPE_BINARY_DOUBLE" => holder.read::<f64>(index)?.map_or(Value::Null, |number| float(number, number)),
        "DB_TYPE_BOOLEAN" => text(holder.read::<bool>(index)?.map(|is_true| is_true.to_string())),
        "DB_TYPE_DATE" | "DB_TYPE_TIMESTAMP" | "DB_TYPE_TIMESTAMP_TZ" | "DB_TYPE_TIMESTAMP_LTZ" => {
            text(holder.read::<OracleTimestamp>(index)?.map(time))
        }
        "DB_TYPE_INTERVAL_DS" => text(holder.read::<OracleIntervalDS>(index)?.map(interval)),
        "DB_TYPE_INTERVAL_YM" => text(holder.read::<OracleIntervalYM>(index)?.map(months)),
        "DB_TYPE_RAW" | "DB_TYPE_LONG_RAW" | "DB_TYPE_BLOB" => {
            holder.read::<Vec<u8>>(index)?.map_or(Value::Null, Value::Bytes)
        }
        "DB_TYPE_JSON" => text(holder.read::<JsonValue>(index)?.map(|json| written_json(&json))),
        "DB_TYPE_VECTOR" => text(holder.read::<Vector>(index)?.map(|own| vector(&own))),
        // The names of its directory and of its file are in a form that only the server reads.
        "DB_TYPE_BFILE" => text(holder.read::<Lob>(index)?.map(|_| "BFILE".into())),
        "DB_TYPE_CURSOR" => Value::Text("CURSOR".into()),
        _ => text(holder.read::<String>(index)?),
    })
}

/// `exact` tells whether it is a number at all. The other one has its own shortest text.
fn float(number: impl std::fmt::Display + std::fmt::LowerExp, exact: f64) -> Value {
    Value::Number(match exact {
        _ if exact != 0. && exact.is_finite() && !(1e-7..1e21).contains(&exact.abs()) => format!("{number:e}"),
        _ if exact.is_nan() => "NaN".into(),
        f64::INFINITY => "Infinity".into(),
        f64::NEG_INFINITY => "-Infinity".into(),
        _ => number.to_string(),
    })
}

fn time(own: OracleTimestamp) -> String {
    let sign = if own.year() < 0 { "-" } else { "" };
    let (year, zone) = (own.year().unsigned_abs(), if own.is_utc() { " +00:00" } else { "" });
    let (month, day, hour, minute, second) = (own.month(), own.day(), own.hour(), own.minute(), own.second());
    let fraction = fraction(own.nanoseconds());
    format!("{sign}{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}{fraction}{zone}")
}

fn fraction(nanoseconds: u32) -> String {
    match nanoseconds {
        0 => String::new(),
        _ => format!(".{nanoseconds:09}").trim_end_matches('0').to_owned(),
    }
}

/// The server writes all digits of the fraction that the column has, as in `10:00:00.500000 +09:00`.
pub fn without_zeros(text: &str) -> String {
    let Some((start, rest)) = text.split_once('.') else { return text.to_owned() };
    let digits = rest.find(|letter: char| !letter.is_ascii_digit()).unwrap_or(rest.len());
    let (fraction, zone) = rest.split_at(digits);
    match fraction.trim_end_matches('0') {
        "" => format!("{start}{zone}"),
        fraction => format!("{start}.{fraction}{zone}"),
    }
}

/// `1 02:03:04.5`, as in the SQL of Oracle.
fn interval(own: OracleIntervalDS) -> String {
    let is_negative = [own.days(), own.hours().into(), own.minutes().into(), own.seconds().into(), own.nanoseconds()]
        .iter()
        .any(|part| *part < 0);
    format!(
        "{}{} {:02}:{:02}:{:02}{}",
        if is_negative { "-" } else { "" },
        own.days().unsigned_abs(),
        own.hours().unsigned_abs(),
        own.minutes().unsigned_abs(),
        own.seconds().unsigned_abs(),
        fraction(own.nanoseconds().unsigned_abs())
    )
}

fn months(own: OracleIntervalYM) -> String {
    let sign = if own.years() < 0 || own.months() < 0 { "-" } else { "" };
    format!("{sign}{}-{:02}", own.years().unsigned_abs(), own.months().unsigned_abs())
}

fn vector(own: &Vector) -> String {
    fn list<T: ToString>(numbers: &[T]) -> String {
        format!("[{}]", numbers.iter().map(T::to_string).collect::<Vec<_>>().join(","))
    }
    let data = |own: &VectorData| match own {
        VectorData::Float32(numbers) => list(numbers),
        VectorData::Float64(numbers) => list(numbers),
        VectorData::Int8(numbers) => list(numbers),
        VectorData::Binary(numbers) => list(numbers),
    };
    match own {
        Vector::Dense(own) => data(own),
        // As the server writes it: how many there are, the places of those that are not zero, and these.
        Vector::Sparse(own) => format!("[{},{},{}]", own.num_dimensions(), list(own.indices()), data(own.values())),
    }
}

fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// For a value inside of an object. All others come as the server writes them.
fn written_json(own: &JsonValue) -> String {
    let list = |own: &[JsonValue]| own.iter().map(written_json).collect::<Vec<_>>().join(",");
    match own {
        JsonValue::Null => "null".into(),
        JsonValue::Boolean(is_true) => is_true.to_string(),
        JsonValue::Number(number) => number.to_string(),
        JsonValue::BinaryDouble(number) => number.to_string(),
        JsonValue::BinaryFloat(number) => number.to_string(),
        JsonValue::String(text) => quoted(text),
        JsonValue::JsonArray(values) => format!("[{}]", list(values)),
        JsonValue::JsonObject(fields) => {
            let mut fields: Vec<_> = fields.iter().collect();
            fields.sort_by_key(|(name, _)| *name);
            let fields = fields.into_iter().map(|(name, own)| format!("{}:{}", quoted(name), written_json(own)));
            format!("{{{}}}", fields.collect::<Vec<_>>().join(","))
        }
        JsonValue::IntervalDS(own) => quoted(&interval(*own)),
        JsonValue::IntervalYM(own) => quoted(&months(*own)),
        JsonValue::Timestamp(own) => quoted(&time(*own)),
        JsonValue::Vector(own) => vector(own),
        JsonValue::Raw(bytes) | JsonValue::JsonId(bytes) => quoted(&hex(bytes)),
    }
}

/// As the SQL that makes it, such as `PAIR(1, 'one')`.
fn object(mut own: DbObject) -> Result<String, Error> {
    let kind = own.db_object_type().clone();
    let parts = kind.attributes().iter().enumerate().map(|(index, metadata)| {
        let name = metadata.name();
        match metadata.db_object_type() {
            None => Ok(literal(plain(&own, index, metadata.db_type())?)),
            Some(inner) if inner.is_object() => sql(own.take(name)?, object),
            Some(inner) if inner.is_varray() => sql(own.take(name)?, varray),
            Some(_) => sql(own.take(name)?, nested_table),
        }
    });
    Ok(constructor(&kind, parts.collect::<Result<_, Error>>()?))
}

fn varray(own: Varray) -> Result<String, Error> {
    let kind = own.db_object_type().clone();
    Ok(constructor(&kind, elements(own, &kind)?))
}

fn nested_table(own: NestedTable) -> Result<String, Error> {
    let kind = own.db_object_type().clone();
    Ok(constructor(&kind, elements(own, &kind)?))
}

fn elements<L: Holder>(list: L, kind: &DbObjectType) -> Result<Vec<String>, Error>
where
    Vec<Option<DbObject>>: TryFrom<L, Error = Error>,
    Vec<Option<Varray>>: TryFrom<L, Error = Error>,
    Vec<Option<NestedTable>>: TryFrom<L, Error = Error>,
{
    let Some(element) = kind.element_metadata() else { return Ok(Vec::new()) };
    match element.db_object_type() {
        None => {
            let mut parts = Vec::new();
            loop {
                match plain(&list, parts.len(), element.db_type()) {
                    Ok(value) => parts.push(literal(value)),
                    // The driver does not tell how many there are.
                    Err(error) if matches!(error.kind(), ErrorKind::InvalidColumnIndex(_)) => return Ok(parts),
                    Err(error) => return Err(error),
                }
            }
        }
        Some(own) if own.is_object() => {
            Vec::<Option<DbObject>>::try_from(list)?.into_iter().map(|own| sql(own, object)).collect()
        }
        Some(own) if own.is_varray() => {
            Vec::<Option<Varray>>::try_from(list)?.into_iter().map(|own| sql(own, varray)).collect()
        }
        Some(_) => Vec::<Option<NestedTable>>::try_from(list)?.into_iter().map(|own| sql(own, nested_table)).collect(),
    }
}

fn sql<T>(own: Option<T>, write: impl Fn(T) -> Result<String, Error>) -> Result<String, Error> {
    own.map_or(Ok("NULL".into()), write)
}

fn literal(value: Value) -> String {
    edit::literal(Engine::Oracle, &value)
}

fn constructor(own: &DbObjectType, parts: Vec<String>) -> String {
    format!("{}({})", identifier(Engine::Oracle, own.name()), parts.join(", "))
}
