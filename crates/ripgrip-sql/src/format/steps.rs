//! What a routine does: a line for each step, and what is inside of a block further to the right.
//!
//! This reads the words around the blocks, such as `IF … THEN`. A statement between them has the
//! same layout as anywhere else. Where something else comes than expected, it gives up, and then the
//! statement stays as it was.

use crate::{Dialect, tsql};

use super::{
    Style,
    clauses::{Node, split_commas, split_conditions, tree},
    definitions::as_keyword,
    lay_out,
    pieces::{Manner, Piece, dress},
    words::is_reserved,
    writer::Writer,
};

pub(super) struct Steps {
    pieces: Vec<Piece>,
    at: usize,
    out: Writer,
    dialect: Dialect,
    style: Style,
    /// Soft keywords that are variables here.
    names: Vec<String>,
    /// The block has just started, so an empty line would be of no use.
    is_first: bool,
    /// The routine is a single statement, which can end without a `;`.
    is_single: bool,
}

impl Steps {
    /// The steps start behind the first `at` pieces, which `out` has already.
    pub fn new(pieces: Vec<Piece>, at: usize, out: Writer, dialect: Dialect, style: Style) -> Self {
        let names = names(&pieces);
        Self { pieces, at, out, dialect, style, names, is_first: true, is_single: false }
    }

    /// All of a body in PostgreSQL.
    pub fn block(mut self) -> Option<Writer> {
        // `#variable_conflict use_column`
        while self.is(0, &["#"]) {
            self.line(0);
            (0..3).for_each(|_| self.copy());
            self.finish_line();
        }
        self.steps(0, &[])?;
        (self.at == self.pieces.len()).then_some(self.out)
    }

    /// What follows the head of a routine in the other databases.
    pub fn body(mut self) -> Option<Writer> {
        let is_block = self.is(0, &["BEGIN"]) || self.is(1, &[":"]);
        // SQL Server needs no block around several statements.
        let at = if is_block || self.dialect == Dialect::TSql { 0 } else { self.style.indent };
        self.is_single = !is_block;
        self.steps(at, &[])?;
        (self.at == self.pieces.len()).then_some(self.out)
    }

    // ------------------------------------------------------------------------
    // Pieces
    // ------------------------------------------------------------------------

    fn piece(&self, ahead: usize) -> Option<&Piece> {
        self.pieces.get(self.at + ahead)
    }

    fn is(&self, ahead: usize, words: &[&str]) -> bool {
        self.piece(ahead).is_some_and(|piece| piece.is_any(words))
    }

    fn copy(&mut self) {
        if let Some(piece) = self.pieces.get(self.at) {
            self.out.piece(piece);
            self.at += 1;
        }
    }

    /// Writes a word of the language, and gives up if it is another one.
    fn word(&mut self, word: &str) -> Option<()> {
        let piece = self.piece(0).filter(|piece| piece.is(word))?;
        let piece = as_keyword(piece, self.style.keywords);
        self.out.piece(&piece);
        self.at += 1;
        Some(())
    }

    /// The first of some words from a place on, outside of parentheses and of an inner `CASE`.
    fn find(&self, start: usize, words: &[&str]) -> Option<usize> {
        let (mut depth, mut cases) = (0_usize, 0_usize);
        for (index, piece) in self.pieces.iter().enumerate().skip(start) {
            if depth == 0 && cases == 0 && piece.is_any(words) {
                return Some(index);
            }
            match () {
                () if piece.is("(") => depth += 1,
                () if piece.is(")") => depth = depth.checked_sub(1)?,
                () if piece.is("CASE") => cases += 1,
                () if piece.is("END") => cases = cases.checked_sub(1)?,
                () if piece.is(";") => return None,
                () => {}
            }
        }
        None
    }

    /// The pieces up to `end`, with a word of the language at the start and maybe at the end.
    fn nodes(&mut self, end: usize, last: Option<&str>) -> Option<Vec<Node>> {
        let mut pieces = self.pieces[self.at..end].to_vec();
        dress(&mut pieces, Manner::Step, &self.names, self.dialect, &self.style);
        let first = pieces.first()?;
        pieces[0] = as_keyword(first, self.style.keywords);
        if last.is_some_and(|word| pieces.last().is_some_and(|piece| piece.is(word))) {
            let word = pieces.pop()?;
            pieces.push(as_keyword(&word, self.style.keywords));
        }
        self.at = end;
        tree(pieces)
    }

