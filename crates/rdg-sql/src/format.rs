//! Lays out statements anew: a line per clause, and lists broken where they are long.
//!
//! The tokens decide the layout, so this also works for SQL that a parser would
//! reject. Only blank space and the case of keywords change. The result is compared
//! with the input, and a statement that would come out different stays as it was.

use std::ops::Range;

use crate::{Dialect, Edit, TokenKind, split, tokenize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Letters {
    #[default]
    Upper,
    Lower,
    AsWritten,
}

/// What people like differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    pub keywords: Letters,
    pub indent: usize,
    /// Lines break when they would get longer.
    pub width: usize,
}

impl Default for Style {
    fn default() -> Self {
        Self { keywords: Letters::Upper, indent: 4, width: 100 }
    }
}

/// Formats the statements that `selection` touches, or all of them if it is empty.
/// Blank lines and comments between statements stay. The commands of Redis have no layout.
pub fn format(text: &str, selection: Range<usize>, dialect: Dialect, style: Style) -> Option<Edit> {
    if dialect == Dialect::Redis {
        return None;
    }
    let touched =
        |range: &Range<usize>| selection.is_empty() || (range.start < selection.end && selection.start < range.end);
    let ranges: Vec<_> = split(text, dialect).into_iter().map(|s| s.range).filter(touched).collect();
    let range = ranges.first()?.start..ranges.last()?.end;
    let mut formatted = String::new();
    let mut done = range.start;
    for statement in ranges {
        formatted.push_str(&text[done..statement.start]);
        formatted.push_str(&format_statement(&text[statement.clone()], dialect, style));
        done = statement.end;
    }
    Some(Edit { range, text: formatted })
}

fn format_statement(sql: &str, dialect: Dialect, style: Style) -> String {
    let pieces = pieces(sql, dialect, style.keywords);
    // PostgreSQL joins two strings only if there is a line break between them.
    if pieces.windows(2).any(|pair| pair.iter().all(|p| p.kind == TokenKind::String) && pair[1].starts_line) {
        return sql.to_owned();
    }
    let layout = || {
        let table = match Opening::of(&pieces)? {
            Opening::Query => false,
            Opening::CreateTable => true,
        };
        let nodes = tree(pieces.clone())?;
        let mut writer = Writer { style, ..Writer::default() };
        match nodes.iter().position(|node| matches!(node, Node::Group { .. })) {
            Some(columns) if table && clauses(&nodes[..columns]).len() == 1 => writer.create_table(&nodes, columns),
            _ => writer.query(&nodes, 0),
        }
        Some(writer.out)
    };
    layout().filter(|formatted| same_tokens(sql, formatted, dialect)).unwrap_or_else(|| sql.to_owned())
}

fn same_tokens(a: &str, b: &str, dialect: Dialect) -> bool {
    let texts = |sql: &str| {
        let tokens = tokenize(sql, dialect).into_iter().filter(|t| t.kind != TokenKind::Whitespace);
        tokens
            .map(|t| match t.kind {
                TokenKind::Keyword | TokenKind::Ident => sql[t.range()].to_ascii_uppercase(),
                _ => sql[t.range()].trim_end().to_owned(),
            })
            .collect::<Vec<_>>()
    };
    texts(a) == texts(b)
}

// ----------------------------------------------------------------------------
// Reading
// ----------------------------------------------------------------------------

#[derive(Clone)]
struct Piece {
    kind: TokenKind,
    text: String,
    /// There is no blank before it in the input.
    glued: bool,
    /// Nothing is before it on its line.
    starts_line: bool,
}

impl Piece {
    fn is(&self, word: &str) -> bool {
        self.kind != TokenKind::QuotedIdent && self.text.eq_ignore_ascii_case(word)
    }

    fn is_any(&self, words: &[&str]) -> bool {
        words.iter().any(|word| self.is(word))
    }

    fn is_line_comment(&self) -> bool {
        self.kind == TokenKind::Comment && !self.text.starts_with("/*")
    }
}

