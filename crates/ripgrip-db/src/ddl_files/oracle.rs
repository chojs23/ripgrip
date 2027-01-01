//! What an Oracle server and its tools write into a definition besides the structure: where the rows are, how large the
//! pages are, and much that is usual anyway. A comparison would only show noise, so all of this goes away here.

use crate::{Engine, complete::identifier, words::Words};

const ENGINE: Engine = Engine::Oracle;

/// The name as the server shows it: `"ID"` is `ID`.
fn next_name(words: &mut Words) -> String {
    words.name().map(|name| identifier(ENGINE, &name)).unwrap_or_default()
}

/// What counts behind the columns of a table.
pub(super) fn table_options(sql: &str) -> String {
    let mut words = Words::new(ENGINE, sql);
    let mut kept = Vec::new();
    while !words.is_done() {
        if words.take("ON COMMIT PRESERVE ROWS") {
            kept.push("ON COMMIT PRESERVE ROWS".to_owned());
        } else if words.take("ON COMMIT DELETE ROWS") {
            kept.push("ON COMMIT DELETE ROWS".to_owned());
        } else if words.take("ORGANIZATION INDEX") {
            kept.push("ORGANIZATION INDEX".to_owned());
        } else if words.take("NESTED TABLE") {
            let column = next_name(&mut words);
            words.take("STORE AS");
            kept.push(format!("NESTED TABLE {column} STORE AS {}", next_name(&mut words)));
        } else if words.take("PARTITION BY") {
            break;
        } else if words.take_group().is_none() {
            words.at += 1;
        }
    }
    kept.join(" ")
}

/// A key or a check without its index and without `ENABLE`.
pub(super) fn rule(sql: &str) -> String {
    const ENDS: [&str; 10] = [
        "USING INDEX",
        "NOT DEFERRABLE",
        "DEFERRABLE",
        "INITIALLY",
        "RELY",
        "NORELY",
        "ENABLE",
        "DISABLE",
        "VALIDATE",
        "NOVALIDATE",
    ];
    let mut words = Words::new(ENGINE, sql);
    let mut rule = words.take_until(&ENDS).to_owned();
    let is_deferrable = words.has("DEFERRABLE") && !words.has("NOT DEFERRABLE");
    if is_deferrable {
        rule += if words.has("INITIALLY DEFERRED") { " DEFERRABLE INITIALLY DEFERRED" } else { " DEFERRABLE" };
    }
    rule += match (words.has("DISABLE"), words.has("VALIDATE"), words.has("NOVALIDATE")) {
        (true, true, _) => " DISABLE VALIDATE",
        (true, ..) => " DISABLE",
        (_, _, true) => " NOVALIDATE",
        _ => "",
    };
    rule
}

/// An index from its columns on.
pub(super) fn index(sql: &str) -> String {
    let mut words = Words::new(ENGINE, sql);
    let mut index = words.take_group().unwrap_or_default().to_owned();
    while !words.is_done() {
        let start = words.at;
        if words.take("INDEXTYPE IS") {
            words.path();
            if words.take("PARAMETERS") {
                words.take_group();
            }
        } else if !words.take("REVERSE") && !words.take("INVISIBLE") {
            if words.take_group().is_none() {
                words.at += 1;
            }
            continue;
        }
        index += " ";
        index += words.text(start..words.at);
    }
    index
}

/// A materialized view behind its name, in the order of the server.
pub(super) fn materialized_view(sql: &str) -> String {
    let mut words = Words::new(ENGINE, sql);
    let columns = words.take_group().map(|group| format!(" {group}")).unwrap_or_default();
    let (mut build, mut refresh, mut rewrite) = ("", "REFRESH FORCE ON DEMAND".to_owned(), "");
    let mut is_told = false;
    while !words.is_done() && !words.take("AS") {
        if words.take("ON PREBUILT TABLE") {
            build = "ON PREBUILT TABLE\n";
        } else if words.take("NEVER REFRESH") {
            refresh = "NEVER REFRESH".into();
        } else if !is_told && words.take("REFRESH") {
            // The word also ends `DISABLE CONCURRENT REFRESH`.
            is_told = true;
            let method = ["FAST", "COMPLETE", "FORCE"].into_iter().find(|method| words.take(method)).unwrap_or("FORCE");
            let mode = ["ON COMMIT", "ON STATEMENT"].into_iter().find(|mode| words.take(mode)).unwrap_or("ON DEMAND");
            refresh = format!("REFRESH {method} {mode}");
        } else if words.take("ENABLE QUERY REWRITE") {
            rewrite = "\nENABLE QUERY REWRITE";
        } else if words.take_group().is_none() {
            words.at += 1;
        }
    }
    format!("{columns}\n{build}{refresh}{rewrite}\nAS {}", words.rest())
}

