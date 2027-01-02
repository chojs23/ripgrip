//! Gives a schema that somebody has written by hand the words of a server.

use std::collections::BTreeMap;

use super::{
    column::{Column, column},
    meaning::{meaning, same, same_query},
    reader::{argument_types, foreign_key},
    types::type_name,
};
use crate::{
    ColumnInfo, Engine, Schema, Table,
    copy::string_value,
    structure::{Kind, Object, Part, PartKind, Structure, read_check, read_foreign_key, read_index, take_apart},
    words::Words,
};

/// Takes over the SQL of the other one for all that means the same in both. What is left really differs.
pub(crate) fn adopt(written: &mut Structure, server: &Structure) {
    let engine = written.engine;
    // Both lay out the text in their own way, and the files went through the same program.
    if matches!(engine, Engine::Sqlite | Engine::DuckDb) {
        return;
    }
    for object in &mut written.objects {
        let types = |object: &Object| argument_types(engine, &format!("({})", object.arguments));
        let own_types = types(object);
        let is_same = |other: &&Object| {
            (other.kind == object.kind || other.kind.is_view() && object.kind.is_view())
                && other.name == object.name
                && types(other) == own_types
        };
        let Some(other) = server.objects.iter().find(is_same) else { continue };
        object.arguments.clone_from(&other.arguments);
        let is_equal = match object.kind {
            Kind::Table => false,
            Kind::View | Kind::MaterializedView => {
                let columns = table_of(&mut written.schema, &object.name)
                    .map(|table| table.columns.iter().map(|info| info.name.clone()).collect::<Vec<_>>());
                let (mine, theirs) = (view(engine, &object.sql), view(engine, &other.sql));
                // CockroachDB always writes the names of the columns, even if they are those of the query.
                // Oracle does so for a view. For a materialized one, it is silent about them, as PostgreSQL is.
                let has_columns = |names: &[String]| {
                    let view = server.schema.tables.iter().find(|table| table.name == other.name);
                    view.is_some_and(|view| view.columns.iter().map(|info| &info.name).eq(names))
                };
                let is_silent = theirs.0.is_empty() && other.kind == Kind::MaterializedView;
                let is_told = mine.0 == theirs.0
                    || mine.0.is_empty() && columns.as_ref() == Some(&theirs.0)
                    || is_silent && has_columns(&mine.0);
                object.kind == other.kind && is_told && same_query(engine, mine.1, theirs.1)
            }
            Kind::Function | Kind::Procedure => {
                let (mine, theirs) = (routine(engine, &object.sql), routine(engine, &other.sql));
                mine == theirs || engine == Engine::Mysql && mine.1 == without_charset(&mine.1, &theirs.1)
            }
            Kind::Sequence => sequence(engine, &object.sql) == sequence(engine, &other.sql),
            Kind::Type => type_parts(engine, &object.sql) == type_parts(engine, &other.sql),
        };
        if is_equal {
            object.sql.clone_from(&other.sql);
        }
        adopt_columns(engine, object, other, &mut written.schema, &server.schema);
        adopt_parts(engine, object, other, &server.schema.name);
    }
}

/// The names of the columns, if somebody has written them, and the query with the options in front of it. What stands
/// before the name is only written by MySQL, such as `ALGORITHM=UNDEFINED`.
fn view(engine: Engine, sql: &str) -> (Vec<String>, &str) {
    let mut words = Words::new(engine, sql);
    words.take_until(&["VIEW"]);
    words.at += 1;
    words.path();
    let columns = words.take_group().map(|group| {
        let words = Words::new(engine, group);
        let names = words.tokens.iter().filter(|token| token.kind != ripgrip_sql::TokenKind::Punct);
        names.map(|token| ripgrip_sql::name_of(&group[token.range()], engine.dialect())).collect()
    });
    let query = words.rest();
    // Oracle forgets the name.
    let is_name = |at: &usize| {
        ["WITH CHECK OPTION CONSTRAINT", "WITH READ ONLY CONSTRAINT"].iter().any(|end| words.is_at(*at, end))
    };
    let end = (words.at..words.tokens.len()).find(is_name).filter(|_| engine == Engine::Oracle);
    (columns.unwrap_or_default(), end.map_or(query, |at| words.text(words.at..at + 3)))
}