/// The tokens without blank space. The lexer has an operator token per character, which
/// are joined here: `<` and `=` become `<=`.
fn pieces(sql: &str, dialect: Dialect, keywords: Letters) -> Vec<Piece> {
    let tokens = tokenize(sql, dialect);
    let mut pieces: Vec<Piece> = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        let text = &sql[token.range()];
        let before = index.checked_sub(1).map(|i| tokens[i]);
        let glued = before.is_some_and(|t| t.kind != TokenKind::Whitespace);
        match (token.kind, pieces.last_mut()) {
            (TokenKind::Whitespace, _) => {}
            // Brackets stand alone, and a sign belongs to what follows: `a=-1`.
            (TokenKind::Operator, Some(last))
                if glued
                    && last.kind == TokenKind::Operator
                    && !last.is_any(&["[", "]", "::"])
                    && !matches!(text, "[" | "]" | "::")
                    && !(matches!(text, "-" | "+") && SPACED_OPERATORS.contains(&last.text.as_str())) =>
            {
                last.text.push_str(text);
            }
            _ => pieces.push(Piece {
                kind: token.kind,
                text: text.trim_end().to_owned(),
                glued,
                starts_line: match before {
                    Some(before) => sql[before.range()].contains('\n'),
                    None => false,
                },
            }),
        }
    }
    set_keyword_case(&mut pieces, keywords);
    pieces
}

/// Leaves a keyword alone where it could be the name of something. On some servers the case
/// of a table name matters.
fn set_keyword_case(pieces: &mut [Piece], keywords: Letters) {
    let write = |piece: &mut Piece| match keywords {
        Letters::Upper => piece.text.make_ascii_uppercase(),
        Letters::Lower => piece.text.make_ascii_lowercase(),
        Letters::AsWritten => {}
    };
    for index in 0..pieces.len() {
        let (before, rest) = pieces.split_at_mut(index);
        let (piece, after) = rest.split_first_mut().expect("index is in range");
        let previous = before.iter().rev().find(|p| p.kind != TokenKind::Comment);
        let follows = |words: &[&str]| previous.is_some_and(|p| p.is_any(words));
        let is_name = follows(&["."])
            || after.first().is_some_and(|p| p.is("."))
            || follows(&["FROM", "JOIN", "INTO", "TABLE"]) && !piece.is_any(&["SELECT", "LATERAL", "IF"])
            || piece.is("KEY") && !follows(&["PRIMARY", "FOREIGN", "UNIQUE", "DUPLICATE", "NO"])
            || piece.is_any(&["COMMENT", "EVENT", "EXTENSION", "SEQUENCE", "TRANSACTION"]);
        // Too common as names to be keywords for the lexer.
        let completes_keyword = match piece.text.to_ascii_uppercase().as_str() {
            "FIRST" | "LAST" => follows(&["NULLS"]),
            "MATCHED" => follows(&["WHEN", "NOT"]),
            "ALWAYS" => follows(&["GENERATED"]),
            "SKIP" | "NOWAIT" => follows(&["UPDATE", "SHARE"]),
            "LOCKED" => follows(&["SKIP"]),
            _ => false,
        };
        if completes_keyword {
            write(piece);
        } else if piece.kind == TokenKind::Keyword {
            match is_name {
                true => piece.kind = TokenKind::Ident,
                false => write(piece),
            }
        }
    }
}

/// The statements with a layout. The rest, such as routines, stays as it is.
enum Opening {
    Query,
    CreateTable,
}

