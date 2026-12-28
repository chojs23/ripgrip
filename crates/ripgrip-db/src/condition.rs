//! Conditions that find rows by the value of one of their cells.

use std::collections::HashSet;

use ripgrip_sql::{TokenKind, tokenize};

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

/// Whether [`list`] can write the values of this many columns.
pub fn has_list(engine: Engine, columns: usize) -> bool {
    match engine {
        Engine::Redis => false,
        // These only look for one value at a time.
        Engine::SqlServer | Engine::DynamoDb | Engine::MongoDb => columns == 1,
        _ => true,
    }
}

/// What comes behind `IN`, or behind `$in` in MongoDB, to find these rows of values, and how many of them are in it.
/// Each one is only there once, and none has a NULL, as `IN` never finds that.
pub fn list<'a>(engine: Engine, columns: &[&Column], rows: impl Iterator<Item = Vec<&'a Value>>) -> (String, usize) {
    let item = |(column, value): (&&Column, &Value)| {
        let value = edit::exact(engine, column, Some(value), value);
        edit::sides(engine, &column.name, &column.type_name, "=", &value).1
    };
    let mut known = HashSet::new();
    let rows = rows.filter(|values| !values.contains(&&Value::Null)).map(|values| {
        let items: Vec<String> = columns.iter().zip(values).map(item).collect();
        if let [item] = items.as_slice() { item.clone() } else { format!("({})", items.join(", ")) }
    });
    let items: Vec<String> = rows.filter(|item| known.insert(item.clone())).collect();
    let (start, end) = if matches!(engine, Engine::DynamoDb | Engine::MongoDb) { ('[', ']') } else { ('(', ')') };
    (format!("{start}{}{end}", items.join(", ")), items.len())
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
    // A comment at the end would take the condition along.
    let last = tokenize(typed, engine.dialect()).pop().filter(|token| token.kind == TokenKind::Comment);
    let (typed, comment) = typed.split_at(last.map_or(typed.len(), |token| token.start));
    let typed = typed.trim_end();
    let mut words = typed.split(|letter: char| !letter.is_alphanumeric());
    // They bind less than the `AND` that is about to come. The last two are of MySQL.
    let is_loose =
        words.any(|word| ["or", "xor"].iter().any(|or| word.eq_ignore_ascii_case(or))) || typed.contains("||");
    let all = match typed {
        "" => condition.to_owned(),
        _ if is_loose => format!("({typed}) AND {condition}"),
        _ => format!("{typed} AND {condition}"),
    };
    if comment.is_empty() { all } else { format!("{all} {comment}") }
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
        // Any language of a login reads this the same way.
        let placed = Column { type_name: "datetime".into(), ..column("placed", ValueKind::DateTime) };
        let found = conditions(Engine::SqlServer, &placed, &Value::Text("2024-02-03 12:34:56.997".into()));
        assert_eq!(found[0], "[placed] = N'2024-02-03T12:34:56.997'");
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
        assert_eq!(both(Engine::Mysql, "a = 1 || c = 3", "b = 2"), "(a = 1 || c = 3) AND b = 2");
        assert_eq!(both(Engine::Mysql, "a = 1 -- old", "b = 2"), "a = 1 AND b = 2 -- old");
    }

    #[test]
    fn writes_values_as_a_list_for_in() {
        let column = |type_name: &str| Column {
            name: "status".into(),
            type_name: type_name.into(),
            kind: ValueKind::Text,
            origin: None,
        };
        let text = |text: &str| Value::Text(text.into());
        let number = |number: &str| Value::Number(number.into());
        let texts = [text("paid"), Value::Null, text("it's"), text("paid")];
        let ids = [text("65a1b2c3d4e5f60718293a4b")];
        for (engine, type_name, values, expected) in [
            (Engine::Postgres, "text", &texts[..], "('paid', 'it''s')"),
            (Engine::Postgres, "real", &[number("0.1")], "('0.1')"),
            (Engine::Mysql, "bigint", &[number("2"), number("1")], "(2, 1)"),
            (Engine::SqlServer, "nvarchar(20)", &texts, "(N'paid', N'it''s')"),
            (Engine::DynamoDb, "S", &texts, "['paid', 'it''s']"),
            (Engine::MongoDb, "string", &texts, r#"["paid", "it's"]"#),
            (Engine::MongoDb, "objectId", &ids, r#"[ObjectId("65a1b2c3d4e5f60718293a4b")]"#),
        ] {
            let (found, _) = list(engine, &[&column(type_name)], values.iter().map(|value| vec![value]));
            assert_eq!(found, expected, "{engine:?} {type_name}");
        }

        let rows = [[number("1"), text("a")], [number("2"), Value::Null], [number("3"), text("b")]];
        let columns = [&column("bigint"), &column("text")];
        for engine in [Engine::Postgres, Engine::Cockroach, Engine::Redshift, Engine::Mysql, Engine::Sqlite] {
            assert!(has_list(engine, 2));
            let found = list(engine, &columns, rows.iter().map(|row| row.iter().collect()));
            assert_eq!(found, ("((1, 'a'), (3, 'b'))".into(), 2), "{engine:?}");
        }
    }
}