/// MySQL writes the character set behind each text type of a routine, if nobody else has.
fn without_charset(mine: &[String], theirs: &[String]) -> Vec<String> {
    let mut plain = Vec::with_capacity(theirs.len());
    let mut words = theirs.iter();
    let is_told = mine.iter().any(|word| word == "charset" || word == "collate");
    while let Some(word) = words.next() {
        match word.as_str() {
            "charset" | "collate" if !is_told => _ = words.next(),
            _ => plain.push(word.clone()),
        }
    }
    plain
}

fn table_of<'a>(schema: &'a mut Schema, name: &str) -> Option<&'a mut Table> {
    schema.tables.iter_mut().find(|table| table.name == name)
}

fn adopt_columns(engine: Engine, object: &mut Object, other: &Object, written: &mut Schema, server: &Schema) {
    let Some(table) = table_of(written, &object.name) else { return };
    let Some(known) = server.tables.iter().find(|table| table.name == other.name) else { return };
    for part in object.parts.iter_mut().filter(|part| part.kind == PartKind::Column) {
        let is_it = |name: &str| {
            if engine.is_postgres_like() { name == part.name } else { name.eq_ignore_ascii_case(&part.name) }
        };
        let Some(now) = other.parts(PartKind::Column).find(|now| is_it(&now.name)) else { continue };
        let info = table.columns.iter_mut().find(|info| is_it(&info.name));
        let (Some(info), Some(known)) = (info, known.columns.iter().find(|info| is_it(&info.name))) else { continue };
        let (Some(mut mine), Some(theirs)) = (column(engine, &part.sql), column(engine, &now.sql)) else { continue };
        // A key says it as well.
        mine.info.not_null |= info.not_null;
        if same_column(engine, &mine, &theirs, known) {
            *part = now.clone();
            *info = known.clone();
            continue;
        }
        // Whatever is the same is no reason for a statement of its own.
        if mine.info.type_name == theirs.info.type_name {
            info.type_name.clone_from(&known.type_name);
        }
        if same_default(engine, &mine.info, &theirs.info) {
            info.default.clone_from(&known.default);
        }
        if same_attributes(engine, &mine.info, &theirs.info) {
            info.attributes.clone_from(&known.attributes);
        }
        info.default_name = info.default_name.take().or(known.default_name.clone());
    }
}

fn same_column(engine: Engine, mine: &Column, theirs: &Column, known: &ColumnInfo) -> bool {
    let not_null = theirs.info.not_null || known.not_null || known.primary_key;
    let is_told = engine.is_postgres_like() || engine == Engine::Oracle;
    let always = |column: &Column| is_told && column.info.identity && column.is_always;
    (mine.info.type_name == theirs.info.type_name || mine.info.generated)
        && mine.info.not_null == not_null
        && mine.info.identity == theirs.info.identity
        && always(mine) == always(theirs)
        && (mine.info.generated, mine.is_stored) == (theirs.info.generated, theirs.is_stored)
        && same_default(engine, &mine.info, &theirs.info)
        && same_attributes(engine, &mine.info, &theirs.info)
        && (engine != Engine::Mysql
            || mine.info.comment.as_deref().unwrap_or("") == theirs.info.comment.as_deref().unwrap_or(""))
}

fn same_default(engine: Engine, a: &ColumnInfo, b: &ColumnInfo) -> bool {
    match (&a.default, &b.default) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            // MySQL writes numbers and `true` as text: `DEFAULT '1'`.
            let plain = |sql: &str| {
                let words = meaning(engine, sql);
                let word = |word: String| match word.trim_start_matches('\'') {
                    "true" => "1".to_owned(),
                    "false" => "0".to_owned(),
                    // `0.00` for `0` in a column with two digits
                    plain if plain.contains('.') && plain.parse::<f64>().is_ok() => {
                        plain.trim_end_matches('0').trim_end_matches('.').to_owned()
                    }
                    plain => plain.to_owned(),
                };
                if engine == Engine::Mysql { words.into_iter().map(word).collect() } else { words }
            };
            plain(a) == plain(b)
        }
        _ => false,
    }
}