impl Opening {
    fn of(pieces: &[Piece]) -> Option<Self> {
        let mut words = pieces.iter().filter(|p| p.kind != TokenKind::Comment);
        let first = words.next()?;
        if first.is("CREATE") {
            let modifiers = ["OR", "REPLACE", "TEMP", "TEMPORARY", "UNLOGGED", "MATERIALIZED", "RECURSIVE"];
            let object = words.find(|word| !word.is_any(&modifiers))?;
            return match () {
                _ if object.is("TABLE") => Some(Opening::CreateTable),
                _ if object.is("VIEW") => Some(Opening::Query),
                _ => None,
            };
        }
        let query = first.is_any(&QUERY_STARTS)
            || first.is_any(&["(", "INSERT", "UPDATE", "DELETE", "MERGE", "REPLACE", "EXPLAIN"]);
        query.then_some(Opening::Query)
    }
}

const QUERY_STARTS: [&str; 3] = ["SELECT", "WITH", "VALUES"];

#[derive(Clone)]
enum Node {
    Leaf(Piece),
    /// `( … )`, `[ … ]` or `CASE … END`.
    Group {
        open: Piece,
        inner: Vec<Node>,
        close: Piece,
    },
}

impl Node {
    fn is(&self, word: &str) -> bool {
        matches!(self, Node::Leaf(piece) if piece.is(word))
    }

    fn is_any(&self, words: &[&str]) -> bool {
        matches!(self, Node::Leaf(piece) if piece.is_any(words))
    }

    fn is_comment(&self) -> bool {
        matches!(self, Node::Leaf(piece) if piece.kind == TokenKind::Comment)
    }

    /// Parentheses with a query in them, maybe with more parentheses around it.
    fn is_query(&self) -> bool {
        let Node::Group { open, inner, .. } = self else { return false };
        let first = inner.iter().find(|node| !node.is_comment());
        open.is("(") && first.is_some_and(|node| node.is_any(&QUERY_STARTS) || node.is_query())
    }
}

/// `None` if a parenthesis or `CASE` is not closed.
fn tree(pieces: Vec<Piece>) -> Option<Vec<Node>> {
    let mut open: Vec<(Piece, Vec<Node>)> = Vec::new();
    let mut nodes = Vec::new();
    for piece in pieces {
        let opens = |piece: &Piece| match piece.text.to_ascii_uppercase().as_str() {
            "(" => Some(")"),
            "[" => Some("]"),
            "CASE" if piece.kind == TokenKind::Keyword => Some("END"),
            _ => None,
        };
        if opens(&piece).is_some() {
            open.push((piece, std::mem::take(&mut nodes)));
        } else if piece.is_any(&[")", "]"]) || piece.is("END") && piece.kind == TokenKind::Keyword {
            let (start, before) = open.pop()?;
            if opens(&start).is_none_or(|end| !piece.is(end)) {
                return None;
            }
            let inner = std::mem::replace(&mut nodes, before);
            nodes.push(Node::Group { open: start, inner, close: piece });
        } else {
            nodes.push(Node::Leaf(piece));
        }
    }
    open.is_empty().then_some(nodes)
}

// ----------------------------------------------------------------------------
// Clauses
// ----------------------------------------------------------------------------

struct Clause<'a> {
    kind: ClauseKind,
    head: &'a [Node],
    body: &'a [Node],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClauseKind {
    /// Items between commas.
    List,
    /// Terms between `AND` and `OR`.
    Condition,
    Join,
    With,
    Limit,
    /// `UNION` and the like, between two queries.
    SetOperator,
    /// What `MERGE` does with a row.
    When,
    Plain,
}

/// Splits a query at the words that start a clause. The first part can have no head.
fn clauses(nodes: &[Node]) -> Vec<Clause<'_>> {
    let mut clauses: Vec<Clause> = Vec::new();
    let mut start = 0;
    let mut index = 0;
    while index < nodes.len() {
        // `LIMIT 10 OFFSET 20` and `THEN INSERT (a) VALUES (1)` stay on one line.
        let continues = match clauses.last().map(|clause| clause.kind) {
            Some(ClauseKind::Limit) => nodes[index].is("OFFSET"),
            Some(ClauseKind::When) => nodes[index].is("VALUES"),
            _ => false,
        };
        match clause_head(nodes, index).filter(|_| !continues) {
            Some((kind, words)) => {
                close(&mut clauses, nodes, start, index);
                let head = &nodes[index..index + words];
                clauses.push(Clause { kind, head, body: &[] });
                start = index + words;
                index = start;
            }
            None => index += 1,
        }
    }
    close(&mut clauses, nodes, start, nodes.len());
    clauses
}

