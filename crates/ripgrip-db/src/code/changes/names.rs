//! Other names for tables and columns.

use ripgrip_sql::{
    Edit, KEYWORDS, TokenKind,
    outline::{ClauseKind, Item, Origin, Role, Span},
};

use super::{Change, Writer};
use crate::{
    Engine,
    code::{Thing, names::Found},
    complete::identifier,
    edit::quote,
};

impl Writer<'_, '_> {
    /// What stands in front of the columns of a source, as the statement writes it.
    pub(super) fn label(&self, query: usize, source: usize) -> Option<String> {
        let source = &self.outline.queries[query].sources[source];
        let name = match &source.origin {
            Origin::Table(names) => source.alias.or(names.last().copied()),
            _ => source.alias,
        };
        match name {
            Some(name) => Some(self.outline.str(name).to_owned()),
            None => Some(identifier(self.engine, &self.outline.label(source)?)),
        }
    }

    pub(super) fn expand_star(&self) -> Option<Change> {
        let outline = self.outline;
        let query = outline.query_at(self.index)?;
        let own = &outline.queries[query];
        let item = own.items.iter().find(|item| item.is_star && item.value.contains(&self.index))?;
        let fields = self.names.star(query, item.value.clone())?;
        let is_long = own.sources.len() > 1 || item.value.len() > 1;
        let is_plain = item.value.len() == 1;
        let columns = fields.into_iter().map(|(query, source, field)| {
            let field = field.name?;
            let name = identifier(self.engine, &field);
            if is_plain && self.is_merged(query, &field) {
                return Some(name);
            }
            Some(match self.label(query, source).filter(|_| is_long) {
                Some(label) => format!("{label}.{name}"),
                None => name,
            })
        });
        let columns: Vec<String> = columns.collect::<Option<_>>()?;
        Some(Change::new("Replace * with all columns", vec![self.replace(item.value.clone(), columns.join(", "))]))
    }

    /// Puts the name of the table in front of columns.
    pub(super) fn qualify(&self) -> Vec<Change> {
        let outline = self.outline;
        let Some(query) = outline.query_at(self.index) else { return Vec::new() };
        let prefix = |index: usize| {
            // The order of a `UNION` knows only the names of its result.
            let clause = outline.clause_at(query, index).map(|clause| clause.kind);
            let is_free = outline.role(index) == Role::Used
                && !(outline.queries[query].sorts.is_some() && clause == Some(ClauseKind::Order))
                && !self.names.is_qualified(index)
                && !outline.is_any(index + 1, &["(", "."])
                && outline.query_at(index) == Some(query)
                && !self.is_merged(query, &outline.name(index))
                && !self.is_shadowed(query, index);
            let Found::Field(field) = (if is_free { self.names.column(index) } else { Found::Missing }) else {
                return None;
            };
            // A name of the result belongs to no table.
            let (own, source) = self.names.owner(index).filter(|_| !self.is_item_name(query, &field.thing))?;
            Some(self.insert(self.start(index), format!("{}.", self.label(own, source)?)))
        };
        let names = outline.queries[query].span.clone().filter(|index| outline.is_name(*index));
        let all: Vec<Edit> = names.filter_map(prefix).collect();
        let mut found = Vec::new();
        if let Some(edit) = outline.is_name(self.index).then(|| prefix(self.index)).flatten() {
            let title = format!("Change to {}{}", edit.text, outline.str(self.index));
            found.push(Change::new(title, vec![edit]));
            if all.len() > 1 {
                found.push(Change::new("Name the table of every column", all));
            }
        }
        found
    }

    /// Whether a `RIGHT` or `FULL` join makes one column with this name out of two. In a row without a
    /// partner, it is not the same as the one of the first table.
    pub(super) fn is_merged(&self, query: usize, name: &str) -> bool {
        let outline = self.outline;
        let mut joins = outline.queries[query].sources.iter().filter_map(|source| source.join.as_ref());
        joins.any(|join| {
            let is_outer = join.head.clone().any(|index| outline.is_any(index, &["RIGHT", "FULL"]));
            let mut shared = join.using.iter().flatten();
            is_outer && (join.is_natural || shared.any(|column| outline.name(*column).eq_ignore_ascii_case(name)))
        })
    }

