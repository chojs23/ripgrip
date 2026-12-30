//! Finds the places in any script where something of the database is used.
//!
//! What stands in a query is known for sure, as [`Names`](super::Names) follows its aliases. Other
//! statements, such as `ALTER TABLE` or `GRANT`, are not taken apart like that. There, the words
//! in front of a name tell what it is.

use std::{collections::HashMap, ops::Range};

use regex::{Regex, RegexBuilder};
use ripgrip_sql::{Token, TokenKind, split, tokenize, unquote};

use super::{Thing, units};
use crate::{Catalog, DbObject, Engine, ObjectKind};

/// A table, a view, a routine or a column that scripts can use.
pub struct UsageSearch {
    engine: Engine,
    object: DbObject,
    column: Option<String>,
    /// Finds the name anywhere. Most scripts do not have it, and need no closer look.
    anywhere: Regex,
}

/// The name of a table comes behind these.
const BEFORE_TABLE: &[&str] = &[
    "ANALYZE",
    "COPY",
    "DESC",
    "DESCRIBE",
    "EXISTS",
    "FROM",
    "INTO",
    "JOIN",
    "LIKE",
    "ON",
    "ONLY",
    "REFERENCES",
    "SETOF",
    "TABLE",
    "TRUNCATE",
    "UPDATE",
    "VACUUM",
    "VIEW",
];

/// These statements can list several tables.
const WITH_LISTS: &[&str] = &["ANALYZE", "DROP", "GRANT", "LOCK", "REVOKE", "TRUNCATE", "VACUUM"];

/// The name of a routine comes behind these, also without parentheses.
const BEFORE_ROUTINE: &[&str] = &["CALL", "EXEC", "EXECUTE", "FUNCTION", "PROC", "PROCEDURE", "ROUTINE"];

impl UsageSearch {
    /// The column is one of the table that the object is.
    pub fn new(engine: Engine, object: DbObject, column: Option<String>) -> Self {
        let name = regex::escape(column.as_ref().unwrap_or(&object.name));
        let anywhere = RegexBuilder::new(&name).case_insensitive(true).build().expect("an escaped name");
        Self { engine, object, column, anywhere }
    }

    /// The places in the order of the text. The catalog is that of the script, whose names without
    /// a schema can mean something else than in another one.
    pub fn places(&self, catalog: Option<&Catalog>, text: &str) -> Vec<Range<usize>> {
        if !self.anywhere.is_match(text) {
            return Vec::new();
        }
        let statements = split(text, self.engine.dialect()).into_iter().map(|statement| statement.range);
        let found = statements.filter(|range| self.anywhere.is_match(&text[range.clone()]));
        let mut places: Vec<_> = found.flat_map(|range| self.in_statement(catalog, text, range)).collect();
        places.sort_by_key(|place| place.start);
        places.dedup();
        places
    }

    fn name(&self) -> &str {
        self.column.as_ref().unwrap_or(&self.object.name)
    }

    fn in_statement(&self, catalog: Option<&Catalog>, text: &str, range: Range<usize>) -> Vec<Range<usize>> {
        let (units, routine) = units(text, range.clone(), self.engine);
        let mut known = HashMap::new();
        for unit in &units {
            let names = unit.names(self.engine, catalog);
            for (index, token) in unit.outline.tokens.iter().enumerate() {
                if unquote(&text[token.range()]).eq_ignore_ascii_case(self.name())
                    && let Some(thing) = names.thing(index)
                {
                    known.insert(token.start, thing);
                }
            }
        }
        let mut places = Vec::new();
        // `NEW.total` in a trigger, which is the column of its table.
        if let Some(routine) = &routine
            && let Some((schema, table)) = &routine.table
            && let Some(column) = &self.column
            && self.is_table(catalog, schema.as_deref(), table)
        {
            let columns = routine.fields.iter().map(|(_, column)| column.clone());
            places.extend(columns.filter(|place| unquote(&text[place.clone()]).eq_ignore_ascii_case(column)));
        }
        // PostgreSQL has the body of a routine in a string.
        let body = routine.map(|routine| routine.body.clone());
        let parts = std::iter::once(range).chain(body);
        for part in parts {
            let mut tokens = tokenize(&text[part.clone()], self.engine.dialect());
            tokens.retain(|token| !token.is_trivia());
            for token in &mut tokens {
                (token.start, token.end) = (token.start + part.start, token.end + part.start);
            }
            let statement = Statement { text, tokens: &tokens };
            let is_used = |index: &usize| {
                statement.is(*index, self.name())
                    && match known.get(&tokens[*index].start) {
                        Some(thing) => self.is_thing(catalog, thing),
                        None => self.is_named(catalog, &statement, *index),
                    }
            };
            places.extend((0..tokens.len()).filter(is_used).map(|index| tokens[index].range()));
        }
        places
    }

    fn is_thing(&self, catalog: Option<&Catalog>, thing: &Thing) -> bool {
        match (thing, &self.column) {
            (Thing::Table { schema, name }, None) => self.is_table(catalog, schema.as_deref(), name),
            (Thing::Column { schema, table, name }, Some(column)) => {
                name.eq_ignore_ascii_case(column) && self.is_table(catalog, schema.as_deref(), table)
            }
            _ => false,
        }
    }

    fn is_table(&self, catalog: Option<&Catalog>, schema: Option<&str>, table: &str) -> bool {
        matches!(self.object.kind, ObjectKind::Table(_))
            && table.eq_ignore_ascii_case(&self.object.name)
            && self.is_in_schema(catalog, schema)
    }

