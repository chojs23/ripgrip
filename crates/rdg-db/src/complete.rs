//! Code completion: matches what the caret expects against the catalog.

use rdg_sql::{CompletionContext, Expected, FUNCTIONS, KEYWORDS, completion_context, is_keyword, unquote};

use crate::{Catalog, Engine, Schema, Table, edit::quote};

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
    let context = completion_context(text, offset, engine.dialect());
    let prefix = unquote(&text[context.prefix.clone()]).trim_start_matches(['"', '`', '[']).to_lowercase();

    let mut found = Vec::new();
    if let Some(catalog) = catalog {
        from_catalog(&mut found, catalog, engine, &context);
    }
    match context.expected {
        Expected::Relation => {
            found.extend(context.ctes.iter().map(|name| named(engine, name, CandidateKind::View, "CTE")));
        }
        Expected::Expression => {
            found.extend(FUNCTIONS.iter().map(|name| Candidate {
                label: (*name).into(),
                insert: format!("{name}("),
                kind: CandidateKind::Function,
                detail: String::new(),
            }));
            found.extend(keywords());
        }
        Expected::Statement => found.extend(keywords()),
        Expected::Member(_) | Expected::Nothing => {}
    }

    // A stable sort keeps the order above within a rank: columns of the statement
    // come before functions, and those before keywords.
    let mut ranked: Vec<(u8, Candidate)> =
        found.into_iter().filter_map(|c| rank(&c.label.to_lowercase(), &prefix).map(|r| (r, c))).collect();
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.truncate(LIMIT);
    Completion { replace: context.prefix, candidates: ranked.into_iter().map(|(_, c)| c).collect() }
}

/// Lower is better. `uid` finds `user_id` through the first letters of its words.
fn rank(label: &str, prefix: &str) -> Option<u8> {
    if label.starts_with(prefix) {
        Some(0)
    } else if label.split('_').filter_map(|word| word.chars().next()).collect::<String>().starts_with(prefix)
        || label.split('_').any(|word| word.starts_with(prefix))
    {
        Some(1)
    } else if prefix.len() > 1 && label.contains(prefix) {
        Some(2)
    } else {
        None
    }
}

fn from_catalog(found: &mut Vec<Candidate>, catalog: &Catalog, engine: Engine, context: &CompletionContext) {
    match &context.expected {
        Expected::Relation => {
            let default = catalog.default_schema.as_deref().and_then(|name| catalog.schema(name));
            if let Some(schema) = default {
                found.extend(schema.tables.iter().map(|t| table(engine, schema, t)));
            }
            found.extend(catalog.schemas.iter().map(|s| named(engine, &s.name, CandidateKind::Schema, "")));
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

fn keywords() -> impl Iterator<Item = Candidate> {
    KEYWORDS.iter().map(|word| Candidate {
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
        // Postgres folds unquoted names to lower case.
        && (engine != Engine::Postgres || !name.bytes().any(|b| b.is_ascii_uppercase()))
        && !is_keyword(name);
    if plain { name.to_owned() } else { quote(engine, name) }
}
