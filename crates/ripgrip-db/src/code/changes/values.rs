//! Other ways to write a value.

use ripgrip_sql::{
    Edit, TokenKind,
    outline::{Role, Span},
};

use super::{Change, Writer};
use crate::Engine;

/// A `CASE` that starts with `WHEN`.
struct Case {
    span: Span,
    /// The conditions, each with its value.
    parts: Vec<(Span, Span)>,
    otherwise: Option<Span>,
}

impl Writer<'_, '_> {
    /// The innermost `CASE` around the caret.
    fn case(&self) -> Option<Case> {
        let outline = self.outline;
        let mut open = Vec::new();
        let span = (0..outline.tokens.len()).find_map(|index| {
            if outline.is(index, "CASE") {
                open.push(index);
            }
            let start = if outline.is(index, "END") { open.pop()? } else { return None };
            (start..=index).contains(&self.index).then_some(start..index + 1)
        })?;
        // Its own words, without those of another one in it.
        let mut depth = 0;
        let words: Vec<usize> = outline
            .top_level(span.start + 1..span.end - 1)
            .filter(|index| {
                depth += usize::from(outline.is(*index, "CASE"));
                let is_own = depth == 0 && outline.is_any(*index, &["WHEN", "THEN", "ELSE"]);
                depth -= usize::from(outline.is(*index, "END") && depth > 0);
                is_own
            })
            .collect();
        let end = |position: usize| words.get(position + 1).copied().unwrap_or(span.end - 1);
        let (mut parts, mut otherwise) = (Vec::new(), None);
        for (position, word) in words.iter().enumerate() {
            let inside = word + 1..end(position);
            if inside.is_empty() {
                return None;
            }
            if outline.is(*word, "THEN") {
                let when = position.checked_sub(1).filter(|when| outline.is(words[*when], "WHEN"))?;
                parts.push((words[when] + 1..*word, inside));
            } else if outline.is(*word, "ELSE") {
                otherwise = Some(inside);
            }
        }
        let is_plain = words.first() == Some(&(span.start + 1)) && !parts.is_empty();
        is_plain.then_some(Case { span, parts, otherwise })
    }

    /// The function for what a `CASE` does.
    pub(super) fn case_to_call(&self) -> Vec<Change> {
        let outline = self.outline;
        let Some(Case { span, parts, otherwise }) = self.case() else { return Vec::new() };
        let is_same = |a: &Span, b: &Span| self.is_same(a, b);
        let is_null = |part: &Span| part.len() == 1 && outline.is(part.start, "NULL");
        // The value in `a IS NULL` or `a IS NOT NULL`.
        let tested = |condition: &Span, words: &[&str]| {
            let end = condition.end.checked_sub(words.len()).filter(|end| *end > condition.start)?;
            let is_test = words.iter().enumerate().all(|(position, word)| outline.is(end + position, word));
            is_test.then_some(condition.start..end)
        };
        let mut calls = Vec::new();

        // `WHEN a IS NOT NULL THEN a WHEN b IS NOT NULL THEN b ELSE c`
        let is_first = |(condition, value): &(Span, Span)| {
            tested(condition, &["IS", "NOT", "NULL"]).is_some_and(|tested| is_same(&tested, value))
        };
        let mut values: Vec<&Span> = parts.iter().map(|(_, value)| value).chain(&otherwise).collect();
        if values.len() < 2 || !parts.iter().all(is_first) {
            values.clear();
        }
        if let ([(condition, value)], Some(otherwise)) = (&parts[..], &otherwise) {
            if tested(condition, &["IS", "NULL"]).is_some_and(|tested| is_same(&tested, otherwise)) {
                values = vec![otherwise, value];
            }
            if let Some((left, "=", right)) = self.comparison(condition).filter(|_| is_null(value)) {
                let pair = [(&left, &right), (&right, &left)].into_iter().find(|(kept, _)| is_same(kept, otherwise));
                let call = |(kept, other)| format!("nullif({}, {})", outline.slice(kept), outline.slice(other));
                calls.extend(pair.map(call));
            }
        }
        if !values.is_empty() {
            let values: Vec<&str> = values.into_iter().map(|value| outline.slice(value)).collect();
            calls.push(format!("coalesce({})", values.join(", ")));
        }
        let name = match self.engine {
            Engine::Mysql | Engine::DuckDb | Engine::ClickHouse => Some("if"),
            Engine::Sqlite | Engine::SqlServer => Some("iif"),
            _ => None,
        };
        if let (Some(name), [(condition, value)]) = (name, &parts[..]) {
            let otherwise = otherwise.as_ref().map_or("NULL", |otherwise| outline.slice(otherwise));
            calls.push(format!("{name}({}, {}, {otherwise})", outline.slice(condition), outline.slice(value)));
        }
        let change = |call: String| Change::new(format!("Change to {call}"), vec![self.replace(span.clone(), call)]);
        calls.into_iter().map(change).collect()
    }

