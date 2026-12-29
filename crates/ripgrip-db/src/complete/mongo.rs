//! Completion for the shell of MongoDB.

use ripgrip_sql::{
    Dialect, Token, TokenKind,
    mongo::{COLLECTION_METHODS, CURSOR_METHODS, DATABASE_METHODS, Method, is_plain_name},
    statement_at, tokenize,
};

use super::{Candidate, CandidateKind, Completion, best, call, templates};
use crate::{Catalog, Schema, Table, complete::Template, document::Node};

/// What compares a field, or joins several filters.
const FILTERS: &[&str] = &[
    "$eq",
    "$ne",
    "$gt",
    "$gte",
    "$lt",
    "$lte",
    "$in",
    "$nin",
    "$exists",
    "$type",
    "$regex",
    "$and",
    "$or",
    "$nor",
    "$not",
    "$all",
    "$elemMatch",
    "$size",
    "$expr",
    "$mod",
    "$text",
    "$geoWithin",
    "$near",
];

const UPDATES: &[&str] = &[
    "$set",
    "$unset",
    "$inc",
    "$push",
    "$pull",
    "$addToSet",
    "$pop",
    "$mul",
    "$min",
    "$max",
    "$rename",
    "$currentDate",
    "$setOnInsert",
    "$each",
];

const STAGES: &[&str] = &[
    "$match",
    "$group",
    "$sort",
    "$project",
    "$limit",
    "$skip",
    "$lookup",
    "$unwind",
    "$addFields",
    "$set",
    "$unset",
    "$count",
    "$facet",
    "$bucket",
    "$sample",
    "$replaceRoot",
    "$sortByCount",
    "$unionWith",
    "$graphLookup",
    "$setWindowFields",
    "$out",
    "$merge",
];

const EXPRESSIONS: &[&str] = &[
    "$sum",
    "$avg",
    "$min",
    "$max",
    "$first",
    "$last",
    "$push",
    "$addToSet",
    "$cond",
    "$ifNull",
    "$concat",
    "$toString",
    "$dateToString",
    "$dateTrunc",
    "$multiply",
    "$divide",
    "$add",
    "$subtract",
    "$round",
    "$size",
    "$filter",
    "$map",
    "$arrayElemAt",
    "$switch",
    "$literal",
];

const VALUES: &[(&str, &str)] =
    &[("ObjectId", "id"), ("ISODate", "date"), ("NumberLong", "number"), ("NumberDecimal", "number"), ("UUID", "id")];

const SHOWN: &[&str] = &["collections", "dbs", "users", "roles"];

/// What the usual statements look like.
const STATEMENTS: &[(&str, &str)] = &[
    ("find", "db.${collection}.find({${}})"),
    (
        "agg",
        "db.${collection}.aggregate([\n  {$match: {${}}},\n  {$group: {_id: \"$${field}\", count: {$sum: 1}}},\n])",
    ),
    ("ins", "db.${collection}.insertOne({${}})"),
    ("upd", "db.${collection}.updateOne({${}}, {$set: {${}}})"),
    ("del", "db.${collection}.deleteOne({${}})"),
];

/// Where the caret is.
struct Place<'a> {
    /// The tokens of the statement up to the word at the caret.
    before: Vec<Token>,
    text: &'a str,
}

