//! Decides which rows a joined query needs from where.

use std::{
    collections::{BTreeSet, HashSet},
    ops::Range,
    sync::Arc,
};

use ripgrip_sql::{
    Dialect, Edit, StatementKind, TokenKind,
    outline::{ClauseKind, Origin, Outline, Source, Span},
    statement_kind,
};

use super::{Place, can_join, place};
use crate::{
    Column, DataSource, DbError, Engine, Result, Value,
    code::names::Names,
    copy::Family,
    edit::{literal, qualified, quote},
    value::is_plain_number,
};

/// The schema for the rows of whole subqueries. The database that SQLite opens first has this name.
pub const MAIN: &str = "main";

pub enum Plan {
    /// One data source has everything, so the query runs there, in the SQL of that database.
    There(Box<DataSource>, Rewritten),
    /// These rows have to come here first.
    Here(Vec<Part>, Rewritten),
}

/// Rows that become a table here.
#[derive(Debug)]
pub struct Part {
    pub source: DataSource,
    /// The name of the table here.
    pub schema: String,
    pub table: String,
    pub rows: Rows,
}

#[derive(Debug)]
pub enum Rows {
    OfTable {
        /// As the server knows it.
        name: String,
        /// Only columns with one of these names, in lower case, unless this is `None`.
        columns: Option<Arc<BTreeSet<String>>>,
        filters: Vec<Filter>,
    },
    /// Of a subquery that one data source can answer alone. It runs there, in its own SQL.
    OfQuery(Rewritten),
}

/// SQL that was made from a part of another one.
#[derive(Debug)]
pub struct Rewritten {
    pub sql: String,
    /// What was taken over, as its place in the original and its start here.
    kept: Vec<(Range<usize>, usize)>,
}

impl Rewritten {
    /// The edits are in the order of their places.
    fn new(original: &str, range: Range<usize>, edits: Vec<Edit>) -> Self {
        let (mut sql, mut kept, mut from) = (String::new(), Vec::new(), range.start);
        for edit in edits {
            kept.push((from..edit.range.start, sql.len()));
            sql += &original[from..edit.range.start];
            sql += &edit.text;
            from = edit.range.end;
        }
        kept.push((from..range.end, sql.len()));
        sql += &original[from..range.end];
        Self { sql, kept }
    }

    /// Moves the place of an error to where the user sees it.
    pub fn trace(&self, error: DbError) -> DbError {
        let position = error.position.map(|position| {
            let (place, start) =
                self.kept.iter().rev().find(|(_, start)| *start <= position).unwrap_or_else(|| &self.kept[0]);
            (place.start + position.saturating_sub(*start)).min(place.end)
        });
        DbError { position, ..error }
    }
}

/// A condition that a server can check before it sends the rows. The query checks it here as well,
/// so this may let too many rows through, but it must not leave one out that counts here.
#[derive(Debug, Clone, PartialEq)]
pub struct Filter {
    column: String,
    operator: String,
    values: Vec<Value>,
}

impl Filter {
    pub fn is_for(&self, column: &Column) -> bool {
        self.column.eq_ignore_ascii_case(&column.name)
    }

    /// `None` if the database could see it in another way than SQLite.
    pub fn sql(&self, engine: Engine, column: &Column) -> Option<String> {
        let family = Family::of(engine, &column.type_name);
        let is_equality = matches!(self.operator.as_str(), "=" | "IN");
        let operator = match &self.values[..] {
            _ if engine == Engine::Sqlite => return None,
            values if values.iter().all(|value| matches!(value, Value::Number(_))) => match family {
                Family::Integer(_) | Family::Decimal(_) => &self.operator,
                Family::Bool if engine == Engine::Mysql => &self.operator,
                // A server compares numbers of four bytes in another way.
                _ => return None,
            },
            values if values.iter().all(|value| matches!(value, Value::Text(_))) => match family {
                Family::Text | Family::Varchar(_) | Family::Char(_) if is_equality => &self.operator,
                Family::Date | Family::Timestamp | Family::Moment if values.iter().all(is_time) => {
                    // Here these are texts, and `2026-12-01 00:00:00` comes after `2026-12-01`.
                    match self.operator.as_str() {
                        ">" => ">=",
                        "<" => "<=",
                        other => other,
                    }
                }
                _ => return None,
            },
            _ => return None,
        };
        let values: Vec<String> = self.values.iter().map(|value| literal(engine, value)).collect();
        let values = if operator == "IN" { format!("({})", values.join(", ")) } else { values.concat() };
        Some(format!("{} {operator} {values}", quote(engine, &column.name)))
    }
}

