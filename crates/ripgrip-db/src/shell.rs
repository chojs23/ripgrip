//! What somebody types into the shell of MongoDB, taken apart, and values as the shell writes them.
//!
//! See [`ripgrip_sql::mongo`] for what of the shell there is.

use std::ops::Range;

use jiff::{Timestamp, civil};
use ripgrip_sql::{Dialect, Token, TokenKind, tokenize};

use crate::{
    Column, DbError, Value, ValueKind,
    document::Node,
    value::{is_plain_number, unhex},
};

/// MongoDB allows 100.
const MAX_DEPTH: usize = 100;

// ----------------------------------------------------------------------------
// Values
// ----------------------------------------------------------------------------

/// The types that somebody can give to a new field, the usual ones first.
pub const FIELD_TYPES: [&str; 11] =
    ["string", "int", "double", "bool", "date", "objectId", "object", "array", "long", "decimal", "binary"];

/// Constructors of the shell, with the names that the app uses for them. Newer versions of the
/// shell have other names than older ones, and take both.
const CONSTRUCTORS: &[(&str, &str)] = &[
    ("ObjectId", "ObjectId"),
    ("ISODate", "ISODate"),
    ("Date", "ISODate"),
    ("NumberLong", "NumberLong"),
    ("Long", "NumberLong"),
    ("NumberDecimal", "NumberDecimal"),
    ("Decimal128", "NumberDecimal"),
    ("NumberInt", "NumberInt"),
    ("Int32", "NumberInt"),
    ("Double", "Double"),
    ("UUID", "UUID"),
    ("BinData", "BinData"),
    ("HexData", "HexData"),
    ("Timestamp", "Timestamp"),
    ("RegExp", "RegExp"),
    ("Code", "Code"),
    ("MinKey", "MinKey"),
    ("MaxKey", "MaxKey"),
];

pub(crate) fn call(name: &str, argument: impl Into<String>) -> Node {
    Node::Call { name: name.to_owned(), arguments: vec![Node::String(argument.into())] }
}

/// The type of a value, as MongoDB calls it.
pub(crate) fn type_of(node: &Node) -> &'static str {
    match node {
        Node::Null => "null",
        Node::Bool(_) => "bool",
        Node::Number(text) if is_whole(text) => "int",
        Node::Number(_) => "double",
        Node::String(_) => "string",
        Node::Bytes(_) => "binary",
        Node::List(_) | Node::Set(_) => "array",
        Node::Map(_) => "object",
        Node::Call { name, .. } => match name.as_str() {
            "ObjectId" => "objectId",
            "ISODate" => "date",
            "NumberLong" => "long",
            "NumberDecimal" => "decimal",
            "UUID" => "uuid",
            "Timestamp" => "timestamp",
            "RegExp" => "regex",
            "Code" => "javascript",
            "MinKey" => "minKey",
            "MaxKey" => "maxKey",
            _ => "binData",
        },
    }
}

/// The type of a column where values have both. Empty if nothing holds for all of them.
pub(crate) fn common_type(a: &'static str, b: &'static str) -> &'static str {
    let is_number = |name: &str| matches!(name, "int" | "long" | "double" | "decimal" | "number");
    match (a, b) {
        _ if a == b => a,
        ("null", other) | (other, "null") => other,
        _ if is_number(a) && is_number(b) => "number",
        _ => "",
    }
}

pub(crate) fn kind_of(type_name: &str) -> ValueKind {
    match type_name {
        "int" | "long" | "double" | "decimal" | "number" => ValueKind::Number,
        "bool" => ValueKind::Bool,
        "date" => ValueKind::DateTime,
        "object" | "array" => ValueKind::Json,
        "binary" | "binData" => ValueKind::Binary,
        _ => ValueKind::Text,
    }
}

pub fn field(name: &str, type_name: &str) -> Column {
    Column { name: name.to_owned(), type_name: type_name.to_owned(), kind: kind_of(type_name), origin: None }
}

