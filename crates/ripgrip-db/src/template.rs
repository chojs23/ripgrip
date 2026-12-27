//! SQL for the user to go on from.

use crate::{
    DbObject, Engine, ObjectKind, RoutineKind, Value,
    change::path,
    complete::identifier,
    edit::{collection_path, literal},
};

/// The parts between commas, except for commas in parentheses.
pub fn split_list(text: &str) -> Vec<&str> {
    let mut depth = 0;
    let parts = text.split(|c| {
        depth += i32::from(c == '(') - i32::from(c == ')');
        c == ',' && depth == 0
    });
    parts.map(str::trim).filter(|part| !part.is_empty()).collect()
}

/// Calls a routine, with a parameter such as `:customer` for each argument. The app asks
/// for their values before it runs the SQL. `None` if the object is not a routine.
pub fn call(engine: Engine, object: &DbObject) -> Option<String> {
    let ObjectKind::Routine { kind, arguments } = &object.kind else { return None };
    let routine = path(engine, &object.schema, &object.name);
    let (mut before, mut values, mut after) = (String::new(), Vec::new(), Vec::new());
    for (index, argument) in split_list(arguments).into_iter().enumerate() {
        let modes = ["IN ", "OUT ", "INOUT ", "VARIADIC "];
        let mode = modes.into_iter().find(|mode| argument.starts_with(mode)).unwrap_or_default();
        let name = parameter_name(&argument[mode.len()..]).unwrap_or_else(|| format!("p{}", index + 1));
        if engine == Engine::SqlServer {
            // Such as `@total decimal(10,2) OUT`.
            let (variable, type_name) = argument.split_once(' ').unwrap_or((argument, ""));
            let name = variable.trim_start_matches('@');
            match type_name.strip_suffix(" OUT") {
                Some(type_name) => {
                    before += &format!("DECLARE {variable} {type_name};\n");
                    values.push(format!("{variable} = {variable} OUTPUT"));
                    after.push(format!("{variable} AS {}", identifier(engine, name)));
                }
                None if *kind == RoutineKind::Procedure => values.push(format!("{variable} = :{name}")),
                None => values.push(format!(":{name}")),
            }
            continue;
        }
        match (engine, mode.trim_end()) {
            // MySQL writes the result into a variable of the session.
            (Engine::Mysql, "OUT" | "INOUT") => {
                if mode == "INOUT " {
                    before += &format!("SET @{name} = :{name};\n");
                }
                values.push(format!("@{name}"));
                after.push(format!("@{name}"));
            }
            // In PostgreSQL it is a part of the result. A procedure still needs a value there.
            (_, "OUT") if *kind == RoutineKind::Function => {}
            (_, "OUT") => values.push("NULL".into()),
            (_, "VARIADIC") => values.push(format!("VARIADIC :{name}")),
            _ => values.push(format!(":{name}")),
        }
    }
    let values = values.join(", ");
    let call = match (kind, engine) {
        (RoutineKind::Procedure, Engine::SqlServer) => format!("EXEC {routine} {values}").trim_end().to_owned(),
        (RoutineKind::Procedure, _) => format!("CALL {routine}({values})"),
        // This also shows the columns of a function that returns rows.
        (RoutineKind::Function, Engine::Postgres | Engine::Cockroach) => format!("SELECT * FROM {routine}({values})"),
        (RoutineKind::Function, _) => format!("SELECT {routine}({values})"),
    };
    let after = if after.is_empty() { String::new() } else { format!("\nSELECT {};", after.join(", ")) };
    Some(format!("{before}{call};{after}\n"))
}

/// The name in `name type`. In PostgreSQL, arguments can have only a type.
fn parameter_name(argument: &str) -> Option<String> {
    const TYPES: [&str; 6] =
        ["double precision", "character varying", "bit varying", "timestamp ", "time ", "interval "];
    let (name, _) = argument.split_once(' ')?;
    let is_word = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let is_type = TYPES.iter().any(|type_name| argument.starts_with(type_name));
    (is_word && !is_type && !name.starts_with(|c: char| c.is_ascii_digit())).then(|| name.to_owned())
}

/// A collection of MongoDB. It also makes the database, if that does not exist yet.
pub fn collection(database: &str) -> String {
    format!(
        "db.getSiblingDB({}).createCollection(\"new_collection\")",
        literal(Engine::MongoDb, &Value::Text(database.into()))
    )
}

pub fn index(table: &DbObject) -> String {
    format!("{}.createIndex({{field: 1}}, {{unique: false}})", collection_path(&table.schema, &table.name))
}

pub fn view(engine: Engine, schema: &str) -> String {
    if engine == Engine::MongoDb {
        let database = literal(engine, &Value::Text(schema.into()));
        return format!(
            "db.getSiblingDB({database}).createView(\"new_view\", \"collection\", [\n  {{$match: {{}}}},\n])"
        );
    }
    format!("CREATE VIEW {} AS\nSELECT *\nFROM ", path(engine, schema, "new_view"))
}

/// SQLite has no statement for this: a schema is a file there.
pub fn schema(engine: Engine, name: &str) -> Option<String> {
    (engine != Engine::Sqlite).then(|| format!("CREATE SCHEMA {}", identifier(engine, name)))
}
