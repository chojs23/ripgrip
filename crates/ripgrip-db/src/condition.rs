//! Conditions that find rows by the value of one of their cells.

use crate::{Column, Engine, Value, ValueKind, document::Node, edit, shell};

/// What the user may want of the other rows, as SQL for a `WHERE`.
pub fn conditions(engine: Engine, column: &Column, value: &Value) -> Vec<String> {
    if engine == Engine::MongoDb {
        return filters(column, value);
    }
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
    let has_order = matches!(column.kind, ValueKind::Number | ValueKind::DateTime);
    let operators: &[&str] = if has_order { &["=", "<>", ">=", "<="] } else { &["=", "<>"] };
    let test = |operator: &&str| edit::compare(engine, &column.name, &column.type_name, operator, value);
    operators.iter().map(test).chain(null).collect()
}

/// The same for MongoDB. There `null` also finds documents without the field.
fn filters(column: &Column, value: &Value) -> Vec<String> {
    let filter = |operator: &str, node: Node| {
        let test = if operator.is_empty() { node } else { Node::Map(vec![(operator.into(), node)]) };
        Node::Map(vec![(column.name.clone(), test)]).to_shell()
    };
    let null = ["", "$ne"].map(|operator| filter(operator, Node::Null));
    if *value == Value::Null || column.kind == ValueKind::Json {
        return null.into();
    }
    let value = Node::from(&edit::exact(Engine::MongoDb, column, Some(value), value));
    let has_order = matches!(column.kind, ValueKind::Number | ValueKind::DateTime);
    let operators: &[&str] = if has_order { &["", "$ne", "$gte", "$lte"] } else { &["", "$ne"] };
    if let Node::Call { name, .. } = &value
        && name == "RegExp"
    {
        // By itself, it would look for texts like this. And `$ne` does not take one.
        let same = Node::Map(vec![("$eq".into(), value)]);
        return [filter("", same.clone()), filter("$not", same)].into_iter().chain(null).collect();
    }
    operators.iter().map(|operator| filter(operator, value.clone())).chain(null).collect()
}

/// Rows have to match both. The first one is what the user has typed so far.
pub fn both(engine: Engine, typed: &str, condition: &str) -> String {
    let typed = typed.trim();
    if engine == Engine::MongoDb && !typed.is_empty() {
        let typed = shell::document(typed);
        return match (shell::value(&typed), shell::value(condition)) {
            // A field can only be there once.
            (Ok(Node::Map(mut all)), Ok(Node::Map(more)))
                if all.iter().all(|(name, _)| more.iter().all(|(other, _)| name != other)) =>
            {
                all.extend(more);
                Node::Map(all).to_shell()
            }
            _ => format!("{{$and: [{typed}, {condition}]}}"),
        };
    }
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

        let id = Column { type_name: "objectId".into(), ..column("customer", ValueKind::Text) };
        let found = conditions(Engine::MongoDb, &id, &Value::Text("65a1b2c3d4e5f60718293a4b".into()));
        assert_eq!(found[0], r#"{customer: ObjectId("65a1b2c3d4e5f60718293a4b")}"#);
        assert_eq!(both(Engine::MongoDb, "n: {$gt: 1}", "{a: 2}"), "{n: {$gt: 1}, a: 2}");
        assert_eq!(both(Engine::MongoDb, "{a: {$gt: 1}}", "{a: 2}"), "{$and: [{a: {$gt: 1}}, {a: 2}]}");

        assert_eq!(both(Engine::Mysql, " ", "b = 2"), "b = 2");
        assert_eq!(both(Engine::Mysql, "a = 1", "b = 2"), "a = 1 AND b = 2");
        assert_eq!(both(Engine::Mysql, "a = 1 or c = 3", "b = 2"), "(a = 1 or c = 3) AND b = 2");
    }
}
