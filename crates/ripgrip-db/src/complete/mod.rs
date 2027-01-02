//! Code completion: what can be written at the caret.
//!
//! In a query, [`query`] knows what every place is for. Everything else, such as `DROP TABLE`
//! and the SQL of DynamoDB, only needs the word in front of the caret.

mod mongo;
mod query;
mod routine;
mod templates;

use std::{collections::HashSet, ops::Range};

use ripgrip_sql::{
    CompletionContext, Expected, Fragment, Function, KEYWORDS, REDIS_COMMANDS, TokenKind, completion_context,
    fragment_at, functions, needs_quotes, oracle, partiql, redshift, statement_at, tokenize, tsql, unquote,
};

pub use templates::Template;

use crate::{
    Catalog, Engine, OtherKind, RoutineKind, Schema, Table,
    code::about,
    edit::{collection_name, collection_path, quote, table_query},
    find::{rank, rank_in_case},
    settings::{Completing, Qualify},
    types::{MYSQL_CASTS, common_types, more_types},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateKind {
    Column,
    Table,
    View,
    Schema,
    /// Another name for the table in front of it.
    Alias,
    Function,
    Keyword,
    /// Of the routine around the caret.
    Variable,
    /// The condition of a join.
    Condition,
    /// A short word for a longer text.
    Template,
    /// The same, made by the user.
    OwnTemplate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub label: String,
    /// The text to insert: the label, quoted when the engine needs it.
    pub insert: String,
    pub kind: CandidateKind,
    /// Shown dimmed at the right, such as the column type.
    pub detail: String,
    /// Places in `insert` that are filled in one after the other.
    pub stops: Vec<Range<usize>>,
    /// More about it, in Markdown.
    pub about: Option<String>,
    /// Where the replaced text starts, if that is before the word at the caret.
    pub start: Option<usize>,
}

impl Candidate {
    fn new(label: impl Into<String>, insert: impl Into<String>, kind: CandidateKind) -> Self {
        Self {
            label: label.into(),
            insert: insert.into(),
            kind,
            detail: String::new(),
            stops: Vec::new(),
            about: None,
            start: None,
        }
    }

    fn detail(self, detail: impl Into<String>) -> Self {
        Self { detail: detail.into(), ..self }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    /// Accepting a candidate replaces this byte range.
    pub replace: Range<usize>,
    pub candidates: Vec<Candidate>,
    /// How many letters have to be typed before the candidates help without being asked for.
    /// None of them where one of the candidates has to come.
    pub letters: usize,
}

const LIMIT: usize = 50;

/// What the user has set about the candidates.
#[derive(Debug, Clone, Copy, Default)]
pub struct Wishes<'a> {
    /// Those that the user has made.
    pub templates: &'a [Template],
    pub names: Completing,
}

pub fn complete(catalog: Option<&Catalog>, wishes: Wishes, engine: Engine, text: &str, offset: usize) -> Completion {
    match engine {
        Engine::Redis => return redis_commands(text, offset),
        Engine::MongoDb => return mongo::complete(catalog, wishes, text, offset),
        _ => {}
    }
    if let Some((fragment, at)) = fragment_at(text, offset, engine.dialect()) {
        return complete_in_string(&fragment, complete(catalog, wishes, engine, &fragment.text, at));
    }
    match routine::complete(catalog, wishes, engine, text, offset) {
        Some(completion) => completion,
        None => complete_with(catalog, wishes, engine, text, offset, Vec::new()),
    }
}

/// What was found for the SQL in a string goes into the text around it.
fn complete_in_string(fragment: &Fragment, mut completion: Completion) -> Completion {
    completion.replace = fragment.range_outside(&completion.replace);
    for candidate in &mut completion.candidates {
        candidate.start = candidate.start.map(|start| fragment.outside(start));
        (candidate.insert, candidate.stops) = fragment.written(&candidate.insert, &candidate.stops);
    }
    completion
}

/// A part of the query of a data tab that has a field of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clause {
    Filter,
    Order,
    /// A single value, for a virtual column.
    Value,
}