/// Gives the nodes up to the next clause to the last one.
fn close<'a>(clauses: &mut Vec<Clause<'a>>, nodes: &'a [Node], start: usize, end: usize) {
    let body = &nodes[start..end];
    match clauses.last_mut() {
        Some(clause) => clause.body = body,
        None if body.is_empty() => {}
        None => clauses.push(Clause { kind: ClauseKind::Plain, head: &[], body }),
    }
}

/// The kind of clause that starts at `index`, and the length of its head.
fn clause_head(nodes: &[Node], index: usize) -> Option<(ClauseKind, usize)> {
    let is = |offset: usize, words: &[&str]| nodes.get(index + offset).is_some_and(|node| node.is_any(words));
    let before = |words: &[&str]| index.checked_sub(1).is_some_and(|i| nodes[i].is_any(words));
    let Node::Leaf(Piece { kind: TokenKind::Keyword, text, .. }) = &nodes[index] else { return None };
    let plain = |length| Some((ClauseKind::Plain, length));
    let list = |length| Some((ClauseKind::List, length));
    match text.to_ascii_uppercase().as_str() {
        "SELECT" if is(1, &["DISTINCT", "ALL"]) && !is(2, &["ON"]) => list(2),
        "SELECT" | "WINDOW" | "RETURNING" => list(1),
        // In MySQL it is also a function: `a = VALUES(a)`.
        "VALUES" => {
            let called = index.checked_sub(1).is_some_and(
                |i| matches!(&nodes[i], Node::Leaf(p) if matches!(p.kind, TokenKind::Operator | TokenKind::Punct)),
            );
            (!called && !before(&["DEFAULT"])).then_some((ClauseKind::List, 1))
        }
        // `a IS DISTINCT FROM b`, and `DELETE FROM` has it in its head.
        "FROM" if !before(&["DISTINCT"]) => list(1),
        "GROUP" | "ORDER" if is(1, &["BY"]) => list(2),
        // `DO UPDATE SET` and `THEN UPDATE SET` read better on one line.
        "SET" if !before(&["UPDATE"]) => list(1),
        "WHERE" | "HAVING" => Some((ClauseKind::Condition, 1)),
        "LIMIT" => Some((ClauseKind::Limit, 1)),
        "OFFSET" | "FETCH" => plain(1),
        "INSERT" if !before(&["THEN"]) => plain(1),
        "REPLACE" | "MERGE" if index == 0 => plain(1),
        "UPDATE" if !before(&["FOR", "KEY", "DO", "THEN", "ON"]) => plain(1),
        "DELETE" if !before(&["THEN", "ON"]) => plain(if is(1, &["FROM"]) { 2 } else { 1 }),
        // Not `WITH TIES`, `WITH (fillfactor = 70)` or `WITH TIME ZONE`.
        "WITH" => {
            let length = if is(1, &["RECURSIVE"]) { 2 } else { 1 };
            let columns = matches!(nodes.get(index + length + 1), Some(Node::Group { .. }));
            is(length + 1 + usize::from(columns), &["AS"]).then_some((ClauseKind::With, length))
        }
        "UNION" | "INTERSECT" | "EXCEPT" => {
            Some((ClauseKind::SetOperator, if is(1, &["ALL", "DISTINCT"]) { 2 } else { 1 }))
        }
        "ON" if is(1, &["CONFLICT"]) => plain(2),
        "ON" if is(1, &["DUPLICATE"]) => plain(2),
        "FOR" if is(1, &["UPDATE", "SHARE", "NO", "KEY"]) => plain(1),
        "WHEN" if is(1, &["MATCHED"]) || is(1, &["NOT"]) && is(2, &["MATCHED"]) => Some((ClauseKind::When, 1)),
        "JOIN" | "NATURAL" | "INNER" | "LEFT" | "RIGHT" | "FULL" | "CROSS" => {
            let words = (0..4).take_while(|&n| is(n, &["NATURAL", "INNER", "LEFT", "RIGHT", "FULL", "CROSS", "OUTER"]));
            let words = words.count();
            is(words, &["JOIN"]).then_some((ClauseKind::Join, words + 1))
        }
        _ => None,
    }
}