    // ------------------------------------------------------------------------
    // Lines
    // ------------------------------------------------------------------------

    /// Starts a line. One empty line between two steps stays.
    fn line(&mut self, at: usize) {
        if self.piece(0).is_some_and(|piece| piece.after_blank) && !self.is_first {
            self.out.newline(0);
        }
        self.close_line(at);
    }

    /// Starts a line for a word that belongs to the block above it.
    fn close_line(&mut self, at: usize) {
        if !self.out.is_empty() {
            self.out.newline(at);
        }
        self.out.indent = at;
        self.is_first = false;
    }

    /// A comment at the end of the line stays there.
    fn finish_line(&mut self) {
        while self.piece(0).is_some_and(|piece| piece.is_comment() && !piece.starts_line) {
            self.copy();
        }
    }

    fn comments(&mut self, at: usize) {
        while self.piece(0).is_some_and(Piece::is_comment) {
            self.line(at);
            self.copy();
        }
    }

    /// Starts to write what is inside of a block.
    fn open(&mut self) {
        self.finish_line();
        self.is_first = true;
    }

    fn steps(&mut self, at: usize, ends: &[&str]) -> Option<()> {
        self.open();
        loop {
            self.comments(at);
            // `EXCEPTION` and `WHEN` could be the name of a variable.
            let is_end = self.is(0, ends) && (!self.is(0, &["EXCEPTION"]) || self.is(1, &["WHEN"]));
            if self.piece(0).is_none() || is_end {
                return Some(());
            }
            self.line(at);
            self.step(at)?;
            self.finish_line();
        }
    }

    // ------------------------------------------------------------------------
    // Blocks
    // ------------------------------------------------------------------------

    fn step(&mut self, at: usize) -> Option<()> {
        if self.dialect == Dialect::TSql {
            return self.step_of_tsql(at);
        }
        let is_postgres = self.dialect.is_postgres_like();
        if self.is(0, &["<<"]) && self.is(2, &[">>"]) {
            (0..3).for_each(|_| self.copy());
            self.finish_line();
            self.close_line(at);
            return self.step(at);
        }
        if self.is(1, &[":"]) && self.is(2, &["BEGIN", "LOOP", "WHILE", "REPEAT", "FOR"]) {
            (0..2).for_each(|_| self.copy());
            return self.step(at);
        }
        let inside = at + self.style.indent;
        let word = self.piece(0)?.text.to_ascii_uppercase();
        match word.as_str() {
            _ if self.is(1, &[":=", "=", ".", "["]) => self.statement(at),
            "IF" => {
                self.condition(at, &["THEN"])?;
                self.steps(inside, &["ELSIF", "ELSEIF", "ELSE", "END"])?;
                while self.is(0, &["ELSIF", "ELSEIF"]) {
                    self.close_line(at);
                    self.condition(at, &["THEN"])?;
                    self.steps(inside, &["ELSIF", "ELSEIF", "ELSE", "END"])?;
                }
                self.otherwise(at)?;
                self.end(at, "IF")
            }
            "CASE" => {
                self.word("CASE")?;
                let end = self.find(self.at, &["WHEN"])?;
                if end > self.at {
                    let mut value = self.pieces[self.at..end].to_vec();
                    dress(&mut value, Manner::Query, &self.names, self.dialect, &self.style);
                    self.out.expression(&tree(value)?);
                    self.at = end;
                }
                self.open();
                while self.is(0, &["WHEN"]) {
                    self.close_line(inside);
                    self.condition(inside, &["THEN"])?;
                    self.steps(inside + self.style.indent, &["WHEN", "ELSE", "END"])?;
                }
                self.otherwise(inside)?;
                self.end(at, "CASE")
            }
            "LOOP" => {
                self.word("LOOP")?;
                self.steps(inside, &["END"])?;
                self.end(at, "LOOP")
            }
            "WHILE" | "FOR" | "FOREACH" => {
                self.condition(at, &["LOOP", "DO"])?;
                self.steps(inside, &["END"])?;
                self.end(at, if is_postgres { "LOOP" } else { &word })
            }
            "REPEAT" => {
                self.word("REPEAT")?;
                self.steps(inside, &["UNTIL"])?;
                self.close_line(at);
                let end = self.find(self.at, &["END"])?;
                let until = self.nodes(end, None)?;
                self.out.condition(&until, at);
                self.end(at, "REPEAT")
            }
            "DECLARE" if is_postgres => {
                self.word("DECLARE")?;
                self.open();
                loop {
                    self.comments(inside);
                    if self.is(0, &["BEGIN", "DECLARE"]) {
                        break;
                    }
                    self.line(inside);
                    self.statement(inside)?;
                    self.finish_line();
                }
                self.close_line(at);
                self.step(at)
            }
            "DECLARE" if self.is(2, &["HANDLER"]) => self.handler(at),
            "BEGIN" => {
                self.word("BEGIN")?;
                if self.is(0, &["NOT"]) {
                    self.word("NOT")?;
                    self.word("ATOMIC")?;
                }
                self.steps(inside, &["EXCEPTION", "END"])?;
                if self.is(0, &["EXCEPTION"]) {
                    self.close_line(at);
                    self.word("EXCEPTION")?;
                    self.open();
                    while self.is(0, &["WHEN"]) {
                        self.close_line(inside);
                        self.condition(inside, &["THEN"])?;
                        self.steps(inside + self.style.indent, &["WHEN", "END"])?;
                    }
                }
                self.end(at, "")
            }
            _ => self.statement(at),
        }
    }

