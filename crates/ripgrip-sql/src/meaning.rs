//! Finds out what a name in a statement stands for.

use std::ops::Range;

use crate::{
    Dialect, Relation, TokenKind,
    context::{is_name, relation_places, significant},
    name_of, statement_at,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Meaning {
    /// It is defined at this place of the text: an alias, or a name from `WITH`.
    Local(Range<usize>),
    /// A table, a view, or a function that is used as one.
    Relation {
        schema: Option<String>,
        name: String,
    },
    /// A column of one of these relations.
    Column {
        name: String,
        relations: Vec<Relation>,
    },
    Routine {
        schema: Option<String>,
        name: String,
    },
}

/// The name at a place in the text, and what it stands for. `None` if it only stands
/// for itself, as where `WITH` defines it, or where the language is no SQL.
pub fn meaning_at(text: &str, offset: usize, dialect: Dialect) -> Option<(Range<usize>, Meaning)> {
    if !dialect.is_sql() {
        return None;
    }
    let statement = statement_at(text, offset, dialect)?.range;
    let sql = &text[statement.clone()];
    let offset = offset.checked_sub(statement.start)?;
    let tokens = significant(sql, dialect);
    let index = tokens.iter().position(|token| is_name(token) && token.start <= offset && offset <= token.end)?;

    let is = |index: usize, text: &str| tokens.get(index).is_some_and(|token| sql[token.range()] == *text);
    let name_of = |index: usize| name_of(&sql[tokens[index].range()], dialect);
    let place = |index: usize| statement.start + tokens[index].start..statement.start + tokens[index].end;
    let name = name_of(index);
    let qualifier = index.checked_sub(2).filter(|&before| is(index - 1, ".") && is_name(&tokens[before])).map(name_of);

    // `name AS (` defines a CTE, if the statement has any.
    let has_ctes = tokens[0].kind == TokenKind::Keyword && sql[tokens[0].range()].eq_ignore_ascii_case("WITH");
    let cte = |name: &str| {
        let defines = |&at: &usize| {
            let as_follows = tokens.get(at + 1).is_some_and(|token| sql[token.range()].eq_ignore_ascii_case("AS"));
            is_name(&tokens[at]) && as_follows && is(at + 2, "(") && name_of(at).eq_ignore_ascii_case(name)
        };
        (0..tokens.len()).filter(|_| has_ctes).find(defines)
    };
    let named = |schema: Option<String>, name: String| match cte(&name).filter(|_| schema.is_none()) {
        Some(defined) if defined == index => None,
        Some(defined) => Some(Meaning::Local(place(defined))),
        None => Some(Meaning::Relation { schema, name }),
    };

    let relations = relation_places(sql, &tokens, dialect);
    let meaning = if let Some((relation, at)) = relations.iter().find(|(_, at)| at.contains(&index)) {
        if relation.alias.is_some() && index + 1 == at.end {
            named(relation.schema.clone(), relation.name.clone())?
        } else if is(index + 1, ".") {
            // A schema has no declaration.
            return None;
        } else {
            named(qualifier, name)?
        }
    } else if is(index + 1, ".") {
        // Subqueries can use an alias again, and then the closest one is meant.
        let same = relations.iter().filter(|(relation, _)| relation.label().eq_ignore_ascii_case(&name));
        let (relation, at) = same.min_by_key(|(_, at)| at.start.abs_diff(index))?;
        match relation.alias {
            Some(_) => Meaning::Local(place(at.end - 1)),
            None => named(relation.schema.clone(), relation.name.clone())?,
        }
    } else if is(index + 1, "(") {
        Meaning::Routine { schema: qualifier, name }
    } else {
        let belongs = |relation: &Relation| match &qualifier {
            Some(qualifier) => relation.label().eq_ignore_ascii_case(qualifier),
            None => true,
        };
        let is_cte = |relation: &Relation| relation.schema.is_none() && cte(&relation.name).is_some();
        let relations = relations.into_iter().map(|(relation, _)| relation);
        Meaning::Column { name, relations: relations.filter(|r| belongs(r) && !is_cte(r)).collect() }
    };
    Some((place(index), meaning))
}