/// Items with their comma, and the comment that follows it on the same line.
fn split_commas(nodes: &[Node]) -> Vec<&[Node]> {
    let mut items = Vec::new();
    let mut start = 0;
    for (index, node) in nodes.iter().enumerate() {
        if node.is(",") {
            let comments = nodes[index + 1..].iter().take_while(|node| ends_line(node)).count();
            items.push(&nodes[start..index + 1 + comments]);
            start = index + 1 + comments;
        }
    }
    items.push(&nodes[start.min(nodes.len())..]);
    items.retain(|item| !item.is_empty());
    items
}

/// Terms with the `AND` or `OR` before them.
fn split_conditions(nodes: &[Node]) -> Vec<&[Node]> {
    let mut terms = Vec::new();
    let (mut start, mut between) = (0, false);
    for (index, node) in nodes.iter().enumerate() {
        if node.is("BETWEEN") {
            between = true;
        } else if node.is("AND") && between {
            between = false;
        } else if node.is_any(&["AND", "OR"]) && index > start {
            terms.push(&nodes[start..index]);
            start = index;
        }
    }
    terms.push(&nodes[start..]);
    terms
}

/// A comment at the end of a line, which belongs to what is before it.
fn ends_line(node: &Node) -> bool {
    matches!(node, Node::Leaf(piece) if piece.kind == TokenKind::Comment && !piece.starts_line)
}

// ----------------------------------------------------------------------------
// Writing
// ----------------------------------------------------------------------------

#[derive(Default)]
struct Writer {
    style: Style,
    out: String,
    line_start: usize,
    last: Option<Piece>,
    /// `last` is a sign, as in `-1`, and no operator between two values.
    sign: bool,
    /// Where lines continue after a break that nothing else decides.
    indent: usize,
    /// The last piece was a line comment, so the line cannot go on.
    must_break: bool,
}

/// These have a space on both sides. Others, such as `->`, stay as they were written.
const SPACED_OPERATORS: [&str; 17] =
    ["=", "<", ">", "<=", ">=", "<>", "!=", "==", "<=>", ":=", "+", "-", "*", "/", "%", "||", "&&"];

/// A space belongs between these and a parenthesis. After other words it stays as it
/// was, because `left(a, 1)` is a call and `count (*)` is an error in MySQL.
const SPACE_BEFORE_PAREN: [&str; 33] = [
    "ALL",
    "AND",
    "ANY",
    "AS",
    "BETWEEN",
    "BY",
    "CASE",
    "CONFLICT",
    "ELSE",
    "EXCEPT",
    "EXISTS",
    "FILTER",
    "FROM",
    "HAVING",
    "IN",
    "INTERSECT",
    "IS",
    "JOIN",
    "KEY",
    "LATERAL",
    "LIKE",
    "LIMIT",
    "NOT",
    "ON",
    "OR",
    "OVER",
    "SELECT",
    "THEN",
    "UNION",
    "USING",
    "WHEN",
    "WHERE",
    "CHECK",
];

impl Writer {
    fn column(&self) -> usize {
        self.out[self.line_start..].chars().count()
    }

    fn newline(&mut self, indent: usize) {
        while self.out.ends_with(' ') {
            self.out.pop();
        }
        self.out.push('\n');
        self.line_start = self.out.len();
        self.out.push_str(&" ".repeat(indent));
        self.must_break = false;
    }