    /// The names of all sources of the queries around this one and in it.
    fn labels_near(&self, query: usize) -> impl Iterator<Item = (usize, usize, String)> {
        let outline = self.outline;
        let own = &outline.queries[query].span;
        let is_near = |other: &Span| {
            other.start <= own.start && own.end <= other.end || own.start <= other.start && other.end <= own.end
        };
        let queries = outline.queries.iter().enumerate().filter(move |(_, other)| is_near(&other.span));
        queries.flat_map(move |(position, other)| {
            let sources = other.sources.iter().enumerate();
            sources.filter_map(move |(source, own)| Some((position, source, outline.label(own)?)))
        })
    }

    fn is_item_name(&self, query: usize, thing: &Option<Thing>) -> bool {
        let own = &self.outline.queries[query];
        matches!(thing, Some(Thing::Named(token)) if own.items.iter().any(|item| item.alias == Some(*token)))
    }

    /// Whether `ORDER BY` could take a name for the one of a result column that is made from it,
    /// as in `SELECT id::text … ORDER BY id`.
    fn is_shadowed(&self, query: usize, index: usize) -> bool {
        let outline = self.outline;
        let own = &outline.queries[query];
        let is_order = outline.clause_at(query, index).is_some_and(|clause| clause.kind == ClauseKind::Order);
        let is_same = |other: usize| outline.is_name(other) && outline.name(other) == outline.name(index);
        let is_made =
            |item: &Item| item.alias.is_none() && outline.item_name(item).is_none() && item.value.clone().any(is_same);
        is_order && own.items.iter().any(is_made)
    }

    /// The places where a source is named: in front of a column, or alone for a whole row and
    /// in `FOR UPDATE OF`.
    fn mentions(&self, query: usize, source: usize) -> Vec<Span> {
        let outline = self.outline;
        let is_mention = |index: &usize| {
            let name = outline.name(*index);
            outline.is_name(*index)
                && outline.role(*index) == Role::Used
                && !outline.is(index + 1, "(")
                && !name.eq_ignore_ascii_case("excluded")
                && self.names.source(&name, *index) == Some((query, source))
                && (outline.is(index + 1, ".")
                    // In SQLite this is the hidden column of a full-text table, which keeps its name.
                    || self.engine != Engine::Sqlite
                        && !self.names.is_qualified(*index)
                        && !matches!(self.names.column(*index), Found::Field(_)))
        };
        let span = |index: usize| {
            // `schema.table.column`
            let start = if self.names.is_qualified(index) { index - 2 } else { index };
            start..index + 1
        };
        (0..outline.tokens.len()).filter(is_mention).map(span).collect()
    }

    pub(super) fn add_alias(&self) -> Option<Change> {
        let outline = self.outline;
        let Role::Table(query, position) = outline.role(self.index) else { return None };
        let own = &outline.queries[query];
        let source = &own.sources[position];
        let is_dual = matches!(self.engine, Engine::Mysql | Engine::Oracle) && outline.is(self.index, "DUAL");
        if source.alias.is_some() || own.target == Some(position) || is_dual {
            return None;
        }
        let mut taken = self.names.labels(self.index);
        taken.extend(self.labels_near(query).map(|(_, _, label)| label));
        let alias = alias(self.engine, &outline.name(self.index), &taken);
        let mut edits = vec![self.insert(outline.range(&source.span).end, format!(" {alias}"))];
        edits.extend(self.mentions(query, position).into_iter().map(|span| self.replace(span, alias.clone())));
        Some(Change::new(format!("Add the alias {alias}"), edits))
    }