/// The keywords of a condition. `TO` is missing on purpose: next to it, `total` would hardly come up.
const IN_CONDITIONS: &[&str] = &[
    "ALL",
    "AND",
    "ANY",
    "AS",
    "BETWEEN",
    "CASE",
    "CAST",
    "COLLATE",
    "CURRENT_DATE",
    "CURRENT_TIME",
    "CURRENT_TIMESTAMP",
    "DISTINCT",
    "ELSE",
    "END",
    "ESCAPE",
    "EXISTS",
    "FALSE",
    "FROM",
    "GLOB",
    "ILIKE",
    "IN",
    "INTERVAL",
    "IS",
    "LIKE",
    "MISSING",
    "NOT",
    "NULL",
    "OR",
    "REGEXP",
    "SELECT",
    "SIMILAR",
    "THEN",
    "TRUE",
    "WHEN",
    "XOR",
];

const IN_ORDERS: &[&str] = &["ASC", "DESC", "FIRST", "LAST", "NULLS"];

impl Clause {
    /// Whether this can be written in the field. In a query inside of it, everything can.
    fn allows(self, candidate: &Candidate) -> bool {
        let is_known = |word: &str| {
            let is_in = |words: &[&str]| words.iter().any(|known| known.eq_ignore_ascii_case(word));
            is_in(IN_CONDITIONS) || self == Clause::Order && is_in(IN_ORDERS)
        };
        candidate.kind != CandidateKind::Keyword || candidate.label.split(' ').all(is_known)
    }
}

/// Completes the text of such a field as if the rest of the query stood in front of it.
pub fn complete_clause(
    catalog: Option<&Catalog>,
    wishes: Wishes,
    engine: Engine,
    (schema, table): (&str, &str),
    clause: Clause,
    text: &str,
    offset: usize,
) -> Completion {
    let tokens = tokenize(text, engine.dialect());
    let front = if engine == Engine::MongoDb {
        let method = if clause == Clause::Filter { "find" } else { "sort" };
        // The user can leave out the brackets.
        let bracket = if text.trim_start().starts_with('{') { "" } else { "{" };
        format!("{}.{method}({bracket}", collection_path(schema, table))
    } else {
        let query = table_query(engine, schema, table, "", "");
        let keyword = if clause == Clause::Order { "ORDER BY" } else { "WHERE" };
        // The keywords are offered in the case of the first one in the query. Here that is up to
        // what the user has typed, and not to the part that nobody sees.
        let first = tokens.iter().find(|token| token.kind == TokenKind::Keyword);
        match first.is_some_and(|first| text[first.range()].starts_with(char::is_lowercase)) {
            true => format!("select{}\n{} ", &query["SELECT".len()..], keyword.to_lowercase()),
            false => format!("{query}\n{keyword} "),
        }
    };
    let start = front.len();
    let mut completion = complete(catalog, wishes, engine, &format!("{front}{text}"), start + offset);
    let has_query = tokens.iter().any(|token| text[token.range()].eq_ignore_ascii_case("SELECT"));
    let is_sql = engine != Engine::MongoDb;
    completion.candidates.retain(|candidate| {
        candidate.start.is_none_or(|own| own >= start) && (!is_sql || has_query || clause.allows(candidate))
    });
    for own in completion.candidates.iter_mut().filter_map(|candidate| candidate.start.as_mut()) {
        *own -= start;
    }
    completion.replace = completion.replace.start - start..completion.replace.end - start;
    // Enter behind a word applies the field, so nothing may come up there by itself.
    completion.letters = completion.letters.max(1);
    completion
}

