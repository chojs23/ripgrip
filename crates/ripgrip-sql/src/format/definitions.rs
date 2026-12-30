//! Statements that define something or say who may use it, such as `ALTER TABLE`, `CREATE INDEX` and `GRANT`.
//!
//! Most of them are short and stay on one line. A long one goes on below, at the words that start
//! its parts.

use std::ops::Range;

use crate::TokenKind;

use super::{
    Letters,
    clauses::{Node, QUERY_STARTS, split_commas},
    pieces::Piece,
    writer::Writer,
};

/// What a `CREATE`, `ALTER` or `DROP` can be about, and the words that start a line in it. Others
/// stay as they are.
const OBJECTS: &[(&str, &[&str])] = &[
    ("INDEX", &["ON", "INCLUDE", "WITH", "TABLESPACE", "WHERE"]),
    ("SEQUENCE", SEQUENCE),
    ("TYPE", &[]),
    ("DOMAIN", &["DEFAULT", "CONSTRAINT", "CHECK"]),
    ("TRIGGER", TRIGGER),
    ("POLICY", &["AS", "FOR", "TO", "USING", "WITH"]),
    ("DEFAULT", &["FOR", "IN", "GRANT", "REVOKE"]),
    ("TABLE", &[]),
    ("VIEW", &[]),
    ("SCHEMA", &[]),
    ("DATABASE", &[]),
    ("EXTENSION", &[]),
    ("ROLE", &[]),
    ("USER", &[]),
    ("LOGIN", &[]),
    ("SYNONYM", &["FOR"]),
    ("STATISTICS", &["ON", "FROM", "WITH"]),
    ("TABLESPACE", &[]),
    ("PUBLICATION", &["FOR", "WITH"]),
    ("SUBSCRIPTION", &["CONNECTION", "PUBLICATION", "WITH"]),
    ("FUNCTION", FUNCTION),
    ("PROCEDURE", FUNCTION),
    ("PROC", FUNCTION),
    ("ROUTINE", FUNCTION),
    ("AGGREGATE", &[]),
    ("EVENT", &["ON", "STARTS", "ENDS", "ENABLE", "DISABLE", "COMMENT", "DO"]),
];

const SEQUENCE: &[&str] =
    &["START", "RESTART", "INCREMENT", "MINVALUE", "MAXVALUE", "NO", "CACHE", "CYCLE", "NOCACHE", "NOCYCLE", "OWNED"];

const TRIGGER: &[&str] = &["BEFORE", "AFTER", "INSTEAD", "FOR", "REFERENCING", "WHEN", "EXECUTE", "WITH"];

pub(super) const FUNCTION: &[&str] = &[
    "RETURNS",
    "LANGUAGE",
    "IMMUTABLE",
    "STABLE",
    "VOLATILE",
    "STRICT",
    "LEAKPROOF",
    "SECURITY",
    "PARALLEL",
    "COST",
    "ROWS",
    "SUPPORT",
    "CALLED",
    "SET",
    "DETERMINISTIC",
    "READS",
    "MODIFIES",
    "CONTAINS",
    "SQL",
    "COMMENT",
    "WITH",
];

/// They can be between `CREATE` and what it makes.
const MODIFIERS: &[&str] = &[
    "OR",
    "REPLACE",
    "ALTER",
    "UNIQUE",
    "TEMP",
    "TEMPORARY",
    "MATERIALIZED",
    "CONSTRAINT",
    "CLUSTERED",
    "NONCLUSTERED",
    "COLUMNSTORE",
    "FULLTEXT",
    "SPATIAL",
];

/// How such a statement starts. All places are in the list of its words.
pub(super) struct Head {
    /// The words up to this one say what it is about.
    pub object: usize,
    /// Whose rights a routine of MySQL has, as in `` DEFINER = `root`@`%` ``.
    pub definer: Range<usize>,
    /// The name of the object, which can be missing.
    pub name: usize,
    pub name_end: usize,
    breaks: &'static [&'static str],
}

