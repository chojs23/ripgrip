//! Tells which arguments a call takes while it is written, and which of them is at the caret.

use std::ops::Range;

use ripgrip_sql::{Function, Token, TokenKind, functions, unquote};

use super::describe::{part, tokens};
use crate::{Catalog, Engine, Routine, RoutineKind, template::parameter_name};

/// A call around a place in the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    /// Where the name of the routine is.
    pub name: Range<usize>,
    /// One for each routine with this name, and for each way to call it.
    pub forms: Vec<Form>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Form {
    /// Such as `tax(price numeric, rate numeric)`.
    pub text: String,
    /// The argument at the place. `None` if this form does not have so many, or has none at all.
    pub current: Option<Range<usize>>,
}

/// The words that stand between the arguments of some functions: `extract(day FROM created_at)`.
const BETWEEN: &[&str] = &["AS", "FOR", "FROM", "IN", "USING"];

/// Behind these, a name with parentheses is no call: `INSERT INTO sums (a, b)`.
const NO_CALL: &[&str] =
    &["AS", "EXISTS", "FUNCTION", "INTO", "PROC", "PROCEDURE", "REFERENCES", "TABLE", "TRIGGER", "VIEW"];

/// The innermost call that a place in the text is in, between the parentheses.
pub fn call_at(catalog: Option<&Catalog>, engine: Engine, text: &str, offset: usize) -> Option<Call> {
    let mut tokens = tokens(text, part(text, offset, engine)?, engine);
    tokens.retain(|token| !token.is_trivia());
    let written = Written { text, tokens: &tokens, end: tokens.partition_point(|token| token.end <= offset) };
    let (mut closed, mut can_be_exec) = (0, engine == Engine::SqlServer);
    for index in (0..written.end).rev() {
        match written.word(index) {
            ")" => closed += 1,
            "(" if closed > 0 => closed -= 1,
            _ if closed > 0 => {}
            ";" => return None,
            "(" => {
                can_be_exec = false;
                // The call around a query has nothing to do with what is written in the query.
                let is_query = ["SELECT", "WITH"].iter().any(|word| written.is(index + 1, word));
                let before = index.checked_sub(1).filter(|&before| written.is_name(before));
                match before.and_then(|name| written.forms(catalog, engine, name, index + 1)) {
                    Some(call) => return Some(call),
                    // Such as `IN (` or a condition.
                    None if !is_query && !before.is_some_and(|name| written.is_own_name(name)) => {}
                    None => return None,
                }
            }
            _ if can_be_exec && ["EXEC", "EXECUTE"].iter().any(|word| written.is(index, word)) => {
                return written.exec(catalog, index, offset);
            }
            _ if tokens[index].kind == TokenKind::Keyword => {
                can_be_exec &= ["DEFAULT", "NULL", "OUT", "OUTPUT"].iter().any(|word| written.is(index, word));
            }
            _ => {}
        }
    }
    None
}

/// The text up to the place.
struct Written<'a> {
    text: &'a str,
    tokens: &'a [Token],
    /// How many tokens end before the place.
    end: usize,
}

