//! Keeps the digits of numbers on their way into another table, and notices those that are lost. The servers
//! round them without a word.

use crate::{Engine, Value, copy::Family, value::is_plain_number};

/// What a column has room for.
pub(crate) enum Room {
    /// All digits. Or the server refuses what does not fit.
    All,
    /// So many digits behind the point.
    Behind(i64),
    /// As many as a `double` has. That is about 15.
    Double,
}

impl Room {
    pub fn of(engine: Engine, family: &Family) -> Self {
        match family {
            // It has no other numbers, whatever the type is called.
            family if engine == Engine::Sqlite && family.is_number() => Room::Double,
            Family::Integer(_) => Room::Behind(0),
            Family::Decimal(Some(digits)) => {
                let behind = digits.split_once(',').and_then(|(_, behind)| behind.trim().parse().ok());
                Room::Behind(behind.unwrap_or(0))
            }
            _ => Room::All,
        }
    }

    pub fn rounds(&self, value: &Value) -> bool {
        let Value::Number(text) = value else { return false };
        match self {
            Room::All => false,
            Room::Behind(most) => digits(text).is_some_and(|(_, last)| -last > *most),
            Room::Double => {
                let kept = text.parse::<f64>().ok().filter(|number| number.is_finite());
                text.parse::<i64>().is_err() && kept.is_some_and(|kept| digits(&kept.to_string()) != digits(text))
            }
        }
    }
}

/// The digits of a number without the zeros around them, and the power of ten of the last one. `None` for 0 and
/// for what is no number, such as `NaN`.
fn digits(text: &str) -> Option<(String, i64)> {
    let (number, power) = text.split_once(['e', 'E']).unwrap_or((text, "0"));
    let number = number.trim_start_matches(['-', '+']);
    let (whole, behind) = number.split_once('.').unwrap_or((number, ""));
    let all = format!("{whole}{behind}");
    let kept = all.trim_end_matches('0');
    let last = power.parse::<i64>().ok()? - behind.len() as i64 + (all.len() - kept.len()) as i64;
    let kept = kept.trim_start_matches('0');
    let is_number = !kept.is_empty() && kept.bytes().all(|byte| byte.is_ascii_digit());
    is_number.then(|| (kept.to_owned(), last))
}

/// Writes a number for a column of decimals so that the server takes all of its digits. `None` if it does already.
///
/// SQL Server and MySQL read `1e-3` as a `float`. In SQL Server, all rows of a statement have one type, so the other
/// numbers of the column would lose digits as well. And it refuses more digits than a decimal can have, even if they
/// are only zeros.
pub(crate) fn written_out(engine: Engine, type_name: &str, text: &str) -> Option<String> {
    let most = match engine {
        Engine::SqlServer => 38,
        Engine::Mysql => 65,
        _ => return None,
    };
    let is_fine = text.len() <= most && !text.contains(['e', 'E']);
    if is_fine
        || !is_plain_number(text)
        || !matches!(Family::of(engine, type_name), Family::Integer(_) | Family::Decimal(_))
    {
        return None;
    }
    let Some((digits, last)) = digits(text) else { return Some("0".into()) };
    let whole = usize::try_from(digits.len() as i64 + last).unwrap_or(0);
    if whole > most {
        return None;
    }
    let sign = if text.starts_with('-') { "-" } else { "" };
    let behind = usize::try_from(-last).unwrap_or(0);
    let all = format!(
        "{}{digits}{}",
        "0".repeat(behind.saturating_sub(digits.len())),
        "0".repeat(whole.saturating_sub(digits.len()))
    );
    let (whole, behind) = all.split_at(all.len() - behind);
    // No column has more digits behind the point than there is room for.
    let behind = &behind[..behind.len().min(most - whole.len())];
    let whole = if whole.is_empty() { "0" } else { whole };
    Some(if behind.is_empty() { format!("{sign}{whole}") } else { format!("{sign}{whole}.{behind}") })
}

/// What the user has to know about it.
pub(crate) fn warning(count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some("1 number was rounded, as the new column has fewer digits".into()),
        _ => Some(format!("{count} numbers were rounded, as the new columns have fewer digits")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_that_lose_digits_are_noticed() {
        let rounded = |engine, type_name, numbers: &[&str]| {
            let room = Room::of(engine, &Family::of(engine, type_name));
            let lose = numbers.iter().filter(|number| room.rounds(&Value::Number((**number).into())));
            lose.map(|number| (*number).to_owned()).collect::<Vec<_>>()
        };
        let numbers = ["0", "-12.50", "1.234", "1e-3", "5e3", "100", "NaN"];
        assert_eq!(rounded(Engine::SqlServer, "decimal(10,2)", &numbers), ["1.234", "1e-3"]);
        assert_eq!(rounded(Engine::Postgres, "integer", &numbers), ["-12.50", "1.234", "1e-3"]);
        assert_eq!(rounded(Engine::Postgres, "numeric", &numbers), [""; 0]);
        let numbers = ["0.1", "9223372036854775807", "9223372036854775808", "1.7976931348623157e308", "0.10", "1e21"];
        assert_eq!(rounded(Engine::Sqlite, "decimal(38,10)", &numbers), ["9223372036854775808"]);
        assert_eq!(rounded(Engine::Sqlite, "numeric", &["12345678901234567.89"]), ["12345678901234567.89"]);
    }

    #[test]
    fn decimals_are_written_without_an_exponent() {
        let written = |text: &str| written_out(Engine::SqlServer, "decimal(38,10)", text);
        for (text, expected) in [
            ("-1E-3", "-0.001"),
            ("1.25e1", "12.5"),
            ("1.25E+4", "12500"),
            ("0E-10", "0"),
            ("123456789012345.000000000000000000000000000000", "123456789012345"),
            ("1e-50", "0.00000000000000000000000000000000000000"),
        ] {
            assert_eq!(written(text).as_deref(), Some(expected), "{text}");
        }
        assert_eq!(written("12.50"), None);
        assert_eq!(written_out(Engine::SqlServer, "float", "1e-3"), None);
    }
}
