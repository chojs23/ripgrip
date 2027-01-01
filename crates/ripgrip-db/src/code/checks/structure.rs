//! Statements that change a table in a way that fails, or that changes more than it says.

use std::ops::Range;

use ripgrip_sql::{Edit, split};

use super::{Change, Check, Problem, Words};
use crate::{Catalog, Engine};

pub(super) fn check(catalog: Option<&Catalog>, engine: Engine, text: &str, statement: Range<usize>) -> Vec<Problem> {
    let words = Words::new(text, statement.clone(), engine);
    let Some(table) = Table::new(&words) else { return Vec::new() };
    let mut found = Found { words: &words, problems: Vec::new() };
    if words.is(0, "CREATE") {
        if engine == Engine::Mysql {
            found.auto_increment(&table);
        }
        return found.problems;
    }
    let before = &text[..statement.start];
    for action in &table.parts {
        if words.is(action.start, "ADD") && engine != Engine::Mysql {
            found.new_column(action, || is_made(before, engine, &table.name));
        }
        if words.is(action.start, "DROP") {
            let known = catalog.and_then(|catalog| catalog.table(table.schema.as_deref(), &table.name));
            let indexes = known.map(|(_, table)| &table.indexes[..]).unwrap_or_default();
            found.dropped_column(action, indexes, engine, before);
        }
    }
    found.problems
}

/// What a statement says about a table.
struct Table {
    schema: Option<String>,
    name: String,
    /// The changes of `ALTER TABLE`, or the columns and keys of `CREATE TABLE`.
    parts: Vec<Range<usize>>,
}

impl Table {
    fn new(words: &Words) -> Option<Self> {
        let is_new = words.is(0, "CREATE");
        if !is_new && !words.is(0, "ALTER") {
            return None;
        }
        let table = (1..4).find(|index| words.is(*index, "TABLE"))?;
        let skipped = ["IF", "NOT", "EXISTS", "ONLY"];
        let mut name = (table + 1..words.tokens.len()).find(|index| !words.is_any(*index, &skipped))?;
        let mut schema = None;
        while words.is(name + 1, ".") {
            schema = Some(ripgrip_sql::unquote(words.str(name)));
            name += 2;
        }
        let start = if is_new { name + 2 } else { name + 1 };
        if is_new && !words.is(name + 1, "(") {
            return None;
        }
        let name = ripgrip_sql::unquote(words.str(name));
        Some(Self { schema, name, parts: parts(words, start) })
    }
}

/// Takes a list apart at its commas, up to the parenthesis that closes it or the end.
fn parts(words: &Words, start: usize) -> Vec<Range<usize>> {
    let (mut parts, mut from, mut depth) = (Vec::new(), start, 0_usize);
    let mut index = start;
    while index < words.tokens.len() {
        match words.str(index) {
            "(" => depth += 1,
            ")" if depth == 0 => break,
            ")" => depth -= 1,
            ";" if depth == 0 => break,
            "," if depth == 0 => {
                parts.push(from..index);
                from = index + 1;
            }
            _ => {}
        }
        index += 1;
    }
    parts.push(from..index);
    parts.retain(|part| !part.is_empty());
    parts
}

/// Whether the script makes this table itself, so that it has no rows yet.
fn is_made(before: &str, engine: Engine, name: &str) -> bool {
    split(before, engine.dialect()).into_iter().any(|statement| {
        let words = Words::new(before, statement.range, engine);
        words.is(0, "CREATE") && Table::new(&words).is_some_and(|table| table.name.eq_ignore_ascii_case(name))
    })
}

struct Found<'a> {
    words: &'a Words<'a>,
    problems: Vec<Problem>,
}

