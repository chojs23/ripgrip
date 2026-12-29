//! The commands of the shell of MongoDB, such as `db.orders.find({status: "new"})`.
//!
//! The shell runs whole programs in JavaScript. Here a statement is one chain of calls, which is
//! nearly all that somebody types into a console.

use std::ops::Range;

use crate::{Statement, StatementKind, Token, TokenKind, Warning, split, split::Cut};

/// What comes after a dot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Method {
    pub name: &'static str,
    /// In the notation of a manual.
    pub arguments: &'static str,
    /// What it does to the data. `None` if that depends on the arguments.
    pub kind: Option<StatementKind>,
}

const fn method(name: &'static str, arguments: &'static str, kind: StatementKind) -> Method {
    Method { name, arguments, kind: Some(kind) }
}

const fn unclear(name: &'static str, arguments: &'static str) -> Method {
    Method { name, arguments, kind: None }
}

use StatementKind::{Other, Query, Write};

/// Those of a collection, the usual ones first.
pub const COLLECTION_METHODS: &[Method] = &[
    method("find", "filter, projection", Query),
    method("findOne", "filter, projection", Query),
    unclear("aggregate", "pipeline, options"),
    method("countDocuments", "filter", Query),
    method("estimatedDocumentCount", "", Query),
    method("distinct", "field, filter", Query),
    method("insertOne", "document", Write),
    method("insertMany", "documents, options", Write),
    method("updateOne", "filter, update, options", Write),
    method("updateMany", "filter, update, options", Write),
    method("replaceOne", "filter, document, options", Write),
    method("deleteOne", "filter", Write),
    method("deleteMany", "filter", Write),
    method("bulkWrite", "operations, options", Write),
    method("findOneAndUpdate", "filter, update, options", Write),
    method("findOneAndReplace", "filter, document, options", Write),
    method("findOneAndDelete", "filter, options", Write),
    method("getIndexes", "", Query),
    method("createIndex", "keys, options", Other),
    method("dropIndex", "name", Other),
    method("dropIndexes", "", Other),
    method("renameCollection", "name, dropTarget", Other),
    method("drop", "", Other),
    method("stats", "", Query),
    method("validate", "options", Query),
    method("explain", "verbosity", Query),
];

/// Those of `db`.
pub const DATABASE_METHODS: &[Method] = &[
    method("getCollection", "name", Query),
    method("getSiblingDB", "name", Query),
    method("getCollectionNames", "", Query),
    method("getCollectionInfos", "filter", Query),
    method("createCollection", "name, options", Other),
    method("createView", "name, source, pipeline", Other),
    unclear("aggregate", "pipeline, options"),
    unclear("runCommand", "command"),
    unclear("adminCommand", "command"),
    method("stats", "", Query),
    method("serverStatus", "", Query),
    method("version", "", Query),
    method("hello", "", Query),
    method("currentOp", "filter", Query),
    method("killOp", "id", Other),
    method("getUsers", "", Query),
    method("getRoles", "", Query),
    method("createUser", "user", Other),
    method("updateUser", "name, changes", Other),
    method("grantRolesToUser", "name, roles", Other),
    method("revokeRolesFromUser", "name, roles", Other),
    method("dropUser", "name", Other),
    method("dropDatabase", "", Other),
];

/// What can follow `find(…)` and `aggregate(…)`.
pub const CURSOR_METHODS: &[Method] = &[
    method("sort", "keys", Query),
    method("limit", "count", Query),
    method("skip", "count", Query),
    method("projection", "fields", Query),
    method("count", "", Query),
    method("explain", "verbosity", Query),
    method("hint", "index", Query),
    method("collation", "collation", Query),
    method("maxTimeMS", "milliseconds", Query),
    method("allowDiskUse", "", Query),
    method("min", "keys", Query),
    method("max", "keys", Query),
    method("comment", "text", Query),
    method("batchSize", "count", Query),
    method("pretty", "", Query),
    method("toArray", "", Query),
];

/// What can follow `show`. Two of them have a second name, which nobody has to be told.
pub const SHOWN: &[&str] = &["collections", "dbs", "users", "roles"];

/// The words that stand for themselves.
const KEYWORDS: &[&str] = &["db", "false", "new", "null", "rs", "show", "true", "undefined", "use"];

