//! Tells what a name in the text stands for.

use std::ops::Range;

use ripgrip_sql::{Token, TokenKind, fragment_at, functions, statement_at, tokenize, unquote};

use super::{Names, Thing, about, routine_at, unit_at};
use crate::{
    Catalog, Engine, ObjectKind,
    navigate::{Declaration, declaration},
};

/// The name at a place in the text, and its description in Markdown.
pub fn describe(
    catalog: Option<&Catalog>,
    engine: Engine,
    text: &str,
    offset: usize,
) -> Option<(Range<usize>, String)> {
    if let Some((fragment, at)) = fragment_at(text, offset, engine.dialect()) {
        let (name, about) = describe(catalog, engine, &fragment.text, at)?;
        return Some((fragment.range_outside(&name), about));
    }
    if let Some(unit) = unit_at(text, offset, engine)
        && let Some(index) = unit.outline.token_at(offset)
        && let Some(about) = in_query(&unit.names(engine, catalog), index)
    {
        return Some((unit.outline.tokens[index].range(), about));
    }
    let routine = routine_at(text, offset, engine);
    if let Some((routine, (variable, place))) =
        routine.as_ref().and_then(|routine| Some((routine, routine.variable_at(text, offset)?)))
    {
        return Some((place, about::variable(&routine.variables[variable])));
    }
    let statement = part(text, offset, engine)?;
    if let Some((place, Declaration::Object { object, column })) = declaration(catalog, engine, text, offset) {
        let schema = catalog?.schema(&object.schema)?;
        let about = match &object.kind {
            ObjectKind::Table(_) => {
                let table = schema.tables.iter().find(|table| table.name == object.name)?;
                match column.and_then(|name| table.columns.iter().find(|column| column.name == name)) {
                    Some(column) => about::column(table, column),
                    None => about::table(schema, table),
                }
            }
            _ => about::routine(schema, schema.routines.iter().find(|routine| routine.name == object.name)?),
        };
        return Some((place, about));
    }
    let tokens = tokens(text, statement, engine);
    let index = tokens.iter().position(|token| token.start <= offset && offset < token.end)?;
    Some((tokens[index].range(), called(catalog, engine, text, &tokens, index)?))
}

/// The function whose arguments are at a place in the text.
pub fn describe_call(
    catalog: Option<&Catalog>,
    engine: Engine,
    text: &str,
    offset: usize,
) -> Option<(Range<usize>, String)> {
    let tokens = tokens(text, part(text, offset, engine)?, engine);
    let mut closed = 0;
    for index in (0..tokens.partition_point(|token| token.end <= offset)).rev() {
        match &text[tokens[index].range()] {
            ")" => closed += 1,
            "(" if closed > 0 => closed -= 1,
            "(" if index > 0 => {
                if let Some(about) = called(catalog, engine, text, &tokens, index - 1) {
                    return Some((tokens[index - 1].range(), about));
                }
            }
            _ => {}
        }
    }
    None
}

/// The statement at a place, or only the body of a routine if the place is in there. PostgreSQL has
/// that in a string.
pub(super) fn part(text: &str, offset: usize, engine: Engine) -> Option<Range<usize>> {
    let body = routine_at(text, offset, engine).map(|routine| routine.body.clone());
    match body.filter(|body| body.start <= offset && offset <= body.end) {
        Some(body) => Some(body),
        None => Some(statement_at(text, offset, engine.dialect())?.range),
    }
}

pub(super) fn tokens(text: &str, statement: Range<usize>, engine: Engine) -> Vec<Token> {
    let mut tokens = tokenize(&text[statement.clone()], engine.dialect());
    for token in &mut tokens {
        token.start += statement.start;
        token.end += statement.start;
    }
    tokens
}

/// The function that is called by the name at a token.
fn called(catalog: Option<&Catalog>, engine: Engine, text: &str, tokens: &[Token], index: usize) -> Option<String> {
    let is_word = matches!(tokens[index].kind, TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::Keyword);
    let is_called = tokens.get(index + 1).is_some_and(|next| &text[next.range()] == "(");
    if !is_word || !is_called {
        return None;
    }
    let name = unquote(&text[tokens[index].range()]);
    if let Some(function) = functions(engine.dialect()).find(|function| function.name.eq_ignore_ascii_case(&name)) {
        return Some(about::function(function));
    }
    let schemas = catalog?.schemas.iter();
    let mut routines = schemas.flat_map(|schema| schema.routines.iter().map(move |routine| (schema, routine)));
    let (schema, routine) = routines.find(|(_, routine)| routine.name.eq_ignore_ascii_case(&name))?;
    Some(about::routine(schema, routine))
}

fn in_query(names: &Names, index: usize) -> Option<String> {
    let outline = names.outline;
    if outline.is(index, "*") {
        let query = outline.query_at(index)?;
        let item = outline.queries[query].items.iter().find(|item| item.is_star && item.value.contains(&index))?;
        let fields: Vec<_> = names.star(query, item.value.clone())?.into_iter().map(|(.., field)| field).collect();
        return Some(about::result(outline.slice(&item.value), &fields));
    }
    match names.thing(index)? {
        Thing::Table { schema, name } => {
            let (schema, table) = names.catalog?.table(schema.as_deref(), &name)?;
            Some(about::table(schema, table))
        }
        Thing::Column { schema, table, name } => {
            let (_, table) = names.catalog?.table(schema.as_deref(), &table)?;
            let column = table.columns.iter().find(|column| column.name.eq_ignore_ascii_case(&name))?;
            Some(about::column(table, column))
        }
        Thing::Alias(query, source) => {
            let own = &outline.queries[query].sources[source];
            Some(match names.table(own) {
                Some((schema, table)) => about::table(schema, table),
                None => about::result(&outline.name(own.alias?), &names.fields(query, source)?),
            })
        }
        Thing::Variable(variable) => Some(about::variable(&names.routine?.variables[variable])),
        Thing::Cte(cte) => {
            let cte = &outline.ctes[cte];
            Some(about::result(&outline.name(cte.name), &names.result(cte.query?)?))
        }
        Thing::Named(token) => {
            let mut queries = outline.queries.iter().enumerate();
            let (query, item) = queries.find_map(|(query, own)| {
                let item = own.items.iter().find(|item| item.alias == Some(token))?;
                Some((query, item))
            })?;
            let fields = names.result(query);
            let mut fields = fields.iter().flat_map(|fields| fields.iter());
            let field = fields.find(|field| field.thing == Some(Thing::Named(token)));
            Some(about::named(&outline.name(token), outline.slice(&item.value), field.and_then(|field| field.info)))
        }
    }
}