fn same_attributes(engine: Engine, a: &ColumnInfo, b: &ColumnInfo) -> bool {
    let read = |info: &ColumnInfo| {
        let mut found = BTreeMap::new();
        let sql = info.attributes.clone().unwrap_or_default();
        let mut words = Words::new(engine, &sql);
        while !words.is_done() {
            let key =
                ["COLLATE", "CHARACTER SET", "CHARSET", "ON UPDATE", "SRID"].into_iter().find(|key| words.take(key));
            let start = words.at;
            words.at += 1;
            words.take_until(&["COLLATE", "CHARACTER SET", "CHARSET", "ON UPDATE", "SRID"]);
            let value = meaning(engine, words.text(start..words.at)).concat();
            let value = value.strip_prefix("pg_catalog.").map(str::to_owned).unwrap_or(value);
            found.insert(if key == Some("CHARSET") { "CHARACTER SET" } else { key.unwrap_or_default() }, value);
        }
        found
    };
    let (mut a, mut b) = (read(a), read(b));
    // A server names the character set together with the collation, which says it already.
    for found in [&mut a, &mut b] {
        if found.contains_key("COLLATE") {
            found.remove("CHARACTER SET");
        }
        // The column has the collation of its database then, and the server does not say so.
        found.retain(|key, value| (*key, value.as_str()) != ("COLLATE", "default"));
    }
    a == b
}

fn adopt_parts(engine: Engine, object: &mut Object, other: &Object, schema: &str) {
    let mut taken: Vec<&Part> = Vec::new();
    for part in object.parts.iter_mut().filter(|part| part.kind != PartKind::Column) {
        let is_same = |now: &&Part| {
            let is_free = part.made_up_name.is_some()
                && matches!(part.kind, PartKind::Key | PartKind::Check | PartKind::ForeignKey);
            let is_it = now.name.eq_ignore_ascii_case(&part.name) || is_free;
            now.kind == part.kind && is_it && !taken.contains(now) && same_part(engine, part, now, schema)
        };
        // One with the same name first, as two constraints can say the same.
        let named = other.parts.iter().filter(|now| now.name == part.name).find(is_same);
        if let Some(now) = named.or_else(|| other.parts.iter().find(is_same)) {
            taken.push(now);
            *part = now.clone();
        }
    }
    if engine == Engine::Mysql {
        // MySQL makes an index for each foreign key by itself if there is none.
        let keys: Vec<String> = object
            .parts(PartKind::ForeignKey)
            .filter_map(|part| Some(foreign_key(engine, &part.sql, schema)?.0.join(",")))
            .collect();
        let is_for_key = |part: &&Part| {
            let index = read_index(engine, &part.sql).filter(|index| !index.unique);
            index.is_some_and(|index| keys.contains(&index.columns.join(",")))
                && !object.parts(PartKind::Index).any(|own| own.name == part.name)
        };
        let made: Vec<Part> = other.parts(PartKind::Index).filter(is_for_key).cloned().collect();
        object.parts.extend(made);
    }
}

