//! Reads the tokens, and decides about the case of the words.

use crate::{Dialect, TYPES, TokenKind, functions, tokenize};

use super::{Letters, Style};

#[derive(Clone)]
pub(super) struct Piece {
    pub kind: TokenKind,
    pub text: String,
    /// There is no blank before it in the input.
    pub glued: bool,
    /// Nothing is before it on its line.
    pub starts_line: bool,
}

impl Piece {
    pub fn is(&self, word: &str) -> bool {
        self.kind != TokenKind::QuotedIdent && self.text.eq_ignore_ascii_case(word)
    }

    pub fn is_any(&self, words: &[&str]) -> bool {
        words.iter().any(|word| self.is(word))
    }

    pub fn is_line_comment(&self) -> bool {
        self.kind == TokenKind::Comment && !self.text.starts_with("/*")
    }

    fn write(&mut self, letters: Letters) {
        match letters {
            Letters::Upper => self.text.make_ascii_uppercase(),
            Letters::Lower => self.text.make_ascii_lowercase(),
            Letters::AsWritten => {}
        }
    }
}

/// The tokens without blank space. The lexer has an operator token per character, which
/// are joined here: `<` and `=` become `<=`.
pub(super) fn pieces(sql: &str, dialect: Dialect, style: &Style) -> Vec<Piece> {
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
    match style.commas_first {
        true => move_commas_down(&mut pieces),
        false => move_commas_up(&mut pieces),
    }
    set_keyword_case(&mut pieces, style.keywords);
    set_function_case(&mut pieces, dialect, style.functions);
    set_type_case(&mut pieces, style.types);
    pieces
}

/// These have a space on both sides. Others, such as `->`, stay as they were written.
pub(super) const SPACED_OPERATORS: [&str; 17] =
    ["=", "<", ">", "<=", ">=", "<>", "!=", "==", "<=>", ":=", "+", "-", "*", "/", "%", "||", "&&"];

/// Some comments are orders to the server, and their place matters.
pub(super) fn is_movable(comment: &str) -> bool {
    !["/*!", "/*+", "/*M!"].iter().any(|start| comment.starts_with(start))
}

fn is_movable_comment(piece: &Piece) -> bool {
    piece.kind == TokenKind::Comment && is_movable(&piece.text)
}

/// `a -- about a`, `, b` becomes `a, -- about a`, `b`.
fn move_commas_up(pieces: &mut [Piece]) {
    for index in 0..pieces.len() {
        if pieces[index].is(",") && pieces[index].starts_line {
            let comments = pieces[..index].iter().rev().take_while(|piece| is_movable_comment(piece)).count();
            pieces[index].starts_line = comments == 0;
            pieces[index - comments..=index].rotate_right(1);
        }
    }
}

/// `a, -- about a`, `b` becomes `a -- about a`, `, b`.
fn move_commas_down(pieces: &mut [Piece]) {
    for index in (0..pieces.len()).rev() {
        if !pieces[index].is(",") {
            continue;
        }
        let comments = pieces[index + 1..].iter().take_while(|piece| is_movable_comment(piece)).count();
        // Any other comment can belong to the next item.
        let ends_line = pieces.get(index + 1).is_some_and(|next| next.is_line_comment() || next.starts_line);
        if ends_line && comments > 0 && pieces.get(index + 1 + comments).is_some_and(|next| next.starts_line) {
            pieces[index].starts_line = true;
            pieces[index..=index + comments].rotate_left(1);
        }
    }
}

/// They belong to statements without a layout, such as `SHOW`. In the others they are names.
const OFTEN_NAMES: [&str; 24] = [
    "ATTACH",
    "BEGIN",
    "CALL",
    "COMMENT",
    "DATABASE",
    "DELIMITER",
    "DETACH",
    "EVENT",
    "EXTENSION",
    "FUNCTION",
    "LOOP",
    "PRAGMA",
    "PROCEDURE",
    "REFRESH",
    "RENAME",
    "RETURN",
    "RETURNS",
    "SAVEPOINT",
    "SCHEMA",
    "SEQUENCE",
    "SHOW",
    "TRANSACTION",
    "TRIGGER",
    "TRUNCATE",
];