/// A value for a column of this type. If all values are dates, nobody has to read `ISODate("…")` in
/// each row. [`exact`] brings it back.
pub(crate) fn cell(node: Node, type_name: &str) -> Value {
    if let Node::Call { name, arguments } = &node
        && let [Node::String(text)] = arguments.as_slice()
    {
        match (name.as_str(), type_name) {
            ("ObjectId", "objectId") | ("ISODate", "date") | ("UUID", "uuid") => return Value::Text(text.clone()),
            ("NumberLong", "long" | "number") | ("NumberDecimal", "decimal") if is_plain_number(text) => {
                return Value::Number(text.clone());
            }
            _ => {}
        }
    }
    node.into()
}

/// What [`cell`] was made of.
pub(crate) fn exact(type_name: &str, value: &Value) -> Node {
    match (type_name, value) {
        ("objectId", Value::Text(text)) => call("ObjectId", text),
        ("date", Value::Text(text)) => call("ISODate", text),
        ("uuid", Value::Text(text)) => call("UUID", text),
        ("long", Value::Number(text)) if is_whole(text) => call("NumberLong", text),
        ("decimal", Value::Number(text)) => call("NumberDecimal", text),
        ("double", Value::Number(text)) if is_whole(text) => Node::Number(format!("{text}.0")),
        _ => value.into(),
    }
}

/// Whether a cell of a type that only MongoDB has can hold this. Everything fits all other types.
pub(crate) fn fits(new: &Value, type_name: &str) -> bool {
    match new {
        Value::Text(text) => match type_name {
            "objectId" => text.len() == 24 && unhex(text).is_some(),
            "date" => milliseconds(text).is_some(),
            "uuid" => uuid::Uuid::parse_str(text).is_ok(),
            "binData" | "timestamp" | "regex" | "javascript" | "minKey" | "maxKey" => false,
            _ => true,
        },
        _ => true,
    }
}

/// Without a dot or an exponent it is a whole number, as in most languages. JavaScript would not make a
/// difference, but the server does.
pub(crate) fn is_whole(text: &str) -> bool {
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
}

/// Reads a date, since 1970. Without a zone it is in UTC, as the shell does it.
pub(crate) fn milliseconds(text: &str) -> Option<i64> {
    let text = text.trim();
    if let Ok(time) = text.parse::<Timestamp>() {
        return Some(time.as_millisecond());
    }
    // A timestamp ends a day before 9999-12-31, which many use for what never ends.
    let local: civil::DateTime = text.strip_suffix(['Z', 'z']).unwrap_or(text).parse().ok()?;
    let since = local.duration_since(civil::date(1970, 1, 1).at(0, 0, 0, 0));
    i64::try_from(since.as_millis()).ok()
}

// ----------------------------------------------------------------------------
// Statements
// ----------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Statement {
    /// `show collections`
    Show(String),
    /// `use shop`
    Use(String),
    Chain(Chain),
}