    fn otherwise(&mut self, at: usize) -> Option<()> {
        if self.is(0, &["ELSE"]) {
            self.close_line(at);
            self.word("ELSE")?;
            self.steps(at + self.style.indent, &["END"])?;
        }
        Some(())
    }

    /// `END IF;`, or `END LOOP totals;` with the label of the loop.
    fn end(&mut self, at: usize, kind: &str) -> Option<()> {
        self.close_line(at);
        self.word("END")?;
        if !kind.is_empty() {
            self.word(kind)?;
        }
        let is_last = |piece: Option<&Piece>| piece.is_none_or(|piece| piece.is(";"));
        if !is_last(self.piece(0)) && is_last(self.piece(1)) {
            self.copy();
        }
        if self.is(0, &[";"]) {
            self.copy();
            return Some(());
        }
        // Without a `;`, only comments can follow.
        self.pieces[self.at..].iter().all(Piece::is_comment).then_some(())
    }

    /// From a word such as `IF` up to one such as `THEN`.
    fn condition(&mut self, at: usize, ends: &[&str]) -> Option<()> {
        let end = self.find(self.at + 1, ends)?;
        let nodes = self.nodes(end + 1, ends.iter().copied().find(|word| self.pieces[end].is(word)))?;
        self.out.condition(&nodes, at);
        Some(())
    }

    /// What MySQL does after an error.
    fn handler(&mut self, at: usize) -> Option<()> {
        // `DECLARE EXIT HANDLER FOR NOT FOUND, SQLSTATE '23000' …`
        let mut body = 4;
        loop {
            body += match () {
                () if self.is(body, &["SQLSTATE"]) && self.is(body + 1, &["VALUE"]) => 3,
                () if self.is(body, &["SQLSTATE", "NOT"]) => 2,
                () => 1,
            };
            if !self.is(body, &[","]) {
                break;
            }
            body += 1;
        }
        if !self.is(body, &["BEGIN"]) {
            return self.statement(at);
        }
        let head = self.nodes(self.at + body, None)?;
        self.out.expression(&head);
        self.close_line(at);
        self.step(at)
    }

    /// A step without others inside, up to its `;`.
    fn statement(&mut self, at: usize) -> Option<()> {
        let mut depth = 0_i32;
        let end = self.pieces[self.at..].iter().position(|piece| {
            depth += i32::from(piece.is("(")) - i32::from(piece.is(")"));
            depth == 0 && piece.is(";")
        });
        let end = match end {
            Some(length) => self.at + length,
            None if self.is_single => self.pieces.len(),
            None => return None,
        };
        self.write(at, end)?;
        if self.is(0, &[";"]) {
            self.copy();
        }
        Some(())
    }

