//! SQL for the user to go on from.

use std::collections::HashSet;

use crate::{
    Catalog, ColumnInfo, DbObject, Engine, ObjectKind, OtherKind, RoutineKind, Table, Value,
    change::path,
    complete::{identifier, object_name},
    edit::{collection_path, literal},
    oracle,
};

/// The parts between commas, except for commas in parentheses and in quoted names.
pub fn split_list(text: &str) -> Vec<&str> {
    let (mut depth, mut is_quoted) = (0, false);
    let parts = text.split(|c| {
        is_quoted ^= c == '"';
        if !is_quoted {
            depth += i32::from(c == '(') - i32::from(c == ')');
        }
        c == ',' && depth == 0 && !is_quoted
    });
    parts.map(str::trim).filter(|part| !part.is_empty()).collect()
}

/// Calls a routine, with a parameter such as `:customer` for each argument. The app asks
/// for their values before it runs the SQL. `None` if the object is not a routine.
pub fn call(engine: Engine, catalog: Option<&Catalog>, object: &DbObject) -> Option<String> {
    let ObjectKind::Routine { kind, arguments } = &object.kind else { return None };
    let routine = path(engine, &object.schema, &object.name);
    if engine == Engine::Oracle && *kind == RoutineKind::Procedure {
        return Some(oracle::call(&routine, arguments));
    }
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
    let schema = catalog.and_then(|catalog| catalog.schema(&object.schema));
    let is_table = schema
        .is_some_and(|schema| schema.routines.iter().any(|routine| routine.is_table && routine.name == object.name));
    let call = match (kind, engine) {
        (RoutineKind::Procedure, Engine::SqlServer) => format!("EXEC {routine} {values}").trim_end().to_owned(),
        (RoutineKind::Procedure, _) => format!("CALL {routine}({values})"),
        // This also shows the columns of a function that returns rows.
        (RoutineKind::Function, Engine::Postgres | Engine::Cockroach) => format!("SELECT * FROM {routine}({values})"),
        (RoutineKind::Function, _) if is_table => format!("SELECT * FROM {routine}({values})"),
        // Before version 23, a query always needs a table.
        (RoutineKind::Function, Engine::Oracle) => format!("SELECT {routine}({values}) FROM DUAL"),
        (RoutineKind::Function, _) => format!("SELECT {routine}({values})"),
    };
    let after = if after.is_empty() { String::new() } else { format!("\nSELECT {};", after.join(", ")) };
    Some(format!("{before}{call};{after}\n"))
}