/// `variables` are those of the routine that the SQL is a part of.
fn complete_with(
    catalog: Option<&Catalog>,
    wishes: Wishes,
    engine: Engine,
    text: &str,
    offset: usize,
    variables: Vec<Candidate>,
) -> Completion {
    let context = completion_context(text, offset, engine.dialect());
    let typed = unquote(&text[context.prefix.clone()]);
    let typed = typed.trim_start_matches(['"', '`', '[']);
    let prefix = typed.to_lowercase();
    let case = Case::of(text, &context.prefix, engine);

    let is_apart =
        matches!(context.expected, Expected::Nothing | Expected::Statement | Expected::Database | Expected::Type);
    let in_query = (engine != Engine::DynamoDb && !is_apart)
        .then(|| query::candidates(catalog, wishes, engine, text, &context, case))
        .flatten();
    let (mut found, letters) = in_query.unwrap_or_else(|| {
        let letters = usize::from(!matches!(context.expected, Expected::Database | Expected::Type));
        (by_context(catalog, wishes, engine, text, &context, case), letters)
    });
    // Inside of a statement they only come when somebody types them. The names there matter more.
    if matches!(context.expected, Expected::Relation | Expected::Expression) && !prefix.is_empty() {
        let own = templates::own(wishes.templates);
        found.extend(own.filter(|template| template.label.to_lowercase().starts_with(&prefix)));
    }
    if context.expected == Expected::Expression {
        // They come after the columns.
        let is_name = |found: &Candidate| matches!(found.kind, CandidateKind::Column | CandidateKind::Table);
        let after = found.iter().rposition(is_name).map_or(0, |last| last + 1);
        found.splice(after..after, variables);
    }
    // Columns of the statement come before functions, and those before keywords.
    let mut candidates = best(found, typed, wishes.names);
    // Only now, as there can be thousands of tables.
    for candidate in &mut candidates {
        let is_table = matches!(candidate.kind, CandidateKind::Table | CandidateKind::View);
        if let Some(catalog) = catalog.filter(|_| is_table && engine != Engine::DynamoDb) {
            let found = catalog.table(Some(&candidate.detail), &candidate.label);
            candidate.about = found.map(|(_, table)| about::table_in_short(table));
        }
    }
    Completion { replace: context.prefix, candidates, letters }
}

fn by_context(
    catalog: Option<&Catalog>,
    wishes: Wishes,
    engine: Engine,
    text: &str,
    context: &CompletionContext,
    case: Case,
) -> Vec<Candidate> {
    let own = wishes.templates;
    let mut found = Vec::new();
    if let Some(catalog) = catalog {
        let mut names = wishes.names;
        // An index or a trigger of SQLite cannot name the schema of its table.
        if engine == Engine::Sqlite && names.qualify == Qualify::Always {
            names.qualify = Qualify::WhereNeeded;
        }
        from_catalog(&mut found, catalog, names, engine, context);
        found.extend(templates::for_table(catalog, wishes.names.qualify, engine, text, context, case));
    }
    match context.expected {
        Expected::Relation => {
            found.extend(context.ctes.iter().map(|name| named(engine, name, CandidateKind::View, "CTE")));
            // `GRANT USAGE ON SCHEMA shop`
            if follows(engine, &text[..context.prefix.start], &["ON"]) {
                found.extend(keywords(engine, case));
            }
        }
        Expected::Type => found.extend(type_names(catalog, engine, &text[..context.prefix.end], &context.prefix)),
        Expected::Expression if engine == Engine::DynamoDb => {
            let function = |name: &&str| Candidate::new(*name, format!("{name}("), CandidateKind::Function);
            found.extend(partiql::FUNCTIONS.iter().map(function));
            found.extend(words(partiql::KEYWORDS, case));
        }
        Expected::Statement if engine == Engine::DynamoDb => {
            found.extend(templates::own(own));
            found.extend(words(partiql::KEYWORDS, case));
        }
        Expected::Expression => {
            if is_call(engine, &text[..context.prefix.start]) {
                found.extend(called(catalog, wishes.names, engine, RoutineKind::Procedure, text, context.prefix.end));
            }
            found.extend(called(catalog, wishes.names, engine, RoutineKind::Function, text, context.prefix.end));
            found.extend(built_in(engine, text, context.prefix.end, case));
            found.extend(keywords(engine, case));
        }
        Expected::Statement => {
            let starts = match engine {
                Engine::SqlServer => MSSQL_STATEMENTS,
                Engine::Oracle => ORACLE_STATEMENTS,
                _ => STATEMENTS,
            };
            found.extend(words(starts, case));
            found.extend(templates::own(own));
            found.extend(keywords(engine, case));
            found.extend(templates::for_statement(own, engine, case));
        }
        Expected::Member(ref qualifier) => {
            if let Some(schema) = catalog.and_then(|catalog| catalog.schema(qualifier)) {
                for kind in [RoutineKind::Procedure, RoutineKind::Function] {
                    found.extend(called_in(schema, "", engine, kind, text, context.prefix.end));
                }
            }
        }
        Expected::Database | Expected::Nothing => {}
    }
    found
}