fn same_part(engine: Engine, mine: &Part, theirs: &Part, schema: &str) -> bool {
    match mine.kind {
        PartKind::ForeignKey => {
            let read = |sql: &str| {
                let (columns, (target_schema, table), targets, _) = foreign_key(engine, sql, schema)?;
                let rules = read_foreign_key(engine, sql)?.rules;
                Some((columns, target_schema.to_lowercase(), table, targets, rules))
            };
            let (Some(mine), Some(theirs)) = (read(&mine.sql), read(&theirs.sql)) else { return false };
            let has_targets = !mine.3.is_empty() && !theirs.3.is_empty();
            (mine.0, mine.1, mine.2, mine.4) == (theirs.0, theirs.1, theirs.2, theirs.4)
                && (!has_targets || mine.3 == theirs.3)
        }
        PartKind::Check => match (read_check(engine, &mine.sql), read_check(engine, &theirs.sql)) {
            (Some(a), Some(b)) => {
                same(engine, &a.condition, &b.condition) && a.options.eq_ignore_ascii_case(&b.options)
            }
            _ => false,
        },
        PartKind::Key => key(engine, &mine.sql) == key(engine, &theirs.sql),
        PartKind::Index => {
            let (Some(a), Some(b)) = (read_index(engine, &mine.sql), read_index(engine, &theirs.sql)) else {
                return false;
            };
            let list = |names: &[String]| names.iter().map(|name| meaning(engine, name)).collect::<Vec<_>>();
            a.unique == b.unique
                && a.details.method.eq_ignore_ascii_case(&b.details.method)
                && list(&a.columns) == list(&b.columns)
                && list(&a.details.include) == list(&b.details.include)
                && same(engine, &a.details.filter, &b.details.filter)
                && same(engine, &a.details.options, &b.details.options)
                && a.details.comment == b.details.comment
        }
        PartKind::Trigger => {
            let plain = |sql: &str| {
                let words = meaning(engine, sql);
                let mut plain: Vec<String> = Vec::with_capacity(words.len());
                for word in words {
                    let follows = plain.last().is_some_and(|last| last == "execute");
                    plain.push(if follows && word == "procedure" { "function".into() } else { word });
                }
                if plain.get(1..3).is_some_and(|words| words == ["or", "replace"]) {
                    plain.drain(1..3);
                }
                plain
            };
            plain(&mine.sql) == plain(&theirs.sql)
        }
        PartKind::Comment => {
            let text = |sql: &str| {
                let words = Words::new(engine, sql);
                let last = words.tokens.iter().rfind(|token| token.kind == ripgrip_sql::TokenKind::String)?;
                string_value(engine, &sql[last.range()])
            };
            mine.sql == theirs.sql || engine.is_postgres_like() && text(&mine.sql) == text(&theirs.sql)
        }
        PartKind::Options => same_options(engine, &mine.sql, &theirs.sql),
        PartKind::Owner => same(engine, &mine.sql, &theirs.sql),
        PartKind::Column | PartKind::Counter => false,
    }
}

/// A primary key or something unique, without its name and without what goes without saying.
fn key(engine: Engine, sql: &str) -> Vec<String> {
    let mut words = Words::new(engine, sql);
    if words.take("CONSTRAINT") {
        words.name();
    }
    let is_primary = words.is_at(words.at, "PRIMARY KEY");
    let usual = if is_primary { "clustered" } else { "nonclustered" };
    let mut plain = meaning(engine, words.rest());
    plain.retain(|word| engine != Engine::SqlServer || word != usual);
    if let Some(at) = plain.windows(2).position(|pair| pair == ["using", "btree"]) {
        plain.drain(at..at + 2);
    }
    plain
}

fn same_options(engine: Engine, mine: &str, theirs: &str) -> bool {
    if engine.is_postgres_like() {
        let plain = |sql: &str| {
            let mut words = Words::new(engine, sql);
            let mut kept = String::new();
            while !words.is_done() {
                kept += words.take_until(&["WITH (", "TABLESPACE", "USING HEAP"]);
                kept += " ";
                if words.take("WITH") {
                    words.take_group();
                } else if words.take("TABLESPACE") || words.take("USING") {
                    words.at += 1;
                }
            }
            // The bounds of a partition: a day is its first moment.
            let word = |word: String| word.strip_suffix(" 00:00:00").map(str::to_owned).unwrap_or(word);
            meaning(engine, &kept).into_iter().map(word).collect::<Vec<_>>()
        };
        // Only CockroachDB has more to say about a table than the files know.
        return plain(mine) == plain(theirs) || engine == Engine::Cockroach && mine.is_empty();
    }
    let read = |sql: &str| {
        let mut words = Words::new(engine, sql);
        let mut found = BTreeMap::new();
        while !words.is_done() {
            if words.is_at(words.at, "PARTITION BY") {
                found.insert("partition".to_owned(), meaning(engine, words.rest()).join(" "));
                break;
            }
            words.take("DEFAULT");
            words.take(",");
            let key = if words.take("CHARACTER SET") { "charset".into() } else { words.word(words.at).to_lowercase() };
            words.at += usize::from(key != "charset" || words.is_at(words.at, "CHARSET"));
            words.take("=");
            let value = meaning(engine, words.text(words.at..words.at + 1)).concat();
            words.at += 1;
            found.insert(key, if value == "utf8" { "utf8mb3".into() } else { value });
        }
        found
    };
    let (mine, theirs) = (read(mine), read(theirs));
    // What a server adds to each table without being asked.
    let is_usual = |key: &str| matches!(key, "engine" | "charset" | "collate" | "page_checksum" | "transactional");
    mine.iter().all(|(key, value)| theirs.get(key) == Some(value))
        && theirs.keys().all(|key| mine.contains_key(key) || is_usual(key))
}

