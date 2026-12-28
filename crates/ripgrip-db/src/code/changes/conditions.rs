//! Other ways to write a condition.

use ripgrip_sql::{
    Edit, TokenKind,
    outline::{ClauseKind, Role, Span},
};

use super::{Change, Writer};
use crate::{Engine, complete::identifier};

/// Operators of comparisons, with those that mean the same when both sides change places.
const COMPARISONS: &[(&str, &str)] =
    &[("=", "="), ("<>", "<>"), ("!=", "!="), ("<", ">"), (">", "<"), ("<=", ">="), (">=", "<=")];

/// Other operators with a sign that is also one of a comparison. The first that fits is meant.
const LONGER: &[&str] =
    &["<=>", "->>", "->", "<<", ">>", "||", "&&", ":=", "==", "<>", "!=", "<=", ">=", "!<", "!>", "=>", "@>", "<@"];

impl Writer<'_, '_> {
    /// Whether a value goes on at this token, as with the plus in `a + 1`.
    fn goes_on(&self, index: usize) -> bool {
        let outline = self.outline;
        let Some(token) = outline.tokens.get(index) else { return false };
        let is_calculation = token.kind == TokenKind::Operator && !self.compares(index);
        // `a DIV b` and `a COLLATE b`. An alias comes after the value.
        let is_word = outline.is_name(index) && outline.role(index) == Role::Used;
        is_calculation || is_word || outline.is_any(index, &["COLLATE", "INTERVAL", "ESCAPE"])
    }

    /// The whole operator around a token of it. The lexer takes them apart.
    fn sign(&self, index: usize) -> Option<Span> {
        let outline = self.outline;
        let is_part = |index: usize| {
            outline.tokens.get(index).is_some_and(|token| token.kind == TokenKind::Operator)
                && !outline.is_any(index, &["[", "]", "::", ":::"])
        };
        let joins = |index: usize| is_part(index) && outline.tokens[index - 1].end == outline.tokens[index].start;
        if !is_part(index) {
            return None;
        }
        let start = (0..=index).rev().find(|index| *index == 0 || !(joins(*index) && is_part(index - 1)))?;
        let end = (index + 1..outline.tokens.len()).find(|index| !joins(*index)).unwrap_or(outline.tokens.len());
        if self.engine.is_postgres_like() {
            // Everybody can add operators there. One ends in a sign of a number only with one of these in it.
            let is_own = outline.slice(&(start..end)).contains(['~', '!', '@', '#', '%', '^', '&', '|', '`', '?']);
            let is_sign = |last: &usize| !is_own && *last > start + 1 && outline.is_any(last - 1, &["-", "+"]);
            let end = std::iter::successors(Some(end), |end| Some(end - 1)).find(|end| !is_sign(end))?;
            return Some(if index < end { start..end } else { index..index + 1 });
        }
        let mut at = start;
        loop {
            let rest = outline.slice(&(at..end));
            let length = LONGER.iter().find(|sign| rest.starts_with(**sign)).map_or(1, |sign| sign.len());
            if index < at + length {
                return Some(at..at + length);
            }
            at += length;
        }
    }

    /// Whether an operator only compares the values on both sides of it.
    fn compares(&self, index: usize) -> bool {
        self.sign(index).is_some_and(|sign| {
            let sign = self.outline.slice(&sign);
            matches!(sign, "==" | "<=>") || COMPARISONS.iter().any(|(own, _)| *own == sign)
        })
    }

    /// Whether something next to a value takes it before `||` does.
    pub(super) fn is_bound(&self, value: usize) -> bool {
        let outline = self.outline;
        let binds = |index: usize| {
            let is_joint = self.sign(index).is_some_and(|sign| outline.slice(&sign) == "||");
            let is_sign = outline.tokens.get(index).is_some_and(|token| token.kind == TokenKind::Operator);
            let is_other = is_joint || self.compares(index) || outline.is_any(index, &["[", "]"]);
            is_sign && !is_other || outline.is_any(index, &["COLLATE", "AT"])
        };
        value > 0 && binds(value - 1) || binds(value + 1)
    }

    /// Whether this is a token of `->` or `->>`.
    pub(super) fn is_arrow(&self, index: usize) -> bool {
        self.sign(index).is_some_and(|sign| matches!(self.outline.slice(&sign), "->" | "->>"))
    }

