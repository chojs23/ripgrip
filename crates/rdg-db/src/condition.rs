//! Conditions that find rows by the value of one of their cells.

use crate::{Column, Engine, Value, ValueKind, edit};

/// What the user may want of the other rows, as SQL for a `WHERE`.
pub fn conditions(engine: Engine, column: &Column, value: &Value) -> Vec<String> {
    let name = edit::quote(engine, &column.name);
    let null = match engine {
        // An item of DynamoDB does not have the attribute at all.
        Engine::DynamoDb => ["IS MISSING", "IS NOT MISSING"],
        _ => ["IS NULL", "IS NOT NULL"],
    };
    let null = null.map(|test| format!("{name} {test}"));
    // JSON has no equality in PostgreSQL, and in MySQL a text is never equal to it.
    if *value == Value::Null || column.kind == ValueKind::Json {
        return null.into();
    }
    let literal = edit::literal(engine, value);
    let has_order = matches!(column.kind, ValueKind::Number | ValueKind::DateTime);
    let operators: &[&str] = if has_order { &["=", "<>", ">=", "<="] } else { &["=", "<>"] };
    operators.iter().map(|operator| format!("{name} {operator} {literal}")).chain(null).collect()
}

/// Rows have to match both. The first one is what the user has typed so far.
pub fn both(typed: &str, condition: &str) -> String {
    let typed = typed.trim();
    let mut words = typed.split(|letter: char| !letter.is_alphanumeric());
    match typed {
        "" => condition.to_owned(),
        // `OR` binds less than the `AND` that is about to come.
        _ if words.any(|word| word.eq_ignore_ascii_case("or")) => format!("({typed}) AND {condition}"),
        _ => format!("{typed} AND {condition}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_rows_like_the_one_of_a_cell() {
        let column = |name: &str, kind| Column { name: name.into(), type_name: String::new(), kind, origin: None };
        let status = column("status", ValueKind::Text);
        let found = conditions(Engine::Mysql, &status, &Value::Text("it's".into()));
        assert_eq!(found, ["`status` = 'it''s'", "`status` <> 'it''s'", "`status` IS NULL", "`status` IS NOT NULL"]);
        let total = conditions(Engine::Postgres, &column("total", ValueKind::Number), &Value::Number("9.5".into()));
        assert_eq!(total[2..4], ["\"total\" >= 9.5", "\"total\" <= 9.5"]);
        let missing = conditions(Engine::DynamoDb, &status, &Value::Null);
        assert_eq!(missing, ["\"status\" IS MISSING", "\"status\" IS NOT MISSING"]);

        assert_eq!(both(" ", "b = 2"), "b = 2");
        assert_eq!(both("a = 1", "b = 2"), "a = 1 AND b = 2");
        assert_eq!(both("a = 1 or c = 3", "b = 2"), "(a = 1 or c = 3) AND b = 2");
    }
}