/// Whether a text is a time in the only form that sorts like one.
fn is_time(value: &Value) -> bool {
    const FORM: &[u8] = b"0000-00-00 00:00:00.000000";
    let Value::Text(text) = value else { return false };
    let fits = |(byte, form): (u8, &u8)| if *form == b'0' { byte.is_ascii_digit() } else { byte == *form };
    matches!(text.len(), 10 | 16 | 19..=26) && text.bytes().zip(FORM).all(fits)
}

pub fn plan(sql: &str, sources: &[DataSource]) -> Result<Plan> {
    if statement_kind(sql, Dialect::Sqlite) != StatementKind::Query {
        return Err(DbError::query("Over several data sources, only SELECT, WITH and VALUES can run"));
    }
    let Some(outline) = Outline::new(sql, 0..sql.len(), Dialect::Sqlite) else {
        return Ok(Plan::Here(Vec::new(), Rewritten::new(sql, 0..sql.len(), Vec::new())));
    };
    Reading::new(&outline, sources)?.plan()
}

/// A table of a data source, where the query names it.
struct Mention {
    /// The query and the source of the outline.
    at: (usize, usize),
    /// The tokens of the name.
    span: Span,
    place: Place,
    /// What is in front of the table, without quotes.
    schema: String,
    table: String,
}

struct Reading<'a> {
    outline: &'a Outline<'a>,
    tables: Vec<Mention>,
    /// Names from `WITH` that are used as a table: the token, and the position of the CTE.
    ctes: Vec<(usize, usize)>,
}

impl<'a> Reading<'a> {
    fn new(outline: &'a Outline<'a>, sources: &[DataSource]) -> Result<Self> {
        let names = Names::new(outline, Engine::Sqlite, None);
        let (mut tables, mut ctes) = (Vec::new(), Vec::new());
        for (query, own) in outline.queries.iter().enumerate() {
            for (index, source) in own.sources.iter().enumerate() {
                let Origin::Table(tokens) = &source.origin else { continue };
                let [before @ .., last] = &tokens[..] else { continue };
                if let Some(cte) = names.cte(source) {
                    ctes.push((*last, cte));
                    continue;
                }
                let table = outline.name(*last);
                let wrong = |message: String| DbError {
                    position: Some(outline.tokens[tokens[0]].start),
                    ..DbError::query(message)
                };
                if before.is_empty() {
                    if table.starts_with("sqlite_") {
                        continue;
                    }
                    let example = sources.iter().find(|source| can_join(source)).map_or("shop", |source| &source.name);
                    return Err(wrong(format!(
                        "{table} needs the name of its data source in front, such as {}.{table}",
                        spelled(example)
                    )));
                }
                let schema = before.iter().map(|token| outline.name(*token)).collect::<Vec<_>>().join(".");
                let Some(place) = place(sources, &schema) else {
                    return Err(wrong(format!("There is no data source {schema}")));
                };
                tables.push(Mention { at: (query, index), span: tokens[0]..last + 1, place, schema, table });
            }
        }
        Ok(Self { outline, tables, ctes })
    }