    /// `coalesce(a, b)` and others as `CASE`, where more conditions can be added.
    pub(super) fn call_to_case(&self) -> Option<Change> {
        let outline = self.outline;
        let calls = ["COALESCE", "IFNULL", "NULLIF", "IF", "IIF"];
        let is_around =
            |name: &usize| outline.is(name + 1, "(") && (*name..outline.close(name + 1) + 1).contains(&self.index);
        let name = (0..=self.index).rev().filter(is_around).find(|index| {
            // Of the calls around the caret, only the innermost one.
            outline.is_name(*index) || outline.tokens[*index].kind == TokenKind::Keyword
        })?;
        let close = outline.close(name + 1);
        if !outline.is_any(name, &calls) || close >= outline.tokens.len() {
            return None;
        }
        let values = outline.list(name + 2..close);
        let word = |word: &str| self.word(word);
        let (case, when, then) = (word("CASE"), word("WHEN"), word("THEN"));
        let (otherwise, end, null) = (word("ELSE"), word("END"), word("NULL"));
        let slice = |value: &Span| outline.slice(value);
        let text = match &values[..] {
            [value, other] if outline.is(name, "NULLIF") => {
                let (value, compared) = (slice(value), self.grouped(value));
                format!("{case} {when} {compared} = {} {then} {null} {otherwise} {value} {end}", self.grouped(other))
            }
            [condition, value, other] if outline.is_any(name, &["IF", "IIF"]) => {
                let (condition, value, other) = (slice(condition), slice(value), slice(other));
                format!("{case} {when} {condition} {then} {value} {otherwise} {other} {end}")
            }
            [first @ .., last] if !first.is_empty() && outline.is_any(name, &["COALESCE", "IFNULL"]) => {
                let part = |value: &Span| {
                    format!("{when} {} {} {then} {}", self.grouped(value), word("IS NOT NULL"), slice(value))
                };
                let parts: Vec<String> = first.iter().map(part).collect();
                format!("{case} {} {otherwise} {} {end}", parts.join(" "), slice(last))
            }
            _ => return None,
        };
        let title = format!("Replace {} with CASE", outline.str(name));
        Some(Change::new(title, vec![self.replace(name..close + 1, text)]))
    }

    /// A value that something follows. In parentheses if it could belong to a part of it only.
    fn grouped(&self, value: &Span) -> String {
        let outline = self.outline;
        let loose = ["AND", "OR", "NOT", "IS", "IN", "LIKE", "BETWEEN", "=", "<", ">", "!"];
        let text = outline.slice(value);
        let is_loose = outline.top_level(value.clone()).any(|index| outline.is_any(index, &loose));
        if is_loose { format!("({text})") } else { text.to_owned() }
    }

    /// `CAST(a AS integer)` and `a::integer` in PostgreSQL.
    pub(super) fn cast(&self) -> Option<Change> {
        let outline = self.outline;
        if !self.engine.is_postgres_like() {
            return None;
        }
        let is_around = |cast: &usize| {
            outline.is(*cast, "CAST")
                && outline.is(cast + 1, "(")
                && (*cast..outline.close(cast + 1) + 1).contains(&self.index)
        };
        let signs = (0..outline.tokens.len()).filter(|index| outline.is(*index, "::"));
        let short = signs.filter_map(|sign| {
            let start = self.operand_before(sign.checked_sub(1)?)?;
            // One after the other, as in `a::text::integer`.
            let is_first = start == 0 || !outline.is(start - 1, "::");
            is_first.then(|| (start, sign, self.type_end(sign + 1)))
        });
        let (span, text) = if let Some(cast) = (0..=self.index).rev().find(is_around) {
            let close = outline.close(cast + 1);
            let as_word = outline.top_level(cast + 2..close).find(|index| outline.is(*index, "AS"))?;
            let value = cast + 2..as_word;
            if value.is_empty() || as_word + 1 >= close || close >= outline.tokens.len() {
                return None;
            }
            let is_single = self.operand_before(as_word - 1) == Some(value.start);
            let text = outline.slice(&value);
            let text = if is_single { text.to_owned() } else { format!("({text})") };
            (cast..close + 1, format!("{text}::{}", outline.slice(&(as_word + 1..close))))
        } else {
            let mut around = short.filter(|(start, _, end)| (*start..*end).contains(&self.index));
            let (start, sign, end) = around.next()?;
            let (value, name) = (outline.slice(&(start..sign)), outline.slice(&(sign + 1..end)));
            (start..end, format!("{}({value} {} {name})", self.word("CAST"), self.word("AS")))
        };
        Some(Change::new(format!("Change to {text}"), vec![self.replace(span, text)]))
    }