/// The arguments, the options in one order, and the body.
fn routine(engine: Engine, sql: &str) -> (Vec<String>, Vec<String>, String) {
    let mut words = Words::new(engine, sql);
    words.take_until(&["FUNCTION", "PROCEDURE", "PROC"]);
    words.at += 1;
    words.path();
    if !engine.is_postgres_like() {
        return (Vec::new(), meaning(engine, words.rest()), String::new());
    }
    const OPTIONS: [&str; 20] = [
        "RETURNS",
        "LANGUAGE",
        "IMMUTABLE",
        "STABLE",
        "VOLATILE",
        "STRICT",
        "CALLED",
        "SECURITY",
        "EXTERNAL",
        "PARALLEL",
        "COST",
        "ROWS",
        "LEAKPROOF",
        "NOT LEAKPROOF",
        "SET",
        "WINDOW",
        "SUPPORT",
        "TRANSFORM",
        "AS",
        "RETURN",
    ];
    let arguments = words.take_group().unwrap_or_default();
    let mut names = meaning(engine, arguments);
    names.retain(|word| word == "out" || word == "inout" || word == "variadic");
    names.push(argument_types(engine, arguments));
    names.extend(argument_names(engine, arguments));
    let (mut options, mut body) = (Vec::new(), String::new());
    while !words.is_done() {
        if words.take("AS") {
            let word = words.word(words.at);
            body = dollar_text(word).or_else(|| string_value(engine, word)).unwrap_or_else(|| words.rest().to_owned());
            words.at += 1;
            continue;
        }
        let start = words.at;
        words.take("NOT");
        words.at += 1;
        words.take_until(&OPTIONS);
        let option = words.text(start..words.at);
        let option = match option.get(..8).filter(|word| word.eq_ignore_ascii_case("returns ")) {
            Some(_) if option[8..].trim_start().to_uppercase().starts_with("TABLE") => {
                meaning(engine, option).join(" ")
            }
            Some(_) if option.eq_ignore_ascii_case("returns null on null input") => "strict".to_owned(),
            Some(_) => format!("returns {}", type_name(engine, &option[8..])),
            None => meaning(engine, option).join(" "),
        };
        options.push(option);
    }
    let usual =
        ["volatile", "called on null input", "security invoker", "parallel unsafe", "cost 100", "not leakproof"];
    options.retain(|option| !usual.contains(&option.as_str()));
    options.sort();
    // CockroachDB writes the body in its own way.
    let body = if engine == Engine::Cockroach { meaning(engine, &body).join(" ") } else { body.trim().to_owned() };
    (names, options, body)
}

/// The names of the arguments and their defaults, which are not a part of the types.
fn argument_names(engine: Engine, group: &str) -> Vec<String> {
    let Some(inner) = group.get(1..group.len().saturating_sub(1)) else { return Vec::new() };
    let read = |mut argument: Words| {
        argument.skip(&["IN", "OUT", "INOUT", "VARIADIC"]);
        let sql = argument.take_until(&["DEFAULT", "="]).to_owned();
        argument.skip(&["DEFAULT", "="]);
        let name = crate::template::parameter_name(&sql).unwrap_or_default();
        format!("{name}={}", meaning(engine, argument.rest()).join(" "))
    };
    Words::new(engine, inner).parts().into_iter().map(read).collect()
}

/// What is between `$$` and `$$`, or between `$body$` and `$body$`.
fn dollar_text(sql: &str) -> Option<String> {
    let rest = sql.strip_prefix('$')?;
    let quote = &sql[..rest.find('$')? + 2];
    Some(sql.strip_prefix(quote)?.strip_suffix(quote)?.to_owned())
}