    fn write(&mut self, at: usize, end: usize) -> Option<()> {
        if end == self.at {
            return None;
        }
        let pieces = self.pieces[self.at..end].to_vec();
        lay_out(&mut self.out, pieces, at, Some(&self.names), self.dialect, self.style)?;
        self.at = end;
        Some(())
    }

    // ------------------------------------------------------------------------
    // SQL Server
    // ------------------------------------------------------------------------

    fn step_of_tsql(&mut self, at: usize) -> Option<()> {
        // `;WITH` is usual here, because a `WITH` needs an end before it.
        if self.is(0, &[";"]) {
            self.copy();
            return match self.piece(0).is_some_and(|piece| !piece.starts_line && !piece.is_comment()) {
                true => self.step_of_tsql(at),
                false => Some(()),
            };
        }
        if self.is(1, &[":"]) {
            (0..2).for_each(|_| self.copy());
            return Some(());
        }
        let starts_block = self.is(0, &["BEGIN"]) && !self.is(1, &TRANSACTIONS);
        if starts_block {
            self.word("BEGIN")?;
            let part = ["TRY", "CATCH"].into_iter().find(|part| self.is(0, &[part]));
            if let Some(part) = part {
                self.word(part)?;
            }
            self.steps(at + self.style.indent, &["END"])?;
            self.close_line(at);
            self.word("END")?;
            if let Some(part) = part {
                self.word(part)?;
            }
            if self.is(0, &[";"]) {
                self.copy();
            }
            return Some(());
        }
        if !self.is(0, &["IF", "WHILE"]) {
            let end = self.end_in_tsql(self.at);
            self.write(at, end)?;
            if self.is(0, &[";"]) {
                self.copy();
            }
            return Some(());
        }
        let has_else = self.is(0, &["IF"]);
        let end = self.end_in_tsql(self.at);
        let nodes = self.nodes(end, None)?;
        self.out.condition(&nodes, at);
        self.inner_step(at)?;
        // The comments in front of `ELSE` belong to it.
        let comments = self.pieces[self.at..].iter().take_while(|piece| piece.is_comment()).count();
        if has_else && self.is(comments, &["ELSE"]) {
            self.finish_line();
            self.comments(at);
            self.close_line(at);
            self.word("ELSE")?;
            return match self.is(0, &["IF"]) {
                true => self.step_of_tsql(at),
                false => self.inner_step(at),
            };
        }
        Some(())
    }

    /// The one statement that a condition is for.
    fn inner_step(&mut self, at: usize) -> Option<()> {
        self.open();
        let comments = self.pieces[self.at..].iter().take_while(|piece| piece.is_comment()).count();
        let is_block = self.is(comments, &["BEGIN"]) && !self.is(comments + 1, &TRANSACTIONS);
        let at = if is_block { at } else { at + self.style.indent };
        self.comments(at);
        if self.is(0, &["END", "ELSE"]) || self.piece(0).is_none() {
            return None;
        }
        self.close_line(at);
        self.step_of_tsql(at)
    }