impl<'a> Place<'a> {
    fn word(&self, from_end: usize) -> &'a str {
        let index = self.before.len().checked_sub(from_end + 1);
        index.map_or("", |index| &self.text[self.before[index].range()])
    }

    /// The names before the caret that belong together, such as `db`, `orders` and `find`. What a call
    /// has between its parentheses is left out.
    fn chain(&self, mut end: usize) -> Vec<(&'a str, bool)> {
        let mut chain = Vec::new();
        loop {
            let mut is_call = false;
            if end > 0 && &self.text[self.before[end - 1].range()] == ")" {
                let mut depth = 0;
                while end > 0 {
                    end -= 1;
                    match &self.text[self.before[end].range()] {
                        ")" | "]" | "}" => depth += 1,
                        "(" | "[" | "{" => depth -= 1,
                        _ => {}
                    }
                    if depth == 0 {
                        break;
                    }
                }
                is_call = true;
            }
            let Some(name) = end.checked_sub(1).map(|index| &self.before[index]) else { break };
            if !matches!(name.kind, TokenKind::Ident | TokenKind::Keyword) {
                break;
            }
            chain.push((&self.text[name.range()], is_call));
            end -= 1;
            if end == 0 || &self.text[self.before[end - 1].range()] != "." {
                break;
            }
            end -= 1;
        }
        chain.reverse();
        chain
    }

    /// The call whose parentheses are open, with how many commas come before the caret in it.
    fn open_call(&self) -> Option<(usize, usize)> {
        let (mut depth, mut commas) = (0_usize, 0);
        let mut found = None;
        for (index, token) in self.before.iter().enumerate().rev() {
            match &self.text[token.range()] {
                ")" | "]" | "}" => depth += 1,
                "(" if depth == 0 => {
                    let name = index.checked_sub(1).map(|before| self.before[before])?;
                    // `ObjectId(` is a value inside of a call.
                    let is_method = index > 1 && &self.text[self.before[index - 2].range()] == ".";
                    if name.kind == TokenKind::Ident && is_method {
                        found = Some((index, commas));
                        break;
                    }
                    commas = 0;
                }
                "[" | "{" if depth == 0 => commas = 0,
                "(" | "[" | "{" => depth -= 1,
                "," if depth == 0 => commas += 1,
                _ => {}
            }
        }
        found
    }

    /// How many brackets are open since this token.
    fn depth_since(&self, index: usize) -> usize {
        self.before[index + 1..].iter().fold(0_usize, |depth, token| match &self.text[token.range()] {
            "{" | "[" | "(" => depth + 1,
            "}" | "]" | ")" => depth.saturating_sub(1),
            _ => depth,
        })
    }
}