    /// Where the value that ends at this token starts: a name with its table, a call, or
    /// something in parentheses. `None` if it is only a part of a larger one.
    fn value_before(&self, last: usize) -> Option<usize> {
        let start = self.operand_before(last)?;
        (start == 0 || !self.goes_on(start - 1)).then_some(start)
    }

    /// The same, but it can be a part of a larger value.
    pub(super) fn operand_before(&self, last: usize) -> Option<usize> {
        let outline = self.outline;
        let mut start = last;
        if outline.is(last, ")") {
            start = (0..last).rev().find(|index| outline.is(*index, "(") && outline.close(*index) == last)?;
            if start > 0 && outline.is_name(start - 1) {
                start -= 1;
            }
        } else if outline.tokens[last].kind == TokenKind::Operator || outline.is(last, "END") {
            return None;
        }
        while start >= 2 && outline.is(start - 1, ".") && outline.is_name(start - 2) {
            start -= 2;
        }
        // `(row).name` in PostgreSQL, and `INTERVAL 1 DAY` or `DATE '2024-01-01'`
        let is_part = |before: usize| {
            let is_value = matches!(outline.tokens[before].kind, TokenKind::Number | TokenKind::String);
            is_value
                || outline.is_name(before) && outline.role(before) == Role::Used
                || outline.is_any(before, &[".", ")"])
        };
        (start == 0 || !is_part(start - 1)).then_some(start)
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
        let sign = self.sign(index)?;
        COMPARISONS.iter().any(|(operator, _)| self.outline.slice(&sign) == *operator).then_some(sign)
    }