    /// The end of the type that starts at a token, such as `timestamp(3) with time zone`.
    fn type_end(&self, start: usize) -> usize {
        let outline = self.outline;
        let mut end = start + 1;
        while outline.is(end, ".") {
            end += 2;
        }
        let pairs = [("double", "precision"), ("character", "varying"), ("bit", "varying")];
        end += usize::from(pairs.iter().any(|(a, b)| outline.is(end - 1, a) && outline.is(end, b)));
        if outline.is(end, "(") {
            end = outline.close(end) + 1;
        }
        let is_zone = outline.is_any(end, &["WITH", "WITHOUT"]) && outline.is(end + 1, "TIME");
        end += if is_zone && outline.is(end + 2, "ZONE") { 3 } else { 0 };
        while outline.is(end, "[") {
            end = outline.close(end) + 1;
        }
        end.min(outline.tokens.len())
    }

    /// One text as two at the caret, or two as one.
    pub(super) fn texts(&self) -> Option<Change> {
        let outline = self.outline;
        let is_text = |index: usize| {
            let kind = outline.tokens.get(index).map(|token| token.kind);
            let text = outline.str(index);
            kind == Some(TokenKind::String) && text.starts_with('\'') && text.ends_with('\'') && text.len() > 1
        };
        let near = [self.index, self.index.wrapping_sub(1), self.index.wrapping_sub(2)];
        let (sign, joined): (&[&str], _) = match self.engine {
            Engine::SqlServer => (&["+"], "' + '"),
            _ => (&["|", "|"], "' || '"),
        };
        // There, `||` is another word for `OR`.
        let has_sign = self.engine != Engine::Mysql;
        let second = |first: usize| first + 1 + sign.len();
        let is_pair = |index: &usize| {
            let has_sign = || sign.iter().enumerate().all(|(place, sign)| outline.is(index + 1 + place, sign));
            is_text(*index) && has_sign() && is_text(second(*index))
        };
        let is_free = |first: &usize| {
            let end = second(*first) + 1;
            !self.is_bound(*first) && !outline.is(end, "::") && !self.is_bound(end - 1)
        };
        // Typing goes on at the end of the first one.
        if let Some(first) = near.into_iter().find(is_pair).filter(|_| has_sign).filter(is_free) {
            let edit = Edit { range: self.end(first) - 1..self.start(second(first)) + 1, text: String::new() };
            return Some(Change::new("Join the two texts", vec![edit]));
        }
        if !is_text(self.index) {
            return None;
        }
        let (start, end) = (self.start(self.index), self.end(self.index));
        let caret = self.caret.filter(|caret| start + 1 < *caret && *caret < end - 1)?;
        // In `DATE '2024-01-01'` it is a part of a value.
        let is_typed = outline.role(self.index) != Role::Used
            || self.index > 0
                && (outline.is_name(self.index - 1) || outline.is_any(self.index - 1, &["DATE", "TIME", "INTERVAL"]));
        let before = &outline.text[start + 1..caret];
        // Dates and numbers are no texts in truth.
        let has_letters = outline.text[start..end].contains(char::is_alphabetic);
        let is_inside_sign = before.chars().rev().take_while(|c| matches!(c, '\'' | '\\')).count() % 2 == 1;
        // `data->'$.a'` of MySQL takes nothing else.
        let is_path = self.engine == Engine::Mysql && self.index > 0 && self.is_arrow(self.index - 1);
        if !has_letters || is_typed || is_inside_sign || is_path || outline.is(self.index + 1, "::") {
            return None;
        }
        let edits = match self.engine {
            Engine::Mysql => vec![self.insert(start, "concat("), self.insert(caret, "', '"), self.insert(end, ")")],
            _ if self.is_bound(self.index) => {
                vec![self.insert(start, "("), self.insert(caret, joined), self.insert(end, ")")]
            }
            _ => vec![self.insert(caret, joined)],
        };
        Some(Change::new("Split the text here", edits))
    }
}
