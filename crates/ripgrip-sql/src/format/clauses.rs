//! Finds the parentheses, clauses, items and conditions of a statement.

use crate::TokenKind;

use super::pieces::Piece;

pub(super) const QUERY_STARTS: [&str; 3] = ["SELECT", "WITH", "VALUES"];

#[derive(Clone)]
pub(super) enum Node {
    Leaf(Piece),
    /// `( … )`, `[ … ]` or `CASE … END`.
    Group {
        open: Piece,
        inner: Vec<Node>,
        close: Piece,
    },
}

impl Node {
    pub fn is(&self, word: &str) -> bool {
        matches!(self, Node::Leaf(piece) if piece.is(word))
    }

    pub fn is_any(&self, words: &[&str]) -> bool {
        matches!(self, Node::Leaf(piece) if piece.is_any(words))
    }

    pub fn is_comment(&self) -> bool {
        matches!(self, Node::Leaf(piece) if piece.kind == TokenKind::Comment)
    }

    /// Parentheses with a query in them, maybe with more parentheses around it.
    pub fn is_query(&self) -> bool {
        let Node::Group { open, inner, .. } = self else { return false };
        let first = inner.iter().find(|node| !node.is_comment());
        open.is("(") && first.is_some_and(|node| node.is_any(&QUERY_STARTS) || node.is_query())
    }
}

/// `None` if a parenthesis or `CASE` is not closed.
pub(super) fn tree(pieces: Vec<Piece>) -> Option<Vec<Node>> {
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

pub(super) struct Clause<'a> {
    pub kind: ClauseKind,
    pub head: &'a [Node],
    pub body: &'a [Node],
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ClauseKind {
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
pub(super) fn clauses(nodes: &[Node]) -> Vec<Clause<'_>> {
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
    let is_filled = before(&["FILL"]) && index.checked_sub(2).is_some_and(|i| nodes[i].is_any(&["WITH"]));
    let Node::Leaf(Piece { kind: TokenKind::Keyword, text, .. }) = &nodes[index] else { return None };
    // The parts behind the columns of a new table of ClickHouse, which has an engine in any case.
    let is_engine =
        |node: &Node| matches!(node, Node::Leaf(piece) if piece.kind == TokenKind::Keyword && piece.is("ENGINE"));
    let has_engine = || nodes[..index].iter().any(is_engine);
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
        // `WITH FILL FROM 1 TO 31` belongs to the order.
        "FROM" if !before(&["DISTINCT"]) && !is_filled => list(1),
        "GROUP" | "ORDER" if is(1, &["BY"]) => list(2),
        // `DO UPDATE SET` and `THEN UPDATE SET` read better on one line.
        "SET" if !before(&["UPDATE"]) => list(1),
        "WHERE" | "HAVING" | "QUALIFY" | "PREWHERE" => Some((ClauseKind::Condition, 1)),
        "ENGINE" => plain(1),
        "PARTITION" | "SAMPLE" if is(1, &["BY"]) && has_engine() => list(2),
        "PRIMARY" if is(1, &["KEY"]) && has_engine() => list(2),
        "TTL" | "COMMENT" if has_engine() => list(1),
        "SETTINGS" => list(1),
        "FORMAT" => plain(1),
        "LIMIT" => Some((ClauseKind::Limit, 1)),
        "OFFSET" | "FETCH" => plain(1),
        "INSERT" if !before(&["THEN"]) => plain(1),
        "REPLACE" | "MERGE" if index == 0 => plain(1),
        "UPDATE" if !before(&["FOR", "KEY", "DO", "THEN", "ON"]) => plain(1),
        "DELETE" if !before(&["THEN", "ON"]) => plain(if is(1, &["FROM"]) { 2 } else { 1 }),
        // Not `WITH TIES`, `WITH (fillfactor = 70)` or `WITH TIME ZONE`.
        // `WITH 5 AS most` in ClickHouse
        "WITH" if index == 0 && !is(1, &["RECURSIVE"]) => Some((ClauseKind::With, 1)),
        "WITH" => {
            let length = if is(1, &["RECURSIVE"]) { 2 } else { 1 };
            let columns = matches!(nodes.get(index + length + 1), Some(Node::Group { .. }));
            is(length + 1 + usize::from(columns), &["AS"]).then_some((ClauseKind::With, length))
        }
        // `* EXCEPT (id)` leaves out a column.
        "EXCEPT" if before(&["*"]) => None,
        "UNION" | "INTERSECT" | "EXCEPT" | "MINUS" => {
            Some((ClauseKind::SetOperator, if is(1, &["ALL", "DISTINCT"]) { 2 } else { 1 }))
        }
        "ON" if is(1, &["CONFLICT"]) => plain(2),
        "ON" if is(1, &["DUPLICATE"]) => plain(2),
        "FOR" if is(1, &["UPDATE", "SHARE", "NO", "KEY"]) => plain(1),
        "WHEN" if is(1, &["MATCHED"]) || is(1, &["NOT"]) && is(2, &["MATCHED"]) => Some((ClauseKind::When, 1)),
        "JOIN" | "NATURAL" | "INNER" | "LEFT" | "RIGHT" | "FULL" | "CROSS" | "ALL" | "ANTI" | "ANY" | "ARRAY"
        | "ASOF" | "GLOBAL" | "PASTE" | "POSITIONAL" | "SEMI" => {
            let sides = ["NATURAL", "INNER", "LEFT", "RIGHT", "FULL", "CROSS", "OUTER"];
            // The ways of DuckDB and ClickHouse.
            let kinds = ["ALL", "ANTI", "ANY", "ARRAY", "ASOF", "GLOBAL", "PASTE", "POSITIONAL", "SEMI"];
            let words = (0..4).take_while(|&n| is(n, &sides) || is(n, &kinds)).count();
            is(words, &["JOIN"]).then_some((ClauseKind::Join, words + 1))
        }
        _ => None,
    }
}

/// Items with the comma after them and the comment that follows it on the same line, or with the
/// comma before them.
pub(super) fn split_commas(nodes: &[Node], commas_first: bool) -> Vec<&[Node]> {
    let mut items = Vec::new();
    let mut start = 0;
    for (index, node) in nodes.iter().enumerate() {
        if node.is(",") {
            let comments = nodes[index + 1..].iter().take_while(|node| ends_line(node)).count();
            let end = if commas_first { index } else { index + 1 + comments };
            items.push(&nodes[start..end]);
            start = end;
        }
    }
    items.push(&nodes[start.min(nodes.len())..]);
    items.retain(|item| !item.is_empty());
    items
}

/// Terms with the `AND` or `OR` before them, or after them.
pub(super) fn split_conditions(nodes: &[Node], operators_last: bool) -> Vec<&[Node]> {
    let mut terms = Vec::new();
    let (mut start, mut between) = (0, false);
    for (index, node) in nodes.iter().enumerate() {
        if node.is("BETWEEN") {
            between = true;
        } else if node.is("AND") && between {
            between = false;
        } else if node.is_any(&["AND", "OR"]) && index > start {
            // After a comment the operator would be on the next line anyway.
            let end = if operators_last && !nodes[index - 1].is_comment() { index + 1 } else { index };
            terms.push(&nodes[start..end]);
            start = end;
        }
    }
    terms.push(&nodes[start..]);
    terms.retain(|term| !term.is_empty());
    terms
}

/// A comment at the end of a line, which belongs to what is before it.
fn ends_line(node: &Node) -> bool {
    matches!(node, Node::Leaf(piece) if piece.kind == TokenKind::Comment && !piece.starts_line)
}