    /// Where the statement or the condition from `start` on ends. Nobody has to write a `;` there. A wrong guess only
    /// breaks a line at an odd place.
    fn end_in_tsql(&self, start: usize) -> usize {
        let is = |index: usize, words: &[&str]| self.pieces.get(index).is_some_and(|piece| piece.is_any(words));
        // The words that still belong to the statement when they come for the first time.
        let awaited = |index: usize| -> &[&str] {
            match () {
                () if is(index, &["INSERT"]) => &["SELECT", "EXEC", "EXECUTE", "WITH"],
                () if is(index, &["WITH"]) => &["SELECT", "INSERT", "UPDATE", "DELETE", "MERGE"],
                () if is(index, &["UPDATE"]) => &["SET"],
                () if is(index, &["ALTER"]) => &["ALTER", "DROP", "SET"],
                () if is(index, &["RETURN"]) => &["SELECT", "WITH"],
                () => &[],
            }
        };
        let is_merge = is(start, &["MERGE"]);
        let mut awaits = awaited(start);
        let (mut depth, mut cases) = (0_usize, 0_usize);
        let mut before = start;
        let mut end = self.pieces.len();
        for index in start + 1..self.pieces.len() {
            let piece = &self.pieces[index];
            if piece.is_comment() {
                continue;
            }
            let is_top = depth == 0 && cases == 0;
            let is_label = piece.starts_line && piece.is_word() && is(index + 1, &[":"]);
            if is_top && (is_label || is(index, &[";", "END", "ELSE"])) {
                end = index;
                break;
            }
            let starts = is_top && !is_merge && self.starts_in_tsql(index, before);
            // `SET NOCOUNT ON SELECT 1`
            let is_switched = is(start, &["SET"]) && is(before, &["ON", "OFF"]);
            if starts && piece.is_any(awaits) {
                awaits = awaited(index);
            } else if starts && (is_switched || !is(before, tsql::GOES_ON)) {
                end = index;
                break;
            } else if is_top && piece.is_any(&["VALUES", "ADD"]) {
                awaits = &[];
            } else if is_top && piece.is("WITH") && self.names_query(index) {
                awaits = awaited(index);
            }
            match () {
                () if piece.is("(") => depth += 1,
                () if piece.is(")") => depth = depth.saturating_sub(1),
                () if piece.is("CASE") => cases += 1,
                () if piece.is("END") => cases = cases.saturating_sub(1),
                () => {}
            }
            before = index;
        }
        // The comments in between belong to what follows, or to the end of the line.
        while end > start + 1 && self.pieces[end - 1].is_comment() && !is(end, &[";"]) {
            end -= 1;
        }
        end
    }

    /// Whether a statement can start with this piece.
    fn starts_in_tsql(&self, index: usize, before: usize) -> bool {
        const STARTS: &[&str] = &[
            "ALTER",
            "BACKUP",
            "BEGIN",
            "BREAK",
            "CLOSE",
            "COMMIT",
            "CONTINUE",
            "CREATE",
            "DBCC",
            "DEALLOCATE",
            "DECLARE",
            "DELETE",
            "DENY",
            "DROP",
            "EXEC",
            "EXECUTE",
            "FETCH",
            "GOTO",
            "GRANT",
            "IF",
            "INSERT",
            "KILL",
            "MERGE",
            "OPEN",
            "PRINT",
            "RAISERROR",
            "RESTORE",
            "RETURN",
            "REVOKE",
            "ROLLBACK",
            "SAVE",
            "SELECT",
            "SET",
            "THROW",
            "TRUNCATE",
            "UPDATE",
            "USE",
            "WAITFOR",
            "WHILE",
        ];
        let piece = &self.pieces[index];
        let is = |index: usize, words: &[&str]| self.pieces.get(index).is_some_and(|piece| piece.is_any(words));
        // An operator, a dot or a comma still needs something behind it.
        let is_open = self.pieces[before].kind == crate::TokenKind::Operator || is(before, &[",", "."]);
        if !piece.is_word() || is_open || is(index + 1, &["."]) {
            return false;
        }
        match () {
            () if piece.is("WITH") => self.names_query(index),
            // `IF UPDATE(total)` in a trigger
            () if piece.is("UPDATE") => !is(index + 1, &["("]),
            // `DROP TABLE IF EXISTS orders`
            () if piece.is("IF") => !is(index + 1, &["EXISTS"]) || is(index + 2, &["("]),
            () if piece.is("FETCH") => !is(before, &["ROW", "ROWS"]),
            () => piece.is_any(STARTS),
        }
    }

    /// `WITH totals (a, b) AS (`
    fn names_query(&self, with: usize) -> bool {
        let is = |index: usize, word: &str| self.pieces.get(index).is_some_and(|piece| piece.is(word));
        let columns = self.pieces[with..].iter().position(|piece| piece.is(")")).map_or(0, |end| with + end + 1);
        let after = if is(with + 2, "(") { columns } else { with + 2 };
        is(after, "AS") && is(after + 1, "(")
    }
}

/// Whether a batch starts with something that only SQL Server runs outside of a routine.
pub(super) fn starts_steps(pieces: &[Piece]) -> bool {
    let mut words = pieces.iter().filter(|piece| !piece.is_comment());
    let first = words.next();
    first.is_some_and(|first| first.is_any(&["DECLARE", "EXEC", "EXECUTE", "IF", "PRINT", "SET", "WHILE"]))
        || first.is_some_and(|first| first.is("BEGIN")) && !words.next().is_some_and(|word| word.is_any(&TRANSACTIONS))
}

