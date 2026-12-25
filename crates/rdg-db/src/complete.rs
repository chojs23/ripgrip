//! Code completion: matches what the caret expects against the catalog.

use rdg_sql::{
    CompletionContext, Expected, FUNCTIONS, KEYWORDS, REDIS_COMMANDS, completion_context, is_keyword, partiql,
    statement_at, unquote,
};

use crate::{Catalog, Engine, Schema, Table, edit::quote, find::rank};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateKind {
    Column,
    Table,
    View,
    Schema,
    Function,
    Keyword,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub label: String,
    /// The text to insert: the label, quoted when the engine needs it.
    pub insert: String,
    pub kind: CandidateKind,
    /// Shown dimmed at the right, such as the column type.
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    /// Accepting a candidate replaces this byte range.
    pub replace: std::ops::Range<usize>,
    pub candidates: Vec<Candidate>,
}

const LIMIT: usize = 50;

pub fn complete(catalog: Option<&Catalog>, engine: Engine, text: &str, offset: usize) -> Completion {
    if engine == Engine::Redis {
        return redis_commands(text, offset);
    }
    let context = completion_context(text, offset, engine.dialect());
    let prefix = unquote(&text[context.prefix.clone()]).trim_start_matches(['"', '`', '[']).to_lowercase();

    let mut found = Vec::new();
    if let Some(catalog) = catalog {
        from_catalog(&mut found, catalog, engine, &context);
    }
    let (functions, keywords) = match engine {
        Engine::DynamoDb => (partiql::FUNCTIONS, partiql::KEYWORDS),
        _ => (FUNCTIONS, KEYWORDS),
    };
    match context.expected {
        Expected::Relation => {
            found.extend(context.ctes.iter().map(|name| named(engine, name, CandidateKind::View, "CTE")));
        }
        Expected::Expression => {
            found.extend(functions.iter().map(|name| Candidate {
                label: (*name).into(),
                insert: format!("{name}("),
                kind: CandidateKind::Function,
                detail: String::new(),
            }));
            found.extend(words(keywords));
        }
        Expected::Statement => found.extend(words(keywords)),
        Expected::Member(_) | Expected::Nothing => {}
    }

    // Columns of the statement come before functions, and those before keywords.
    Completion { replace: context.prefix, candidates: best(found, &prefix) }
}

/// The candidates that fit. Within a rank they keep their order.
fn best(found: Vec<Candidate>, prefix: &str) -> Vec<Candidate> {
    let mut ranked: Vec<(usize, Candidate)> =
        found.into_iter().filter_map(|c| rank(&c.label, prefix).map(|r| (r, c))).collect();
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.truncate(LIMIT);
    ranked.into_iter().map(|(_, candidate)| candidate).collect()
}

/// The commands that start like the line. Some have two words, as `CONFIG GET`. What follows
/// is up to the user: finding keys takes too long for a popup.
fn redis_commands(text: &str, offset: usize) -> Completion {
    let start = statement_at(text, offset, Engine::Redis.dialect()).map(|command| command.range.start);
    let start = start.filter(|&start| start <= offset && !text[start..offset].contains('\n')).unwrap_or(offset);
    let typed = &text[start..offset];
    let candidates = REDIS_COMMANDS.iter().map(|command| Candidate {
        label: command.name.to_owned(),
        insert: command.name.to_owned(),
        kind: CandidateKind::Keyword,
        detail: command.arguments.to_owned(),
    });
    let is_name = !typed.starts_with('#') && typed.split_ascii_whitespace().count() <= 2;
    let candidates = if is_name { best(candidates.collect(), &typed.to_lowercase()) } else { Vec::new() };
    Completion { replace: start..offset, candidates }
}

fn from_catalog(found: &mut Vec<Candidate>, catalog: &Catalog, engine: Engine, context: &CompletionContext) {
    match &context.expected {
        Expected::Relation => {
            let default = catalog.default_schema.as_deref().and_then(|name| catalog.schema(name));
            if let Some(schema) = default {
                found.extend(schema.tables.iter().map(|t| table(engine, schema, t)));
            }
            // A statement of DynamoDB cannot name its only schema, which is the region.
            if engine != Engine::DynamoDb {
                found.extend(catalog.schemas.iter().map(|s| named(engine, &s.name, CandidateKind::Schema, "")));
            }
            // Tables elsewhere only work with their schema in front.
            for schema in catalog.schemas.iter().filter(|s| default.is_none_or(|d| d.name != s.name)) {
                found.extend(schema.tables.iter().map(|t| {
                    let candidate = table(engine, schema, t);
                    let insert = format!("{}.{}", identifier(engine, &schema.name), candidate.insert);
                    Candidate { insert, ..candidate }
                }));
            }
        }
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
        Expected::Statement | Expected::Nothing => {}
    }
}

fn columns(engine: Engine, table: &Table) -> impl Iterator<Item = Candidate> {
    table.columns.iter().map(move |c| named(engine, &c.name, CandidateKind::Column, &c.type_name))
}

fn table(engine: Engine, schema: &Schema, table: &Table) -> Candidate {
    let kind = if table.kind.is_view() { CandidateKind::View } else { CandidateKind::Table };
    named(engine, &table.name, kind, &schema.name)
}

fn named(engine: Engine, name: &str, kind: CandidateKind, detail: &str) -> Candidate {
    Candidate { label: name.to_owned(), insert: identifier(engine, name), kind, detail: detail.to_owned() }
}

fn words(keywords: &[&str]) -> impl Iterator<Item = Candidate> {
    keywords.iter().map(|word| Candidate {
        label: word.to_lowercase(),
        insert: word.to_lowercase(),
        kind: CandidateKind::Keyword,
        detail: String::new(),
    })
}

/// Quotes a name only if it would not survive unquoted.
pub fn identifier(engine: Engine, name: &str) -> String {
    let plain = name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && !name.is_empty()
        // It has hundreds of reserved words, such as `name` and `status`.
        && engine != Engine::DynamoDb
        // Postgres folds unquoted names to lower case.
        && (engine != Engine::Postgres || !name.bytes().any(|b| b.is_ascii_uppercase()))
        && !is_keyword(name);
    if plain { name.to_owned() } else { quote(engine, name) }
}
