//! Writes the statement, line by line.

use crate::TokenKind;

use super::{
    Lines, Style,
    clauses::{Clause, ClauseKind, Node, clauses, split_commas, split_conditions},
    definitions::with_space,
    pieces::{Piece, SPACED_OPERATORS},
};

#[derive(Default)]
pub(super) struct Writer {
    pub style: Style,
    out: String,
    line_start: usize,
    last: Option<Piece>,
    /// `last` is a sign, as in `-1`, and no operator between two values.
    sign: bool,
    /// Where lines continue after a break that nothing else decides.
    pub indent: usize,
    /// The last piece was a line comment, so the line cannot go on.
    must_break: bool,
}

/// A place in an item, and how far to the right of the start of the item it goes.
type Stop = Option<(usize, usize)>;

/// These start a part of a new table that is no column.
const CONSTRAINTS: [&str; 10] =
    ["CONSTRAINT", "PRIMARY", "FOREIGN", "UNIQUE", "CHECK", "KEY", "INDEX", "EXCLUDE", "FULLTEXT", "LIKE"];

/// A space belongs between these and a parenthesis. After other words it stays as it
/// was, because `left(a, 1)` is a call and `count (*)` is an error in MySQL.
const SPACE_BEFORE_PAREN: [&str; 35] = [
    "ALL",
    "AND",
    "ANY",
    "AS",
    "BETWEEN",
    "BY",
    "CASE",
    "CONFLICT",
    "ELSE",
    "ENUM",
    "EXCEPT",
    "EXISTS",
    "FILTER",
    "FROM",
    "HAVING",
    "IN",
    "INCLUDE",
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
    pub fn new(style: Style) -> Self {
        Self { style, ..Self::default() }
    }

    pub fn finish(self) -> String {
        self.out
    }

    pub fn is_empty(&self) -> bool {
        self.out.is_empty()
    }

    fn column(&self) -> usize {
        self.out[self.line_start..].chars().count()
    }

    pub fn newline(&mut self, indent: usize) {
        while self.out.ends_with(' ') {
            self.out.pop();
        }
        self.out.push('\n');
        self.line_start = self.out.len();
        self.out.push_str(&" ".repeat(indent));
        self.must_break = false;
    }

    pub fn piece(&mut self, piece: &Piece) {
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

    pub fn inline(&mut self, nodes: &[Node]) {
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

    /// Whether the nodes fit in the rest of the line, and may stand there.
    pub fn fits(&self, nodes: &[Node]) -> bool {
        if self.wants_lines(nodes) {
            return false;
        }
        let mut line = Writer { style: self.style, last: self.last.clone(), sign: self.sign, ..Writer::default() };
        line.inline(nodes);
        // Each line break comes from a comment or from a string with several lines.
        !line.out.contains('\n') && !line.must_break && self.column() + 1 + line.column() <= self.style.width
    }

    /// Whether something in there has several lines however short it is.
    fn wants_lines(&self, nodes: &[Node]) -> bool {
        let is_always = |lines: Lines| lines == Lines::Always;
        nodes.iter().any(|node| match node {
            Node::Leaf(_) => false,
            Node::Group { open, inner, .. } => {
                is_always(self.style.subqueries) && node.is_query()
                    || is_always(self.style.cases) && open.is("CASE")
                    || self.wants_lines(inner)
            }
        })
    }

    pub fn query(&mut self, nodes: &[Node], indent: usize) {
        for (index, clause) in clauses(nodes).iter().enumerate() {
            let is_inside = clause.kind == ClauseKind::Join && self.style.indent_joins;
            let at = if is_inside { indent + self.style.indent } else { indent };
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
                for (index, item) in split_commas(body, false).into_iter().enumerate() {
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
            _ if clause.kind != ClauseKind::SetOperator && !self.is_spread(clause, body) && self.fits(body) => {
                self.inline(body);
            }
            ClauseKind::List => self.list(clause.head, body, at),
            ClauseKind::Condition => {
                let terms = split_conditions(body, self.style.operators_last);
                let indent = if self.style.starts_below && terms.len() > 1 {
                    self.indent = at + self.style.indent;
                    self.newline(self.indent);
                    self.indent
                } else if self.style.operators_last {
                    self.column() + 1
                } else {
                    at + 2
                };
                self.lines(&terms, indent);
            }
            ClauseKind::Join => self.join(body, at),
            ClauseKind::SetOperator if !body.is_empty() => {
                self.newline(at);
                self.expression(body);
            }
            ClauseKind::SetOperator | ClauseKind::Limit | ClauseKind::When | ClauseKind::Plain => self.expression(body),
        }
        self.indent = at;
        self.inline(comments);
    }

    /// Whether the style gives each part of the clause a line, even if one would do.
    fn is_spread(&self, clause: &Clause, body: &[Node]) -> bool {
        let is_long_list =
            clause.head.first().is_some_and(|word| word.is_any(&["SELECT", "SET", "VALUES", "RETURNING"]));
        let has_terms = || self.style.conditions == Lines::Always && split_conditions(body, false).len() > 1;
        match clause.kind {
            ClauseKind::List => {
                self.style.lists == Lines::Always && is_long_list && split_commas(body, false).len() > 1
            }
            ClauseKind::Condition => has_terms(),
            ClauseKind::Join => self.style.on_below && join_condition(body).is_some() || has_terms(),
            _ => false,
        }
    }

    fn join(&mut self, body: &[Node], at: usize) {
        let mut indent = at + self.style.indent;
        let mut condition = body;
        if self.style.on_below
            && let Some(on) = join_condition(body)
        {
            self.expression(&body[..on]);
            self.newline(indent);
            condition = &body[on..];
            if self.style.conditions == Lines::WhenLong && self.fits(condition) {
                return self.inline(condition);
            }
            if self.style.operators_last {
                // Below what follows `ON `.
                indent += 3;
            }
        }
        self.lines(&split_conditions(condition, self.style.operators_last), indent);
    }

    fn list(&mut self, head: &[Node], body: &[Node], at: usize) {
        let items = split_commas(body, self.style.commas_first);
        if let [item] = &items[..] {
            return self.expression(item);
        }
        let mut indent = self.column() + 1;
        if self.style.starts_below {
            indent = at + self.style.indent;
            self.newline(indent);
        }
        let is_head = |word: &str| head.first().is_some_and(|node| node.is(word));
        let place = |word: &'static str| move |item: &[Node]| item.iter().rposition(|node| node.is(word));
        let stops = if is_head("SELECT") && self.style.align_aliases {
            self.stops(&items, place("AS"))
        } else if is_head("SET") && self.style.align_values {
            self.stops(&items, |item| item.iter().position(|node| node.is("=")))
        } else {
            Vec::new()
        };
        self.items(&items, indent, &stops);
    }

    /// Finds how far to the right a part of each item has to go, so that they stand below each other.
    fn stops(&self, items: &[&[Node]], place: impl Fn(&[Node]) -> Option<usize>) -> Vec<Stop> {
        let width = |item: &&[Node]| {
            let at = place(item).filter(|at| *at > 0)?;
            let mut before = Writer::new(self.style);
            before.inline(&item[..at]);
            let is_line = !self.wants_lines(&item[..at]) && !before.out.contains('\n') && !before.must_break;
            // A comma in front stands to the left of where the items start. Behind it there may be nothing yet.
            let comma = if item[0].is(",") { 2 } else { 0 };
            let is_near = before.column() <= self.style.width / 2;
            (is_line && is_near).then(|| (at, before.column().saturating_sub(comma)))
        };
        let widths: Vec<_> = items.iter().map(width).collect();
        let widest = widths.iter().flatten().map(|(_, width)| *width).max().unwrap_or(0);
        widths.into_iter().map(|width| width.map(|(at, _)| (at, widest))).collect()
    }

    /// Writes the items of a list, each on its line. The first one goes on the current line.
    pub fn items(&mut self, items: &[&[Node]], indent: usize, stops: &[Stop]) {
        for (index, item) in items.iter().enumerate() {
            self.indent = indent;
            if index > 0 {
                self.newline(if self.style.commas_first { indent.saturating_sub(2) } else { indent });
            }
            let Some((at, width)) = stops.get(index).copied().flatten() else {
                self.expression(item);
                continue;
            };
            self.inline(&item[..at]);
            let missing = (indent + width).saturating_sub(self.column());
            // Nothing has to be between them in `1as total`, but here it starts a column.
            let is_glued = matches!(&item[at], Node::Leaf(piece) if !piece.is(",") && !self.needs_space(piece));
            self.out.push_str(&" ".repeat(missing + usize::from(is_glued)));
            self.expression(&item[at..]);
        }
    }

    /// The first item goes on the current line, and each other on its own.
    pub fn lines(&mut self, items: &[&[Node]], indent: usize) {
        for (index, item) in items.iter().enumerate() {
            if index > 0 {
                self.indent = indent;
                self.newline(indent);
            }
            self.expression(item);
        }
    }

    /// Breaks inside of parentheses and `CASE` where the line is too short.
    pub fn expression(&mut self, nodes: &[Node]) {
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
        let items = split_commas(inner, false);
        for (index, item) in items.iter().enumerate() {
            if index > 0 && !self.fits(item) {
                self.newline(self.indent);
            }
            self.expression(item);
        }
        self.indent = indent;
        self.piece(close);
    }

    pub fn create_table(&mut self, nodes: &[Node], columns: usize, at: usize) {
        self.inline(&nodes[..columns]);
        self.columns(&with_space(&nodes[columns]), at);
        self.query(&nodes[columns + 1..], at);
    }

    /// A line for each column and constraint, or for each parameter of a routine.
    pub fn columns(&mut self, group: &Node, at: usize) {
        let inside = at + self.style.indent;
        if let Node::Group { open, inner, close } = group {
            self.piece(open);
            self.newline(inside);
            let items = split_commas(inner, self.style.commas_first);
            let stops = match self.style.align_types {
                true => self.stops(&items, type_of_column),
                false => Vec::new(),
            };
            self.items(&items, inside, &stops);
            self.newline(at);
            self.indent = at;
            self.piece(close);
        }
    }
}

/// Where the condition of a join starts.
fn join_condition(body: &[Node]) -> Option<usize> {
    body.iter().position(|node| node.is_any(&["ON", "USING"])).filter(|at| *at > 0)
}

fn type_of_column(item: &[Node]) -> Option<usize> {
    let name = item.iter().position(|node| !node.is(",") && !node.is_comment())?;
    (!item[name].is_any(&CONSTRAINTS) && name + 1 < item.len()).then_some(name + 1)
}