/// How most statements start.
const STATEMENTS: &[&str] = &[
    "SELECT",
    "INSERT INTO",
    "UPDATE",
    "DELETE FROM",
    "WITH",
    "CREATE TABLE",
    "CREATE INDEX",
    "CREATE VIEW",
    "ALTER TABLE",
    "DROP TABLE",
    "EXPLAIN",
    "BEGIN",
    "COMMIT",
    "ROLLBACK",
    "TRUNCATE",
];

/// `BEGIN` starts a block there.
const ORACLE_STATEMENTS: &[&str] = &[
    "SELECT",
    "INSERT INTO",
    "UPDATE",
    "DELETE FROM",
    "WITH",
    "MERGE INTO",
    "CALL",
    "BEGIN",
    "DECLARE",
    "CREATE TABLE",
    "CREATE INDEX",
    "CREATE VIEW",
    "CREATE OR REPLACE PROCEDURE",
    "CREATE OR REPLACE FUNCTION",
    "ALTER TABLE",
    "DROP TABLE",
    "TRUNCATE TABLE",
    "COMMIT",
    "ROLLBACK",
];

const MSSQL_STATEMENTS: &[&str] = &[
    "SELECT",
    "SELECT TOP",
    "INSERT INTO",
    "UPDATE",
    "DELETE FROM",
    "WITH",
    "MERGE INTO",
    "EXEC",
    "DECLARE",
    "CREATE TABLE",
    "CREATE INDEX",
    "CREATE VIEW",
    "CREATE OR ALTER PROCEDURE",
    "ALTER TABLE",
    "DROP TABLE",
    "BEGIN TRANSACTION",
    "COMMIT",
    "ROLLBACK",
    "TRUNCATE TABLE",
    "GO",
];

/// Whether keywords are written in capitals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Case {
    Upper,
    Lower,
}

impl Case {
    /// The one of the typed letters, or else of the first keyword in the statement.
    pub(crate) fn of(text: &str, prefix: &Range<usize>, engine: Engine) -> Self {
        let is_upper = |text: &str| text.starts_with(char::is_uppercase);
        let typed = &text[prefix.clone()];
        if is_upper(typed) {
            return Case::Upper;
        }
        let dialect = engine.dialect();
        let statement = statement_at(text, prefix.start, dialect).map(|statement| &text[statement.range]);
        let first = statement.and_then(|statement| {
            let mut tokens = tokenize(statement, dialect).into_iter();
            let keyword = tokens.find(|token| token.kind == TokenKind::Keyword)?;
            Some(&statement[keyword.range()])
        });
        if first.is_some_and(|first| is_upper(first) && first.len() > typed.len()) { Case::Upper } else { Case::Lower }
    }

    /// Writes the shape of a statement like this, but not the places in it.
    pub(crate) fn around(self, shape: &str) -> String {
        if self == Case::Upper {
            return shape.to_owned();
        }
        let (mut written, mut at) = (String::new(), 0);
        for place in Template::places(shape) {
            written.push_str(&shape[at..place.start].to_lowercase());
            written.push_str(&shape[place.clone()]);
            at = place.end;
        }
        written + &shape[at..].to_lowercase()
    }

    fn write(self, word: &str) -> String {
        match self {
            Case::Upper => word.to_uppercase(),
            Case::Lower => word.to_lowercase(),
        }
    }
}

/// The candidates that fit. Within a rank they keep their order.
fn best(mut found: Vec<Candidate>, typed: &str, names: Completing) -> Vec<Candidate> {
    if !names.parentheses {
        for function in found.iter_mut().filter(|candidate| candidate.kind == CandidateKind::Function) {
            if function.insert.ends_with("()") {
                function.insert.truncate(function.insert.len() - "()".len());
                function.stops.clear();
            }
        }
    }
    let prefix = typed.to_lowercase();
    let is_name = |c: &Candidate| match c.kind {
        CandidateKind::Keyword | CandidateKind::Function => false,
        CandidateKind::Template | CandidateKind::OwnTemplate => false,
        // `ON o.customer_id = c.id` starts with a keyword, and `orders o ON …` with a name.
        CandidateKind::Condition => !c.label.get(..3).is_some_and(|start| start.eq_ignore_ascii_case("ON ")),
        _ => true,
    };
    let fits = |c: &Candidate| match names.match_case && is_name(c) {
        true => rank_in_case(&c.label, typed),
        false => rank(&c.label, &prefix),
    };
    // A template is only shorter than a keyword, not more likely. But who has made one and types
    // its whole name wants it.
    let own = |c: &Candidate, rank: usize| if c.kind == CandidateKind::Template { rank.max(1) } else { rank };
    let mut ranked: Vec<(usize, Candidate)> =
        found.into_iter().filter_map(|c| fits(&c).map(|r| (own(&c, r), c))).collect();
    ranked.sort_by_key(|(rank, _)| *rank);
    let mut seen = HashSet::new();
    ranked.retain(|(_, c)| seen.insert((c.insert.to_lowercase(), c.start)));
    ranked.truncate(LIMIT);
    if names.by_name {
        ranked.sort_by_cached_key(|(_, candidate)| candidate.label.to_lowercase());
    }
    ranked.into_iter().map(|(_, candidate)| candidate).collect()
}