    fn piece(&mut self, piece: &Piece) {
        let at_line_start = self.out[self.line_start..].trim().is_empty();
        if self.must_break || piece.starts_line && piece.kind == TokenKind::Comment && !at_line_start {
            self.newline(self.indent);
        } else if !at_line_start && self.needs_space(piece) {
            self.out.push(' ');
        }
        self.sign = piece.is_any(&["-", "+"])
            && self.last.as_ref().is_none_or(|last| {
                last.kind == TokenKind::Operator && !last.is("]")
                    || last.kind == TokenKind::Keyword
                    || last.is_any(&["(", ","])
            });
        self.out.push_str(&piece.text);
        self.must_break = piece.is_line_comment();
        self.last = Some(piece.clone());
        if let Some(newline) = piece.text.rfind('\n') {
            self.line_start = self.out.len() - piece.text.len() + newline + 1;
        }
    }

    fn needs_space(&self, next: &Piece) -> bool {
        let Some(last) = &self.last else { return false };
        let spaced = |piece: &Piece| SPACED_OPERATORS.contains(&piece.text.as_str());
        if last.kind == TokenKind::Comment || next.kind == TokenKind::Comment {
            return true;
        }
        if last.is_any(&["(", ".", "::"]) || next.is_any(&[".", "::", ",", ";", ")"]) {
            return false;
        }
        if self.sign {
            return !next.glued;
        }
        if last.is(",") || spaced(last) || spaced(next) {
            return true;
        }
        if next.is("(") && last.kind == TokenKind::Keyword && last.is_any(&SPACE_BEFORE_PAREN) {
            return true;
        }
        let word = matches!(next.kind, TokenKind::Keyword | TokenKind::Ident | TokenKind::QuotedIdent);
        !next.glued || last.is(")") && word
    }

    fn inline(&mut self, nodes: &[Node]) {
        for node in nodes {
            match node {
                Node::Leaf(piece) => self.piece(piece),
                Node::Group { open, inner, close } => {
                    self.piece(open);
                    self.inline(inner);
                    self.piece(close);
                }
            }
        }
    }

    /// Whether the nodes fit in the rest of the line.
    fn fits(&self, nodes: &[Node]) -> bool {
        let mut line = Writer { style: self.style, last: self.last.clone(), sign: self.sign, ..Writer::default() };
        line.inline(nodes);
        // Each line break comes from a comment or from a string with several lines.
        !line.out.contains('\n') && !line.must_break && self.column() + 1 + line.column() <= self.style.width
    }

    fn query(&mut self, nodes: &[Node], indent: usize) {
        for (index, clause) in clauses(nodes).iter().enumerate() {
            let at = if clause.kind == ClauseKind::Join { indent + self.style.indent } else { indent };
            if index > 0 {
                self.newline(at);
            }
            self.clause(clause, at);
        }
    }

    fn clause(&mut self, clause: &Clause, at: usize) {
        self.indent = at;
        self.inline(clause.head);
        let comments = clause.body.iter().rev().take_while(|node| node.is_comment()).count();
        let (body, comments) = clause.body.split_at(clause.body.len() - comments);
        match clause.kind {
            ClauseKind::With => {
                for (index, item) in split_commas(body).into_iter().enumerate() {
                    if index > 0 {
                        self.newline(at);
                    }
                    for node in item {
                        match node {
                            Node::Group { open, inner, close } if node.is_query() => {
                                self.broken_query(open, inner, close);
                            }
                            _ => self.inline(std::slice::from_ref(node)),
                        }
                    }
                }
            }
            _ if clause.kind != ClauseKind::SetOperator && self.fits(body) => self.inline(body),
            ClauseKind::List => match &split_commas(body)[..] {
                [item] => self.expression(item),
                items => {
                    self.indent = self.column() + 1;
                    self.lines(items, self.indent);
                }
            },
            ClauseKind::Condition => self.lines(&split_conditions(body), at + 2),
            ClauseKind::Join => self.lines(&split_conditions(body), at + self.style.indent),
            ClauseKind::SetOperator if !body.is_empty() => {
                self.newline(at);
                self.expression(body);
            }
            ClauseKind::SetOperator | ClauseKind::Limit | ClauseKind::When | ClauseKind::Plain => self.expression(body),
        }
        self.indent = at;
        self.inline(comments);
    }