/// All numbers of a sequence, also those that nobody has written.
pub(super) fn sequence(engine: Engine, sql: &str) -> [String; 7] {
    let mut words = Words::new(engine, sql);
    words.take_until(&["SEQUENCE"]);
    words.at += 1;
    words.path();
    let [mut kind, mut step, mut least, mut most, mut start, mut cache, mut cycle] = [const { String::new() }; 7];
    let number = |words: &mut Words| {
        let start = words.at;
        words.take("-");
        words.at += 1;
        words.text(start..words.at).replace(' ', "")
    };
    while !words.is_done() {
        if words.take("AS") {
            kind = type_name(
                engine,
                words.take_until(&["START", "INCREMENT", "MINVALUE", "MAXVALUE", "NO", "CACHE", "CYCLE", "OWNED"]),
            );
        } else if words.take("INCREMENT") {
            words.take("BY");
            step = number(&mut words);
        } else if words.take("MINVALUE") {
            least = number(&mut words);
        } else if words.take("MAXVALUE") {
            most = number(&mut words);
        } else if words.take("START") {
            words.take("WITH");
            start = number(&mut words);
        } else if words.take("CACHE") {
            cache = number(&mut words);
        } else if words.take("CYCLE") {
            cycle = "cycle".into();
        } else if words.take("NO CYCLE") {
            cycle.clear();
        } else {
            words.at += 1;
        }
    }
    let or = |value: String, usual: &str| if value.is_empty() { usual.to_owned() } else { value };
    let kind = or(kind, "bigint");
    let step = or(step, "1");
    let is_down = step.starts_with('-');
    let (lowest, highest) = match kind.as_str() {
        "smallint" => ("-32768", "32767"),
        "integer" | "int" => ("-2147483648", "2147483647"),
        _ => ("-9223372036854775808", "9223372036854775807"),
    };
    if engine == Engine::Oracle {
        // Where it started is gone, as the server only knows how far it has come.
        let (lowest, highest) = (format!("-{}", "9".repeat(27)), "9".repeat(28));
        let least = or(least, if is_down { &lowest } else { "1" });
        let most = or(most, if is_down { "-1" } else { &highest });
        let cache = if words.has("NOCACHE") { "0".into() } else { or(cache, "20") };
        return [String::new(), step, least, most, String::new(), cache, cycle];
    }
    let from_one = engine != Engine::SqlServer;
    let least = or(least, if from_one && !is_down { "1" } else { lowest });
    let most = or(most, if from_one && is_down { "-1" } else { highest });
    let start = or(start, if is_down { &most } else { &least });
    // SQL Server chooses this by itself, and its structure does not have it.
    let cache = if engine == Engine::SqlServer { String::new() } else { or(cache, "1") };
    [kind, step, least, most, start, cache, cycle]
}

/// The type of a domain, and what counts for it. PostgreSQL makes up names for the checks, which do not matter.
fn domain(engine: Engine, mut words: Words) -> Vec<String> {
    const OPTIONS: [&str; 7] = ["NOT NULL", "NULL", "DEFAULT", "CHECK", "CONSTRAINT", "COLLATE", "NOT VALID"];
    words.take("AS");
    let mut plain = vec![type_name(engine, words.take_until(&OPTIONS))];
    while !words.is_done() {
        if words.take("CONSTRAINT") {
            words.name();
        }
        let start = words.at;
        words.at += 1;
        words.take_until(&OPTIONS);
        let option = meaning(engine, words.text(start..words.at)).join(" ");
        plain.extend((option != "null").then_some(option));
    }
    plain[1..].sort();
    plain
}

/// `CREATE TYPE place AS (x int, y int)` with the usual names of the types.
fn type_parts(engine: Engine, sql: &str) -> Vec<String> {
    let mut words = Words::new(engine, sql);
    words.take_until(&["TYPE", "DOMAIN"]);
    words.at += 1;
    words.path();
    if words.is_at(words.at, "AS (")
        && let Some((clauses, _)) = take_apart(words.rest(), engine.dialect())
    {
        let read = |clause: &str| {
            column(engine, clause).map(|column| format!("{} {}", column.info.name, column.info.type_name))
        };
        return clauses.into_iter().filter_map(read).collect();
    }
    if engine.is_postgres_like() && sql.to_uppercase().contains("DOMAIN") {
        return domain(engine, words);
    }
    if words.take("FROM") || !words.is_at(words.at, "AS ENUM") && !words.is_at(words.at, "AS RANGE") && words.take("AS")
    {
        let name = type_name(engine, words.take_until(&["NULL", "NOT", "DEFAULT", "CHECK", "CONSTRAINT", "COLLATE"]));
        let mut rest = meaning(engine, words.rest());
        rest.retain(|word| word != "null" || engine != Engine::SqlServer);
        rest.insert(0, name);
        return rest;
    }
    meaning(engine, words.rest())
}
