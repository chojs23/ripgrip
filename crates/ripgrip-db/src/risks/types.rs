//! Which types a column can get without a change to its rows.

use crate::Engine;

struct ColumnType {
    name: String,
    /// What is in the parentheses.
    arguments: Vec<String>,
}

impl ColumnType {
    fn new(engine: Engine, text: &str) -> Self {
        let text = text.to_lowercase();
        let (name, arguments, rest) = match (text.find('('), text.rfind(')')) {
            (Some(open), Some(close)) if open < close => (&text[..open], &text[open + 1..close], &text[close + 1..]),
            _ => (&text[..], "", ""),
        };
        let words: Vec<&str> = name.split_whitespace().chain(rest.split_whitespace()).collect();
        let name = words.join(" ");
        let name = match name.as_str() {
            "character varying" => "varchar",
            "decimal" | "dec" | "fixed" => "numeric",
            "integer" | "int4" => "int",
            "int8" => "bigint",
            "int2" => "smallint",
            "boolean" if engine == Engine::Mysql => "tinyint",
            "boolean" => "bool",
            "float8" => "double precision",
            "timestamp without time zone" => "timestamp",
            "timestamp with time zone" => "timestamptz",
            name => name,
        };
        // How many digits to show, which is no part of the values.
        let is_number = name.split(' ').next().is_some_and(|name| name.ends_with("int"));
        let arguments = if is_number { "" } else { arguments };
        let arguments = arguments.split(',').map(|part| part.trim().to_owned()).filter(|part| !part.is_empty());
        Self { name: name.to_owned(), arguments: arguments.collect() }
    }

    fn number(&self, index: usize) -> Option<u32> {
        self.arguments.get(index)?.parse().ok()
    }
}

/// Whether the server only has to remember the new type. If in doubt, it is not.
pub(super) fn keeps_rows(engine: Engine, old: &str, new: &str) -> bool {
    let (old, new) = (ColumnType::new(engine, old), ColumnType::new(engine, new));
    let (is_same_kind, more) = (old.name == new.name, || Some(new.number(0)? >= old.number(0)?));
    if is_same_kind && old.arguments == new.arguments {
        return true;
    }
    let is_longer = is_same_kind && more() == Some(true);
    match engine {
        Engine::Postgres => match (old.name.as_str(), new.name.as_str()) {
            ("varchar" | "text", "varchar" | "text") => new.arguments.is_empty() || is_longer,
            ("numeric", "numeric") => new.arguments.is_empty() || is_longer && old.number(1) == new.number(1),
            _ => false,
        },
        Engine::Mysql => match old.name.as_str() {
            // The length is in one byte up to 255 bytes, and a character has up to 4 of these.
            "varchar" => {
                is_longer && (new.number(0) <= Some(63) || old.number(0).is_some_and(|characters| characters > 255))
            }
            // New values at the end.
            "enum" | "set" => is_same_kind && new.arguments.starts_with(&old.arguments),
            _ => false,
        },
        Engine::SqlServer => matches!(old.name.as_str(), "varchar" | "nvarchar" | "varbinary") && is_longer,
        _ => false,
    }
}