    /// The first item goes on the current line, and each other on its own.
    fn lines(&mut self, items: &[&[Node]], indent: usize) {
        for (index, item) in items.iter().enumerate() {
            if index > 0 {
                self.indent = indent;
                self.newline(indent);
            }
            self.expression(item);
        }
    }

    /// Breaks inside of parentheses and `CASE` where the line is too short.
    fn expression(&mut self, nodes: &[Node]) {
        if self.fits(nodes) {
            return self.inline(nodes);
        }
        for node in nodes {
            match node {
                Node::Group { open, inner, close } if !self.fits(std::slice::from_ref(node)) => {
                    if node.is_query() {
                        self.broken_query(open, inner, close);
                    } else if open.is("CASE") {
                        self.broken_case(open, inner, close);
                    } else {
                        self.filled(open, inner, close);
                    }
                }
                _ => self.inline(std::slice::from_ref(node)),
            }
        }
    }

    fn broken_query(&mut self, open: &Piece, inner: &[Node], close: &Piece) {
        let indent = self.indent;
        self.piece(open);
        self.newline(indent + self.style.indent);
        self.query(inner, indent + self.style.indent);
        self.newline(indent);
        self.indent = indent;
        self.piece(close);
    }

    fn broken_case(&mut self, open: &Piece, inner: &[Node], close: &Piece) {
        let indent = self.indent;
        self.piece(open);
        let branches = |node: &Node| node.is_any(&["WHEN", "ELSE"]);
        let mut rest = inner;
        while !rest.is_empty() {
            let length = rest[1..].iter().position(branches).map_or(rest.len(), |n| n + 1);
            let (branch, after) = rest.split_at(length);
            if branches(&branch[0]) {
                self.newline(indent + self.style.indent);
            }
            self.indent = indent + self.style.indent;
            self.expression(branch);
            rest = after;
        }
        self.newline(indent);
        self.indent = indent;
        self.piece(close);
    }

    /// As many items as fit go on each line, such as the numbers of a long `IN`.
    fn filled(&mut self, open: &Piece, inner: &[Node], close: &Piece) {
        let indent = self.indent;
        self.piece(open);
        self.indent = self.column();
        let items = split_commas(inner);
        for (index, item) in items.iter().enumerate() {
            if index > 0 && !self.fits(item) {
                self.newline(self.indent);
            }
            self.expression(item);
        }
        self.indent = indent;
        self.piece(close);
    }

    /// A line for each column and constraint.
    fn create_table(&mut self, nodes: &[Node], columns: usize) {
        self.inline(&nodes[..columns]);
        if let Node::Group { open, inner, close } = &nodes[columns] {
            self.piece(&Piece { glued: false, ..open.clone() });
            self.indent = self.style.indent;
            self.newline(self.style.indent);
            self.lines(&split_commas(inner), self.style.indent);
            self.newline(0);
            self.indent = 0;
            self.piece(close);
        }
        self.query(&nodes[columns + 1..], 0);
    }
}

/// Finds the place in `new` that has as much text before it as `offset` in `old`, when
/// they differ only in blank space.
pub fn same_place(old: &str, offset: usize, new: &str) -> usize {
    let before = old[..offset].chars().filter(|c| !c.is_whitespace()).count();
    let mut characters = new.char_indices().filter(|(_, c)| !c.is_whitespace());
    match before.checked_sub(1) {
        Some(index) => characters.nth(index).map_or(new.len(), |(at, c)| at + c.len_utf8()),
        None => 0,
    }
}