    pub(super) fn remove_alias(&self) -> Option<Change> {
        let outline = self.outline;
        let Thing::Alias(query, position) = self.names.thing(self.index)? else { return None };
        let source = &outline.queries[query].sources[position];
        let (Origin::Table(names), Some(alias)) = (&source.origin, source.alias) else { return None };
        let table = outline.str(*names.last()?);
        // The other one is only called like the table. In a query around this one or in it, it would hide it.
        let name = outline.name(*names.last()?);
        let is_taken = self
            .labels_near(query)
            .any(|(other, place, label)| (other, place) != (query, position) && label.eq_ignore_ascii_case(&name));
        if is_taken || !source.columns.is_empty() {
            return None;
        }
        let mut edits = vec![Edit { range: outline.range(&source.span).end..self.end(alias), text: String::new() }];
        edits.extend(self.mentions(query, position).into_iter().map(|span| self.replace(span, table)));
        Some(Change::new(format!("Replace the alias {} with {table}", outline.str(alias)), edits))
    }

    /// Takes the name of the table away from columns that only one table has.
    pub(super) fn unqualify(&self) -> Vec<Change> {
        let outline = self.outline;
        let Some(query) = outline.query_at(self.index) else { return Vec::new() };
        let own = &outline.queries[query];
        let clause = |index: usize| outline.clause_at(query, index).map(|clause| clause.kind);
        let cut = |index: usize| {
            let is_column = outline.is_name(index)
                && outline.role(index) == Role::Used
                && self.names.is_qualified(index)
                && !outline.is_any(index + 1, &["(", "."])
                && outline.query_at(index) == Some(query)
                // There the row that was not added has the same columns.
                && clause(index) != Some(ClauseKind::Conflict);
            let (_, source) = is_column
                .then(|| self.names.source(&outline.name(index - 2), index))
                .flatten()
                .filter(|(owner, _)| *owner == query)?;
            let name = outline.name(index);
            let is_only_one = (0..own.sources.len()).all(|other| match self.names.in_source(query, other, &name) {
                Found::Field(_) => other == source,
                Found::Missing => other != source,
                _ => false,
            });
            // `ORDER BY name` would mean the column of the result.
            let is_alias = |alias: usize| alias != index && outline.name(alias).eq_ignore_ascii_case(&name);
            let is_taken = own.items.iter().filter_map(|item| item.alias).any(is_alias);
            if !is_only_one || is_taken || self.is_shadowed(query, index) {
                return None;
            }
            let mut start = index - 2;
            while self.names.is_qualified(start) {
                start -= 2;
            }
            Some(Edit { range: self.start(start)..self.start(index), text: String::new() })
        };
        let here = if outline.is(self.index + 1, ".") { self.index + 2 } else { self.index };
        let Some(edit) = cut(here) else { return Vec::new() };
        let all: Vec<Edit> = own.span.clone().filter_map(cut).collect();
        let mut found = vec![Change::new(format!("Change to {}", outline.str(here)), vec![edit])];
        if all.len() > 1 {
            found.push(Change::new("Remove the table in front of every column", all));
        }
        found
    }

    /// `CREATE TABLE` for a table that does not exist yet, with the columns that the statement uses.
    pub(super) fn create_table(&self) -> Option<Change> {
        let outline = self.outline;
        let Role::Table(query, position) = outline.role(self.index) else { return None };
        let source = &outline.queries[query].sources[position];
        if !self.names.is_missing(source) {
            return None;
        }
        let name = outline.name(self.index);
        let mut columns: Vec<&str> = Vec::new();
        let targets = outline.queries[query].columns.iter().map(|column| column.end - 1);
        for index in targets.chain(0..outline.tokens.len()) {
            let is_column = matches!(
                self.names.thing(index),
                Some(Thing::Column { table, .. }) if table == name.to_lowercase()
            );
            if is_column && !columns.iter().any(|other| other.eq_ignore_ascii_case(outline.str(index))) {
                columns.push(outline.str(index));
            }
        }
        if columns.is_empty() {
            columns.push("id");
        }
        let mut text = format!("{} {} (", self.word("CREATE TABLE"), outline.slice(&source.span));
        let start = outline.tokens[0].start;
        let mut stops = Vec::new();
        for (position, column) in columns.iter().enumerate() {
            text += if position > 0 { ",\n    " } else { "\n    " };
            text += &format!("{column} ");
            let is_key = column.eq_ignore_ascii_case("id");
            let is_number = is_key || column.to_ascii_lowercase().ends_with("_id");
            // The user knows better, and gets to each of them with the Tab key.
            let type_name = match self.engine {
                Engine::Oracle if is_number => "number",
                _ if is_number => "integer",
                Engine::Mysql => "varchar(255)",
                Engine::SqlServer => "nvarchar(255)",
                Engine::Oracle => "varchar2(255)",
                _ => "text",
            };
            stops.push(start + text.len()..start + text.len() + type_name.len());
            text += type_name;
            if is_key {
                text += &format!(" {}", self.word("PRIMARY KEY"));
            }
        }
        text += "\n);\n";
        let title = format!("Write CREATE TABLE {}", outline.str(self.index));
        Some(Change { stops, ..Change::new(title, vec![self.insert(start, text)]) })
    }