/// `db.orders.find({}).limit(5)`
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Chain {
    /// It starts with `rs`, which is about the servers that belong together, and not with `db`.
    pub of_replica_set: bool,
    /// The one from `getSiblingDB`.
    pub database: Option<String>,
    pub collection: Option<String>,
    pub calls: Vec<Call>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Call {
    pub name: String,
    pub arguments: Vec<Node>,
    /// Where the name is in the statement.
    pub at: usize,
}

/// Reads a value from all of the text.
pub(crate) fn value(text: &str) -> Result<Node, DbError> {
    let mut parser = Parser::new(text);
    let node = parser.value(0)?;
    parser.end()?;
    Ok(node)
}

/// What somebody has typed into the field for a filter or an order. The brackets can be left out.
pub(crate) fn document(text: &str) -> String {
    let text = text.trim();
    let has_brackets = text.starts_with('{') && value(text).is_ok();
    if text.is_empty() || has_brackets { text.to_owned() } else { format!("{{{text}\n}}") }
}

/// The same query, but it only tells how many documents it finds.
pub(crate) fn counting(text: &str) -> Option<String> {
    let Ok(Statement::Chain(chain)) = statement(text) else { return None };
    let reads = |call: &Call| {
        let is_output = |name: &String| name == "$out" || name == "$merge";
        let writes = |stage: &Node| matches!(stage, Node::Map(parts) if parts.iter().any(|(name, _)| is_output(name)));
        let of_list = |argument: &Node| matches!(argument, Node::List(stages) if stages.iter().any(writes));
        matches!(&*call.name, "find" | "aggregate") && !call.arguments.iter().any(|one| writes(one) || of_list(one))
    };
    let others = ["explain", "count", "size", "itcount"];
    let can_count =
        chain.calls.first().is_some_and(reads) && chain.calls.iter().all(|call| !others.contains(&call.name.as_str()));
    let tokens = tokenize(text, Dialect::Mongo);
    let last = tokens.iter().rfind(|token| !token.is_trivia() && &text[token.range()] != ";")?;
    can_count.then(|| format!("{}.itcount()", &text[..last.end]))
}

pub(crate) fn statement(text: &str) -> Result<Statement, DbError> {
    let mut parser = Parser::new(text);
    let word = parser.peek().unwrap_or_default();
    match word {
        "show" | "use" => {
            let place = parser.next().map_or(0..0, |token| token.range());
            let name = text[place.end..].trim().trim_end_matches(';').trim_matches(['"', '\'']).to_owned();
            if name.is_empty() {
                return Err(problem(place.start, format!("A name has to follow {word}")));
            }
            Ok(if word == "use" { Statement::Use(name) } else { Statement::Show(name) })
        }
        "db" | "rs" => {
            parser.next();
            let chain = parser.chain(word == "rs")?;
            parser.end()?;
            Ok(Statement::Chain(chain))
        }
        _ => Err(problem(
            parser.place().start,
            "Statements start with db, show or use here, as in db.orders.find(). Programs in JavaScript do not run",
        )),
    }
}

fn problem(at: usize, message: impl Into<String>) -> DbError {
    DbError { position: Some(at), ..DbError::query(message) }
}

/// The collection that a statement is about.
pub fn collection_of(text: &str) -> Option<String> {
    match statement(text) {
        Ok(Statement::Chain(chain)) => chain.collection,
        _ => None,
    }
}

struct Parser<'a> {
    text: &'a str,
    tokens: Vec<Token>,
    next: usize,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Self {
        let tokens = tokenize(text, Dialect::Mongo).into_iter().filter(|token| !token.is_trivia()).collect();
        Self { text, tokens, next: 0 }
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.next).copied();
        self.next += usize::from(token.is_some());
        token
    }

    fn peek(&self) -> Option<&'a str> {
        self.tokens.get(self.next).map(|token| &self.text[token.range()])
    }

    /// Of the next token, or the end of the text.
    fn place(&self) -> Range<usize> {
        self.tokens.get(self.next).map_or(self.text.len()..self.text.len(), Token::range)
    }

    fn takes(&mut self, sign: &str) -> bool {
        let is_next = self.peek() == Some(sign);
        self.next += usize::from(is_next);
        is_next
    }

    fn expect(&mut self, sign: &str) -> Result<(), DbError> {
        match self.peek() {
            _ if self.takes(sign) => Ok(()),
            Some(found) => Err(problem(self.place().start, format!("There should be a {sign} in place of {found}"))),
            None => Err(problem(self.text.len(), format!("A {sign} is missing at the end"))),
        }
    }

    fn end(&mut self) -> Result<(), DbError> {
        self.takes(";");
        match self.peek() {
            Some(found) => Err(problem(self.place().start, format!("{found} is not expected here"))),
            None => Ok(()),
        }
    }

    // ------------------------------------------------------------------------
    // Calls
    // ------------------------------------------------------------------------

    fn chain(&mut self, of_replica_set: bool) -> Result<Chain, DbError> {
        let mut chain = Chain { of_replica_set, ..Chain::default() };
        loop {
            let at = self.place().start;
            if self.takes("[") {
                let name = self.name_in_quotes()?;
                self.expect("]")?;
                self.add_name(&mut chain, &name, at)?;
                continue;
            }
            if !self.takes(".") {
                return Ok(chain);
            }
            let place = self.place();
            let name = match self.next() {
                Some(token) if matches!(token.kind, TokenKind::Ident | TokenKind::Keyword) => &self.text[token.range()],
                _ => return Err(problem(place.start, "A name has to follow the dot")),
            };
            if self.peek() != Some("(") {
                self.add_name(&mut chain, name, place.start)?;
                continue;
            }
            let arguments = self.arguments(0)?;
            match (name, arguments.as_slice()) {
                ("getSiblingDB" | "getDB", [Node::String(name)]) if chain.collection.is_none() => {
                    chain.database = Some(name.clone());
                }
                ("getCollection", [Node::String(name)]) if chain.collection.is_none() => {
                    chain.collection = Some(name.clone());
                }
                _ => chain.calls.push(Call { name: name.to_owned(), arguments, at: place.start }),
            }
        }
    }

    /// Collections can have a dot in their name, as in `db.system.users`.
    fn add_name(&self, chain: &mut Chain, name: &str, at: usize) -> Result<(), DbError> {
        if !chain.calls.is_empty() || chain.of_replica_set {
            return Err(problem(at, format!("Parentheses have to follow {name}")));
        }
        chain.collection = Some(match chain.collection.take() {
            Some(start) => format!("{start}.{name}"),
            None => name.to_owned(),
        });
        Ok(())
    }

    fn name_in_quotes(&mut self) -> Result<String, DbError> {
        let place = self.place();
        match self.next() {
            Some(token) if token.kind == TokenKind::String => self.string(token),
            _ => Err(problem(place.start, "There should be a name in quotes")),
        }
    }

    fn arguments(&mut self, depth: usize) -> Result<Vec<Node>, DbError> {
        self.expect("(")?;
        self.parts(")", |parser| parser.value(depth + 1))
    }

    /// The parts up to a closing bracket. A comma can follow the last one.
    fn parts<T>(
        &mut self,
        close: &str,
        mut part: impl FnMut(&mut Self) -> Result<T, DbError>,
    ) -> Result<Vec<T>, DbError> {
        let mut parts = Vec::new();
        while !self.takes(close) {
            parts.push(part(self)?);
            if self.peek() != Some(close) {
                self.expect(",")?;
            }
        }
        Ok(parts)
    }

    // ------------------------------------------------------------------------
    // Values
    // ------------------------------------------------------------------------

    fn value(&mut self, depth: usize) -> Result<Node, DbError> {
        let place = self.place();
        let missing = || problem(place.start, "There should be a value here");
        if depth > MAX_DEPTH {
            return Err(problem(place.start, "This has too many levels"));
        }
        let token = self.next().ok_or_else(missing)?;
        let word = &self.text[token.range()];
        match (token.kind, word) {
            (_, "{") => self.parts("}", |parser| parser.entry(depth)).map(Node::Map),
            (_, "[") => self.parts("]", |parser| parser.value(depth + 1)).map(Node::List),
            (_, "-" | "+") => match self.value(depth + 1)? {
                Node::Number(number) if !number.starts_with('-') => {
                    Ok(Node::Number(if word == "-" { format!("-{number}") } else { number }))
                }
                _ => Err(missing()),
            },
            (_, "new") => match self.value(depth)? {
                call @ Node::Call { .. } => Ok(call),
                _ => Err(missing()),
            },
            (TokenKind::String, _) if word.starts_with('/') => {
                let end = word.rfind('/').unwrap_or_default();
                let arguments = [&word[1..end], &word[end + 1..]].map(|part| Node::String(part.to_owned()));
                Ok(Node::Call { name: "RegExp".into(), arguments: arguments.into() })
            }
            (TokenKind::String, _) => self.string(token).map(Node::String),
            (TokenKind::Number, _) => number(word).map(Node::Number).ok_or_else(missing),
            (_, "true") => Ok(Node::Bool(true)),
            (_, "false") => Ok(Node::Bool(false)),
            (_, "null" | "undefined") => Ok(Node::Null),
            (_, "NaN" | "Infinity") => Ok(Node::Number(word.to_owned())),
            // Bytes, as the grid writes them.
            (_, "X" | "x") if self.peek().is_some_and(|next| next.starts_with('\'')) => {
                let digits = self.name_in_quotes()?;
                unhex(&digits).map(Node::Bytes).ok_or_else(missing)
            }
            (TokenKind::Ident, _) => {
                let Some((_, name)) = CONSTRUCTORS.iter().find(|(known, _)| *known == word) else {
                    let hint = if word == "function" { "Functions do not run here" } else { "Texts need quotes" };
                    return Err(problem(place.start, format!("{word} is not known. {hint}")));
                };
                let is_constant = matches!(word, "MinKey" | "MaxKey") && self.peek() != Some("(");
                let arguments = if is_constant { Vec::new() } else { self.arguments(depth)? };
                Ok(constructed(name, arguments))
            }
            _ => Err(missing()),
        }
    }

    fn entry(&mut self, depth: usize) -> Result<(String, Node), DbError> {
        let place = self.place();
        let token = self.next();
        let name = match token {
            Some(token) if token.kind == TokenKind::String && !self.text[token.range()].starts_with('/') => {
                self.string(token)?
            }
            Some(token) if matches!(token.kind, TokenKind::Ident | TokenKind::Keyword | TokenKind::Number) => {
                self.text[token.range()].to_owned()
            }
            _ => return Err(problem(place.start, "There should be the name of a field")),
        };
        self.expect(":")?;
        Ok((name, self.value(depth + 1)?))
    }

    fn string(&self, token: Token) -> Result<String, DbError> {
        let quoted = &self.text[token.range()];
        let quote = quoted.chars().next().unwrap_or_default();
        let inside = quoted[1..].strip_suffix(quote);
        // `"\"` ends with a quote that belongs to the text.
        let is_open = |inside: &&str| !(inside.len() - inside.trim_end_matches('\\').len()).is_multiple_of(2);
        match inside.filter(|inside| !is_open(inside)) {
            Some(inside) => {
                unescape(inside).ok_or_else(|| problem(token.start, "This text has a \\ that means nothing"))
            }
            None => Err(problem(token.start, "This quote is not closed")),
        }
    }
}