impl Found<'_> {
    fn add(&mut self, check: Check, span: Range<usize>, message: impl Into<String>, fixes: Vec<Change>) {
        let range = self.words.tokens[span.start].start..self.words.tokens[span.end - 1].end;
        self.problems.push(Problem { check, range, message: message.into(), is_hint: false, fixes });
    }

    fn has(&self, part: &Range<usize>, any: &[&str]) -> bool {
        part.clone().any(|index| self.words.is_any(index, any))
    }

    /// `ADD … NOT NULL` without a value for the rows that are already there.
    fn new_column(&mut self, action: &Range<usize>, is_new_table: impl Fn() -> bool) {
        let not_columns =
            ["CONSTRAINT", "PRIMARY", "UNIQUE", "FOREIGN", "CHECK", "EXCLUDE", "INDEX", "KEY", "VALUE", "PARTITION"];
        let makes_values = [
            "DEFAULT",
            "GENERATED",
            "IDENTITY",
            "AS",
            "SERIAL",
            "BIGSERIAL",
            "SMALLSERIAL",
            "SERIAL4",
            "SERIAL8",
            "ROWVERSION",
        ];
        let not = action.clone().find(|index| self.words.is(*index, "NOT") && self.words.is(index + 1, "NULL"));
        let Some(not) = not.filter(|not| not + 2 <= action.end) else { return };
        if self.words.is_any(action.start + 1, &not_columns) || self.has(action, &makes_values) || is_new_table() {
            return;
        }
        let message = "The rows of the table get no value for this column, so it needs a DEFAULT.";
        self.add(Check::NewColumn, not..not + 2, message, Vec::new());
    }

    /// `DROP COLUMN` with an index on it.
    fn dropped_column(&mut self, action: &Range<usize>, indexes: &[crate::Index], engine: Engine, before: &str) {
        let not_columns =
            ["CONSTRAINT", "PRIMARY", "FOREIGN", "CHECK", "INDEX", "KEY", "PARTITION", "DEFAULT", "IDENTITY"];
        let skipped = ["COLUMN", "IF", "EXISTS"];
        let column = (action.start + 1..action.end).find(|index| !self.words.is_any(*index, &skipped));
        let Some(column) = column.filter(|column| !self.words.is_any(*column, &not_columns)) else { return };
        let name = ripgrip_sql::unquote(self.words.str(column));
        let uses = |index: &&crate::Index| index.columns.iter().any(|column| column.eq_ignore_ascii_case(&name));
        // The script may have dropped it on its own, or do so in the same statement.
        let is_named = |text: &str, index: &str| {
            ripgrip_sql::tokenize(text, engine.dialect())
                .iter()
                .any(|token| ripgrip_sql::unquote(&text[token.range()]).eq_ignore_ascii_case(index))
        };
        let own = &self.words.text[self.words.tokens[0].start..];
        let own = &own[..self.words.tokens.last().map_or(0, |token| token.end) - self.words.tokens[0].start];
        let index =
            indexes.iter().filter(uses).find(|index| !is_named(before, &index.name) && !is_named(own, &index.name));
        let Some(index) = index else { return };
        let message = match engine {
            Engine::Sqlite | Engine::DuckDb | Engine::SqlServer => {
                format!("{} cannot drop this column, as the index {} uses it.", engine.label(), index.name)
            }
            _ => format!("This also changes the index {}.", index.name),
        };
        self.add(Check::IndexedColumn, column..column + 1, message, Vec::new());
    }

    fn auto_increment(&mut self, table: &Table) {
        const WORD: &str = "AUTO_INCREMENT";
        let words = self.words;
        let find = |part: &Range<usize>| part.clone().find(|index| words.is(*index, WORD));
        let mut numbered = table.parts.iter().filter_map(|part| Some((part.clone(), find(part)?)));
        let Some((part, word)) = numbered.next() else { return };
        if let Some((_, second)) = numbered.next() {
            let message = "MySQL allows only one AUTO_INCREMENT column in a table.";
            return self.add(Check::AutoIncrement, second..second + 1, message, Vec::new());
        }
        let column = ripgrip_sql::unquote(words.str(part.start));
        let is_key = |part: &Range<usize>| {
            let starts = ["PRIMARY", "UNIQUE", "KEY", "INDEX", "CONSTRAINT"];
            let mut names = part.clone().filter(|index| words.is_any(index - 1, &["(", ","]));
            words.is_any(part.start, &starts)
                && names.any(|index| ripgrip_sql::unquote(words.str(index)).eq_ignore_ascii_case(&column))
        };
        if self.has(&part, &["PRIMARY", "UNIQUE", "KEY"]) || table.parts.iter().any(is_key) {
            return;
        }
        let has_primary = table.parts.iter().any(|part| self.has(part, &["PRIMARY"]));
        let end = words.tokens[part.end - 1].end;
        let fix = Change::new("Add PRIMARY KEY", vec![Edit { range: end..end, text: " PRIMARY KEY".into() }]);
        let fixes = if has_primary { Vec::new() } else { vec![fix] };
        self.add(Check::AutoIncrement, word..word + 1, "An AUTO_INCREMENT column has to be a key.", fixes);
    }
}
