//! Joins without a condition, and conditions that do nothing.

use ripgrip_sql::{
    Edit, TokenKind,
    outline::{ClauseKind, Origin, Source},
};

use super::{Change, Check, Checker};
use crate::{
    Engine,
    code::joins::{Side, conditions},
};

impl Checker<'_, '_> {
    pub(super) fn joins(&mut self, query: usize) {
        let (own, engine) = (&self.outline.queries[query], self.engine);
        let needs_condition = |source: &Source| {
            source.join.as_ref().is_some_and(|join| {
                let is_free = join.is_natural
                    || self.outline.is_any(join.head.start, &["CROSS", "PASTE", "POSITIONAL", "STRAIGHT_JOIN"])
                    || self.outline.is(join.head.end - 1, "APPLY")
                    // `LEFT ARRAY JOIN tags AS tag` reads from the row itself.
                    || join.head.clone().any(|index| self.outline.is(index, "ARRAY"))
                    // `JOIN json_each(t.tags)` reads from the table before it.
                    || matches!(engine, Engine::Sqlite | Engine::Mysql) && source.origin == Origin::Function
                    || join.on.is_some()
                    || join.using.is_some();
                !is_free
            })
        };
        // In `a JOIN b JOIN c ON … ON …` every condition comes at the end.
        let Some(from) = own.clauses.iter().find(|clause| matches!(clause.kind, ClauseKind::From | ClauseKind::Target))
        else {
            return;
        };
        let conditions_written =
            from.body.clone().filter(|index| self.outline.is_any(*index, &["ON", "USING"])).count();
        let read = own.sources.iter().filter_map(|source| source.join.as_ref());
        let conditions_read = read.filter(|join| join.on.is_some() || join.using.is_some()).count();
        if conditions_written != conditions_read {
            return;
        }
        for (position, source) in own.sources.iter().enumerate().filter(|(_, source)| needs_condition(source)) {
            let end = self.outline.range(&(source.span.start..source.alias.map_or(source.span.end, |a| a + 1))).end;
            let joined = Side::new(self.names, query, position);
            let others = (0..position).filter_map(|other| Side::new(self.names, query, other));
            let found = others.filter_map(|other| Some(conditions(self.engine, joined.as_ref()?, &other))).flatten();
            let on = self.names.word("ON");
            let change = |condition: String| {
                Change::new(
                    format!("Add ON {condition}"),
                    vec![Edit { range: end..end, text: format!(" {on} {condition}") }],
                )
            };
            let fixes = found.map(change).collect();
            let message = match self.engine {
                engine if engine.is_postgres_like() || matches!(engine, Engine::ClickHouse | Engine::Oracle) => {
                    "This join needs a condition: ON or USING.".to_owned()
                }
                Engine::SqlServer => "This join needs a condition with ON.".to_owned(),
                _ => "Without ON, this joins every row with every other one.".to_owned(),
            };
            let head = source.join.as_ref().expect("it is a join").head.clone();
            self.add(Check::JoinCondition, &(head.start..source.span.end), message, fixes);
        }
    }

    /// `a = a`, which is easy to write by accident when a table is joined with itself.
    pub(super) fn comparison(&mut self, index: usize) {
        let outline = self.outline;
        let is_operator = |index: usize| {
            outline.tokens.get(index).is_some_and(|token| token.kind == TokenKind::Operator && !outline.is(index, "."))
        };
        if !outline.is(index, "=") || index == 0 || is_operator(index - 1) || is_operator(index + 1) {
            return;
        }
        let Some(query) = outline.query_at(index) else { return };
        let clause = outline.clause_at(query, index).map(|clause| clause.kind);
        if !matches!(clause, Some(ClauseKind::Where | ClauseKind::From | ClauseKind::Having)) {
            return;
        }
        let (mut start, mut end) = (index - 1, index + 1);
        while start >= 2 && outline.is(start - 1, ".") {
            start -= 2;
        }
        while outline.is(end + 1, ".") {
            end += 2;
        }
        let starts = ["WHERE", "ON", "HAVING", "AND", "OR", "NOT", "("];
        let ends = ["AND", "OR", ")", "GROUP", "ORDER", "LIMIT", "HAVING", ""];
        if start == 0 || !outline.is_any(start - 1, &starts) || !outline.is_any(end + 1, &ends) {
            return;
        }
        let (left, right) = (outline.slice(&(start..index)), outline.slice(&(index + 1..end + 1)));
        let kinds = (outline.tokens[index - 1].kind, outline.tokens.get(index + 1).map(|token| token.kind));
        let is_literal = |kind: TokenKind| matches!(kind, TokenKind::Number | TokenKind::String);
        if let Some((message, fixes)) = kinds.1.and_then(|_| self.both_the_same(index - 1, end)) {
            return self.add(Check::FixedComparison, &(start..end + 1), message, fixes);
        }
        let message = match kinds {
            // `1 = 1` is often written on purpose.
            (TokenKind::Number, _) if left == "1" && right == "1" => return,
            (a, Some(b)) if is_literal(a) && is_literal(b) => {
                "This compares two fixed values, so it is the same for every row."
            }
            (a, Some(_)) if !is_literal(a) && left.eq_ignore_ascii_case(right) => "This compares a value with itself.",
            _ => return,
        };
        if outline.is_name(index - 1) || is_literal(outline.tokens[index - 1].kind) {
            self.add(Check::FixedComparison, &(start..end + 1), message, Vec::new());
        }
    }
}