const TRANSACTIONS: [&str; 5] = ["TRAN", "TRANSACTION", "DISTRIBUTED", "DIALOG", "CONVERSATION"];

/// Words that are keywords for the lexer, but variables here.
fn names(pieces: &[Piece]) -> Vec<String> {
    const STEPS: &[&str] = &[
        "COMMIT",
        "EXECUTE",
        "LOCK",
        "MERGE",
        "REFRESH",
        "REPLACE",
        "ROLLBACK",
        "SAVEPOINT",
        "SHOW",
        "TRUNCATE",
        "USE",
    ];
    let is = |index: usize, words: &[&str]| pieces.get(index).is_some_and(|piece| piece.is_any(words));
    let is_name = |index: &usize| {
        let piece = &pieces[*index];
        let before = |words: &[&str]| index.checked_sub(1).is_some_and(|before| is(before, words));
        let has_type = pieces.get(index + 1).is_some_and(|next| next.kind == crate::TokenKind::Ident);
        piece.kind == crate::TokenKind::Keyword
            && !is_reserved(piece)
            && (before(&["."])
                || is(index + 1, &[".", ":="])
                || before(&["FOR"]) && is(index + 1, &["IN"])
                || before(&["DECLARE", ";", ",", "("]) && has_type && !piece.is_any(STEPS))
    };
    let names = (0..pieces.len()).filter(is_name).map(|index| pieces[index].text.clone());
    names.collect()
}

/// These come before a query that is a part of the step.
const BEFORE_QUERY: &[&str] = &["FOR", "IN", "IS", "QUERY", "RETURN"];

/// Where a query starts in `RETURN QUERY SELECT …` or `FOR line IN SELECT … LOOP`.
fn query_inside(nodes: &[Node]) -> Option<usize> {
    const QUERIES: &[&str] = &["SELECT", "WITH", "VALUES", "INSERT", "UPDATE", "DELETE"];
    (1..nodes.len()).find(|index| nodes[*index].is_any(QUERIES) && nodes[index - 1].is_any(BEFORE_QUERY))
}

impl Writer {
    /// From `IF` to `THEN`, or the head of a loop.
    fn condition(&mut self, nodes: &[Node], at: usize) {
        self.indent = at;
        if self.fits(nodes) {
            return self.inline(nodes);
        }
        let inside = at + self.style.indent;
        if let Some(query) = query_inside(nodes) {
            let end = nodes.len() - 1;
            self.inline(&nodes[..query]);
            self.newline(inside);
            self.query(&nodes[query..end], inside);
            self.newline(at);
            self.indent = at;
            return self.inline(&nodes[end..]);
        }
        self.indent = inside;
        self.lines(&split_conditions(nodes, self.style.operators_last), inside);
    }

    /// Something that is no statement outside of a routine, such as `RAISE` or `x := 1`.
    pub fn step(&mut self, nodes: &[Node], at: usize) {
        self.indent = at;
        if self.fits(nodes) {
            return self.inline(nodes);
        }
        let inside = at + self.style.indent;
        if let Some(query) = query_inside(nodes) {
            self.inline(&nodes[..query]);
            self.newline(inside);
            return self.query(&nodes[query..], inside);
        }
        let mut rest = nodes;
        // `EXEC @result = shop.close_day @day = '2026-01-01', @force = 1`
        if nodes[0].is_any(&["EXEC", "EXECUTE"]) {
            let is = |index: usize, word: &str| nodes.get(index).is_some_and(|node| node.is(word));
            let mut name = if is(2, "=") { 4 } else { 2 };
            while is(name, ".") {
                name += 2;
            }
            if matches!(nodes.get(name), Some(Node::Leaf(piece)) if !piece.is(",")) {
                self.inline(&nodes[..name]);
                self.newline(inside);
                rest = &nodes[name..];
            }
        }
        let items = split_commas(rest, self.style.commas_first);
        if let [item] = &items[..] {
            return self.expression(item);
        }
        self.items(&items, inside, &[]);
    }
}