/// The token that starts here. What comes before it makes no difference.
pub(crate) fn token(text: &str, start: usize) -> Token {
    let rest = &text[start..];
    let up_to = |end: Option<usize>| end.unwrap_or(rest.len());
    let line_end = || up_to(rest.find('\n'));
    let first = rest.chars().next().unwrap_or(' ');
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
    let (kind, length) = match first {
        _ if first.is_whitespace() => (TokenKind::Whitespace, up_to(rest.find(|c: char| !c.is_whitespace()))),
        '/' if rest.starts_with("//") => (TokenKind::Comment, line_end()),
        '/' if rest.starts_with("/*") => (TokenKind::Comment, up_to(rest[2..].find("*/").map(|end| end + 4))),
        // Nothing gets divided here.
        '/' => match regex_end(rest) {
            Some(end) => (TokenKind::String, end),
            None => (TokenKind::Operator, 1),
        },
        '"' | '\'' | '`' => {
            (TokenKind::String, string_end(rest).unwrap_or_else(|| if first == '`' { rest.len() } else { line_end() }))
        }
        '0'..='9' => (TokenKind::Number, number_end(rest)),
        '.' if rest[1..].starts_with(|c: char| c.is_ascii_digit()) => (TokenKind::Number, number_end(rest)),
        '(' | ')' | ',' | ';' | '.' => (TokenKind::Punct, 1),
        _ if is_word(first) => {
            let length = up_to(rest.find(|c| !is_word(c)));
            (if KEYWORDS.contains(&&rest[..length]) { TokenKind::Keyword } else { TokenKind::Ident }, length)
        }
        _ => (TokenKind::Operator, first.len_utf8()),
    };
    Token { kind, start, end: start + length }
}

/// Where the string ends that the text starts with. Only one in backticks can have several lines.
fn string_end(text: &str) -> Option<usize> {
    let mut letters = text.char_indices();
    let (_, quote) = letters.next()?;
    while let Some((at, letter)) = letters.next() {
        match letter {
            '\\' => drop(letters.next()),
            '\n' if quote != '`' => return None,
            _ if letter == quote => return Some(at + 1),
            _ => {}
        }
    }
    None
}

/// Where `/^a/i` ends.
fn regex_end(text: &str) -> Option<usize> {
    let (mut letters, mut in_class) = (text.char_indices().skip(1), false);
    while let Some((at, letter)) = letters.next() {
        match letter {
            '\\' => drop(letters.next()),
            '\n' => return None,
            '[' => in_class = true,
            ']' => in_class = false,
            '/' if !in_class => {
                let options = text[at + 1..].find(|c: char| !c.is_ascii_lowercase());
                return Some(options.map_or(text.len(), |length| at + 1 + length));
            }
            _ => {}
        }
    }
    None
}

fn number_end(text: &str) -> usize {
    let bytes = text.as_bytes();
    if text.starts_with("0x") || text.starts_with("0X") {
        return 2 + bytes[2..].iter().take_while(|byte| byte.is_ascii_hexdigit()).count();
    }
    let digits =
        |from: usize| from + bytes[from..].iter().take_while(|byte| byte.is_ascii_digit() || **byte == b'.').count();
    let end = digits(0);
    if !matches!(bytes.get(end), Some(b'e' | b'E')) {
        return end;
    }
    let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
    if bytes.get(end + 1 + sign).is_some_and(u8::is_ascii_digit) { digits(end + 1 + sign) } else { end }
}

struct Tokens<'a> {
    text: &'a str,
    at: usize,
}

impl Iterator for Tokens<'_> {
    type Item = Token;

    fn next(&mut self) -> Option<Token> {
        let token = (self.at < self.text.len()).then(|| token(self.text, self.at))?;
        self.at = token.end;
        Some(token)
    }
}

/// The next statement. It ends with a semicolon or with its line, unless a bracket is open or the
/// next line goes on with a dot.
pub(crate) fn cut(text: &str, start: usize) -> Cut {
    let mut statement: Option<Range<usize>> = None;
    let (mut depth, mut goes_on, mut has_break) = (0_usize, false, false);
    for token in (Tokens { text, at: start }) {
        let word = &text[token.range()];
        if token.is_trivia() {
            has_break |= word.contains('\n');
            continue;
        }
        if statement.is_some() && has_break && depth == 0 && !goes_on && word != "." && word != ";" {
            // The space up to here belongs to this part. A dot at its end would change it.
            return Cut::new(statement, token.start, false);
        }
        if word == ";" && depth == 0 {
            return Cut::new(statement, token.end, false);
        }
        match word {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth = depth.saturating_sub(1),
            _ => {}
        }
        goes_on = word == ".";
        has_break = false;
        statement.get_or_insert(token.range()).end = token.end;
    }
    Cut::new(statement, text.len(), true)
}

/// The methods that a statement calls one after the other, with the place of what is between their
/// parentheses.
pub fn calls(statement: &str) -> Vec<(&str, Range<usize>)> {
    let tokens: Vec<Token> = Tokens { text: statement, at: 0 }.filter(|token| !token.is_trivia()).collect();
    let (mut depth, mut calls) = (0_usize, Vec::<(&str, Range<usize>)>::new());
    for (index, token) in tokens.iter().enumerate() {
        match &statement[token.range()] {
            open @ ("(" | "[" | "{") => {
                let name = index.checked_sub(1).map(|before| &tokens[before]);
                if let Some(name) = name.filter(|name| depth == 0 && open == "(" && name.kind == TokenKind::Ident) {
                    calls.push((&statement[name.range()], token.end..statement.len()));
                }
                depth += 1;
            }
            ")" | "]" | "}" => {
                depth = depth.saturating_sub(1);
                if let Some((_, inside)) =
                    calls.last_mut().filter(|(_, inside)| depth == 0 && inside.end == statement.len())
                {
                    inside.end = token.start;
                }
            }
            _ => {}
        }
    }
    calls
}