impl Head {
    /// `word` has the words outside of parentheses, or at least those of the head.
    pub fn new<'a>(word: impl Fn(usize) -> Option<&'a Piece>) -> Option<Self> {
        let is = |index: usize, words: &[&str]| word(index).is_some_and(|piece| piece.is_any(words));
        let mut object = 1;
        let mut definer = 0..0;
        let breaks: &'static [&'static str] = match word(0)?.text.to_ascii_uppercase().as_str() {
            "CREATE" | "ALTER" | "DROP" => {
                while is(object, MODIFIERS) {
                    object += 1;
                }
                if is(object, &["DEFINER"]) {
                    let kinds = ["PROCEDURE", "FUNCTION", "TRIGGER", "EVENT", "VIEW"];
                    let end = (object..object + 9).find(|index| is(*index, &kinds))?;
                    definer = object + 1..end;
                    object = end;
                }
                // `CREATE EVENT TRIGGER`
                object += usize::from(is(object, &["EVENT"]) && is(object + 1, &["TRIGGER"]));
                OBJECTS.iter().find(|(name, _)| is(object, &[name]))?.1
            }
            "COMMENT" if is(1, &["ON"]) => {
                object = 2 + usize::from(is(2, &["MATERIALIZED", "EVENT"]));
                &["IS"]
            }
            "GRANT" | "REVOKE" | "DENY" => {
                return Some(Self { object: 0, definer, name: 1, name_end: 1, breaks: &["ON", "TO", "FROM", "WITH"] });
            }
            "TRUNCATE" | "RENAME" if is(1, &["TABLE"]) => &[],
            "TRUNCATE" => {
                object = 0;
                &[]
            }
            "DO" => return Some(Self { object: 0, definer, name: 1, name_end: 1, breaks: &[] }),
            "REFRESH" if is(1, &["MATERIALIZED"]) && is(2, &["VIEW"]) => {
                object = 2;
                &[]
            }
            _ => return None,
        };
        // `ALTER DEFAULT PRIVILEGES` is about no object with a name.
        if is(object, &["DEFAULT"]) && is(object + 1, &["PRIVILEGES"]) {
            return Some(Self { object: object + 1, definer, name: object + 2, name_end: object + 2, breaks });
        }
        let mut name = object + 1;
        while is(name, &["CONCURRENTLY", "IF", "NOT", "EXISTS", "ONLY"]) {
            name += 1;
        }
        // PostgreSQL finds a name for an index itself.
        let mut name_end = name + usize::from(!is(name, &["ON"]));
        while is(name_end, &["."]) {
            name_end += 2;
        }
        Some(Self { object, definer, name, name_end, breaks })
    }

    fn of_nodes(nodes: &[Node]) -> Option<Self> {
        Self::new(|index| match nodes.get(index) {
            Some(Node::Leaf(piece)) => Some(piece),
            _ => None,
        })
    }
}

/// The parts of a statement that start with one of some words.
pub(super) fn split_at_words<'a>(nodes: &'a [Node], words: &[&str]) -> Vec<&'a [Node]> {
    let mut parts = Vec::new();
    let mut start = 0;
    for index in 1..nodes.len() {
        // `ON DELETE SET NULL`, `READS SQL DATA` and `LANGUAGE SQL` stay together.
        const GOES_ON: &[&str] = &[
            "NOT",
            "NO",
            "DELETE",
            "UPDATE",
            "CHARACTER",
            "LANGUAGE",
            "READS",
            "MODIFIES",
            "CONTAINS",
            "SQL",
            ".",
            ",",
        ];
        let is_start = nodes[index].is_any(words) && !nodes[index - 1].is_any(GOES_ON);
        if is_start {
            parts.push(&nodes[start..index]);
            start = index;
        }
    }
    parts.push(&nodes[start..]);
    parts
}