impl Written<'_> {
    fn word(&self, index: usize) -> &str {
        self.tokens.get(index).map_or("", |token| &self.text[token.range()])
    }

    fn is(&self, index: usize, word: &str) -> bool {
        self.word(index).eq_ignore_ascii_case(word)
    }

    fn is_name(&self, index: usize) -> bool {
        matches!(self.tokens[index].kind, TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::Keyword)
    }

    fn is_own_name(&self, index: usize) -> bool {
        matches!(self.tokens[index].kind, TokenKind::Ident | TokenKind::QuotedIdent)
    }

    /// The routines that the name at a token can stand for. Their arguments start at another token.
    fn forms(&self, catalog: Option<&Catalog>, engine: Engine, name: usize, start: usize) -> Option<Call> {
        let is_qualified = name >= 2 && self.word(name - 1) == ".";
        let schema = is_qualified.then(|| unquote(self.word(name - 2)));
        // The first token of the whole name.
        let first =
            (0..name).rev().step_by(2).take_while(|&dot| self.word(dot) == ".").last().map_or(name, |dot| dot - 1);
        if let Some(before) = first.checked_sub(1) {
            let is_type = self.is_own_name(before);
            if is_type || NO_CALL.iter().any(|word| self.is(before, word)) {
                return None;
            }
        }
        let token = &self.tokens[name];
        let called = unquote(self.word(name));
        let own = own_routines(catalog, schema.as_deref(), &called);
        let own = own.into_iter().map(|routine| self.own_form(engine, routine, start));
        let given = functions(engine.dialect()).filter(|function| {
            !is_qualified && token.kind != TokenKind::QuotedIdent && function.name.eq_ignore_ascii_case(&called)
        });
        let forms: Vec<Form> = given.flat_map(|function| self.given_forms(function, start)).chain(own).collect();
        (!forms.is_empty()).then(|| Call { name: token.range(), forms })
    }

    /// SQL Server calls a procedure without parentheses: `EXEC @done = dbo.restock 'a', 2`.
    fn exec(&self, catalog: Option<&Catalog>, index: usize, offset: usize) -> Option<Call> {
        let mut name = index + 1;
        if self.word(name).starts_with('@') && self.is(name + 1, "=") {
            name += 2;
        }
        while self.word(name + 1) == "." {
            name += 2;
        }
        // The name itself is still being written.
        let is_done = name < self.end && self.tokens[name].end < offset;
        if !is_done || !self.is_name(name) {
            return None;
        }
        self.forms(catalog, Engine::SqlServer, name, name + 1)
    }

    /// Of the argument at the place: its first token, and what divides it from those before it.
    fn arguments(&self, start: usize, divides: impl Fn(&str) -> bool) -> (usize, usize) {
        let (mut depth, mut count, mut first) = (0, 0, start);
        for index in start..self.end {
            match self.word(index) {
                "(" => depth += 1,
                ")" => depth -= 1,
                // The commas behind it belong to the order: `string_agg(name, ',' ORDER BY city, id)`.
                word if depth == 0 && word.eq_ignore_ascii_case("ORDER") => break,
                word if depth == 0 && divides(word) => (count, first) = (count + 1, index + 1),
                _ => {}
            }
        }
        (count, first)
    }

    fn own_form(&self, engine: Engine, routine: &Routine, start: usize) -> Form {
        let (position, first) = self.arguments(start, |word| word == ",");
        let before = routine.name.len() + 1;
        let text = format!("{}({})", routine.name, routine.arguments);
        let mut parts = own_parts(&routine.arguments);
        // They are the result of a function in PostgreSQL, and nothing to write into the call.
        if routine.kind == RoutineKind::Function && engine != Engine::SqlServer {
            parts.retain(|part| !routine.arguments[part.clone()].starts_with("OUT "));
        }
        let sign = self.tokens.get(first).map_or("", |token| self.text[token.end..].trim_start());
        let is_named = match engine {
            Engine::SqlServer => self.word(first).starts_with('@') && sign.starts_with('='),
            _ => first < self.end && (sign.starts_with("=>") || sign.starts_with(":=")),
        };
        let current = if is_named {
            let name = unquote(self.word(first));
            parts.into_iter().find(|part| name_of(&routine.arguments[part.clone()]).eq_ignore_ascii_case(&name))
        } else {
            let takes_rest = parts.last().is_some_and(|last| routine.arguments[last.clone()].starts_with("VARIADIC "));
            let position = if takes_rest { position.min(parts.len() - 1) } else { position };
            parts.into_iter().nth(position)
        };
        Form { text, current: current.map(|part| before + part.start..before + part.end) }
    }

    fn given_forms(&self, function: &Function, start: usize) -> Vec<Form> {
        let form = |arguments: &str| {
            // `substring(name FROM 2 FOR 3)` is another way to write the commas.
            let has = |word: &str| {
                arguments.split(' ').any(|own| own == word) || function.name == "substring" && word != "IN"
            };
            let (position, _) = self.arguments(start, |word| {
                word == "," || BETWEEN.iter().any(|between| word.eq_ignore_ascii_case(between) && has(between))
            });
            let parts = given_parts(arguments);
            let goes_on = parts.last().is_some_and(|last| &arguments[last.clone()] == "…");
            let position = if goes_on { position.min(parts.len() - 1) } else { position };
            let before = function.name.len() + 1;
            let current = parts.into_iter().nth(position).map(|part| before + part.start..before + part.end);
            Form { text: format!("{}({arguments})", function.name), current }
        };
        ways(function.arguments).into_iter().map(form).collect()
    }
}

