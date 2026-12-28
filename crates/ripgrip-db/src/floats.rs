//! Reads a `float` of MySQL as it is. The server only sends six digits of one, so 123456.79 would come back as
//! 123457 from wherever its row is written.

use crate::{ColumnInfo, Engine, Value, edit::quote};

/// A column for a query whose rows are written again. As a `double`, it has all of its digits.
pub(crate) fn exactly(engine: Engine, info: &ColumnInfo) -> String {
    let name = quote(engine, &info.name);
    if is_cut(engine, info) { format!("{name} + 0e0 AS {name}") } else { name }
}

pub(crate) fn is_cut(engine: Engine, info: &ColumnInfo) -> bool {
    engine == Engine::Mysql && info.type_name.to_ascii_lowercase().starts_with("float")
}

/// A value that was read [exactly], for a comparison with such a column. MySQL compares them as `double`, where the
/// 0.1 of a `float` is a little more than 0.1.
pub(crate) fn as_double(value: &Value) -> Option<String> {
    match value {
        Value::Number(text) => text.parse::<f32>().ok().map(|number| format!("{:e}", f64::from(number))),
        _ => None,
    }
}

/// Leaves only as many digits as tell the value from others: `0.1` and not `0.10000000149011612`.
pub(crate) fn shorten(value: &mut Value) {
    if let Value::Number(text) = value
        && let Ok(number) = text.parse::<f32>()
        && number.is_finite()
    {
        let is_plain = number == 0.0 || (1e-5..1e15).contains(&number.abs());
        *text = match number {
            // MySQL refuses the shortest text of it, as that is a little more.
            f32::MAX => "3.4028234e38".to_owned(),
            f32::MIN => "-3.4028234e38".to_owned(),
            _ if is_plain => number.to_string(),
            _ => format!("{number:e}"),
        };
    }
}

/// The places of such columns in a row.
#[derive(Default)]
pub(crate) struct Floats(Vec<usize>);

impl Floats {
    pub fn of<'a>(engine: Engine, columns: impl Iterator<Item = &'a ColumnInfo>) -> Self {
        Self(columns.enumerate().filter(|(_, info)| is_cut(engine, info)).map(|(place, _)| place).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn shorten(&self, row: &mut [Value]) {
        self.0.iter().for_each(|&place| shorten(&mut row[place]));
    }
}
