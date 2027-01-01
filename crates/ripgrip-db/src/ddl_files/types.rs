//! One name for each type, as many of them have several.

use ripgrip_sql::unquote;

use crate::{Engine, complete::identifier};

/// The name that the catalog of a server has for a type. `INT` and `int4` are the same for PostgreSQL, for example.
pub(crate) fn type_name(engine: Engine, sql: &str) -> String {
    let written = Written::new(sql);
    match engine {
        Engine::Postgres | Engine::Cockroach | Engine::Redshift => postgres(engine, written),
        Engine::Mysql => mysql(written),
        Engine::SqlServer => mssql(written),
        Engine::Oracle => super::oracle::type_name(sql),
        _ => sql.to_owned(),
    }
}

struct Written {
    /// All words but the ones in parentheses, in small letters.
    name: String,
    /// What is in the parentheses.
    arguments: Vec<String>,
    /// Such as `[]`, once for each dimension.
    array: String,
}

impl Written {
    fn new(sql: &str) -> Self {
        let mut array = String::new();
        let mut sql = sql.trim();
        // `integer[]`, `integer[3]` and `integer ARRAY`. The size means nothing to a server.
        while let Some(open) = sql.ends_with(']').then(|| sql.rfind('[')).flatten() {
            let size = &sql[open + 1..sql.len() - 1];
            if !size.trim().chars().all(|c| c.is_ascii_digit()) {
                break;
            }
            array += "[]";
            sql = sql[..open].trim_end();
        }
        if let Some(rest) = sql.get(..sql.len().saturating_sub(6)).filter(|_| sql.to_lowercase().ends_with(" array")) {
            array += "[]";
            sql = rest.trim_end();
        }
        let (name, arguments, rest) = match (sql.find('('), sql.rfind(')')) {
            (Some(open), Some(close)) if open < close => (&sql[..open], &sql[open + 1..close], &sql[close + 1..]),
            _ => (sql, "", ""),
        };
        let words = name.split_whitespace().chain(rest.split_whitespace());
        // Names in quotes keep their letters.
        let word = |word: &str| if word.contains(['"', '[']) { word.to_owned() } else { word.to_lowercase() };
        let arguments = arguments.split(',').map(|part| part.trim().to_owned()).filter(|part| !part.is_empty());
        Self { name: words.map(word).collect::<Vec<_>>().join(" "), arguments: arguments.collect(), array }
    }

    fn with(&self, name: &str) -> String {
        match self.arguments.is_empty() {
            true => format!("{name}{}", self.array),
            false => format!("{name}({}){}", self.arguments.join(","), self.array),
        }
    }
}

fn postgres(engine: Engine, mut written: Written) -> String {
    let is_cockroach = engine == Engine::Cockroach;
    // `timestamp(3) with time zone`: the number stands in the middle.
    let timed = |name: &str, zone: &str| match written.arguments.first() {
        Some(digits) => format!("{name}({digits}) {zone}{}", written.array),
        None => format!("{name} {zone}{}", written.array),
    };
    let name = written.name.strip_prefix("pg_catalog.").unwrap_or(&written.name).to_owned();
    match name.as_str() {
        "timestamp" | "timestamp without time zone" => return timed("timestamp", "without time zone"),
        "timestamptz" | "timestamp with time zone" => return timed("timestamp", "with time zone"),
        "time" | "time without time zone" => return timed("time", "without time zone"),
        "timetz" | "time with time zone" => return timed("time", "with time zone"),
        "numeric" | "decimal" | "dec" => {
            if written.arguments.len() == 1 {
                written.arguments.push("0".into());
            }
            return written.with("numeric");
        }
        "char" | "character" if written.arguments.is_empty() => return format!("character(1){}", written.array),
        "bit" if written.arguments.is_empty() => return format!("bit(1){}", written.array),
        "float" => {
            let is_short =
                written.arguments.first().and_then(|digits| digits.parse().ok()).is_some_and(|d: u32| d < 25);
            return format!("{}{}", if is_short { "real" } else { "double precision" }, written.array);
        }
        _ => {}
    }
    let name = match name.as_str() {
        "int" | "integer" if is_cockroach => "bigint",
        "string" if is_cockroach && !written.arguments.is_empty() => "string",
        "string" if is_cockroach => "text",
        "bytes" | "blob" if is_cockroach => "bytea",
        "json" if is_cockroach => "jsonb",
        "int" | "int4" => "integer",
        "int8" | "int64" => "bigint",
        "int2" => "smallint",
        "bool" => "boolean",
        "float8" => "double precision",
        "float4" => "real",
        "varchar" | "char varying" => "character varying",
        "char" => "character",
        "varbit" => "bit varying",
        name => name,
    };
    written.with(name)
}

