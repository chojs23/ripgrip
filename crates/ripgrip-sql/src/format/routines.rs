//! The head of a function, a procedure or a trigger, and how its body starts. What the body does is in
//! [`super::steps`].

use crate::{Dialect, TokenKind, tokenize};

use super::{
    Style,
    clauses::{Node, split_commas, tree},
    definitions::{FUNCTION, Head, as_keyword, split_at_words},
    format, has_split_string,
    pieces::{Manner, Piece, dress, pieces},
    same_tokens,
    steps::Steps,
    writer::Writer,
};

// ----------------------------------------------------------------------------
// PostgreSQL
// ----------------------------------------------------------------------------

/// Whether a function has its body in quotes, or is a block that runs at once.
pub(super) fn is_quoted(pieces: &[Piece]) -> bool {
    let words: Vec<&Piece> = pieces.iter().filter(|piece| !piece.is_comment()).collect();
    let is = |index: usize, list: &[&str]| words.get(index).is_some_and(|piece| piece.is_any(list));
    let kind = if is(1, &["OR"]) { 3 } else { 1 };
    let is_body = |pair: &[&Piece]| pair[0].is("AS") && pair[1].kind == TokenKind::String;
    is(0, &["DO"]) || is(0, &["CREATE"]) && is(kind, &["FUNCTION", "PROCEDURE"]) && words.windows(2).any(is_body)
}

/// The statement with a new layout in its body, which is a string in PostgreSQL. `None` if it stays.
pub(super) fn with_body(sql: &str, dialect: Dialect, style: Style) -> Option<String> {
    // Most statements are something else, and one with a lot of data takes long to read.
    let starts_with = |word: &str| sql.get(..word.len()).is_some_and(|start| start.eq_ignore_ascii_case(word));
    if !dialect.is_postgres_like() || !(starts_with("CREATE") || starts_with("DO")) {
        return None;
    }
    let tokens = tokenize(sql, dialect);
    let words: Vec<_> = tokens.iter().filter(|token| !token.is_trivia()).collect();
    let is = |index: usize, words_here: &[&str]| {
        let word = words.get(index).map(|token| &sql[token.range()]);
        word.is_some_and(|word| words_here.iter().any(|other| other.eq_ignore_ascii_case(word)))
    };
    let is_block = is(0, &["DO"]);
    let kind = if is(1, &["OR"]) { 3 } else { 1 };
    if !is_block && !(is(0, &["CREATE"]) && is(kind, &["FUNCTION", "PROCEDURE"])) {
        return None;
    }
    let language = (1..words.len()).rfind(|index| is(*index, &["LANGUAGE"])).and_then(|index| words.get(index + 1));
    let language = language.map(|token| sql[token.range()].trim_matches(['\'', '"']).to_lowercase());
    let is_plain_sql = match language.as_deref() {
        Some("sql") => true,
        Some("plpgsql") => false,
        None if is_block => false,
        _ => return None,
    };
    let is_body = |index: &usize| {
        let before = index.checked_sub(1);
        words[*index].kind == TokenKind::String
            && if is_block {
                !before.is_some_and(|at| is(at, &["LANGUAGE"]))
            } else {
                before.is_some_and(|at| is(at, &["AS"]))
            }
    };
    let place = (0..words.len()).find(is_body)?;
    // PostgreSQL joins two strings on two lines, so this would only be a part of the body.
    if words.get(place + 1).is_some_and(|next| next.kind == TokenKind::String) {
        return None;
    }
    let body = words[place];
    let literal = &sql[body.range()];
    // In other quotes, some signs are written twice. Only a body without them can be read here.
    let quote = match literal.strip_prefix('$') {
        Some(rest) => &literal[..rest.find('$')? + 2],
        None => "'",
    };
    let inside = literal.strip_prefix(quote)?.strip_suffix(quote)?;
    if quote == "'" && inside.contains(['\'', '\\']) {
        return None;
    }
    let new = match is_plain_sql {
        true => {
            let edit = format(inside, 0..0, dialect, style)?;
            format!("{}{}{}", &inside[..edit.range.start], edit.text, &inside[edit.range.end..])
        }
        false => steps_of(inside, dialect, style)?,
    };
    let new = new.trim();
    // A function that is short stays short.
    let is_short = is_plain_sql && !inside.contains('\n') && !new.contains('\n') && !new.contains("--");
    let blank = if is_short { " " } else { "\n" };
    Some(format!("{}{quote}{blank}{new}{blank}{quote}{}", &sql[..body.start], &sql[body.end..]))
}