/// Brings those that only say the type of a number to the number itself.
fn constructed(name: &str, arguments: Vec<Node>) -> Node {
    let text = match arguments.as_slice() {
        [Node::String(text) | Node::Number(text)] => Some(text.clone()),
        _ => None,
    };
    match (name, text) {
        ("NumberInt", Some(text)) if is_whole(&text) => Node::Number(text),
        ("Double", Some(text)) => Node::Number(if is_whole(&text) { format!("{text}.0") } else { text }),
        ("NumberLong" | "NumberDecimal", Some(text)) => call(name, text),
        _ => Node::Call { name: name.to_owned(), arguments },
    }
}

fn number(word: &str) -> Option<String> {
    if let Some(digits) = word.strip_prefix("0x").or_else(|| word.strip_prefix("0X")) {
        return i64::from_str_radix(digits, 16).ok().map(|number| number.to_string());
    }
    let text = if word.starts_with('.') { format!("0{word}") } else { word.to_owned() };
    is_plain_number(&text).then_some(text)
}

/// Takes a number off the start.
fn hex(rest: &mut &str, digits: usize) -> Option<u32> {
    let code = u32::from_str_radix(rest.get(..digits)?, 16).ok()?;
    *rest = &rest[digits..];
    Some(code)
}

fn unescape(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        let escaped = rest[at + 1..].chars().next()?;
        rest = &rest[at + 1 + escaped.len_utf8()..];
        match escaped {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{c}'),
            'v' => out.push('\u{b}'),
            '0' => out.push('\0'),
            'x' => out.push(char::from_u32(hex(&mut rest, 2)?)?),
            'u' if rest.starts_with('{') => {
                let end = rest.find('}')?;
                out.push(char::from_u32(u32::from_str_radix(&rest[1..end], 16).ok()?)?);
                rest = &rest[end + 1..];
            }
            'u' => {
                let first = hex(&mut rest, 4)?;
                // Letters beyond the first 65536 come as two of these.
                let code = if (0xd800..0xdc00).contains(&first) {
                    rest = rest.strip_prefix("\\u")?;
                    let second = hex(&mut rest, 4)?.checked_sub(0xdc00)?;
                    0x10000 + ((first - 0xd800) << 10) + second
                } else {
                    first
                };
                out.push(char::from_u32(code)?);
            }
            // It only continues the text on the next line.
            '\n' => {}
            other => out.push(other),
        }
    }
    out.push_str(rest);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(text: &str) -> String {
        value(text).map_or_else(|error| format!("{} at {:?}", error.message, error.position), |node| node.to_shell())
    }

    #[test]
    fn values_can_be_written_as_in_the_shell() {
        let typed = r#"{
            name: 'It\'s "A" \u00e9', "a-b": [1, 2.0, -3e2, .5,], // a comment
            _id: ObjectId("65a1b2c3d4e5f60718293a4b"), at: new Date("2026-01-02"), n: Long("5"),
            like: /^a\/b/i, $gt: NumberInt(3), last: MaxKey, no: undefined,
        }"#;
        assert_eq!(
            shown(typed),
            r#"{name: "It's \"A\" é", "a-b": [1, 2.0, -3e2, 0.5], _id: ObjectId("65a1b2c3d4e5f60718293a4b"), at: ISODate("2026-01-02"), n: NumberLong("5"), like: RegExp("^a\\/b", "i"), $gt: 3, last: MaxKey(), no: null}"#
        );
        // What is shown means the same again.
        assert_eq!(value(&shown(typed)).unwrap(), value(typed).unwrap());
        assert_eq!(value(&value(typed).unwrap().to_text()).unwrap(), value(typed).unwrap());
        assert_eq!(shown("{a: new}"), "There should be a value here at Some(7)");
        assert_eq!(shown("{a: open}"), "open is not known. Texts need quotes at Some(4)");
        assert_eq!(shown("{a: 1"), "A , is missing at the end at Some(5)");
    }

    #[test]
    fn a_chain_of_calls_is_taken_apart() {
        let Ok(Statement::Chain(chain)) =
            statement("db.getSiblingDB('shop').system.items\n  .find({a: 1}, {b: 1}).limit(5);")
        else {
            panic!("this is a chain")
        };
        assert_eq!((chain.database.as_deref(), chain.collection.as_deref()), (Some("shop"), Some("system.items")));
        let calls: Vec<_> = chain.calls.iter().map(|call| (call.name.as_str(), call.arguments.len())).collect();
        assert_eq!(calls, [("find", 2), ("limit", 1)]);
        assert_eq!(statement("use  shop").unwrap(), Statement::Use("shop".into()));
    }

    #[test]
    fn a_column_of_one_type_shows_the_bare_value() {
        let id = call("ObjectId", "65a1b2c3d4e5f60718293a4b");
        let shown = cell(id.clone(), "objectId");
        assert_eq!(shown, Value::Text("65a1b2c3d4e5f60718293a4b".into()));
        assert_eq!(exact("objectId", &shown), id);
        assert_eq!(cell(id, ""), Value::Document(r#"ObjectId("65a1b2c3d4e5f60718293a4b")"#.into()));
        assert_eq!(exact("double", &Value::Number("5".into())), Node::Number("5.0".into()));
    }
}