    /// A comparison as its left side, its operator and its right side. It has to be all of `span`.
    pub(super) fn comparison(&self, span: &Span) -> Option<(Span, &str, Span)> {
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

        if word == "OR" {
            return self.alternatives(span);
        }
        let other = "OR";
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

    /// The conditions around the caret between `OR`, without those that are more than one. `AND`
    /// comes first in `a OR b AND c`.
    fn alternatives(&self, span: Span) -> Option<Vec<Span>> {
        let outline = self.outline;
        let mut runs: Vec<Vec<Span>> = vec![Vec::new()];
        let mut start = span.start;
        let ends = outline.top_level(span.clone()).filter(|index| outline.is(*index, "OR")).chain([span.end]);
        for end in ends {
            if outline.top_level(start..end).any(|index| outline.is(index, "AND")) {
                runs.push(Vec::new());
            } else {
                runs.last_mut()?.push(start..end);
            }
            start = end + 1;
        }
        runs.into_iter().find(|run| run.iter().any(|part| part.contains(&self.index)))
    }

    pub(super) fn flip(&self) -> Option<Change> {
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
        // SQL Server gives a value a name with `SELECT name = value`.
        let is_item = outline.clause_at(query, start).is_some_and(|clause| {
            clause.kind == ClauseKind::Select
                && outline.list(clause.body.clone()).iter().any(|part| part.start == start)
        });
        if self.engine == Engine::SqlServer && is_item {
            return None;
        }
        // In `a = b = c` and `a = b LIKE c` it only compares with a part of what is there.
        let others = ["LIKE", "ILIKE", "IN", "BETWEEN", "IS", "SIMILAR", "REGEXP", "RLIKE", "GLOB", "MATCH", "NOT"];
        let goes_further = |index: usize| self.compares(index) || outline.is_any(index, &others);
        if start > 0 && goes_further(start - 1) && !outline.is(start - 1, "NOT") || goes_further(end) {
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

    pub(super) fn in_to_or(&self) -> Option<Change> {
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
        // `PIVOT (count(id) FOR city IN (…))`
        if left.start > 0 && outline.is(left.start - 1, "FOR") {
            return None;
        }
        let (sign, joint) = if is_not { ("<>", "AND") } else { ("=", "OR") };
        let parts: Vec<String> =
            values.iter().map(|value| format!("{} {sign} {}", outline.slice(&left), outline.slice(value))).collect();
        let text = parts.join(&format!(" {} ", self.word(joint)));
        let text = if parts.len() > 1 { format!("({text})") } else { text };
        Some(Change::new(format!("Replace IN with {joint}"), vec![self.replace(left.start..close + 1, text)]))
    }

    pub(super) fn or_to_in(&self) -> Option<Change> {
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

    pub(super) fn split_between(&self) -> Option<Change> {
        let outline = self.outline;
        let word = self.keyword_around("BETWEEN").filter(|word| !outline.is(word - 1, "NOT"))?;
        let and = self.value_after(word + 1).filter(|and| outline.is(*and, "AND"))?;
        let end = self.value_after(and + 1)?;
        let start = self.value_before(word - 1)?;
        let (value, low, high) =
            (outline.slice(&(start..word)), outline.slice(&(word + 1..and)), outline.slice(&(and + 1..end)));
        let text = format!("{value} >= {low} {} {value} <= {high}", self.word("AND"));
        // `NOT` would take only the first one.
        let is_inside = start > 0 && outline.is(start - 1, "NOT") || outline.is(end, "IS") || self.compares(end);
        let text = if is_inside { format!("({text})") } else { text };
        Some(Change::new("Replace BETWEEN with two comparisons", vec![self.replace(start..end, text)]))
    }

    pub(super) fn make_between(&self) -> Option<Change> {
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

    pub(super) fn on_to_using(&self) -> Option<Change> {
        let outline = self.outline;
        if self.engine == Engine::SqlServer {
            return None;
        }
        let (query, position) = self.source()?;
        let own = &outline.queries[query];
        let on = own.sources[position].join.as_ref()?.on.clone()?;
        let label = outline.label(&own.sources[position])?;
        if self.has_plain_star(query) {
            return None;
        }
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
            // With more than one of them, it would not be clear which one is meant.
            let has = |source: &usize| match self.names.fields(query, *source) {
                Some(fields) => fields.iter().any(|field| field.is(&outline.name(left.end - 1))),
                None => true,
            };
            if (0..position).filter(has).count() != 1 {
                return None;
            }
            columns.push(outline.str(left.end - 1));
            start = end + 1;
        }
        let text = format!("{} ({})", self.word("USING"), columns.join(", "));
        Some(Change::new("Replace ON with USING", vec![self.replace(on.start - 1..on.end, text)]))
    }

    /// Whether the result has every column of the sources. `USING` makes one column out of two.
    fn has_plain_star(&self, query: usize) -> bool {
        self.outline.queries[query].items.iter().any(|item| item.is_star && item.value.len() == 1)
    }

    pub(super) fn using_to_on(&self) -> Option<Change> {
        let outline = self.outline;
        let (query, position) = self.source()?;
        let own = &outline.queries[query];
        let columns = own.sources[position].join.as_ref()?.using.as_ref()?;
        if self.has_plain_star(query) {
            return None;
        }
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
            let free: Vec<usize> = own.span.clone().filter(is_free).collect();
            if !free.is_empty() && self.is_merged(query, &name) {
                return None;
            }
            edits.extend(free.into_iter().map(|index| self.insert(self.start(index), format!("{other}."))));
        }
        let word = columns.first()? - 2;
        let end = outline.close(word + 1) + 1;
        let text = format!("{} {}", self.word("ON"), parts.join(&format!(" {} ", self.word("AND"))));
        edits.push(self.replace(word..end, text));
        Some(Change::new("Replace USING with ON", edits))
    }

    /// `NATURAL JOIN` takes all columns with the same names, also those that a table gets later.
    pub(super) fn natural_to_using(&self) -> Option<Change> {
        let outline = self.outline;
        let (query, position) = self.source()?;
        let sources = &outline.queries[query].sources;
        let source = &sources[position];
        let head = source.join.as_ref().filter(|join| join.is_natural)?.head.clone();
        let natural = head.clone().find(|index| outline.is(*index, "NATURAL"))?;
        let before: Vec<_> = (0..position).map(|other| self.names.fields(query, other)).collect::<Option<_>>()?;
        let own = self.names.fields(query, position)?;
        let names = own.iter().filter_map(|field| field.name.as_ref());
        let is_shared = |name: &&String| before.iter().any(|fields| fields.iter().any(|field| field.is(name)));
        let shared: Vec<String> = names.filter(is_shared).map(|name| identifier(self.engine, name)).collect();
        if shared.is_empty() {
            return None;
        }
        let end = outline.range(&(source.span.start..source.alias.map_or(source.span.end, |alias| alias + 1))).end;
        let edits = vec![
            Edit { range: self.start(natural)..self.start(natural + 1), text: String::new() },
            self.insert(end, format!(" {} ({})", self.word("USING"), shared.join(", "))),
        ];
        Some(Change::new("Replace NATURAL with USING", edits))
    }
}