fn steps_of(body: &str, dialect: Dialect, style: Style) -> Option<String> {
    let pieces = pieces(body, dialect);
    // Outside of the body, the comment is found for the statement as a whole.
    let is_kept = pieces.iter().any(|piece| piece.is_comment() && piece.text.contains("@formatter:off"));
    if is_kept || has_split_string(&pieces) {
        return None;
    }
    let new = Steps::new(pieces, 0, Writer::new(style), dialect, style).block()?.finish();
    same_tokens(body, &new, dialect).then_some(new)
}

// ----------------------------------------------------------------------------
// The others
// ----------------------------------------------------------------------------

/// Whether this is a routine that has its steps in the open.
pub(super) fn has_steps(pieces: &[Piece], dialect: Dialect) -> bool {
    let words: Vec<&Piece> = pieces.iter().filter(|piece| !piece.is_comment()).collect();
    let is = |index: usize, list: &[&str]| words.get(index).is_some_and(|piece| piece.is_any(list));
    let Some(object) = Head::new(|index| words.get(index).copied()).map(|head| head.object) else { return false };
    match dialect {
        Dialect::Mysql => is(0, &["CREATE"]) && is(object, &["PROCEDURE", "FUNCTION", "TRIGGER", "EVENT"]),
        Dialect::Sqlite => is(0, &["CREATE"]) && is(object, &["TRIGGER"]),
        Dialect::TSql => is(0, &["CREATE", "ALTER"]) && is(object, &["PROCEDURE", "PROC", "FUNCTION", "TRIGGER"]),
        _ => false,
    }
}

/// Where the body starts.
fn body(pieces: &[Piece], dialect: Dialect) -> Option<usize> {
    let is = |index: usize, words: &[&str]| pieces.get(index).is_some_and(|piece| piece.is_any(words));
    let kinds = ["PROCEDURE", "PROC", "FUNCTION", "TRIGGER", "EVENT"];
    let kind = (1..pieces.len()).find(|index| is(*index, &kinds))?;
    let mut depth = 0_i32;
    let is_body = |index: &usize| {
        let index = *index;
        depth += i32::from(is(index, &["("])) - i32::from(is(index, &[")"]));
        if depth > 0 {
            return false;
        }
        let before = |words: &[&str]| is(index - 1, words);
        match dialect {
            // `@id AS int` is a parameter, and `WITH EXECUTE AS OWNER` an option.
            Dialect::TSql => {
                let is_as = is(index, &["AS"]);
                is_as && pieces[index - 1].kind != TokenKind::Param && !before(&["EXECUTE", "EXEC"])
                    || is(kind, &["FUNCTION"]) && is(index, &["BEGIN", "RETURN"])
            }
            Dialect::Sqlite => is(index, &["BEGIN"]),
            _ if is(kind, &["EVENT"]) => before(&["DO"]),
            _ if is(kind, &["TRIGGER"]) => {
                let is_ordered = |index: usize| is(index, &["FOLLOWS", "PRECEDES"]);
                before(&["ROW"]) && is(index - 2, &["EACH"]) && !is_ordered(index) || index > 2 && is_ordered(index - 2)
            }
            _ => {
                const STARTS: &[&str] = &[
                    "BEGIN", "CALL", "CASE", "DELETE", "IF", "INSERT", "LOOP", "REPEAT", "REPLACE", "RETURN", "SELECT",
                    "SET", "UPDATE", "WHILE", "WITH",
                ];
                is(index, STARTS) && !before(&["CHARACTER"]) || is(index + 1, &[":"])
            }
        }
    };
    (kind + 2..pieces.len()).find(is_body)
}

