//! Offers other ways to write the SQL at the caret, with the same result.

use std::ops::Range;

use rdg_sql::{
    Edit, TokenKind,
    outline::{ClauseKind, Origin, Outline, Role, Span},
    split, statement_at,
};

use super::{
    Change, Names, Thing,
    checks::{changed_tables, check_statement, remove_cte},
    names::Found,
};
use crate::{Catalog, Engine, complete::identifier, edit::quote};

/// What can be done at a selection: first the fixes for problems there, then other ways to
/// write the same.
pub fn changes(catalog: Option<&Catalog>, engine: Engine, text: &str, selection: Range<usize>) -> Vec<Change> {
    let dialect = engine.dialect();
    let Some(statement) = statement_at(text, selection.start, dialect) else { return Vec::new() };
    let statement = statement.range;
    let changed = changed_tables(text, engine);
    let touches = |range: &Range<usize>| range.start <= selection.end && selection.start <= range.end;
    let problems = check_statement(catalog, engine, text, statement.clone(), &changed).into_iter();
    let mut found: Vec<Change> = problems.filter(|p| touches(&p.range)).flat_map(|problem| problem.fixes).collect();

    if let Some(outline) = Outline::new(text, statement.clone(), dialect) {
        let names = Names::new(&outline, engine, catalog).without(&changed);
        let before = outline.tokens.iter().rposition(|token| token.end <= selection.start);
        if let Some(index) = outline.token_at(selection.start).or(before) {
            let writer = Writer { names: &names, outline: &outline, engine, index };
            found.extend(writer.all());
            found.extend(merge_inserts(engine, &writer, statement.clone()));
        }
        let start = statement.start;
        found.extend(affected_rows(engine, &outline).map(|sql| Change {
            stops: std::iter::once(start..start).collect(),
            ..Change::new("Write a SELECT for its rows", vec![Edit { range: start..start, text: format!("{sql};\n") }])
        }));
    }
    let mut titles = std::collections::HashSet::new();
    found.retain(|change| titles.insert(change.title.clone()));
    found
}

/// A query for the rows that an `UPDATE` or `DELETE` writes to.
fn affected_rows(engine: Engine, outline: &Outline) -> Option<String> {
    let query = outline.queries.iter().position(|query| query.parent.is_none() && query.target.is_some())?;
    let own = &outline.queries[query];
    if !outline.is_any(own.span.start, &["UPDATE", "DELETE"]) {
        return None;
    }
    let target = &own.clauses.iter().find(|clause| clause.kind == ClauseKind::Target)?.body;
    let label = outline.label(&own.sources[own.target?])?;
    // What comes in front, such as `WITH`, stays.
    let with = outline.slice(&(0..own.span.start));
    let with = if with.is_empty() { String::new() } else { format!("{with} ") };
    let mut sql = format!("{with}SELECT {}.* FROM {}", identifier(engine, &label), outline.slice(target));
    for clause in &own.clauses {
        let body = outline.slice(&clause.body);
        match clause.kind {
            // The other tables of `UPDATE … FROM` and `DELETE … USING`.
            ClauseKind::From => sql.push_str(&format!(", {body}")),
            ClauseKind::Where | ClauseKind::Order | ClauseKind::Limit => {
                sql.push_str(&format!(" {} {body}", outline.slice(&clause.head)));
            }
            _ => {}
        }
    }
    Some(sql)
}

struct Writer<'a, 'b> {
    names: &'b Names<'a>,
    outline: &'b Outline<'a>,
    engine: Engine,
    /// The token at the caret.
    index: usize,
}

/// Operators of comparisons, with those that mean the same when both sides change places.
const COMPARISONS: &[(&str, &str)] =
    &[("=", "="), ("<>", "<>"), ("!=", "!="), ("<", ">"), (">", "<"), ("<=", ">="), (">=", "<=")];

impl Writer<'_, '_> {
    fn all(&self) -> Vec<Change> {
        let mut found = Vec::new();
        found.extend(self.expand_star());
        found.extend(self.qualify());
        found.extend(self.add_alias());
        found.extend(self.remove_alias());
        found.extend(self.to_cte());
        found.extend(self.inline_cte());
        found.extend(self.in_to_or());
        found.extend(self.or_to_in());
        found.extend(self.split_between());
        found.extend(self.make_between());
        found.extend(self.on_to_using());
        found.extend(self.using_to_on());
        found.extend(self.flip());
        found.extend(self.name_to_number());
        found.extend(self.distinct_to_group());
        found.extend(self.group_to_distinct());
        found.extend(self.case_to_coalesce());
        found.extend(self.remove_column());
        found.extend(self.split_insert());
        found.extend(self.wrap());
        found.extend(self.quotes());
        found
    }

    /// A keyword in the case that the statement uses.
    fn word(&self, word: &str) -> String {
        self.names.word(word)
    }

    fn start(&self, index: usize) -> usize {
        self.outline.range(&(index..index + 1)).start
    }

    fn end(&self, index: usize) -> usize {
        self.outline.range(&(index..index + 1)).end
    }

    fn replace(&self, span: Span, text: impl Into<String>) -> Edit {
        Edit { range: self.outline.range(&span), text: text.into() }
    }

    fn insert(&self, at: usize, text: impl Into<String>) -> Edit {
        Edit { range: at..at, text: text.into() }
    }