    pub(super) fn quotes(&self) -> Option<Change> {
        let outline = self.outline;
        if !outline.is_name(self.index) || outline.is(self.index + 1, "(") {
            return None;
        }
        let name = outline.name(self.index);
        let span = self.index..self.index + 1;
        if outline.tokens[self.index].kind == TokenKind::QuotedIdent {
            let is_plain = identifier(self.engine, &name) == name;
            return is_plain.then(|| Change::new("Remove the quotes", vec![self.replace(span, name)]));
        }
        // Many words, such as `FIRST` in `NULLS FIRST`, only look like names.
        self.names.thing(self.index)?;
        let name = if self.engine.is_postgres_like() { name.to_lowercase() } else { name };
        Some(Change::new("Put the name in quotes", vec![self.replace(span, quote(self.engine, &name))]))
    }
}

/// A short name for a table that is still free: `oi` for `order_items`.
pub(crate) fn alias(engine: Engine, table: &str, taken: &[String]) -> String {
    let mut short: String = words(table).iter().filter_map(|word| word.chars().next()).collect();
    if short.is_empty() {
        short.push('t');
    }
    let numbered = (2..).map(|number| format!("{short}{number}"));
    let mut all = [short.clone()].into_iter().chain(numbered);
    all.find(|name| is_free(engine, name, taken)).expect("there is always a next number")
}

/// The same with others to choose from: also `items` for `order_items`, and `cus` for `customers`.
pub(crate) fn aliases(engine: Engine, table: &str, taken: &[String]) -> Vec<String> {
    let longer = match &words(table)[..] {
        [] => None,
        [word] => word.get(..3).map(str::to_owned),
        [.., last] => Some(last.clone()),
    };
    // The start of a keyword, such as `ord`, would be in the way of somebody who types that.
    let starts_word = |name: &str| KEYWORDS.iter().any(|word| word.starts_with(&name.to_ascii_uppercase()));
    let longer = longer.filter(|name| {
        let is_other = name.len() > 1 && !name.eq_ignore_ascii_case(table);
        is_other && !starts_word(name) && is_free(engine, name, taken)
    });
    [alias(engine, table, taken)].into_iter().chain(longer).collect()
}

/// The words of `order_items` and `OrderItems` in small letters, as far as they need no quotes.
fn words(table: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut is_start = true;
    let mut was_small = false;
    for letter in table.chars() {
        if is_start || was_small && letter.is_uppercase() {
            words.push(String::new());
        }
        // A name cannot start with a number, and any other letter would need quotes.
        if let Some(word) = words.last_mut()
            && (letter.is_ascii_alphabetic() || letter.is_ascii_digit() && !word.is_empty())
        {
            word.push(letter.to_ascii_lowercase());
        }
        is_start = !letter.is_alphanumeric();
        was_small = letter.is_lowercase();
    }
    words.retain(|word| !word.is_empty());
    words
}

/// Whether nothing else has the name, and it is no word of the language.
fn is_free(engine: Engine, name: &str, taken: &[String]) -> bool {
    // The names of Oracle become capitals by themselves.
    let name = if engine == Engine::Oracle { &name.to_ascii_uppercase() } else { name };
    identifier(engine, name) == *name && !taken.iter().any(|taken| taken.eq_ignore_ascii_case(name))
}