/// Without a schema in the text, the routines of the usual one come before those of all the others.
fn own_routines<'a>(catalog: Option<&'a Catalog>, schema: Option<&str>, name: &str) -> Vec<&'a Routine> {
    let Some(catalog) = catalog else { return Vec::new() };
    let named = |schema: &'a crate::Schema| {
        schema.routines.iter().filter(|routine| routine.name.eq_ignore_ascii_case(name)).collect::<Vec<_>>()
    };
    let usual = schema.or(catalog.default_schema.as_deref()).and_then(|name| catalog.schema(name));
    let found = usual.map(named).unwrap_or_default();
    if !found.is_empty() || schema.is_some() { found } else { catalog.schemas.iter().flat_map(named).collect() }
}

/// The name of an argument such as `INOUT total numeric` or `@total decimal(10,2) OUT`.
fn name_of(argument: &str) -> String {
    let modes = ["IN ", "OUT ", "INOUT ", "VARIADIC "];
    let argument = modes.iter().find_map(|mode| argument.strip_prefix(mode)).unwrap_or(argument);
    let word = argument.split(' ').next().unwrap_or_default();
    if word.starts_with(['@', '"', '`']) { unquote(word) } else { parameter_name(argument).unwrap_or_default() }
}

/// Where the arguments of a routine are in the text that lists them.
fn own_parts(arguments: &str) -> Vec<Range<usize>> {
    let mut depth = 0;
    let parts = divided(arguments, |letter| {
        depth += i32::from(letter == '(') - i32::from(letter == ')');
        letter == ',' && depth == 0
    });
    parts.into_iter().map(|part| trimmed(arguments, part, &[' '], &[' '])).filter(|part| !part.is_empty()).collect()
}

/// The ways to call a function, which has `|` between them. In `'one' | 'all'`, it only stands
/// between the values of one argument.
fn ways(arguments: &'static str) -> Vec<&'static str> {
    match arguments.split_once(" | ") {
        Some((before, after)) if !(before.ends_with('\'') && after.starts_with('\'')) => {
            [vec![before], ways(after)].concat()
        }
        _ => vec![arguments],
    }
}

/// Where the arguments of a function are in its description, such as `text, start [, length]`.
fn given_parts(arguments: &str) -> Vec<Range<usize>> {
    let mut starts = vec![0];
    let mut ends = Vec::new();
    for part in divided(arguments, |letter| letter == ',') {
        if part.start > 0 {
            ends.push(part.start - 1);
            starts.push(part.start);
        }
        for word in BETWEEN {
            let word = format!(" {word} ");
            if let Some(at) = arguments[part.clone()].find(&word) {
                ends.push(part.start + at);
                starts.push(part.start + at + word.len());
            }
        }
    }
    ends.push(arguments.len());
    starts.sort_unstable();
    ends.sort_unstable();
    let parts = starts.into_iter().zip(ends).map(|(start, end)| {
        let mut part = trimmed(arguments, start..end, &[' ', ']'], &[' ', '[']);
        // What can be left out has brackets around it, which can also be around several of them.
        loop {
            let text = &arguments[part.clone()];
            let (opened, closed) = (text.matches('[').count(), text.matches(']').count());
            match () {
                () if opened > closed && text.starts_with('[') => part.start += 1,
                () if closed > opened && text.ends_with(']') => part.end -= 1,
                () => break part,
            }
        }
    });
    parts.filter(|part| !part.is_empty()).collect()
}

/// Cuts a text where a letter says so, unless that is in quotes.
fn divided(text: &str, mut cuts: impl FnMut(char) -> bool) -> Vec<Range<usize>> {
    let (mut parts, mut start, mut quote) = (Vec::new(), 0, None);
    for (at, letter) in text.char_indices() {
        match quote {
            Some(open) if open == letter => quote = None,
            Some(_) => {}
            None if matches!(letter, '\'' | '"' | '`') => quote = Some(letter),
            None if cuts(letter) => {
                parts.push(start..at);
                start = at + letter.len_utf8();
            }
            None => {}
        }
    }
    parts.push(start..text.len());
    parts
}

fn trimmed(text: &str, part: Range<usize>, before: &[char], after: &[char]) -> Range<usize> {
    let start = part.end - text[part.clone()].trim_start_matches(before).len();
    start..start + text[start..part.end].trim_end_matches(after).len()
}
