//! Reads the clause of a column.

use super::types::type_name;
use crate::{
    ColumnInfo, Engine,
    clickhouse::{never_null, nullable},
    copy::string_value,
    words::Words,
};

/// What can come behind the type of a column.
const OPTIONS: [&str; 32] = [
    "CONSTRAINT",
    "NOT",
    "NULL",
    "DEFAULT",
    "PRIMARY",
    "UNIQUE",
    "KEY",
    "CHECK",
    "REFERENCES",
    "GENERATED",
    "COLLATE",
    "AS",
    "IDENTITY",
    "AUTO_INCREMENT",
    "COMMENT",
    "ON",
    "CHARACTER SET",
    "CHARSET",
    "STORAGE",
    "COMPRESSION",
    "VIRTUAL",
    "STORED",
    "PERSISTED",
    "INVISIBLE",
    "VISIBLE",
    "SPARSE",
    "ROWGUIDCOL",
    "MASKED",
    "SRID",
    "DEFERRABLE",
    "INITIALLY",
    "ENCODE",
];

const OPTIONS_OF_ORACLE: [&str; 17] = [
    "CONSTRAINT",
    "NOT NULL",
    "NULL",
    "DEFAULT",
    "PRIMARY KEY",
    "UNIQUE",
    "CHECK",
    "REFERENCES",
    "GENERATED",
    "COLLATE",
    "AS",
    "INVISIBLE",
    "VISIBLE",
    "ENABLE",
    "DISABLE",
    "ENCRYPT",
    "SORT",
];

const OPTIONS_OF_CLICKHOUSE: [&str; 15] = [
    "NOT",
    "NULL",
    "DEFAULT",
    "MATERIALIZED",
    "ALIAS",
    "EPHEMERAL",
    "PRIMARY",
    "COLLATE",
    "COMMENT",
    "CODEC",
    "STATISTICS",
    "TTL",
    "SETTINGS",
    "FIRST",
    "AFTER",
];

pub(super) struct Column {
    pub info: ColumnInfo,
    /// The clause without the constraints that stand in it.
    pub sql: String,
    /// The numbers always come from the server, and nobody can give another one.
    pub is_always: bool,
    /// The computed value is kept.
    pub is_stored: bool,
    /// The keys and checks that stand here as well.
    pub constraints: Vec<Constraint>,
    /// It takes its numbers from a sequence that belongs to it, as `serial` says.
    pub is_serial: bool,
    /// Somebody has written that it can be empty, and not only left out the opposite.
    pub says_null: bool,
}

pub(super) struct Constraint {
    pub name: Option<String>,
    /// As for the whole table, without the name.
    pub sql: String,
}