/// The commands that start like the line. Some have two words, as `CONFIG GET`. What follows
/// is up to the user: finding keys takes too long for a popup.
fn redis_commands(text: &str, offset: usize) -> Completion {
    let start = statement_at(text, offset, Engine::Redis.dialect()).map(|command| command.range.start);
    let start = start.filter(|&start| start <= offset && !text[start..offset].contains('\n')).unwrap_or(offset);
    let typed = &text[start..offset];
    let candidates = REDIS_COMMANDS
        .iter()
        .map(|command| Candidate::new(command.name, command.name, CandidateKind::Keyword).detail(command.arguments));
    let is_name = !typed.starts_with('#') && typed.split_ascii_whitespace().count() <= 2;
    let candidates = if is_name { best(candidates.collect(), typed, Completing::default()) } else { Vec::new() };
    Completion { replace: start..offset, candidates, letters: 1 }
}

fn from_catalog(
    found: &mut Vec<Candidate>,
    catalog: &Catalog,
    names: Completing,
    engine: Engine,
    context: &CompletionContext,
) {
    match &context.expected {
        Expected::Relation => relations(found, catalog, names, engine),
        Expected::Member(qualifier) => {
            let relation = context.relations.iter().find(|r| r.label().eq_ignore_ascii_case(qualifier));
            if let Some(relation) = relation
                && let Some((_, table)) = catalog.table(relation.schema.as_deref(), &relation.name)
            {
                found.extend(columns(engine, table));
            } else if let Some(schema) = catalog.schema(qualifier) {
                found.extend(schema.tables.iter().map(|t| table(engine, schema, t)));
            }
        }
        Expected::Expression => {
            for relation in &context.relations {
                if let Some((_, table)) = catalog.table(relation.schema.as_deref(), &relation.name) {
                    found.extend(columns(engine, table));
                    let detail = relation.alias.as_ref().map_or("", |_| relation.name.as_str());
                    found.push(named(engine, relation.label(), CandidateKind::Table, detail));
                }
            }
        }
        Expected::Database => {
            let names: Vec<&String> = match engine {
                Engine::Mysql | Engine::DuckDb | Engine::ClickHouse => catalog.schema_names().collect(),
                _ => catalog.databases.iter().collect(),
            };
            // PostgreSQL has databases too, but no `USE`.
            let has_use = !matches!(engine, Engine::Postgres | Engine::Sqlite | Engine::Oracle);
            found.extend(
                names.into_iter().filter(|_| has_use).map(|name| named(engine, name, CandidateKind::Schema, "")),
            );
        }
        Expected::Statement | Expected::Type | Expected::Nothing => {}
    }
}

/// What can be read from: the tables of the default schema, all schemas, and other tables.
fn relations(found: &mut Vec<Candidate>, catalog: &Catalog, names: Completing, engine: Engine) {
    let default = catalog.default_schema.as_deref().and_then(|name| catalog.schema(name));
    let tables = |schema: &Schema| -> Vec<Candidate> {
        let insert = |t: &Table| relation_name(catalog, names.qualify, engine, schema, t);
        schema.tables.iter().map(|t| Candidate { insert: insert(t), ..table(engine, schema, t) }).collect()
    };
    found.extend(default.into_iter().flat_map(tables));
    // A statement of DynamoDB cannot name its only schema, which is the region.
    if engine != Engine::DynamoDb {
        found.extend(catalog.schemas.iter().map(|s| named(engine, &s.name, CandidateKind::Schema, "")));
    }
    if names.all_schemas || default.is_none() {
        let others = catalog.schemas.iter().filter(|s| default.is_none_or(|d| d.name != s.name));
        found.extend(others.flat_map(tables));
    }
}