/// `own` are the templates of the user.
pub fn complete(catalog: Option<&Catalog>, own: &[Template], text: &str, offset: usize) -> Completion {
    let none = || Completion { replace: offset..offset, candidates: Vec::new(), letters: 1 };
    let start = statement_at(text, offset, Dialect::Mongo).map(|statement| statement.range.start);
    let start = start.filter(|start| *start <= offset).unwrap_or(offset);
    let statement = &text[start..offset];
    let mut before = tokenize(statement, Dialect::Mongo);
    let last = before.last().copied();
    let mut typed = offset;
    match last {
        Some(token) if token.kind == TokenKind::Comment => return none(),
        // In a text, only the names of fields can be known: `"$total"`
        Some(token) if token.kind == TokenKind::String => {
            let quoted = &statement[token.range()];
            let is_open = quoted.len() == 1 || !quoted.ends_with(['"', '\'']);
            let Some(_) = quoted.strip_prefix(['"', '\'']).filter(|_| is_open) else { return none() };
            typed = start + token.start + 1;
            typed += usize::from(text[typed..offset].starts_with('$'));
            before.pop();
        }
        Some(token) if matches!(token.kind, TokenKind::Ident | TokenKind::Keyword) => {
            typed = start + token.start;
            before.pop();
        }
        _ => {}
    }
    before.retain(|token| !token.is_trivia());
    let place = Place { before, text: statement };
    let in_text = last.is_some_and(|token| token.kind == TokenKind::String);

    let mut found = Vec::new();
    let mut letters = 1;
    let is_open = text[offset..].starts_with('(');
    let methods = |found: &mut Vec<Candidate>, methods: &[Method]| {
        found.extend(methods.iter().map(|method| call(method.name, method.name.into(), method.arguments, is_open)));
    };
    if place.before.is_empty() {
        if in_text {
            return none();
        }
        found.push(Candidate::new("db", "db", CandidateKind::Keyword));
        let shown = SHOWN.iter().map(|shown| format!("show {shown}"));
        found.extend(shown.map(|command| Candidate::new(command.clone(), command, CandidateKind::Keyword)));
        found.push(Candidate::new("use", "use ", CandidateKind::Keyword));
        found.extend(templates::own(own));
        let is_replaced = |name: &str| own.iter().any(|own| own.name.eq_ignore_ascii_case(name));
        let built_in = STATEMENTS.iter().filter(|(name, _)| !is_replaced(name));
        found.extend(built_in.map(|(name, text)| templates::shape(name, text)));
    } else if place.word(0) == "show" && place.before.len() == 1 {
        found.extend(SHOWN.iter().map(|shown| Candidate::new(*shown, *shown, CandidateKind::Keyword)));
        letters = 0;
    } else if place.word(0) == "use" && place.before.len() == 1 {
        let names = catalog.into_iter().flat_map(Catalog::schema_names);
        found.extend(names.map(|name| Candidate::new(name, name, CandidateKind::Schema)));
        letters = 0;
    } else if place.word(0) == "." && !in_text {
        letters = 0;
        let chain = place.chain(place.before.len() - 1);
        let calls = chain.iter().filter(|(name, is_call)| *is_call && !leads(name)).count();
        match chain.as_slice() {
            [("rs", _)] => methods(&mut found, REPLICA_SET_METHODS),
            [("db", _), ..] if calls > 0 => methods(&mut found, CURSOR_METHODS),
            [("db", _)] | [("db", _), ("getSiblingDB" | "getDB", true)] => {
                let schema = place.database(catalog);
                found.extend(schema.into_iter().flat_map(|schema| &schema.tables).map(collection));
                methods(&mut found, DATABASE_METHODS);
            }
            [("db", _), ..] => methods(&mut found, COLLECTION_METHODS),
            _ => {}
        }
    } else if let Some((call, commas)) = place.open_call() {
        let chain = place.chain(call);
        let method = chain.last().map_or("", |(name, _)| *name);
        let database = place.database(catalog);
        if in_text && matches!(method, "getSiblingDB" | "getCollection") {
            let names: Vec<&String> = match (method, database) {
                ("getCollection", Some(schema)) => schema.tables.iter().map(|table| &table.name).collect(),
                _ => catalog.into_iter().flat_map(Catalog::schema_names).collect(),
            };
            let kind = if method == "getCollection" { CandidateKind::Table } else { CandidateKind::Schema };
            found.extend(names.into_iter().map(|name| Candidate::new(name, name, kind)));
        } else {
            let known = database.and_then(|schema| place.collection(schema, &chain));
            place.inside(&mut found, known, method, (call, commas), in_text);
        }
    }
    let prefix = text[typed..offset].to_lowercase();
    Completion { replace: typed..offset, candidates: best(found, &prefix), letters }
}

const REPLICA_SET_METHODS: &[Method] = &[
    Method { name: "status", arguments: "", kind: None },
    Method { name: "conf", arguments: "", kind: None },
    Method { name: "hello", arguments: "", kind: None },
];

/// Whether a call only says what the next one is about.
fn leads(name: &str) -> bool {
    matches!(name, "getSiblingDB" | "getDB" | "getCollection" | "explain")
}

fn collection(table: &Table) -> Candidate {
    let kind = if table.kind.is_view() { CandidateKind::View } else { CandidateKind::Table };
    let name = &table.name;
    let is_plain = name.split('.').all(is_plain_name);
    let insert =
        if is_plain { name.clone() } else { format!("getCollection({})", Node::String(name.clone()).to_shell()) };
    Candidate::new(name, insert, kind)
}