impl Writer {
    pub(super) fn definition(&mut self, nodes: &[Node], at: usize) {
        let Some(head) = Head::of_nodes(nodes) else { return self.expression(nodes) };
        let inside = at + self.style.indent;
        self.indent = inside;
        let is = |index: usize, words: &[&str]| nodes.get(index).is_some_and(|node| node.is_any(words));
        // `CREATE TYPE place AS (x int, y int)` is like a table.
        if is(0, &["CREATE"]) && is(head.object, &["TYPE"]) {
            let group = nodes.iter().position(|node| matches!(node, Node::Group { .. }));
            if let Some(group) = group.filter(|group| is(group - 1, &["AS", "TABLE", "ENUM"])) {
                if is(group - 1, &["ENUM"]) && self.fits(nodes) {
                    return self.inline(nodes);
                }
                return self.create_table(nodes, group, at);
            }
        }
        if is(head.object, &["INDEX"]) {
            let condition = nodes.iter().position(|node| node.is("WHERE")).unwrap_or(nodes.len());
            let spaced: Vec<Node> =
                nodes[..condition].iter().map(with_space).chain(nodes[condition..].iter().cloned()).collect();
            return match self.fits(&spaced) {
                true => self.inline(&spaced),
                false => self.parts(&spaced, head.breaks, at),
            };
        }
        let start = head.name_end.min(nodes.len());
        let has_changes = is(0, &["ALTER"]) && is(head.object, &["TABLE", "TYPE", "DOMAIN"]) && start < nodes.len();
        let changes = if has_changes { split_commas(&nodes[start..], self.style.commas_first) } else { Vec::new() };
        if changes.len() < 2 && self.fits(nodes) {
            return self.inline(nodes);
        }
        if has_changes {
            self.inline(&nodes[..start]);
            self.newline(inside);
            return self.changes(&changes, inside);
        }
        self.parts(nodes, head.breaks, at);
    }

    /// Goes on below at some words. What is still too long then breaks at its commas.
    pub fn parts(&mut self, nodes: &[Node], breaks: &[&str], at: usize) {
        let inside = at + self.style.indent;
        for (index, part) in split_at_words(nodes, breaks).into_iter().enumerate() {
            self.indent = inside;
            if index > 0 {
                self.newline(inside);
            }
            self.indent = inside + self.style.indent;
            self.wrapped(part);
        }
    }

    /// What `ALTER TABLE` does, with a line for each change.
    fn changes(&mut self, changes: &[&[Node]], at: usize) {
        let comma = if self.style.commas_first { 2 } else { 0 };
        for (index, change) in changes.iter().enumerate() {
            self.indent = at;
            if index > 0 {
                self.newline(at.saturating_sub(comma));
            }
            match self.fits(change) {
                true => self.inline(change),
                false => self.parts(change, &["FOREIGN", "REFERENCES", "CHECK", "USING"], at),
            }
        }
    }

    /// As much as fits goes on each line.
    pub(super) fn wrapped(&mut self, nodes: &[Node]) {
        if self.fits(nodes) {
            return self.inline(nodes);
        }
        for (index, item) in split_commas(nodes, false).into_iter().enumerate() {
            if index > 0 && !self.fits(item) {
                self.newline(self.indent);
            }
            self.expression(item);
        }
    }
}

/// `orders (id)` is no call, so there is a space.
pub(super) fn with_space(node: &Node) -> Node {
    let mut node = node.clone();
    if let Node::Group { open, .. } = &mut node {
        open.glued = false;
    }
    node
}

/// Whether a view gets a query, and not another name.
pub(super) fn has_query(pieces: &[Piece]) -> bool {
    let mut words = pieces.iter().filter(|piece| !piece.is_comment()).skip_while(|piece| !piece.is("AS")).skip(1);
    words.find(|piece| !piece.is("(")).is_some_and(|piece| piece.is_any(&QUERY_STARTS))
}

/// The letters for a word that is a keyword in any case.
pub(super) fn as_keyword(piece: &Piece, letters: Letters) -> Piece {
    let mut piece = Piece { kind: TokenKind::Keyword, ..piece.clone() };
    piece.write(letters);
    piece
}

/// Whether there is a layout for this statement.
pub(super) fn is_known(pieces: &[Piece]) -> bool {
    let words: Vec<&Piece> = pieces.iter().filter(|piece| !piece.is_comment()).collect();
    let is = |index: usize, list: &[&str]| words.get(index).is_some_and(|piece| piece.is_any(list));
    let Some(head) = Head::new(|index| words.get(index).copied()) else { return false };
    // A schema can be made with all that is in it, and a function of PostgreSQL can have its steps in the open.
    let has_more = || (1..words.len()).any(|index| is(index, &["CREATE", "BEGIN"]) && index > head.object);
    let is_routine = is(0, &["CREATE"]) && is(head.object, &["FUNCTION", "PROCEDURE", "PROC", "EVENT", "AGGREGATE"]);
    !is_routine && !has_more()
}