/// The name of a table for a statement. Tables outside of the default schema only work with
/// their schema in front.
fn relation_name(catalog: &Catalog, qualify: Qualify, engine: Engine, schema: &Schema, table: &Table) -> String {
    match qualify {
        Qualify::WhereNeeded => object_name(Some(catalog), engine, &schema.name, &table.name),
        Qualify::Always => object_name(None, engine, &schema.name, &table.name),
        Qualify::Never => identifier(engine, &table.name),
    }
}

/// The same for anything in a schema, and for every engine.
pub fn object_name(catalog: Option<&Catalog>, engine: Engine, schema: &str, name: &str) -> String {
    let is_default = catalog.and_then(|catalog| catalog.default_schema.as_deref()) == Some(schema);
    match engine {
        Engine::MongoDb if is_default => format!("db.{}", collection_name(name)),
        Engine::MongoDb => collection_path(schema, name),
        // Its only schema is the region, which no statement can name.
        Engine::DynamoDb => identifier(engine, name),
        _ if is_default => identifier(engine, name),
        _ => format!("{}.{}", identifier(engine, schema), identifier(engine, name)),
    }
}

fn columns(engine: Engine, table: &Table) -> impl Iterator<Item = Candidate> {
    table.columns.iter().map(move |c| Candidate {
        about: c.comment.as_deref().map(about::comment),
        ..named(engine, &c.name, CandidateKind::Column, &c.type_name)
    })
}

fn table(engine: Engine, schema: &Schema, table: &Table) -> Candidate {
    let kind = if table.kind.is_view() { CandidateKind::View } else { CandidateKind::Table };
    named(engine, &table.name, kind, &schema.name)
}

fn named(engine: Engine, name: &str, kind: CandidateKind, detail: &str) -> Candidate {
    Candidate::new(name, identifier(engine, name), kind).detail(detail)
}

/// The types of the engine and those of the user. `text` ends at the caret.
fn type_names(catalog: Option<&Catalog>, engine: Engine, text: &str, typed: &Range<usize>) -> Vec<Candidate> {
    let is_cast = engine == Engine::Mysql && follows(engine, &text[..typed.start], &["AS"]);
    let common = if is_cast { &[] } else { common_types(engine) };
    let more = if is_cast { MYSQL_CASTS } else { more_types(engine) };
    let more = more.split_whitespace().filter(|name| !common.contains(name));
    let last = text[typed.clone()].chars().last().filter(|_| engine != Engine::ClickHouse);
    let named_type = |name: &str| {
        // As it is typed, and without that as the engine writes it itself.
        let insert = match last {
            Some(last) if last.is_uppercase() => name.to_uppercase(),
            Some(last) if last.is_lowercase() => name.to_lowercase(),
            _ => name.to_owned(),
        };
        Candidate::new(name, insert, CandidateKind::Keyword)
    };
    let schemas = catalog.into_iter().flat_map(|catalog| &catalog.schemas);
    let own = schemas.flat_map(|schema| {
        let types = schema.others.iter().filter(|other| other.kind == OtherKind::Type);
        types.map(|own| Candidate {
            insert: object_name(catalog, engine, &schema.name, &own.name),
            ..named(engine, &own.name, CandidateKind::Keyword, &schema.name)
        })
    });
    common.iter().copied().chain(more).map(named_type).chain(own).collect()
}

/// Whether a procedure comes next.
fn is_call(engine: Engine, before: &str) -> bool {
    follows(engine, before, &["CALL", "EXEC", "EXECUTE"])
}

/// Whether the text ends with one of these words.
fn follows(engine: Engine, text: &str, words: &[&str]) -> bool {
    let last = tokenize(text, engine.dialect()).into_iter().rfind(|token| !token.is_trivia());
    last.is_some_and(|token| words.iter().any(|word| text[token.range()].eq_ignore_ascii_case(word)))
}