    /// The source around the caret, from its join to its condition.
    fn source(&self) -> Option<(usize, usize)> {
        let query = self.outline.query_at(self.index)?;
        let contains = |source: &rdg_sql::outline::Source| {
            let start = source.join.as_ref().map_or(source.span.start, |join| join.head.start);
            let on = source.join.as_ref().and_then(|join| join.on.as_ref()).map(|on| on.end);
            let using = source.join.as_ref().and_then(|join| join.using.as_ref()?.last().map(|column| column + 2));
            let end = on.or(using).unwrap_or(source.alias.map_or(source.span.end, |alias| alias + 1));
            (start..end).contains(&self.index)
        };
        Some((query, self.outline.queries[query].sources.iter().position(contains)?))
    }

    // ------------------------------------------------------------------------
    // Names
    // ------------------------------------------------------------------------

    /// What stands in front of the columns of a source, as the statement writes it.
    fn label(&self, query: usize, source: usize) -> Option<String> {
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

    fn expand_star(&self) -> Option<Change> {
        let outline = self.outline;
        let query = outline.query_at(self.index)?;
        let own = &outline.queries[query];
        let item = own.items.iter().find(|item| item.is_star && item.value.contains(&self.index))?;
        let fields = self.names.star(query, item.value.clone())?;
        let is_long = own.sources.len() > 1 || item.value.len() > 1;
        let columns = fields.into_iter().map(|(query, source, field)| {
            let name = identifier(self.engine, &field.name?);
            Some(match self.label(query, source).filter(|_| is_long) {
                Some(label) => format!("{label}.{name}"),
                None => name,
            })
        });
        let columns: Vec<String> = columns.collect::<Option<_>>()?;
        Some(Change::new("Replace * with all columns", vec![self.replace(item.value.clone(), columns.join(", "))]))
    }

    /// Puts the name of the table in front of columns.
    fn qualify(&self) -> Vec<Change> {
        let outline = self.outline;
        let Some(query) = outline.query_at(self.index) else { return Vec::new() };
        let prefix = |index: usize| {
            // The order of a `UNION` knows only the names of its result.
            let clause = outline.clause_at(query, index).map(|clause| clause.kind);
            let is_free = outline.role(index) == Role::Used
                && !(outline.queries[query].set.is_some() && clause == Some(ClauseKind::Order))
                && !self.names.is_qualified(index)
                && !outline.is_any(index + 1, &["(", "."])
                && outline.query_at(index) == Some(query);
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

    fn is_item_name(&self, query: usize, thing: &Option<Thing>) -> bool {
        let own = &self.outline.queries[query];
        matches!(thing, Some(Thing::Named(token)) if own.items.iter().any(|item| item.alias == Some(*token)))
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
                    || !self.names.is_qualified(*index) && !matches!(self.names.column(*index), Found::Field(_)))
        };
        let span = |index: usize| {
            // `schema.table.column`
            let start = if self.names.is_qualified(index) { index - 2 } else { index };
            start..index + 1
        };
        (0..outline.tokens.len()).filter(is_mention).map(span).collect()
    }

    fn add_alias(&self) -> Option<Change> {
        let outline = self.outline;
        let Role::Table(query, position) = outline.role(self.index) else { return None };
        let own = &outline.queries[query];
        let source = &own.sources[position];
        let is_dual = self.engine == Engine::Mysql && outline.is(self.index, "DUAL");
        if source.alias.is_some() || own.target == Some(position) || is_dual {
            return None;
        }
        let alias = alias(self.engine, &outline.name(self.index), &self.names.labels(self.index));
        let mut edits = vec![self.insert(outline.range(&source.span).end, format!(" {alias}"))];
        edits.extend(self.mentions(query, position).into_iter().map(|span| self.replace(span, alias.clone())));
        Some(Change::new(format!("Add the alias {alias}"), edits))
    }

    fn remove_alias(&self) -> Option<Change> {
        let outline = self.outline;
        let Thing::Alias(query, position) = self.names.thing(self.index)? else { return None };
        let own = &outline.queries[query];
        let source = &own.sources[position];
        let (Origin::Table(names), Some(alias)) = (&source.origin, source.alias) else { return None };
        let table = outline.str(*names.last()?);
        // The other one is only called like the table.
        let others = own.sources.iter().enumerate().filter(|(other, _)| *other != position);
        let is_taken = others
            .filter_map(|(_, other)| outline.label(other))
            .any(|other| other.eq_ignore_ascii_case(&outline.name(*names.last().expect("a table has a name"))));
        if is_taken || !source.columns.is_empty() {
            return None;
        }
        let mut edits = vec![Edit { range: outline.range(&source.span).end..self.end(alias), text: String::new() }];
        edits.extend(self.mentions(query, position).into_iter().map(|span| self.replace(span, table)));
        Some(Change::new(format!("Replace the alias {} with {table}", outline.str(alias)), edits))
    }

    fn quotes(&self) -> Option<Change> {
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
        let name = if self.engine == Engine::Postgres { name.to_lowercase() } else { name };
        Some(Change::new("Put the name in quotes", vec![self.replace(span, quote(self.engine, &name))]))
    }

    // ------------------------------------------------------------------------
    // Queries in queries
    // ------------------------------------------------------------------------

    fn to_cte(&self) -> Option<Change> {
        let outline = self.outline;
        let inside = outline.queries.iter().flat_map(|query| &query.sources).filter(|source| {
            let end = source.alias.map_or(source.span.end, |alias| alias + 1);
            matches!(source.origin, Origin::Query(Some(_))) && (source.span.start..end).contains(&self.index)
        });
        let source = inside.min_by_key(|source| source.span.len())?;
        // A lateral one needs what comes before it.
        if source.span.start > 0 && outline.is(source.span.start - 1, "LATERAL") || !source.columns.is_empty() {
            return None;
        }
        let root = outline.queries.iter().find(|query| query.parent.is_none())?;
        let first = if outline.ctes.is_empty() { root.span.start } else { self.with()? };
        // There it only works behind `INSERT INTO`.
        if self.engine == Engine::Mysql && outline.is_any(root.span.start, &["INSERT", "REPLACE"]) {
            return None;
        }
        let label = source.alias.map(|alias| outline.name(alias));
        let is_table = |name: &str| {
            let sources = outline.queries.iter().flat_map(|query| &query.sources);
            let mut names = sources.filter_map(|source| match &source.origin {
                Origin::Table(names) => names.last().map(|name| outline.name(*name)),
                _ => None,
            });
            names.any(|table| table.eq_ignore_ascii_case(name))
        };
        let name = match &label {
            Some(label) if !is_table(label) => label.clone(),
            Some(label) => format!("{label}_rows"),
            None => "part".to_owned(),
        };
        let quoted = identifier(self.engine, &name);
        let inner = outline.slice(&(source.span.start + 1..source.span.end - 1));
        let definition = format!("{quoted} {} ({inner})", self.word("AS"));
        let around = outline.ctes.iter().find(|cte| cte.span.contains(&source.span.start));
        let added = match (around, outline.ctes.iter().rfind(|cte| cte.scope.end >= root.span.end)) {
            (Some(cte), _) => self.insert(self.start(cte.name), format!("{definition}, ")),
            (None, Some(last)) => self.insert(outline.range(&last.span).end, format!(", {definition}")),
            (None, None) => self.insert(self.start(first), format!("{} {definition}\n", self.word("WITH"))),
        };
        let used = match (&label, source.alias) {
            (Some(label), Some(alias)) if *label == name => self.replace(source.span.start..alias + 1, quoted),
            _ => self.replace(source.span.clone(), quoted),
        };
        Some(Change::new(format!("Move the subquery to WITH {name}"), vec![added, used]))
    }

    /// The token of the first `WITH`.
    fn with(&self) -> Option<usize> {
        let first = self.outline.ctes.first()?.name.checked_sub(1)?;
        Some(if self.outline.is(first, "RECURSIVE") { first - 1 } else { first })
    }

    fn inline_cte(&self) -> Option<Change> {
        let outline = self.outline;
        let Thing::Cte(position) = self.names.thing(self.index)? else { return None };
        let cte = &outline.ctes[position];
        let query = cte.query?;
        let is_recursive = cte.scope.start == cte.name
            && outline.queries.iter().any(|query| {
                cte.span.contains(&query.span.start)
                    && query.sources.iter().any(|s| self.names.cte(s) == Some(position))
            });
        if is_recursive || !cte.columns.is_empty() || !outline.is_any(outline.queries[query].span.start, &["SELECT"]) {
            return None;
        }
        // From behind the parenthesis after `AS` to the last one.
        let open = (cte.name..cte.span.end).find(|index| outline.is(*index, "("))?;
        let inner = outline.slice(&(open + 1..cte.span.end - 1));
        let sources = outline.queries.iter().flat_map(|query| &query.sources);
        let used: Vec<Edit> = sources
            .filter(|source| self.names.cte(source) == Some(position))
            .map(|source| {
                let name = outline.slice(&source.span);
                let alias = if source.alias.is_some() { String::new() } else { format!(" {} {name}", self.word("AS")) };
                self.replace(source.span.clone(), format!("({inner}){alias}"))
            })
            .collect();
        if used.is_empty() {
            return None;
        }
        let mut edits = vec![remove_cte(outline, position)?];
        edits.extend(used);
        Some(Change::new(format!("Put {} where it is used", outline.name(cte.name)), edits))
    }

    /// Makes a query a part of another one, for a further condition or a count.
    fn wrap(&self) -> Option<Change> {
        let outline = self.outline;
        let root = outline.queries.iter().find(|query| query.parent.is_none())?;
        let is_there = self.index == root.span.start && outline.is(self.index, "SELECT") && root.set.is_none();
        if !is_there || !outline.ctes.is_empty() || outline.is(self.index + 1, "SQL_CALC_FOUND_ROWS") {
            return None;
        }
        let (select, from) = (self.word("SELECT"), self.word("FROM"));
        let edits = vec![
            self.insert(self.start(root.span.start), format!("{select} * {from} (")),
            self.insert(outline.range(&root.span).end, format!(") {} t", self.word("AS"))),
        ];
        Some(Change::new("Wrap it in SELECT * FROM (…)", edits))
    }

    // ------------------------------------------------------------------------
    // Conditions
    // ------------------------------------------------------------------------

    /// Whether a value goes on at this token, as with the plus in `a + 1`.
    fn goes_on(&self, index: usize) -> bool {
        let outline = self.outline;
        let Some(token) = outline.tokens.get(index) else { return false };
        let is_calculation =
            token.kind == TokenKind::Operator && !outline.is_any(index, &["(", ")", ",", "<", ">", "=", "!", ";"]);
        // `a DIV b` and `a COLLATE b`. An alias comes after the value.
        let is_word = outline.is_name(index) && outline.role(index) == Role::Used;
        is_calculation || is_word || outline.is_any(index, &["COLLATE", "INTERVAL", "ESCAPE"])
    }

    /// Where the value that ends at this token starts: a name with its table, a call, or
    /// something in parentheses. `None` if it is only a part of a larger one.
    fn value_before(&self, last: usize) -> Option<usize> {
        let outline = self.outline;
        let mut start = last;
        if outline.is(last, ")") {
            start = (0..last).rev().find(|index| outline.is(*index, "(") && outline.close(*index) == last)?;
            if start > 0 && outline.is_name(start - 1) {
                start -= 1;
            }
        } else if outline.tokens[last].kind == TokenKind::Operator {
            return None;
        }
        while start >= 2 && outline.is(start - 1, ".") && outline.is_name(start - 2) {
            start -= 2;
        }
        (start == 0 || !self.goes_on(start - 1)).then_some(start)
    }

    /// The end of the value that starts at this token, in the same way.
    fn value_after(&self, first: usize) -> Option<usize> {
        let outline = self.outline;
        let kind = |index: usize| outline.tokens.get(index).map(|token| token.kind);
        let mut last = first;
        // Of these, more follows, or they only work on the right side.
        if outline.is_any(first, &["ANY", "ALL", "SOME", "SYMMETRIC", "CASE", "INTERVAL", "NOT", "EXISTS", "ROW"]) {
            return None;
        }
        // `-1`, and types in front as in `DATE '2024-01-01'`
        if outline.is_any(first, &["-", "+"]) || outline.is_name(first) && kind(first + 1) == Some(TokenKind::String) {
            last += 1;
        }
        while outline.is(last + 1, ".") && outline.is_name(last + 2) {
            last += 2;
        }
        if outline.is(last, "(") {
            last = outline.close(last);
        } else if outline.is(last + 1, "(") && outline.is_name(last) {
            last = outline.close(last + 1);
        } else if kind(last)? == TokenKind::Operator {
            return None;
        }
        (last < outline.tokens.len() && !self.goes_on(last + 1)).then_some(last + 1)
    }

    /// The operator of the comparison at a token, which can have more than one character.
    fn operator(&self, index: usize) -> Option<Span> {
        let outline = self.outline;
        let is_part = |index: usize| outline.is_any(index, &["<", ">", "=", "!"]);
        let joins = |index: usize| is_part(index) && outline.tokens[index - 1].end == outline.tokens[index].start;
        if !is_part(index) {
            return None;
        }
        let start = (1..=index).rev().find(|index| !(joins(*index) && is_part(index - 1)))?;
        let end = (index + 1..outline.tokens.len()).find(|index| !joins(*index)).unwrap_or(outline.tokens.len());
        COMPARISONS.iter().any(|(operator, _)| outline.slice(&(start..end)) == *operator).then_some(start..end)
    }

    /// A comparison as its left side, its operator and its right side. It has to be all of `span`.
    fn comparison(&self, span: &Span) -> Option<(Span, &str, Span)> {
        let operator = self.outline.top_level(span.clone()).find_map(|index| self.operator(index))?;
        let (left, right) = (span.start..operator.start, operator.end..span.end);
        let is_whole = !left.is_empty()
            && !right.is_empty()
            && self.value_before(left.end - 1) == Some(left.start)
            && self.value_after(right.start).is_none_or(|end| end == right.end);
        is_whole.then(|| (left, self.outline.slice(&operator), right))
    }

    /// The conditions around the caret, as far as nothing but `word` is between them.
    fn joined_by(&self, word: &str) -> Option<Vec<Span>> {
        let outline = self.outline;
        let query = &outline.queries[outline.query_at(self.index)?];
        // The innermost parentheses that group conditions, or else the whole clause.
        let groups = (query.span.start..self.index).filter(|open| {
            let is_call = *open > 0 && (outline.is_name(open - 1) || outline.is(open - 1, "IN"));
            outline.is(*open, "(") && !is_call && outline.close(*open) > self.index
        });
        let mut around: Vec<Span> = groups.map(|open| open + 1..outline.close(open)).collect();
        let conditions = |kind| matches!(kind, ClauseKind::Where | ClauseKind::Having);
        around.extend(query.clauses.iter().filter(|clause| conditions(clause.kind)).map(|clause| clause.body.clone()));
        around.extend(query.sources.iter().filter_map(|source| source.join.as_ref()?.on.clone()));
        let span = around.into_iter().filter(|span| span.contains(&self.index)).min_by_key(Span::len)?;

        let other = if word == "OR" { "AND" } else { "OR" };
        let is_here = |parts: &[Span]| parts.iter().any(|part| part.contains(&self.index));
        let mut parts = Vec::new();
        let mut start = span.start;
        let mut is_between = false;
        for index in outline.top_level(span.clone()) {
            is_between |= outline.is(index, "BETWEEN");
            // The `AND` of `BETWEEN` joins nothing.
            if is_between && outline.is(index, "AND") {
                is_between = false;
            } else if outline.is(index, other) {
                parts.push(start..index);
                if is_here(&parts) {
                    return Some(parts);
                }
                parts.clear();
                start = index + 1;
            } else if outline.is(index, word) {
                parts.push(start..index);
                start = index + 1;
            }
        }
        parts.push(start..span.end);
        is_here(&parts).then_some(parts)
    }

    fn flip(&self) -> Option<Change> {
        let outline = self.outline;
        let near = [self.index, self.index + 1, self.index.wrapping_sub(1)];
        let operator = near
            .into_iter()
            .find_map(|index| (index > 0 && index < outline.tokens.len()).then(|| self.operator(index)).flatten())?;
        let query = outline.query_at(operator.start)?;
        // In `SET a = 1` it is no comparison.
        if outline
            .clause_at(query, operator.start)
            .is_none_or(|clause| matches!(clause.kind, ClauseKind::Set | ClauseKind::Conflict | ClauseKind::Other))
        {
            return None;
        }
        let sign = outline.slice(&operator);
        let (_, turned) = COMPARISONS.iter().find(|(own, _)| *own == sign)?;
        let start = self.value_before(operator.start - 1)?;
        let end = self.value_after(operator.end)?;
        let (left, right) = (start..operator.start, operator.end..end);
        if outline.is(left.start, "NULL") || outline.is(right.start, "NULL") {
            return None;
        }
        let text = format!("{} {turned} {}", outline.slice(&right), outline.slice(&left));
        Some(Change::new(format!("Change to {text}"), vec![self.replace(start..end, text)]))
    }

    /// Finds `x IN (…)` or the like around the caret, by the place of its keyword.
    fn keyword_around(&self, word: &str) -> Option<usize> {
        let outline = self.outline;
        let first = self.index.saturating_sub(30);
        let is_around = |index: &usize| {
            let start = self.value_before(index.checked_sub(1 + usize::from(outline.is(index - 1, "NOT")))?)?;
            let end = if outline.is(index + 1, "(") { outline.close(index + 1) + 1 } else { index + 6 };
            (start..end).contains(&self.index).then_some(())
        };
        let end = (self.index + 8).min(outline.tokens.len());
        (first.max(1)..end).filter(|index| outline.is(*index, word)).find(|index| is_around(index).is_some())
    }

    fn in_to_or(&self) -> Option<Change> {
        let outline = self.outline;
        let word = self.keyword_around("IN").filter(|word| outline.is(word + 1, "("))?;
        let is_not = outline.is(word - 1, "NOT");
        let close = outline.close(word + 1);
        let values = outline.list(word + 2..close);
        let is_query = outline.is_any(word + 2, &["SELECT", "WITH", "VALUES"]);
        if is_query || values.is_empty() || close >= outline.tokens.len() {
            return None;
        }
        let left = self.value_before(word - 1 - usize::from(is_not))?..word - usize::from(is_not);
        let (sign, joint) = if is_not { ("<>", "AND") } else { ("=", "OR") };
        let parts: Vec<String> =
            values.iter().map(|value| format!("{} {sign} {}", outline.slice(&left), outline.slice(value))).collect();
        let text = parts.join(&format!(" {} ", self.word(joint)));
        let text = if parts.len() > 1 { format!("({text})") } else { text };
        Some(Change::new(format!("Replace IN with {joint}"), vec![self.replace(left.start..close + 1, text)]))
    }

    fn or_to_in(&self) -> Option<Change> {
        let outline = self.outline;
        let parts = self.joined_by("OR").filter(|parts| parts.len() > 1)?;
        let sides: Vec<_> = parts.iter().map(|part| self.comparison(part)).collect::<Option<_>>()?;
        let left = outline.slice(&sides[0].0);
        if !sides.iter().all(|(own, sign, _)| *sign == "=" && outline.slice(own).eq_ignore_ascii_case(left)) {
            return None;
        }
        let values: Vec<&str> = sides.iter().map(|(_, _, value)| outline.slice(value)).collect();
        let mut span = parts[0].start..parts[parts.len() - 1].end;
        if span.start > 0 && outline.is(span.start - 1, "(") && outline.is(span.end, ")") {
            span = span.start - 1..span.end + 1;
        }
        let text = format!("{left} {} ({})", self.word("IN"), values.join(", "));
        Some(Change::new("Replace OR with IN", vec![self.replace(span, text)]))
    }

    fn split_between(&self) -> Option<Change> {
        let outline = self.outline;
        let word = self.keyword_around("BETWEEN").filter(|word| !outline.is(word - 1, "NOT"))?;
        let and = self.value_after(word + 1).filter(|and| outline.is(*and, "AND"))?;
        let end = self.value_after(and + 1)?;
        let start = self.value_before(word - 1)?;
        let (value, low, high) =
            (outline.slice(&(start..word)), outline.slice(&(word + 1..and)), outline.slice(&(and + 1..end)));
        let text = format!("{value} >= {low} {} {value} <= {high}", self.word("AND"));
        Some(Change::new("Replace BETWEEN with two comparisons", vec![self.replace(start..end, text)]))
    }

    fn make_between(&self) -> Option<Change> {
        let outline = self.outline;
        let parts = self.joined_by("AND")?;
        let current = parts.iter().position(|part| part.contains(&self.index))?;
        let pairs = [current.checked_sub(1).map(|before| (before, current)), Some((current, current + 1))];
        for (first, second) in pairs.into_iter().flatten().filter(|(_, second)| *second < parts.len()) {
            let (Some(a), Some(b)) = (self.comparison(&parts[first]), self.comparison(&parts[second])) else {
                continue;
            };
            let (value, low, high) = match (a.1, b.1) {
                (">=", "<=") => (a.0.clone(), a.2, b.2),
                ("<=", ">=") => (a.0.clone(), b.2, a.2),
                _ => continue,
            };
            if !outline.slice(&a.0).eq_ignore_ascii_case(outline.slice(&b.0)) {
                continue;
            }
            let (value, low, high) = (outline.slice(&value), outline.slice(&low), outline.slice(&high));
            let text = format!("{value} {} {low} {} {high}", self.word("BETWEEN"), self.word("AND"));
            let edit = self.replace(parts[first].start..parts[second].end, text);
            return Some(Change::new("Replace the two comparisons with BETWEEN", vec![edit]));
        }
        None
    }

    fn on_to_using(&self) -> Option<Change> {
        let outline = self.outline;
        let (query, position) = self.source()?;
        let own = &outline.queries[query];
        let on = own.sources[position].join.as_ref()?.on.clone()?;
        let label = outline.label(&own.sources[position])?;
        let mut columns = Vec::new();
        let mut start = on.start;
        let ends = outline.top_level(on.clone()).filter(|index| outline.is(*index, "AND")).chain([on.end]);
        for end in ends {
            let (left, sign, right) = self.comparison(&(start..end))?;
            let is_pair = left.len() == 3 && right.len() == 3 && sign == "=";
            let same = is_pair && outline.name(left.end - 1).eq_ignore_ascii_case(&outline.name(right.end - 1));
            let mut sides = [left.start, right.start].into_iter();
            if !same || !sides.any(|side| outline.name(side).eq_ignore_ascii_case(&label)) {
                return None;
            }
            columns.push(outline.str(left.end - 1));
            start = end + 1;
        }
        let text = format!("{} ({})", self.word("USING"), columns.join(", "));
        Some(Change::new("Replace ON with USING", vec![self.replace(on.start - 1..on.end, text)]))
    }

    fn using_to_on(&self) -> Option<Change> {
        let outline = self.outline;
        let (query, position) = self.source()?;
        let own = &outline.queries[query];
        let columns = own.sources[position].join.as_ref()?.using.as_ref()?;
        let label = |source: usize| self.label(query, source);
        let joined = label(position)?;
        let mut parts = Vec::new();
        let mut edits = Vec::new();
        for column in columns {
            let name = outline.name(*column);
            let has = |source: &usize| match self.names.fields(query, *source) {
                Some(fields) => fields.iter().any(|field| field.is(&name)),
                None => position == 1,
            };
            let other = label((0..position).find(has)?)?;
            parts.push(format!("{other}.{0} = {joined}.{0}", outline.str(*column)));
            // Without `USING` it is no longer clear which one of them is meant.
            let is_free = |index: &usize| {
                outline.is_name(*index)
                    && outline.role(*index) == Role::Used
                    && !self.names.is_qualified(*index)
                    && !outline.is_any(index + 1, &["(", "."])
                    && outline.query_at(*index) == Some(query)
                    && outline.name(*index).eq_ignore_ascii_case(&name)
            };
            let free = own.span.clone().filter(is_free);
            edits.extend(free.map(|index| self.insert(self.start(index), format!("{other}."))));
        }
        let word = columns.first()? - 2;
        let end = outline.close(word + 1) + 1;
        let text = format!("{} {}", self.word("ON"), parts.join(&format!(" {} ", self.word("AND"))));
        edits.push(self.replace(word..end, text));
        Some(Change::new("Replace USING with ON", edits))
    }

    /// `CASE WHEN a IS NULL THEN b ELSE a END`
    fn case_to_coalesce(&self) -> Option<Change> {
        let outline = self.outline;
        let start = (0..=self.index).rev().find(|index| outline.is(*index, "CASE"))?;
        let word = |from: usize, word: &str| (from..outline.tokens.len()).find(|index| outline.is(*index, word));
        let then = word(start, "THEN")?;
        let (otherwise, end) = (word(then, "ELSE")?, word(then, "END")?);
        if !outline.is(start + 1, "WHEN") || end < self.index || otherwise > end || then < start + 5 {
            return None;
        }
        let value = outline.slice(&(start + 2..then - 2));
        let is_null = outline.is(then - 2, "IS") && outline.is(then - 1, "NULL");
        let has_more = (start + 2..end).any(|index| outline.is_any(index, &["WHEN", "CASE"]));
        if !is_null || has_more || outline.slice(&(otherwise + 1..end)) != value {
            return None;
        }
        let instead = outline.slice(&(then + 1..otherwise));
        let text = format!("coalesce({value}, {instead})");
        Some(Change::new(format!("Change to {text}"), vec![self.replace(start..end + 1, text)]))
    }

    // ------------------------------------------------------------------------
    // Results
    // ------------------------------------------------------------------------

    /// In `ORDER BY` and `GROUP BY`, a column can have its name or its place.
    fn name_to_number(&self) -> Option<Change> {
        let outline = self.outline;
        let query = outline.query_at(self.index)?;
        let clause = outline.clause_at(query, self.index)?;
        let is_list = matches!(clause.kind, ClauseKind::Order | ClauseKind::Group) && clause.body.contains(&self.index);
        let items = &outline.queries[query].items;
        if !is_list || items.iter().any(|item| item.is_star) {
            return None;
        }
        let part = outline.list(clause.body.clone()).into_iter().find(|part| part.contains(&self.index))?;
        if outline.top_level(part.clone()).any(|index| outline.is(index, "COLLATE")) {
            return None;
        }
        let is_word = |index: &usize| outline.is_any(*index, &["ASC", "DESC", "NULLS", "USING"]);
        let end = outline.top_level(part.clone()).find(is_word).unwrap_or(part.end);
        let value = part.start..end;
        let typed = outline.slice(&value);
        if let Ok(number) = typed.parse::<usize>() {
            let item = items.get(number.checked_sub(1)?)?;
            let name = item.alias.map_or(outline.slice(&item.value), |alias| outline.str(alias));
            return Some(Change::new(format!("Replace {number} with {name}"), vec![self.replace(value, name)]));
        }
        let is_same = |item: &rdg_sql::outline::Item| {
            let alias = item.alias.map(|alias| outline.str(alias));
            let last = outline.item_name(item).map(|name| outline.str(name));
            [Some(outline.slice(&item.value)), alias, last].into_iter().flatten().any(|n| n.eq_ignore_ascii_case(typed))
        };
        let number = items.iter().position(is_same)? + 1;
        Some(Change::new(format!("Replace {typed} with {number}"), vec![self.replace(value, number.to_string())]))
    }

    /// The query at the caret, if the caret is on its list of columns or its grouping.
    fn distinct_to_group(&self) -> Option<Change> {
        let outline = self.outline;
        let own = &outline.queries[outline.query_at(self.index)?];
        let select = own.clauses.iter().find(|clause| clause.kind == ClauseKind::Select)?;
        let distinct = select.head.start + 1;
        let is_there = select.head.contains(&self.index) && outline.is(distinct, "DISTINCT") && select.head.len() == 2;
        let is_grouped = own.clauses.iter().any(|clause| matches!(clause.kind, ClauseKind::Group | ClauseKind::Having));
        let has_call = select.body.clone().any(|index| outline.is(index, "("));
        if !is_there || is_grouped || has_call || own.items.is_empty() || own.items.iter().any(|item| item.is_star) {
            return None;
        }
        let columns: Vec<&str> = own.items.iter().map(|item| outline.slice(&item.value)).collect();
        let from = own.clauses.iter().rfind(|clause| matches!(clause.kind, ClauseKind::From | ClauseKind::Where))?;
        let edits = vec![
            Edit { range: self.start(distinct)..self.start(distinct + 1), text: String::new() },
            self.insert(outline.range(&from.body).end, format!(" {} {}", self.word("GROUP BY"), columns.join(", "))),
        ];
        Some(Change::new("Replace DISTINCT with GROUP BY", edits))
    }

    fn group_to_distinct(&self) -> Option<Change> {
        let outline = self.outline;
        let own = &outline.queries[outline.query_at(self.index)?];
        let position = own.clauses.iter().position(|c| c.kind == ClauseKind::Group && c.head.contains(&self.index))?;
        let group = &own.clauses[position];
        let grouped = outline.list(group.body.clone());
        let is_same = own.items.len() == grouped.len()
            && own
                .items
                .iter()
                .zip(&grouped)
                .all(|(item, part)| outline.slice(&item.value).eq_ignore_ascii_case(outline.slice(part)));
        let select = own.clauses.iter().find(|clause| clause.kind == ClauseKind::Select)?;
        let has_having = own.clauses.iter().any(|clause| clause.kind == ClauseKind::Having);
        if !is_same || has_having || select.head.len() > 1 || position == 0 {
            return None;
        }
        let before = outline.range(&own.clauses[position - 1].body).end;
        let edits = vec![
            self.insert(self.end(select.head.start), format!(" {}", self.word("DISTINCT"))),
            Edit { range: before..outline.range(&group.body).end, text: String::new() },
        ];
        Some(Change::new("Replace GROUP BY with DISTINCT", edits))
    }

    // ------------------------------------------------------------------------
    // Inserts
    // ------------------------------------------------------------------------

    fn remove_column(&self) -> Option<Change> {
        let outline = self.outline;
        let own = outline.queries.iter().find(|query| {
            let parts = query.columns.iter().chain(query.rows.iter().flatten());
            !query.columns.is_empty() && parts.into_iter().any(|part| part.contains(&self.index))
        })?;
        let mut lists: Vec<Vec<Span>> = vec![own.columns.clone()];
        lists.extend(own.rows.iter().cloned());
        if let Some(select) = own.select {
            let items = &outline.queries[select].items;
            let has_star = items.iter().any(|item| item.is_star) || outline.queries[select].set.is_some();
            if has_star {
                return None;
            }
            lists.push(
                items.iter().map(|item| item.value.start..item.alias.map_or(item.value.end, |a| a + 1)).collect(),
            );
        }
        let position = lists.iter().find_map(|list| list.iter().position(|part| part.contains(&self.index)))?;
        if own.columns.len() < 2 || lists.iter().any(|list| list.len() != own.columns.len()) {
            return None;
        }
        let remove = |list: &Vec<Span>| {
            let own = outline.range(&list[position]);
            // Its comma goes too: the one behind it, or in front of the last one.
            let range = match list.get(position + 1) {
                Some(next) => own.start..outline.range(next).start,
                None => outline.range(&list[position - 1]).end..own.end,
            };
            Edit { range, text: String::new() }
        };
        let name = outline.slice(&own.columns[position]);
        Some(Change::new(format!("Remove {name} and its values"), lists.iter().map(remove).collect()))
    }

    fn split_insert(&self) -> Option<Change> {
        let outline = self.outline;
        let own = outline.queries.iter().find(|query| query.parent.is_none())?;
        let values = own.clauses.iter().find(|clause| clause.kind == ClauseKind::Values)?;
        let is_there = self.index <= values.head.start && outline.is(own.span.start, "INSERT");
        if !is_there || own.rows.len() < 2 || own.rows.iter().any(Vec::is_empty) {
            return None;
        }
        let head = outline.slice(&(own.span.start..values.head.end));
        let first = outline.range(&own.rows[0][0]).start;
        let after = outline.slice(&(values.body.end..own.span.end));
        let after = if after.is_empty() { String::new() } else { format!(" {after}") };
        let row = |row: &Vec<Span>| outline.slice(&(row[0].start - 1..row[row.len() - 1].end + 1));
        let statements: Vec<String> = own.rows.iter().map(|own| format!("{head} {}{after}", row(own))).collect();
        debug_assert!(first > outline.range(&own.span).start);
        let edit = Edit { range: outline.range(&own.span), text: statements.join(";\n") };
        Some(Change::new(format!("Split into {} INSERTs", own.rows.len()), vec![edit]))
    }
}

/// Puts the rows of the next `INSERT`s into the same table together with this one.
fn merge_inserts(engine: Engine, writer: &Writer, statement: Range<usize>) -> Option<Change> {
    let text = writer.outline.text;
    // The part up to `VALUES`, and the rows.
    let parts = |outline: &Outline| {
        let own = outline.queries.first()?;
        let values = own.clauses.last().filter(|clause| clause.kind == ClauseKind::Values)?;
        let head = (own.span.start..values.head.end).map(|index| outline.str(index).to_lowercase());
        outline.is(own.span.start, "INSERT").then(|| (head.collect::<Vec<_>>(), outline.range(&values.body)))
    };
    let (head, rows) = parts(writer.outline)?;
    let mut merged = text[rows.clone()].to_owned();
    let mut end = statement.end;
    let mut count = 0;
    for next in split(text, engine.dialect()).into_iter().filter(|next| next.range.start >= statement.end) {
        let outline = Outline::new(text, next.range.clone(), engine.dialect());
        let Some((_, rows)) = outline.as_ref().and_then(parts).filter(|(other, _)| *other == head) else { break };
        merged.push_str(&format!(",\n{}", &text[rows]));
        end = next.range.end;
        count += 1;
    }
    let title = format!("Join with the next {}", if count == 1 { "INSERT".into() } else { format!("{count} INSERTs") });
    (count > 0).then(|| Change::new(title, vec![Edit { range: rows.start..end, text: merged }]))
}

/// A short name for a table that is still free: `oi` for `order_items`.
pub(crate) fn alias(engine: Engine, table: &str, taken: &[String]) -> String {
    let mut short = String::new();
    let mut is_start = true;
    let mut was_small = false;
    for letter in table.chars() {
        if letter.is_alphabetic() && (is_start || was_small && letter.is_uppercase()) {
            short.extend(letter.to_lowercase());
        }
        is_start = !letter.is_alphanumeric();
        was_small = letter.is_lowercase();
    }
    if short.is_empty() {
        short.push('t');
    }
    let is_free = |name: &String| {
        identifier(engine, name) == *name && !taken.iter().any(|taken| taken.eq_ignore_ascii_case(name))
    };
    let numbered = (2..).map(|number| format!("{short}{number}"));
    [short.clone()].into_iter().chain(numbered).find(is_free).expect("there is always a next number")
}

/// All edits of a change as one, and where an offset is after it.
pub fn merge(text: &str, mut edits: Vec<Edit>, offset: usize) -> Option<(Edit, usize)> {
    edits.sort_by_key(|edit| (edit.range.start, edit.range.end));
    let range = edits.first()?.range.start..edits.iter().map(|edit| edit.range.end).max()?;
    let (mut merged, mut at) = (String::new(), range.start);
    let mut moved = offset;
    for edit in &edits {
        // Two parts that overlap cannot both be done.
        if edit.range.start < at {
            continue;
        }
        merged.push_str(&text[at..edit.range.start]);
        let start = range.start + merged.len();
        merged.push_str(&edit.text);
        at = edit.range.end;
        if edit.range.end <= offset {
            moved = start + edit.text.len() + (offset - edit.range.end);
        } else if edit.range.contains(&offset) {
            moved = start + edit.text.len();
        }
    }
    merged.push_str(&text[at..range.end]);
    Some((Edit { range, text: merged }, moved))
}