/// A view behind its name, without what is usual.
pub(super) fn view(sql: &str) -> String {
    let mut words = Words::new(ENGINE, sql);
    let columns = words.take_group().map(|group| format!("{group} ")).unwrap_or_default();
    words.take_until(&["AS"]);
    format!("{columns}{}", words.rest())
}

/// The type as the catalog has it.
pub(super) fn type_name(sql: &str) -> String {
    let words = Words::new(ENGINE, sql);
    let mut name = String::new();
    for at in 0..words.tokens.len() {
        let word = match words.word(at) {
            quoted if quoted.starts_with('"') => identifier(ENGINE, &ripgrip_sql::unquote(quoted)),
            word => word.to_uppercase(),
        };
        let is_apart = !name.is_empty() && !name.ends_with(['(', ',', '.']) && !matches!(&*word, "(" | ")" | "," | ".");
        if is_apart {
            name.push(' ');
        }
        name += &word;
    }
    let (first, arguments) = match name.split_once('(') {
        Some((first, rest)) => (first, rest.strip_suffix(')').unwrap_or(rest)),
        None => (name.as_str(), ""),
    };
    let sized = |plain: &str, usual: &str| {
        let arguments = arguments.strip_suffix(" BYTE").unwrap_or(arguments);
        format!("{plain}({})", if arguments.is_empty() { usual } else { arguments })
    };
    match first {
        "VARCHAR" | "VARCHAR2" | "CHAR VARYING" | "CHARACTER VARYING" => sized("VARCHAR2", "1"),
        "CHAR" | "CHARACTER" => sized("CHAR", "1"),
        "NVARCHAR2" | "NCHAR VARYING" | "NATIONAL CHAR VARYING" | "NATIONAL CHARACTER VARYING" => {
            sized("NVARCHAR2", "1")
        }
        "NCHAR" | "NATIONAL CHAR" | "NATIONAL CHARACTER" => sized("NCHAR", "1"),
        "INTEGER" | "INT" | "SMALLINT" => "NUMBER(*,0)".into(),
        "NUMBER" if matches!(arguments, "" | "*") => "NUMBER".into(),
        "NUMBER" | "NUMERIC" | "DECIMAL" | "DEC" => {
            let digits = sized("NUMBER", "*,0");
            match digits.strip_suffix(",0)") {
                Some(digits) if !digits.ends_with('*') => format!("{digits})"),
                _ => digits,
            }
        }
        "FLOAT" => sized("FLOAT", "126"),
        "DOUBLE PRECISION" => "FLOAT(126)".into(),
        "REAL" => "FLOAT(63)".into(),
        "BOOL" => "BOOLEAN".into(),
        "UROWID" => sized("UROWID", "4000"),
        "SYS.XMLTYPE" => "XMLTYPE".into(),
        "VECTOR" => {
            let mut parts: Vec<&str> = arguments.split(',').filter(|part| !part.is_empty()).collect();
            parts.extend(["*", "*", "DENSE"].into_iter().skip(parts.len()));
            format!("VECTOR({})", parts.join(","))
        }
        _ if first.starts_with("TIMESTAMP WITH") => name.replacen("TIMESTAMP", "TIMESTAMP(6)", 1),
        "TIMESTAMP" if arguments.is_empty() => "TIMESTAMP(6)".into(),
        _ if first.starts_with("INTERVAL") => {
            let name = name.replace("YEAR TO", "YEAR(2) TO").replace("DAY TO", "DAY(2) TO");
            if name.ends_with("SECOND") { name + "(6)" } else { name }
        }
        _ => name,
    }
}