    fn plan(&self) -> Result<Plan> {
        let everything = 0..self.outline.tokens.len();
        if let Some(source) = self.only_source(&everything) {
            return Ok(Plan::There(Box::new(source.clone()), self.as_there(&everything)));
        }
        let (mut parts, mut edits, mut answered) = (Vec::new(), Vec::new(), Vec::<Span>::new());
        for query in self.subqueries() {
            if answered.iter().any(|larger| larger.contains(&query.start)) {
                continue;
            }
            let Some(source) = self.only_source(&query) else { continue };
            let table = format!("q{}", parts.len() + 1);
            edits.push(Edit { range: self.outline.range(&query), text: format!("SELECT * FROM {MAIN}.{table}") });
            let rows = Rows::OfQuery(self.as_there(&query));
            parts.push(Part { source: source.clone(), schema: MAIN.into(), table, rows });
            answered.push(query);
        }

        let words = Arc::new(self.words());
        let left = self.tables.iter().filter(|table| !answered.iter().any(|query| query.contains(&table.span.start)));
        let left: Vec<&Mention> = left.collect();
        let mut done = HashSet::new();
        for table in &left {
            if [MAIN, "temp"].iter().any(|taken| table.schema.eq_ignore_ascii_case(taken)) {
                return Err(DbError::query(format!(
                    "A data source called {} needs another name for this, as SQLite uses that one itself",
                    table.schema
                )));
            }
            // Its parts are one name here.
            if table.span.len() > 3 {
                let text = qualified(Engine::Sqlite, &table.schema, &table.table);
                edits.push(Edit { range: self.outline.range(&table.span), text });
            }
            let name = |table: &Mention| (table.schema.to_lowercase(), table.table.to_lowercase());
            if !done.insert(name(table)) {
                continue;
            }
            // The same rows are for all of them.
            let same: Vec<&&Mention> = left.iter().filter(|other| name(other) == name(table)).collect();
            let is_whole = same.iter().any(|table| self.needs_all_columns(table));
            let filters = if same.len() == 1 { self.filters(table) } else { Vec::new() };
            parts.push(Part {
                source: table.place.source.clone(),
                schema: table.schema.clone(),
                table: table.table.clone(),
                rows: Rows::OfTable {
                    name: self.name_there(table),
                    columns: (!is_whole).then(|| words.clone()),
                    filters,
                },
            });
        }
        edits.sort_by_key(|edit| edit.range.start);
        Ok(Plan::Here(parts, Rewritten::new(self.outline.text, 0..self.outline.text.len(), edits)))
    }

    /// The queries in `FROM` and in `WITH`, without their parentheses, the larger ones first. Other
    /// subqueries can use columns of the query around them.
    fn subqueries(&self) -> Vec<Span> {
        let outline = self.outline;
        let sources = outline.queries.iter().flat_map(|query| &query.sources);
        let opening = sources
            .filter(|source| matches!(source.origin, Origin::Query(Some(_))))
            .map(|source| source.span.start)
            .chain(outline.ctes.iter().filter_map(|cte| {
                cte.query?;
                cte.span.clone().find(|index| outline.is(*index, "(") && outline.close(*index) + 1 == cte.span.end)
            }));
        let inside = opening.filter(|index| outline.is(*index, "(")).map(|index| index + 1..outline.close(index));
        let mut queries: Vec<Span> = inside.collect();
        queries.sort_by_key(|query| std::cmp::Reverse(query.len()));
        queries
    }

    /// The data source that has all tables of a part.
    fn only_source(&self, span: &Span) -> Option<&DataSource> {
        let from_outside =
            |(token, cte): &(usize, usize)| span.contains(token) && !span.contains(&self.outline.ctes[*cte].name);
        if self.ctes.iter().any(from_outside) {
            return None;
        }
        let mut sources =
            self.tables.iter().filter(|table| span.contains(&table.span.start)).map(|table| &table.place.source);
        let first = sources.next()?;
        // The database of the data source itself can also be named like the others on the server.
        let is_same = |other: &DataSource| (other.root(), &other.database) == (first.root(), &first.database);
        sources.all(is_same).then_some(first)
    }

    /// A part as its data source understands it.
    fn as_there(&self, span: &Span) -> Rewritten {
        let tables = self.tables.iter().filter(|table| span.contains(&table.span.start));
        let mut edits: Vec<Edit> =
            tables.map(|table| Edit { range: self.outline.range(&table.span), text: self.name_there(table) }).collect();
        edits.sort_by_key(|edit| edit.range.start);
        Rewritten::new(self.outline.text, self.outline.range(span), edits)
    }

    fn name_there(&self, table: &Mention) -> String {
        let engine = table.place.source.engine;
        // PostgreSQL turns names without quotes into lower case, and Oracle into capitals.
        let folded = |token: usize, name: &str| {
            let is_plain = self.outline.tokens[token].kind != TokenKind::QuotedIdent;
            match engine {
                _ if !is_plain => name.to_owned(),
                Engine::Oracle => name.to_uppercase(),
                _ if engine.is_postgres_like() => name.to_lowercase(),
                _ => name.to_owned(),
            }
        };
        let last = table.span.end - 1;
        let name = folded(last, &table.table);
        match &table.place.schema {
            Some(schema) => qualified(engine, &folded(last - 2, schema), &name),
            None => quote(engine, &name),
        }
    }