/// Whether a keyword stands where the name of something has to be, and whether that is for sure.
fn is_name(pieces: &[Piece], index: usize) -> (bool, bool) {
    let (piece, after) = (&pieces[index], &pieces[index + 1..]);
    let previous = pieces[..index].iter().rev().find(|p| p.kind != TokenKind::Comment);
    let follows = |words: &[&str]| previous.is_some_and(|p| p.is_any(words));
    let is_next = |at: usize, words: &[&str]| after.get(at).is_some_and(|p| p.is_any(words));
    let after_columns = match is_next(0, &["("]) {
        true => closing(pieces, index + 1).map_or(after.len(), |close| close - index),
        false => 0,
    };
    let is_cte = follows(&["WITH", "RECURSIVE", ","])
        && is_next(after_columns, &["AS"])
        && is_next(after_columns + 1, &["(", "NOT", "MATERIALIZED"]);
    let after_as = ["SELECT", "WITH", "VALUES", "TABLE", "EXECUTE", "NOT", "MATERIALIZED", "INTERVAL"];
    let is_certain = follows(&["."]) || is_next(0, &["."]) || is_cte || follows(&["AS"]) && !piece.is_any(&after_as);
    let creates = ["CREATE", "REPLACE", "TEMP", "TEMPORARY", "MATERIALIZED", "RECURSIVE"];
    // No clause starts there.
    let is_value = follows(&["SELECT", "DISTINCT", "BY", "WHERE", "HAVING", "AND", "OR", "NOT", "SET", ",", "("])
        || previous.is_some_and(|p| p.kind == TokenKind::Operator && !p.is("]"));
    let is_name = is_certain
        || follows(&["FROM", "JOIN", "INTO", "TABLE"]) && !piece.is_any(&["SELECT", "LATERAL", "IF"])
        || piece.is("KEY") && !follows(&["PRIMARY", "FOREIGN", "UNIQUE", "DUPLICATE", "NO"])
        || piece.is_any(&["TEMP", "TEMPORARY", "VIEW"]) && !follows(&creates)
        || piece.is("OFFSET") && is_value
        || piece.is_any(&OFTEN_NAMES);
    (is_name, is_certain)
}

/// Leaves a keyword alone where it could be the name of something. On some servers the case
/// of a table name or an alias matters.
fn set_keyword_case(pieces: &mut [Piece], keywords: Letters) {
    let found: Vec<_> = (0..pieces.len())
        .map(|index| if pieces[index].kind == TokenKind::Keyword { is_name(pieces, index) } else { (false, false) })
        .collect();
    // `orders full` could be a part of a join, but not if there is a `full.id`.
    let certain = found.iter().zip(&*pieces).filter(|((_, is_certain), _)| *is_certain);
    let names: Vec<String> = certain.map(|(_, piece)| piece.text.clone()).collect();
    for index in 0..pieces.len() {
        let (before, rest) = pieces.split_at_mut(index);
        let piece = &mut rest[0];
        let previous = before.iter().rev().find(|p| p.kind != TokenKind::Comment);
        let follows = |words: &[&str]| previous.is_some_and(|p| p.is_any(words));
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
            piece.write(keywords);
        } else if piece.kind == TokenKind::Keyword {
            match found[index].0 {
                true => piece.kind = TokenKind::Ident,
                false if names.iter().any(|name| piece.is(name)) => {}
                false => piece.write(keywords),
            }
        }
    }
}

/// The end of the parenthesis that opens at `open`.
fn closing(pieces: &[Piece], open: usize) -> Option<usize> {
    let mut depth = 0;
    (open..pieces.len()).find(|&index| {
        depth += i32::from(pieces[index].is("(")) - i32::from(pieces[index].is(")"));
        depth == 0
    })
}