/// Writes a routine with its steps.
pub(super) fn routine(pieces: Vec<Piece>, dialect: Dialect, style: Style) -> Option<Writer> {
    let body = body(&pieces, dialect)?;
    let comments = pieces[..body].iter().rev().take_while(|piece| piece.is_comment()).count();
    let mut head = pieces[..body - comments].to_vec();
    dress(&mut head, Manner::Definition, &[], dialect, &style);
    let mut writer = Writer::new(style);
    writer.signature(&tree(head)?);
    let mut start = body - comments;
    if pieces[body].is("AS") {
        if pieces.get(body + 1).is_some_and(|next| next.is("EXTERNAL")) || comments > 0 {
            return None;
        }
        writer.newline(0);
        writer.piece(&as_keyword(&pieces[body], style.keywords));
        start = body + 1;
    }
    Steps::new(pieces, start, writer, dialect, style).body()
}

impl Writer {
    /// `CREATE FUNCTION` with its body in quotes, or `DO`.
    pub fn quoted_routine(&mut self, nodes: &[Node]) {
        let is_body = |index: &usize| {
            nodes[index - 1].is("AS") && matches!(&nodes[*index], Node::Leaf(piece) if piece.kind == TokenKind::String)
        };
        let Some(body) = (1..nodes.len()).find(is_body) else { return self.inline(nodes) };
        let (head, rest) = nodes.split_at(body - 1);
        if self.fits(&nodes[..body]) {
            self.inline(head);
        } else {
            self.signature(head);
            self.newline(0);
        }
        self.inline(&rest[..2]);
        self.parts(&rest[2..], FUNCTION, 0);
    }

    /// A routine up to its body: the name, the parameters and the options.
    fn signature(&mut self, nodes: &[Node]) {
        if self.fits(nodes) {
            return self.inline(nodes);
        }
        let inside = self.style.indent;
        self.indent = inside;
        let is_param = |node: &Node| matches!(node, Node::Leaf(piece) if piece.kind == TokenKind::Param);
        let group = nodes.iter().position(|node| matches!(node, Node::Group { .. }));
        let param = nodes.iter().position(is_param).filter(|param| group.is_none_or(|group| *param < group));
        let rest;
        if let Some(param) = param {
            // SQL Server needs no parentheses around the parameters of a procedure.
            let end = nodes.iter().position(|node| node.is_any(&["WITH", "FOR"])).unwrap_or(nodes.len());
            self.inline(&nodes[..param]);
            self.newline(inside);
            self.items(&split_commas(&nodes[param..end], self.style.commas_first), inside, &[]);
            rest = &nodes[end..];
        } else if let Some(group) = group {
            self.inline(&nodes[..group]);
            match self.fits(&nodes[group..=group]) {
                true => self.inline(&nodes[group..=group]),
                false => self.columns(&nodes[group], 0),
            }
            rest = &nodes[group + 1..];
        } else {
            return self.definition(nodes, 0);
        }
        if rest.is_empty() {
            return;
        }
        for part in split_at_words(rest, FUNCTION) {
            self.newline(inside);
            self.indent = inside;
            // `RETURNS TABLE (id int, total numeric)`
            let table = part.iter().position(|node| node.is("TABLE")).map(|table| table + 1);
            match table.filter(|table| matches!(part.get(*table), Some(Node::Group { .. }))) {
                Some(table) if !self.fits(part) => {
                    self.inline(&part[..table]);
                    self.columns(&part[table], inside);
                    self.inline(&part[table + 1..]);
                }
                _ => self.wrapped(part),
            }
        }
    }
}