fn mysql(mut written: Written) -> String {
    let (first, rest) = written.name.split_once(' ').map_or((&*written.name, ""), |(first, rest)| (first, rest));
    let (mut first, mut rest) = (first.to_owned(), rest.to_owned());
    for (long, short) in
        [("double precision", "double"), ("character varying", "varchar"), ("national varchar", "varchar")]
    {
        if let Some(after) = written.name.strip_prefix(long) {
            (first, rest) = (short.to_owned(), after.trim().to_owned());
        }
    }
    let name = match first.as_str() {
        "integer" => "int",
        "bool" | "boolean" => {
            written.arguments = vec!["1".into()];
            "tinyint"
        }
        "dec" | "numeric" | "fixed" => "decimal",
        "real" => "double",
        "character" => "char",
        name => name,
    }
    .to_owned();
    match name.as_str() {
        // The width only says how many digits to show, and MySQL has given it up. MariaDB still writes it.
        "smallint" | "mediumint" | "int" | "bigint" | "year" => written.arguments.clear(),
        "tinyint" if written.arguments.first().is_none_or(|width| width != "1") => written.arguments.clear(),
        "decimal" if written.arguments.is_empty() => written.arguments = vec!["10".into(), "0".into()],
        "decimal" if written.arguments.len() == 1 => written.arguments.push("0".into()),
        "char" | "bit" | "binary" if written.arguments.is_empty() => written.arguments.push("1".into()),
        _ => {}
    }
    let rest = if rest.is_empty() { rest } else { format!(" {rest}") };
    written.with(&name) + &rest
}

fn mssql(mut written: Written) -> String {
    let path: Vec<String> = written.name.split('.').map(|part| unquote(part.trim())).collect();
    // `sys.int` is the same as `int`, and the others with a schema belong to somebody.
    if path.len() > 1 && !path[0].eq_ignore_ascii_case("sys") {
        return path.iter().map(|name| identifier(Engine::SqlServer, name)).collect::<Vec<_>>().join(".");
    }
    let name = path.last().map(|name| name.to_lowercase()).unwrap_or_default();
    let name = match name.as_str() {
        "integer" => "int",
        "dec" => "decimal",
        "character" => "char",
        "character varying" | "char varying" => "varchar",
        "national character varying" | "national char varying" => "nvarchar",
        "national character" | "national char" => "nchar",
        "binary varying" => "varbinary",
        "double precision" => "float",
        "timestamp" => "rowversion",
        name => name,
    };
    match name {
        "varchar" | "char" | "nvarchar" | "nchar" | "binary" | "varbinary" => match written.arguments.first_mut() {
            Some(length) => *length = length.to_lowercase(),
            None => written.arguments.push("1".into()),
        },
        "decimal" | "numeric" => {
            let missing = ["18", "0"].into_iter().skip(written.arguments.len());
            written.arguments.extend(missing.map(str::to_owned).collect::<Vec<_>>());
        }
        "datetime2" | "datetimeoffset" | "time" if written.arguments.is_empty() => written.arguments.push("7".into()),
        "float" => match written.arguments.pop().and_then(|digits| digits.parse::<u32>().ok()) {
            Some(digits) if digits < 25 => return "real".into(),
            _ => written.arguments.clear(),
        },
        _ => {}
    }
    written.with(name)
}