/// Whether an aggregation puts its result into a collection.
fn has_output(pipeline: &str) -> bool {
    let is_output = |token: Token| {
        let word = pipeline[token.range()].trim_matches(['"', '\'', '`']);
        !token.is_trivia() && matches!(word, "$out" | "$merge")
    };
    Tokens { text: pipeline, at: 0 }.any(is_output)
}

pub(crate) fn kind(statement: &str) -> StatementKind {
    let calls = calls(statement);
    if calls.is_empty() {
        return if statement.trim_start().starts_with("show") { Query } else { Other };
    }
    let known = |name: &str| {
        let mut all = COLLECTION_METHODS.iter().chain(DATABASE_METHODS).chain(CURSOR_METHODS);
        all.find(|method| method.name == name).and_then(|method| method.kind)
    };
    let kinds = calls.iter().map(|(name, inside)| match *name {
        "aggregate" if has_output(&statement[inside.clone()]) => Write,
        "aggregate" => Query,
        name => known(name).unwrap_or(Other),
    });
    kinds
        .max_by_key(|kind| match kind {
            Query => 0,
            Write => 1,
            Other => 2,
        })
        .unwrap_or(Other)
}

/// Statements that write to every document, or drop a database.
pub(crate) fn inspect(text: &str) -> Vec<Warning> {
    let mut warnings = Vec::new();
    for Statement { range } in split(text, crate::Dialect::Mongo) {
        let statement = &text[range.clone()];
        for (name, inside) in calls(statement) {
            let is_for_all = || {
                let mut words = Tokens { text: &statement[inside.clone()], at: 0 }.filter(|token| !token.is_trivia());
                let mut next = || words.next().map(|token| &statement[inside.clone()][token.range()]);
                matches!([next(), next()], [None, _] | [Some("{"), Some("}")])
            };
            let message = match name {
                "dropDatabase" => "Drops the database with all of its collections.",
                "deleteMany" | "remove" if is_for_all() => "Deletes every document, as the filter is empty.",
                "updateMany" if is_for_all() => "Changes every document, as the filter is empty.",
                _ => continue,
            };
            // The name is right in front of its parenthesis.
            let start = range.start + statement[..inside.start].rfind(name).unwrap_or(0);
            let range = start..start + name.len();
            warnings.push(Warning { range, message: message.to_owned(), is_risky: true, fix: None });
        }
    }
    warnings
}

/// Whether a name can stand behind a dot, or in front of a colon.
pub fn is_plain_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_alphabetic() || matches!(c, '_' | '$'))
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '$'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Dialect, statement_kind};

    #[test]
    fn a_statement_ends_with_its_line_unless_it_goes_on() {
        let script = "show dbs\n\
                      db.orders.find({\n  status: /a;b/i, // new; or old\n})\n  .sort({placed: -1})\n\n\
                      // the second\n\
                      db.items.drop(); db.x.stats()";
        let statements: Vec<_> = split(script, Dialect::Mongo).into_iter().map(|s| &script[s.range]).collect();
        assert_eq!(
            statements,
            [
                "show dbs",
                "db.orders.find({\n  status: /a;b/i, // new; or old\n})\n  .sort({placed: -1})",
                "db.items.drop()",
                "db.x.stats()"
            ]
        );
    }

    #[test]
    fn the_methods_tell_what_a_statement_does() {
        let kind = |text| statement_kind(text, Dialect::Mongo);
        assert_eq!(kind("db.getCollection('a').find({}).limit(5)"), Query);
        assert_eq!(kind("db.a.aggregate([{$match: {}}])"), Query);
        assert_eq!(kind("db.a.aggregate([{$out: 'b'}])"), Write);
        assert_eq!(kind("db.a.updateOne({_id: 1}, {$set: {find: 2}})"), Write);
        assert_eq!(kind("db.a.drop()"), Other);
        assert_eq!(kind("db.runCommand({ping: 1})"), Other);
    }

    #[test]
    fn writing_to_every_document_is_worth_a_question() {
        let script =
            "db.a.deleteMany({ })\ndb.a.deleteMany({a: 1})\ndb.a.updateMany({}, {$set: {a: 1}})\ndb.dropDatabase()";
        let found: Vec<_> = crate::inspect(script, Dialect::Mongo).into_iter().map(|w| &script[w.range]).collect();
        assert_eq!(found, ["deleteMany", "updateMany", "dropDatabase"]);
    }
}