/// Only the names of the functions that come with the database, as others can have the name of a
/// table: `INSERT INTO log(a)`.
fn set_function_case(pieces: &mut [Piece], dialect: Dialect, letters: Letters) {
    let names = [
        "INSERT",
        "IGNORE",
        "REPLACE",
        "INTO",
        "TABLE",
        "EXISTS",
        "REFERENCES",
        "UPDATE",
        "WITH",
        "RECURSIVE",
        "INDEX",
        "KEY",
        "AS",
        "VIEW",
        ".",
    ];
    for index in 0..pieces.len() {
        let is_call = matches!(pieces[index].kind, TokenKind::Ident | TokenKind::Keyword)
            && pieces.get(index + 1).is_some_and(|next| next.is("(") && next.glued)
            && !index.checked_sub(1).is_some_and(|before| pieces[before].is_any(&names));
        if !is_call || !functions(dialect).any(|function| pieces[index].is(function.name)) {
            continue;
        }
        // `WITH a AS (…), count(b) AS (…)`
        let after = closing(pieces, index + 1).map_or(&[][..], |close| &pieces[close + 1..]);
        if !matches!(after, [word, open, ..] if word.is("AS") && open.is("(")) {
            pieces[index].write(letters);
        }
    }
}

/// Types that are no column names as often as those in [`TYPES`], and words that are part of one.
const TYPE_WORDS: &[&str] = &[
    "bigserial",
    "bool",
    "bpchar",
    "character",
    "cidr",
    "citext",
    "enum",
    "float4",
    "float8",
    "inet",
    "int2",
    "int4",
    "int8",
    "interval",
    "longblob",
    "longtext",
    "macaddr",
    "mediumblob",
    "mediumint",
    "mediumtext",
    "money",
    "nchar",
    "nvarchar",
    "precision",
    "signed",
    "smallserial",
    "tinyblob",
    "tinytext",
    "unsigned",
    "varbinary",
    "varying",
    "xml",
    "year",
    "zone",
];

/// Writes the types where only a type can stand. Elsewhere `date` can be a column.
fn set_type_case(pieces: &mut [Piece], letters: Letters) {
    if letters == Letters::AsWritten {
        return;
    }
    let is_type = |piece: &Piece| {
        piece.kind != TokenKind::QuotedIdent && TYPES.iter().chain(TYPE_WORDS).any(|name| piece.is(name))
    };
    let is_new_table = pieces.first().is_some_and(|first| first.is("CREATE"))
        && pieces.iter().take_while(|piece| !piece.is("(")).any(|piece| piece.is("TABLE"));
    // What is in each open parenthesis: the place of the piece in its item, and what types it has.
    let mut open: Vec<(usize, bool)> = Vec::new();
    let mut seen_columns = false;
    let mut index = 0;
    while index < pieces.len() {
        let before = index.checked_sub(1).map(|before| &pieces[before]);
        let follows = |word: &str| before.is_some_and(|before| before.is(word));
        let (place, is_cast) = open.last().copied().unwrap_or((0, false));
        let is_column = is_new_table && open.len() == 1 && place == 1;
        let is_literal = pieces.get(index + 1).is_some_and(|next| next.kind == TokenKind::String);
        let has_type = follows("::") || is_cast && follows("AS") || is_column || is_literal && !follows(".");
        if has_type && is_type(&pieces[index]) {
            let mut end = index;
            while let Some(piece) = pieces.get_mut(end) {
                if is_type(piece) {
                    piece.write(letters);
                } else if piece.is("(") {
                    // `timestamp(3) with time zone`
                    match closing(pieces, end) {
                        Some(close) => end = close,
                        None => break,
                    }
                } else if !piece.is_any(&["WITH", "WITHOUT"]) {
                    break;
                }
                end += 1;
            }
            if let Some((place, _)) = open.last_mut() {
                *place += end - index;
            }
            index = end;
            continue;
        }
        let piece = &pieces[index];
        if piece.is("(") {
            let is_cast = before.is_some_and(|before| before.is_any(&["CAST", "TRY_CAST"]));
            // Only the first parenthesis has the columns. Later ones are options.
            let place = if open.is_empty() && seen_columns { usize::MAX / 2 } else { 0 };
            seen_columns |= open.is_empty();
            open.push((place, is_cast));
        } else if piece.is(")") {
            open.pop();
            if let Some((place, _)) = open.last_mut() {
                *place += 1;
            }
        } else if let Some((place, _)) = open.last_mut() {
            *place = if piece.is(",") { 0 } else { *place + usize::from(piece.kind != TokenKind::Comment) };
        }
        index += 1;
    }
}