    /// All names in the statement. A column that is not among them is not needed.
    fn words(&self) -> BTreeSet<String> {
        let is_word = |kind: TokenKind| matches!(kind, TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::Keyword);
        let tokens = self.outline.tokens.iter().enumerate();
        tokens
            .filter(|(_, token)| is_word(token.kind))
            .map(|(index, _)| self.outline.name(index).to_lowercase())
            .collect()
    }

    fn needs_all_columns(&self, table: &Mention) -> bool {
        let query = &self.outline.queries[table.at.0];
        let is_natural = |source: &Source| source.join.as_ref().is_some_and(|join| join.is_natural);
        query.items.iter().any(|item| item.is_star) || query.sources.iter().any(is_natural)
    }

    /// The conditions of `WHERE` that are only about one table and fixed values. All of them have to
    /// be true, and none is for a row that a join has not found.
    fn filters(&self, table: &Mention) -> Vec<Filter> {
        let outline = self.outline;
        let query = &outline.queries[table.at.0];
        let Some(clause) = query.clauses.iter().find(|clause| clause.kind == ClauseKind::Where) else {
            return Vec::new();
        };
        let (mut conditions, mut start, mut in_between) = (Vec::new(), clause.body.start, false);
        for index in outline.top_level(clause.body.clone()) {
            match () {
                () if outline.is_any(index, &["OR", "CASE", "NOT"]) => return Vec::new(),
                () if outline.is(index, "BETWEEN") => in_between = true,
                () if outline.is(index, "AND") && !std::mem::take(&mut in_between) => {
                    conditions.push(start..index);
                    start = index + 1;
                }
                () => {}
            }
        }
        conditions.push(start..clause.body.end);
        conditions.into_iter().filter_map(|condition| self.filter(table, condition)).collect()
    }

    fn filter(&self, table: &Mention, condition: Span) -> Option<Filter> {
        let outline = self.outline;
        let sources = &outline.queries[table.at.0].sources;
        let label = outline.label(&sources[table.at.1])?;
        let start = condition.start;
        let column = if outline.is(start + 1, ".") {
            outline.name(start).eq_ignore_ascii_case(&label).then_some(start + 2)?
        } else {
            // With several tables, it is not clear yet whose column this is.
            (sources.len() == 1).then_some(start)?
        };
        if !outline.is_name(column) {
            return None;
        }
        let rest = column + 1..condition.end;
        let (operator, values) = if outline.is(rest.start, "IN") && outline.is(rest.start + 1, "(") {
            let list = rest.start + 2..rest.end - 1;
            let is_all = outline.close(rest.start + 1) == list.end;
            let values = is_all.then(|| outline.list(list).into_iter().map(|value| self.value(value)))?;
            ("IN".to_owned(), values.collect::<Option<Vec<_>>>()?)
        } else {
            // Each sign is a token.
            let signs = rest.clone().take_while(|index| outline.is_any(*index, &["<", ">", "="]));
            let operator: String = signs.map(|index| outline.str(index)).collect();
            let value = self.value(rest.start + operator.len()..rest.end)?;
            (operator, vec![value])
        };
        let is_known = matches!(operator.as_str(), "=" | "<" | "<=" | ">" | ">=" | "IN");
        (is_known && !values.is_empty()).then(|| Filter { column: outline.name(column), operator, values })
    }

    /// A number or a text, and nothing else.
    fn value(&self, span: Span) -> Option<Value> {
        let text = self.outline.slice(&span);
        let last = self.outline.tokens.get(span.end.checked_sub(1)?)?;
        match (last.kind, span.len()) {
            (TokenKind::Number, 1 | 2) if is_plain_number(text) => Some(Value::Number(text.to_owned())),
            (TokenKind::String, 1) => {
                let inner = text.strip_prefix('\'')?.strip_suffix('\'')?;
                Some(Value::Text(inner.replace("''", "'")))
            }
            _ => None,
        }
    }
}

/// A name as it has to be written in SQLite.
fn spelled(name: &str) -> String {
    let is_plain = name.starts_with(|c: char| c.is_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        && !ripgrip_sql::is_keyword(name);
    if is_plain { name.to_owned() } else { quote(Engine::Sqlite, name) }
}