pub(super) fn column(engine: Engine, sql: &str) -> Option<Column> {
    let options: &[&str] = match engine {
        Engine::ClickHouse => &OPTIONS_OF_CLICKHOUSE,
        Engine::Oracle => &OPTIONS_OF_ORACLE,
        _ => &OPTIONS,
    };
    let mut words = Words::new(engine, sql);
    let name = words.name()?;
    let quoted = words.text(0..1).to_owned();
    let type_sql = words.take_until(options);
    let mut column = Column {
        info: ColumnInfo { type_name: type_name(engine, type_sql), name, ..ColumnInfo::default() },
        sql: String::new(),
        is_always: false,
        is_stored: false,
        constraints: Vec::new(),
        is_serial: false,
        says_null: false,
    };
    let mut pieces = vec![quoted.clone()];
    match serial(engine, &column.info.type_name) {
        Some(plain) => {
            column.info.type_name = plain.to_owned();
            (column.is_serial, column.info.not_null) = (engine != Engine::Mysql, true);
            column.info.identity = engine == Engine::Mysql;
            pieces.push(plain.to_owned());
        }
        None => pieces.push(type_sql.to_owned()),
    }
    let mut attributes = Vec::new();
    while !words.is_done() {
        let start = words.at;
        let name = if words.take("CONSTRAINT") { words.name() } else { None };
        let mut constraint = |sql: String| column.constraints.push(Constraint { name: name.clone(), sql });
        if words.take("PRIMARY KEY") || engine == Engine::Mysql && words.take("KEY") {
            let how = words.take_until(options);
            let is_clustered = how.to_uppercase().ends_with("CLUSTERED");
            let how = if is_clustered { format!("{how} ") } else { String::new() };
            constraint(format!("PRIMARY KEY {how}({quoted})"));
            column.info.not_null = true;
            continue;
        }
        if words.take("UNIQUE") {
            words.take("KEY");
            let how = words.take_until(options);
            let how = if how.to_uppercase().ends_with("CLUSTERED") { format!("{how} ") } else { String::new() };
            constraint(format!("UNIQUE {how}({quoted})"));
            continue;
        }
        if words.take("CHECK") {
            let condition = words.take_group().unwrap_or_default();
            let from = words.at;
            words.skip(&["NO INHERIT", "NOT VALID", "NOT ENFORCED", "ENFORCED"]);
            let how = words.text(from..words.at);
            constraint(format!("CHECK {condition} {how}").trim_end().to_owned());
            continue;
        }
        if words.take("REFERENCES") {
            let from = words.at;
            words.path();
            words.take_group();
            while words.take("ON DELETE") || words.take("ON UPDATE") {
                words.skip(&["NO ACTION", "RESTRICT", "CASCADE", "SET NULL", "SET DEFAULT"]);
                words.take_group();
            }
            words.skip(&["MATCH FULL", "MATCH SIMPLE", "MATCH PARTIAL", "NOT FOR REPLICATION", "NOT VALID"]);
            words.skip(&["NOT DEFERRABLE", "DEFERRABLE", "INITIALLY DEFERRED", "INITIALLY IMMEDIATE"]);
            let target = words.text(from..words.at);
            constraint(format!("FOREIGN KEY ({quoted}) REFERENCES {target}"));
            continue;
        }
        let info = &mut column.info;
        if words.take("NOT NULL") {
            info.not_null = true;
        } else if words.take("NULL") {
            column.says_null = true;
        } else if words.take("DEFAULT") {
            let from = words.at;
            // For Oracle, this is a part of the default.
            words.skip(&["ON NULL FOR INSERT ONLY", "ON NULL FOR INSERT AND UPDATE", "ON NULL"]);
            // The first word can be `NULL`, and more of them can only follow behind an operator.
            if words.take_group().is_none() {
                words.at += 1;
            }
            words.take_until(options);
            let default = words.text(from..words.at);
            info.default = (!default.eq_ignore_ascii_case("null")).then(|| default.to_owned());
            info.default_is_named = name.is_some();
            info.default_name = name;
        } else if words.take("GENERATED") {
            column.is_always = words.take("ALWAYS");
            words.skip(&["BY DEFAULT", "ON NULL"]);
            words.take("AS");
            if words.take("IDENTITY") {
                info.identity = true;
                // The server does not put the options into parentheses.
                if words.take_group().is_none() && engine == Engine::Oracle {
                    words.take_until(options);
                }
            } else {
                computed(&mut words, info, &mut column.is_stored);
            }
        } else if words.take("EPHEMERAL") || engine == Engine::Oracle && words.take("INVISIBLE") {
            // ClickHouse only takes it in an `INSERT`, and nobody can read it. Oracle does not show it.
            return None;
        } else if engine == Engine::ClickHouse && (words.take("MATERIALIZED") || words.take("ALIAS")) {
            words.at += 1;
            words.take_until(options);
            info.generated = true;
        } else if words.take("AS") {
            computed(&mut words, info, &mut column.is_stored);
        } else if words.take("IDENTITY") {
            info.identity = true;
            words.take_group();
        } else if words.take("AUTO_INCREMENT") {
            info.identity = true;
        } else if words.take("COMMENT") {
            info.comment = string_value(engine, words.word(words.at));
            words.at += 1;
        } else {
            words.at += 1;
            words.take_until(options);
            // The catalog of Oracle does not have them.
            if engine != Engine::Oracle {
                attributes.push(words.text(start..words.at).to_owned());
            }
        }
        pieces.push(words.text(start..words.at).to_owned());
    }
    if engine == Engine::ClickHouse {
        let info = &mut column.info;
        if column.says_null {
            info.type_name = nullable(&info.type_name);
        }
        info.not_null = never_null(&info.type_name) == info.type_name;
    }
    column.info.attributes = (!attributes.is_empty()).then(|| attributes.join(" "));
    pieces.retain(|piece| !piece.is_empty());
    column.sql = pieces.join(" ");
    Some(column)
}

fn computed(words: &mut Words, info: &mut ColumnInfo, is_stored: &mut bool) {
    let expression = words.take_group().unwrap_or_default();
    info.default =
        Some(expression.strip_prefix('(').and_then(|sql| sql.strip_suffix(')')).unwrap_or(expression).into());
    info.generated = true;
    *is_stored = words.take("STORED") || words.take("PERSISTED");
    words.take("VIRTUAL");
}

/// The type that is really behind these short names.
fn serial(engine: Engine, type_name: &str) -> Option<&'static str> {
    Some(match (engine, type_name) {
        (Engine::Mysql, "serial") => "bigint unsigned",
        (Engine::Cockroach, "serial" | "serial2" | "serial4" | "serial8" | "smallserial" | "bigserial") => "bigint",
        (Engine::Postgres, "serial" | "serial4") => "integer",
        (Engine::Postgres, "bigserial" | "serial8") => "bigint",
        (Engine::Postgres, "smallserial" | "serial2") => "smallint",
        _ => return None,
    })
}