/// The name in `name type`. In PostgreSQL, arguments can have only a type.
pub(crate) fn parameter_name(argument: &str) -> Option<String> {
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

/// A view of MongoDB.
pub fn pipeline(database: &str) -> String {
    let database = literal(Engine::MongoDb, &Value::Text(database.into()));
    format!("db.getSiblingDB({database}).createView(\"new_view\", \"collection\", [\n  {{$match: {{}}}},\n])")
}

/// What the user can make in a schema. Each has a name, and SQL that only needs to be filled in.
pub fn new_objects(engine: Engine, is_mariadb: bool, schema: &str) -> Vec<(&'static str, String)> {
    let name = |name: &str| path(engine, schema, name);
    let (function, procedure) = (name("new_function"), name("new_procedure"));
    let mut found = vec![("View", format!("CREATE VIEW {} AS\nSELECT *\nFROM ", name("new_view")))];
    let routines = match engine {
        Engine::Postgres | Engine::Cockroach => Some([
            format!(
                "CREATE FUNCTION {function}(value integer) RETURNS integer\nLANGUAGE plpgsql AS $$\n\
                 BEGIN\n  RETURN value;\nEND\n$$;\n"
            ),
            format!(
                "CREATE PROCEDURE {procedure}(value integer)\nLANGUAGE plpgsql AS $$\n\
                 BEGIN\n  RAISE NOTICE '%', value;\nEND\n$$;\n"
            ),
        ]),
        Engine::Redshift => Some([
            format!(
                "CREATE FUNCTION {function}(integer) RETURNS integer\nIMMUTABLE AS $$\n  SELECT $1\n$$ LANGUAGE sql;\n"
            ),
            format!(
                "CREATE PROCEDURE {procedure}(value integer) AS $$\nBEGIN\n  RAISE INFO '%', value;\nEND\n$$ LANGUAGE plpgsql;\n"
            ),
        ]),
        Engine::Mysql => Some([
            format!("CREATE FUNCTION {function}(value INT) RETURNS INT DETERMINISTIC\nBEGIN\n  RETURN value;\nEND;\n"),
            format!("CREATE PROCEDURE {procedure}(IN value INT)\nBEGIN\n  SELECT value;\nEND;\n"),
        ]),
        Engine::SqlServer => Some([
            format!("CREATE FUNCTION {function}(@value int) RETURNS int AS\nBEGIN\n  RETURN @value;\nEND\n"),
            format!("CREATE PROCEDURE {procedure} @value int AS\nBEGIN\n  SELECT @value;\nEND\n"),
        ]),
        Engine::Oracle => Some([
            format!("CREATE FUNCTION {function}(value NUMBER) RETURN NUMBER IS\nBEGIN\n  RETURN value;\nEND;\n/\n"),
            format!("CREATE PROCEDURE {procedure}(value NUMBER) IS\nBEGIN\n  DBMS_OUTPUT.PUT_LINE(value);\nEND;\n/\n"),
        ]),
        // It has no procedures. What it calls a macro is one expression or one query.
        Engine::DuckDb => {
            found.push(("Function", format!("CREATE FUNCTION {function}(value) AS value + 1;\n")));
            None
        }
        // Its functions belong to the whole server.
        Engine::Sqlite | Engine::ClickHouse | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => None,
    };
    if let Some([function, procedure]) = routines {
        found.extend([("Function", function), ("Procedure", procedure)]);
    }
    if OtherKind::of(engine, is_mariadb).contains(&OtherKind::Sequence) {
        // Without a type, it counts in the largest one, which starts below zero in SQL Server.
        let start = if engine == Engine::SqlServer { " AS int START WITH 1" } else { " START WITH 1" };
        found.push(("Sequence", format!("CREATE SEQUENCE {}{start} INCREMENT BY 1;\n", name("new_sequence"))));
    }
    if OtherKind::of(engine, is_mariadb).contains(&OtherKind::Package) {
        let package = name("new_package");
        let sql = match engine {
            Engine::Oracle => format!(
                "CREATE PACKAGE {package} IS\n  FUNCTION one(value NUMBER) RETURN NUMBER;\nEND;\n/\n\n\
                 CREATE PACKAGE BODY {package} IS\n  FUNCTION one(value NUMBER) RETURN NUMBER IS\n  BEGIN\n    \
                 RETURN value;\n  END;\nEND;\n/\n"
            ),
            _ => format!(
                "CREATE PACKAGE {package}\n  FUNCTION one(value INT) RETURNS INT;\nEND;\n\n\
             CREATE PACKAGE BODY {package}\n  FUNCTION one(value INT) RETURNS INT\n  BEGIN\n    RETURN value;\n  END;\nEND;\n"
            ),
        };
        found.push(("Package", sql));
    }
    if engine == Engine::Mysql {
        let event = name("new_event");
        found.push(("Event", format!("CREATE EVENT {event} ON SCHEDULE EVERY 1 DAY DISABLE DO\nBEGIN\n  \nEND;\n")));
    }
    found
}

/// `None` if the engine has no triggers.
pub fn trigger(engine: Engine, table: &DbObject) -> Option<String> {
    let (name, short) = (path(engine, &table.schema, "new_trigger"), identifier(engine, "new_trigger"));
    let on = path(engine, &table.schema, &table.name);
    Some(match engine {
        Engine::Postgres | Engine::Cockroach => format!(
            "CREATE FUNCTION {name}() RETURNS trigger\nLANGUAGE plpgsql AS $$\nBEGIN\n  RETURN NEW;\nEND\n$$;\n\n\
             CREATE TRIGGER {short} BEFORE INSERT OR UPDATE ON {on}\nFOR EACH ROW EXECUTE FUNCTION {name}();\n"
        ),
        Engine::Mysql => format!("CREATE TRIGGER {name} BEFORE INSERT ON {on}\nFOR EACH ROW\nBEGIN\n  \nEND;\n"),
        Engine::SqlServer => {
            format!("CREATE TRIGGER {name} ON {on} AFTER INSERT AS\nBEGIN\n  SET NOCOUNT ON;\nEND\n")
        }
        Engine::Oracle => {
            format!("CREATE TRIGGER {name} BEFORE INSERT ON {on}\nFOR EACH ROW\nBEGIN\n  NULL;\nEND;\n/\n")
        }
        Engine::Sqlite => {
            let on = identifier(engine, &table.name);
            format!("CREATE TRIGGER {name} AFTER INSERT ON {on}\nBEGIN\n  SELECT 1;\nEND;\n")
        }
        Engine::DuckDb => {
            format!("CREATE TRIGGER {short} AFTER INSERT ON {on}\nFOR EACH STATEMENT INSERT INTO log VALUES (now());\n")
        }
        Engine::Redshift | Engine::ClickHouse | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => return None,
    })
}

/// SQLite has no statement for this: a schema is a file there.
pub fn schema(engine: Engine, name: &str) -> Option<String> {
    let what = match engine {
        Engine::ClickHouse => "DATABASE",
        // Without a password, nobody can log in as this one.
        Engine::Oracle => return Some(format!("CREATE USER {} NO AUTHENTICATION", identifier(engine, name))),
        _ => "SCHEMA",
    };
    (engine != Engine::Sqlite).then(|| format!("CREATE {what} {}", identifier(engine, name)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Statement {
    Select,
    Insert,
    Update,
}

impl Statement {
    pub const ALL: [Self; 3] = [Self::Select, Self::Insert, Self::Update];

    pub fn name(self, engine: Engine) -> &'static str {
        match (self, engine) {
            (Self::Select, Engine::MongoDb) => "find",
            (Self::Insert, Engine::MongoDb) => "insertOne",
            (Self::Update, Engine::MongoDb) => "updateOne",
            (Self::Select, _) => "SELECT",
            (Self::Insert, _) => "INSERT",
            (Self::Update, _) => "UPDATE",
        }
    }
}

/// A statement with every column of a table. The app asks for the values of its parameters, such as
/// `:email`, before it runs. DynamoDB and MongoDB have no parameters, so there are empty values to fill in.
/// `None` if the table is a view and the statement writes.
pub fn statement(
    engine: Engine,
    catalog: Option<&Catalog>,
    schema: &str,
    table: &Table,
    kind: Statement,
) -> Option<String> {
    if table.kind.is_view() && kind != Statement::Select {
        return None;
    }
    let name = object_name(catalog, engine, schema, &table.name);
    let mut keys: Vec<&ColumnInfo> = table.columns.iter().filter(|column| column.primary_key).collect();
    if keys.is_empty() {
        keys.extend(table.columns.first());
    }
    let is_free = |column: &&ColumnInfo| !column.generated && !column.identity && !keys.contains(column);
    let mut others: Vec<&ColumnInfo> = table.columns.iter().filter(is_free).collect();
    Some(match engine {
        Engine::MongoDb => in_shell(&name, table, &keys, &others, kind),
        Engine::DynamoDb => in_partiql(&name, table, &keys, &others, kind),
        _ => {
            if others.is_empty() {
                others.clone_from(&keys);
            }
            let named = |column: &ColumnInfo| identifier(engine, &column.name);
            let names = parameters(table);
            let of = |column: &ColumnInfo| {
                let place = table.columns.iter().position(|other| other.name == column.name).unwrap_or_default();
                &names[place]
            };
            match kind {
                Statement::Select if table.columns.is_empty() => format!("SELECT *\nFROM {name};\n"),
                Statement::Select => {
                    format!("SELECT {}\nFROM {name};\n", joined(&table.columns, ", ", named))
                }
                Statement::Insert => {
                    let is_given = |column: &&ColumnInfo| !column.generated && !table.makes_up(engine, column);
                    let given: Vec<&ColumnInfo> = table.columns.iter().filter(is_given).collect();
                    match given.is_empty() {
                        true if engine == Engine::Mysql => format!("INSERT INTO {name} () VALUES ();\n"),
                        true if engine == Engine::Oracle => {
                            let first = table.columns.first().map(named).unwrap_or_default();
                            format!("INSERT INTO {name} ({first})\nVALUES (DEFAULT);\n")
                        }
                        true => format!("INSERT INTO {name} DEFAULT VALUES;\n"),
                        false => format!(
                            "INSERT INTO {name} ({})\nVALUES ({});\n",
                            joined(given.iter().copied(), ", ", named),
                            joined(given.iter().copied(), ", ", |column| of(column).0.clone()),
                        ),
                    }
                }
                Statement::Update => {
                    let set = |column: &ColumnInfo| {
                        // The same parameter would write the value back that the row was found by.
                        let (own, new) = of(column);
                        format!("{} = {}", named(column), if keys.contains(&column) { new } else { own })
                    };
                    let key = |column: &ColumnInfo| format!("{} = {}", named(column), of(column).0);
                    format!(
                        "UPDATE {name}\nSET {}\nWHERE {};\n",
                        joined(others.iter().copied(), ", ", set),
                        joined(keys.iter().copied(), " AND ", key),
                    )
                }
            }
        }
    })
}

fn joined<'a>(
    columns: impl IntoIterator<Item = &'a ColumnInfo>,
    between: &str,
    write: impl Fn(&ColumnInfo) -> String,
) -> String {
    columns.into_iter().map(write).collect::<Vec<_>>().join(between)
}

/// `:order_id` for a column that is called `order id`, and `:new_order_id` for what it changes to. No two are the
/// same, as they would get the same value.
fn parameters(table: &Table) -> Vec<(String, String)> {
    let mut taken = HashSet::new();
    let mut free = |mut name: String| {
        while !taken.insert(name.clone()) {
            name.push('_');
        }
        name
    };
    let mut own = Vec::new();
    for column in &table.columns {
        let name: String = column.name.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
        let before = if name.starts_with(|c: char| c.is_numeric()) { ":p" } else { ":" };
        own.push(free(format!("{before}{name}")));
    }
    own.into_iter().map(|name| (name.clone(), free(name.replacen(':', ":new_", 1)))).collect()
}

fn in_shell(name: &str, table: &Table, keys: &[&ColumnInfo], others: &[&ColumnInfo], kind: Statement) -> String {
    let empty = |column: &ColumnInfo| match &*column.type_name {
        "string" => "\"\"",
        "int" | "double" => "0",
        "long" => "NumberLong(\"0\")",
        "decimal" => "NumberDecimal(\"0\")",
        "bool" => "false",
        "date" => "new Date()",
        // It has to be filled in, so nothing is found or written by accident.
        "objectId" => "ObjectId(\"\")",
        "array" => "[]",
        "object" => "{}",
        _ => "null",
    };
    let field = |column: &ColumnInfo| format!("{}: {}", identifier(Engine::MongoDb, &column.name), empty(column));
    let lines = |columns: Vec<&ColumnInfo>| joined(columns, "", |column| format!("  {},\n", field(column)));
    match kind {
        Statement::Select => format!("{name}.find({{}})\n"),
        Statement::Insert => {
            let is_given = |column: &&ColumnInfo| column.name != "_id" || column.type_name != "objectId";
            format!("{name}.insertOne({{\n{}}})\n", lines(table.columns.iter().filter(is_given).collect()))
        }
        Statement::Update => format!(
            "{name}.updateOne({{{}}}, {{$set: {{\n{}}}}})\n",
            joined(keys.iter().copied(), ", ", field),
            lines(others.to_vec()),
        ),
    }
}

/// Of a table of DynamoDB, only the columns of its keys are known.
fn in_partiql(name: &str, table: &Table, keys: &[&ColumnInfo], others: &[&ColumnInfo], kind: Statement) -> String {
    let empty = |column: &ColumnInfo| if column.type_name == "number" { "0" } else { "''" };
    let equal = |column: &ColumnInfo| format!("{} = {}", identifier(Engine::DynamoDb, &column.name), empty(column));
    match kind {
        Statement::Select => format!("SELECT *\nFROM {name};\n"),
        Statement::Insert => {
            let field = |column: &ColumnInfo| format!("'{}': {}", column.name.replace('\'', "''"), empty(column));
            format!("INSERT INTO {name}\nVALUE {{{}}};\n", joined(&table.columns, ", ", field))
        }
        Statement::Update => {
            let set = match others {
                [] => "\"attribute\" = ''".to_owned(),
                others => joined(others.iter().copied(), ", ", equal),
            };
            format!("UPDATE {name}\nSET {set}\nWHERE {};\n", joined(keys.iter().copied(), " AND ", equal))
        }
    }
}