impl Place<'_> {
    /// The database that the statement is about.
    fn database<'c>(&self, catalog: Option<&'c Catalog>) -> Option<&'c Schema> {
        let catalog = catalog?;
        let mut words = self.before.iter().map(|token| &self.text[token.range()]);
        let named = words.find(|word| matches!(*word, "getSiblingDB" | "getDB")).and_then(|_| words.nth(1));
        let name = named.map(|name| name.trim_matches(['"', '\''])).or(catalog.default_schema.as_deref())?;
        catalog.schemas.iter().find(|schema| schema.name == name)
    }

    fn collection<'c>(&self, schema: &'c Schema, chain: &[(&str, bool)]) -> Option<&'c Table> {
        let plain = chain.iter().skip(1).filter(|(name, is_call)| !is_call && !leads(name));
        let mut name = plain.map(|(name, _)| *name).collect::<Vec<_>>();
        // The last one is the open call itself, unless the chain goes on after it.
        if name.len() > 1 || !chain.iter().any(|(_, is_call)| *is_call) {
            name.truncate(name.len().max(1) - usize::from(name.len() > 1));
        }
        let mut words = self.before.iter().map(|token| &self.text[token.range()]);
        let called = words.find(|word| *word == "getCollection").and_then(|_| words.nth(1));
        let name = called.map_or_else(|| name.join("."), |name| name.trim_matches(['"', '\'']).to_owned());
        schema.tables.iter().find(|table| table.name == name)
    }

    /// What can come between the parentheses of a method.
    fn inside(
        &self,
        found: &mut Vec<Candidate>,
        table: Option<&Table>,
        method: &str,
        (call, commas): (usize, usize),
        in_text: bool,
    ) {
        let fields = || {
            let columns = table.into_iter().flat_map(|table| &table.columns);
            columns.map(|column| {
                let is_plain = in_text || is_plain_name(&column.name);
                let name = &column.name;
                let insert = if is_plain { name.clone() } else { Node::String(name.clone()).to_shell() };
                Candidate::new(name, insert, CandidateKind::Column).detail(&column.type_name)
            })
        };
        if in_text {
            return found.extend(fields());
        }
        let operators = |names: &[&str]| -> Vec<Candidate> {
            names.iter().map(|name| Candidate::new(*name, *name, CandidateKind::Function)).collect()
        };
        // After a colon comes a value, and else the name of a field.
        if self.word(0) == ":" || self.word(0) == "[" || (self.word(0) == "," && self.is_in_list()) {
            let value = |(name, argument): &(&str, &str)| {
                let insert = format!("{name}(\"\")");
                let stops = vec![insert.len() - 2..insert.len() - 2, insert.len()..insert.len()];
                let detail = format!("({argument})");
                Candidate { stops, ..Candidate::new(*name, insert, CandidateKind::Function).detail(detail) }
            };
            found.extend(["true", "false", "null"].map(|word| Candidate::new(word, word, CandidateKind::Keyword)));
            return found.extend(VALUES.iter().map(value));
        }
        let depth = self.depth_since(call);
        match method {
            _ if depth == 0 => {}
            "aggregate" if depth <= 2 => found.extend(operators(STAGES)),
            "aggregate" => {
                found.extend(fields());
                found.extend(operators(FILTERS));
                found.extend(operators(EXPRESSIONS));
            }
            "updateOne" | "updateMany" | "findOneAndUpdate" if commas > 0 => {
                if depth == 1 {
                    found.extend(operators(UPDATES));
                } else {
                    found.extend(fields());
                    found.extend(operators(UPDATES));
                }
            }
            _ => {
                found.extend(fields());
                found.extend(operators(FILTERS));
            }
        }
    }

    /// Whether the caret is directly in `[…]`.
    fn is_in_list(&self) -> bool {
        let mut depth = 0_usize;
        for token in self.before.iter().rev() {
            match &self.text[token.range()] {
                ")" | "]" | "}" => depth += 1,
                open @ ("(" | "[" | "{") if depth == 0 => return open == "[",
                "(" | "[" | "{" => depth -= 1,
                _ => {}
            }
        }
        false
    }
}