/// The functions or the procedures of the catalog.
fn called(
    catalog: Option<&Catalog>,
    names: Completing,
    engine: Engine,
    kind: RoutineKind,
    text: &str,
    end: usize,
) -> Vec<Candidate> {
    let mut found = Vec::new();
    let is_own = |schema: &Schema| catalog.is_some_and(|own| own.default_schema.as_ref() == Some(&schema.name));
    let (own, others): (Vec<_>, Vec<_>) =
        catalog.into_iter().flat_map(|catalog| &catalog.schemas).partition(|schema| is_own(schema));
    let others = if names.all_schemas || own.is_empty() { others } else { Vec::new() };
    for schema in own.into_iter().chain(others) {
        // SQL Server only finds its own functions without a schema.
        let is_short = match names.qualify {
            Qualify::WhereNeeded => is_own(schema) && engine != Engine::SqlServer,
            Qualify::Always => false,
            Qualify::Never => engine != Engine::SqlServer || kind == RoutineKind::Procedure,
        };
        let before = if is_short { String::new() } else { format!("{}.", identifier(engine, &schema.name)) };
        found.extend(called_in(schema, &before, engine, kind, text, end));
    }
    found
}

/// Those of one schema, with this in front of their names.
fn called_in(
    schema: &Schema,
    before: &str,
    engine: Engine,
    kind: RoutineKind,
    text: &str,
    end: usize,
) -> impl Iterator<Item = Candidate> {
    // SQL Server gives a procedure its values without parentheses.
    let is_open = engine == Engine::SqlServer && kind == RoutineKind::Procedure || text[end..].starts_with('(');
    schema.routines.iter().filter(move |routine| routine.kind == kind).map(move |routine| {
        let insert = format!("{before}{}", identifier(engine, &routine.name));
        call(&routine.name, insert, &routine.arguments, is_open)
    })
}

/// The functions of the database itself.
fn built_in(engine: Engine, text: &str, end: usize, case: Case) -> impl Iterator<Item = Candidate> {
    // Functions are mostly written small, also between keywords in capitals.
    let is_large = case == Case::Upper && text[..end].ends_with(char::is_uppercase);
    let is_open = text[end..].starts_with('(');
    functions(engine.dialect()).map(move |function: &Function| {
        let insert = if is_large { case.write(function.name) } else { function.name.to_owned() };
        call(function.name, insert, function.arguments, is_open)
    })
}

/// A name with parentheses, unless they are there already.
fn call(label: &str, insert: String, arguments: &str, is_open: bool) -> Candidate {
    let candidate = Candidate::new(label, insert, CandidateKind::Function).detail(format!("({arguments})"));
    if is_open {
        return candidate;
    }
    let insert = format!("{}()", candidate.insert);
    let stops = match arguments.is_empty() {
        true => Vec::new(),
        false => vec![insert.len() - 1..insert.len() - 1, insert.len()..insert.len()],
    };
    Candidate { insert, stops, ..candidate }
}

fn words(keywords: &[&str], case: Case) -> impl Iterator<Item = Candidate> {
    keywords.iter().map(move |word| Candidate::new(word.to_lowercase(), case.write(word), CandidateKind::Keyword))
}

/// All words of the language.
fn keywords(engine: Engine, case: Case) -> Vec<Candidate> {
    match engine {
        Engine::SqlServer => words(&tsql::keywords().collect::<Vec<_>>(), case).collect(),
        Engine::Redshift => words(KEYWORDS, case).chain(words(redshift::KEYWORDS, case)).collect(),
        Engine::Oracle => {
            let is_known = |word: &&str| !matches!(*word, "LIMIT" | "ILIKE" | "USE");
            let common = KEYWORDS.iter().copied().filter(is_known).collect::<Vec<_>>();
            words(&common, case).chain(words(oracle::KEYWORDS, case)).collect()
        }
        _ => words(KEYWORDS, case).collect(),
    }
}

/// Quotes a name only if it would not survive unquoted.
pub fn identifier(engine: Engine, name: &str) -> String {
    let plain = name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && !name.is_empty()
        // It has hundreds of reserved words, such as `name` and `status`.
        && engine != Engine::DynamoDb
        // Postgres folds unquoted names to lower case.
        && (!engine.is_postgres_like() || !name.bytes().any(|b| b.is_ascii_uppercase()))
        && match engine {
            Engine::SqlServer => !tsql::needs_brackets(name),
            Engine::Redshift => !redshift::needs_quotes(name),
            _ => !needs_quotes(name, engine.dialect()),
        };
    if plain { name.to_owned() } else { quote(engine, name) }
}