    /// Whether a name can be the one that was looked for, if this is the schema in front of it.
    fn is_in_schema(&self, catalog: Option<&Catalog>, schema: Option<&str>) -> bool {
        let usual = catalog.and_then(|catalog| catalog.default_schema.as_deref());
        // Without a structure, nobody knows what the name means there.
        schema.or(usual).is_none_or(|schema| schema.eq_ignore_ascii_case(&self.object.schema))
    }

    /// Judges a name by the words around it.
    fn is_named(&self, catalog: Option<&Catalog>, statement: &Statement, index: usize) -> bool {
        match (&self.object.kind, &self.column) {
            (ObjectKind::Table(_), None) => self.is_own_table(catalog, statement, index),
            (ObjectKind::Table(_), Some(_)) => {
                if statement.is_after(index, ".") {
                    return self.is_own_table(catalog, statement, index - 2);
                }
                // A type can have the name of a column: `ADD shipped date`.
                let is_type = index > 0 && statement.is_name(index - 1);
                let owner = if is_type { None } else { statement.owner(index) };
                owner.is_some_and(|table| self.is_own_table(catalog, statement, table))
            }
            (ObjectKind::Routine { .. }, _) => {
                let start = statement.start_of_name(index);
                let is_called = statement.is(index + 1, "(") && !statement.is_table(index);
                (is_called
                    || statement.is_after_any(start, BEFORE_ROUTINE)
                    || statement.is_function(start)
                    || statement.is_exec(start))
                    && self.is_in_schema(catalog, statement.schema(index).as_deref())
            }
            (ObjectKind::Other { .. }, _) => false,
        }
    }

    fn is_own_table(&self, catalog: Option<&Catalog>, statement: &Statement, index: usize) -> bool {
        // Such as `total orders.total%TYPE` in a routine.
        let is_type = statement.is(index + 1, "%") || statement.is(index + 1, ".") && statement.is(index + 3, "%");
        // `COMMENT ON COLUMN orders.total`
        let is_owner =
            statement.is(index + 1, ".") && statement.is_after_any(statement.start_of_name(index), &["COLUMN"]);
        statement.is(index, &self.object.name)
            && (is_type || is_owner || statement.is_table(index))
            && self.is_in_schema(catalog, statement.schema(index).as_deref())
    }
}

struct Statement<'a> {
    text: &'a str,
    tokens: &'a [Token],
}

impl Statement<'_> {
    fn is(&self, index: usize, word: &str) -> bool {
        let Some(token) = self.tokens.get(index) else { return false };
        let text = &self.text[token.range()];
        match token.kind {
            TokenKind::QuotedIdent => unquote(text).eq_ignore_ascii_case(word),
            TokenKind::String => false,
            _ => text.eq_ignore_ascii_case(word),
        }
    }

    fn is_name(&self, index: usize) -> bool {
        matches!(self.tokens[index].kind, TokenKind::Ident | TokenKind::QuotedIdent)
    }

    fn is_after(&self, index: usize, word: &str) -> bool {
        index > 0 && self.is(index - 1, word)
    }

    fn is_after_any(&self, index: usize, words: &[&str]) -> bool {
        words.iter().any(|word| self.is_after(index, word))
    }

    /// Where a name with its schema starts.
    fn start_of_name(&self, mut index: usize) -> usize {
        while index >= 2 && self.is_after(index, ".") {
            index -= 2;
        }
        index
    }

    fn schema(&self, index: usize) -> Option<String> {
        self.is_after(index, ".")
            .then(|| unquote(&self.text[self.tokens[index.checked_sub(2)?].range()]).into())
            .flatten()
    }

    /// Whether a name can only be that of a table, or of something like it.
    fn is_table(&self, index: usize) -> bool {
        let start = self.start_of_name(index);
        let is_listed = self.is_after(start, ",") && WITH_LISTS.iter().any(|word| self.is(0, word));
        self.is_after_any(start, BEFORE_TABLE) && !self.is_function(start) || is_listed
    }

    /// `GRANT EXECUTE ON FUNCTION tax`, but also `DROP FUNCTION IF EXISTS tax`.
    fn is_function(&self, start: usize) -> bool {
        self.is_after(start, "EXISTS") && start >= 3 && self.is_after_any(start - 2, BEFORE_ROUTINE)
    }

    /// `EXEC @done = restock 'a'`
    fn is_exec(&self, start: usize) -> bool {
        start >= 3 && self.is_after(start, "=") && self.is_after_any(start - 2, &["EXEC", "EXECUTE"])
    }

    /// The table that a column belongs to, going by the parentheses around it. In
    /// `CREATE TABLE items (id int, city int REFERENCES cities (id))`, the last one is of `cities`.
    fn owner(&self, index: usize) -> Option<usize> {
        let mut closed = 0;
        for at in (1..index).rev() {
            if self.is(at, ")") {
                closed += 1;
            } else if self.is(at, "(") {
                if closed > 0 {
                    closed -= 1;
                } else if self.is_table(at - 1) {
                    return Some(at - 1);
                }
            }
        }
        // The one that the statement is about.
        (0..self.tokens.len()).filter(|&at| self.is_table(at)).find_map(|at| {
            let last = (at..self.tokens.len()).step_by(2).find(|&at| !self.is(at + 1, "."))?;
            (self.is_name(last) || self.tokens[last].kind == TokenKind::Keyword).then_some(last)
        })
    }
}
