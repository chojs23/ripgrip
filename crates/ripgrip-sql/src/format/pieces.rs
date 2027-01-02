//! Reads the tokens, and decides about the case of the words.

use crate::{
    Dialect, TYPES, Token, TokenKind, functions,
    named::{Use, Words},
    tokenize,
};

use super::{
    Letters, Style,
    words::{is_reserved, set_definition_case},
};

#[derive(Clone)]
pub(super) struct Piece {
    pub kind: TokenKind,
    pub text: String,
    /// There is no blank before it in the input.
    pub glued: bool,
    /// Nothing is before it on its line.
    pub starts_line: bool,
    /// And there is an empty line above it.
    pub after_blank: bool,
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

    pub fn is_comment(&self) -> bool {
        self.kind == TokenKind::Comment
    }

    pub fn is_word(&self) -> bool {
        matches!(self.kind, TokenKind::Keyword | TokenKind::Ident)
    }

    pub fn write(&mut self, letters: Letters) {
        match letters {
            Letters::Upper => self.text.make_ascii_uppercase(),
            Letters::Lower => self.text.make_ascii_lowercase(),
            Letters::AsWritten => {}
        }
    }
}

/// What decides which words are keywords.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Manner {
    Query,
    /// Such as `ALTER TABLE`, see [`super::definitions`].
    Definition,
    /// What only a routine can do, such as `RAISE`.
    Step,
}

/// The tokens without blank space. The lexer has an operator token per character, which
/// are joined here: `<` and `=` become `<=`.
pub(super) fn pieces(sql: &str, dialect: Dialect) -> Vec<Piece> {
    let tokens = tokenize(sql, dialect);
    let mut pieces: Vec<Piece> = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        let text = &sql[token.range()];
        let before = index.checked_sub(1).map(|i| tokens[i]);
        let glued = before.is_some_and(|t| t.kind != TokenKind::Whitespace);
        match (token.kind, pieces.last_mut()) {
            (TokenKind::Whitespace, _) => {}
            // `1 .. n` in a loop, and the types `orders%ROWTYPE` and `orders.id%TYPE`.
            (TokenKind::Punct, Some(last)) if glued && text == "." && last.is(".") && dialect.is_postgres_like() => {
                last.text.push('.');
                last.kind = TokenKind::Operator;
            }
            (TokenKind::Ident, Some(last))
                if glued
                    && last.is("%")
                    && last.glued
                    && dialect.is_postgres_like()
                    && ["TYPE", "ROWTYPE"].iter().any(|word| word.eq_ignore_ascii_case(text)) =>
            {
                last.text.push_str(text);
            }
            // Brackets stand alone, and a sign belongs to what follows: `a=-1`.
            (TokenKind::Operator, Some(last))
                if glued
                    && last.kind == TokenKind::Operator
                    && !last.is_any(&["[", "]", "::"])
                    && !matches!(text, "[" | "]" | "::")
                    && !(matches!(text, "-" | "+")
                        && SPACED_OPERATORS.contains(&last.text.as_str())
                        && !goes_on(sql, &tokens[index + 1..])) =>
            {
                last.text.push_str(text);
            }
            _ => pieces.push(Piece {
                kind: token.kind,
                // A string without its end goes up to the end of the text, with all blanks.
                text: if token.kind == TokenKind::Comment { text.trim_end() } else { text }.to_owned(),
                glued,
                starts_line: match before {
                    Some(before) => sql[before.range()].contains('\n'),
                    None => false,
                },
                after_blank: before.is_some_and(|before| sql[before.range()].matches('\n').count() > 1),
            }),
        }
    }
    pieces
}

/// Whether the operator does not end with this sign, as in `<->`.
fn goes_on(sql: &str, rest: &[Token]) -> bool {
    rest.first().is_some_and(|next| {
        next.kind == TokenKind::Operator && !matches!(&sql[next.range()], "-" | "+" | "[" | "]" | "::")
    })
}

/// Gives a statement the letters and the commas that the user likes. `names` are words that it uses as names, such as
/// those of the variables around it.
pub(super) fn dress(pieces: &mut [Piece], manner: Manner, names: &[String], dialect: Dialect, style: &Style) {
    match style.commas_first {
        true => move_commas_down(pieces),
        false => move_commas_up(pieces),
    }
    match manner {
        Manner::Definition => set_definition_case(pieces, dialect, style.keywords),
        Manner::Query => set_keyword_case(pieces, names, style.keywords),
        Manner::Step => {
            // Many a loop has the label `outer`.
            let has_label = pieces[0].is_any(&["CONTINUE", "EXIT", "GOTO", "ITERATE", "LEAVE"]);
            let label = (1..pieces.len()).find(|index| !pieces[*index].is_comment()).filter(|_| has_label);
            let label = label.filter(|index| pieces[*index].is_word() && !pieces[*index].is("WHEN"));
            let label = label.map(|index| (index, Piece { kind: TokenKind::Ident, ..pieces[index].clone() }));
            set_keyword_case(pieces, names, style.keywords);
            if let Some((index, label)) = label {
                pieces[index] = label;
            }
            set_step_case(pieces, dialect, style.keywords);
        }
    }
    if manner != Manner::Definition {
        set_function_case(pieces, dialect, style.functions);
    }
    set_type_case(pieces, manner, style.types);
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
            // What was behind the comma follows this comment now.
            if pieces[index].is_line_comment()
                && let Some(next) = pieces.get_mut(index + 1)
            {
                next.starts_line = true;
            }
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

/// Leaves a keyword alone where it could be the name of something. On some servers the case
/// of a table name or an alias matters.
fn set_keyword_case(pieces: &mut [Piece], known: &[String], keywords: Letters) {
    let words: Vec<usize> = (0..pieces.len()).filter(|index| pieces[*index].kind != TokenKind::Comment).collect();
    let texts = Words(words.iter().map(|index| (pieces[*index].kind, pieces[*index].text.as_str())).collect());
    let uses: Vec<Use> = (0..words.len()).map(|word| texts.uses(word)).collect();
    // `orders full` could be a part of a join, but not if there is a `full.id`.
    let certain = words.iter().zip(&uses).filter(|(_, own)| **own == Use::CertainName);
    let names: Vec<String> = certain.map(|(index, _)| pieces[*index].text.clone()).collect();
    // The columns of a new table are in its first parentheses.
    let columns = match pieces.iter().position(|piece| piece.is("(")) {
        Some(open) if pieces[0].is("CREATE") && pieces[..open].iter().any(|piece| piece.is("TABLE")) => {
            open..closing(pieces, open).unwrap_or(pieces.len())
        }
        _ => 0..0,
    };
    for (word, &index) in words.iter().enumerate() {
        let previous = word.checked_sub(1).map(|before| pieces[words[before]].text.to_ascii_uppercase());
        let follows = |others: &[&str]| previous.as_deref().is_some_and(|own| others.contains(&own));
        let next = words.get(word + 1).map(|next| &pieces[*next]);
        let has_text =
            |ahead: usize| words.get(word + ahead).is_some_and(|next| pieces[*next].kind == TokenKind::String);
        let is_note = !columns.is_empty()
            && pieces[index].is("COMMENT")
            && (has_text(1) || next.is_some_and(|next| next.is("=")) && has_text(2));
        let is_column = columns.contains(&index)
            && follows(&["(", ","])
            && !is_reserved(&pieces[index])
            && next.is_some_and(Piece::is_word);
        let piece = &mut pieces[index];
        // Too common as names to be keywords for the lexer.
        let completes_keyword = match piece.text.to_ascii_uppercase().as_str() {
            "FIRST" | "LAST" => follows(&["NULLS"]),
            "MATCHED" => follows(&["WHEN", "NOT"]),
            "ALWAYS" => follows(&["GENERATED"]),
            "SKIP" | "NOWAIT" => follows(&["UPDATE", "SHARE"]),
            "LOCKED" => follows(&["SKIP"]),
            _ => false,
        };
        if completes_keyword || is_note {
            piece.write(keywords);
        } else if piece.kind == TokenKind::Keyword {
            match uses[word] {
                Use::Name | Use::CertainName => piece.kind = TokenKind::Ident,
                Use::Keyword if is_column => piece.kind = TokenKind::Ident,
                Use::Keyword if known.iter().any(|name| piece.is(name)) => piece.kind = TokenKind::Ident,
                Use::Keyword if names.iter().any(|name| piece.is(name)) => {}
                Use::Keyword => piece.write(keywords),
            }
        }
    }
}

/// Words of routines that the lexer takes for names.
fn set_step_case(pieces: &mut [Piece], dialect: Dialect, keywords: Letters) {
    const STARTS: &[&str] = &[
        "ASSERT",
        "BREAK",
        "CLOSE",
        "CONTINUE",
        "DEALLOCATE",
        "DECLARE",
        "ELSIF",
        "EXEC",
        "EXECUTE",
        "EXIT",
        "GET",
        "GOTO",
        "ITERATE",
        "LEAVE",
        "MOVE",
        "OPEN",
        "PERFORM",
        "PRINT",
        "RAISE",
        "RAISERROR",
        "RESIGNAL",
        "RETURN",
        "SAVEPOINT",
        "SIGNAL",
        "THROW",
        "UNDO",
        "WAITFOR",
    ];
    // The second word is one of the language if it follows the first one.
    const PAIRS: &[(&str, &[&str])] = &[
        ("CONTINUE", &["HANDLER"]),
        ("CURRENT", &["DIAGNOSTICS"]),
        ("EXIT", &["HANDLER"]),
        ("GET", &["CURRENT", "DIAGNOSTICS", "STACKED"]),
        ("FETCH", &["ABSOLUTE", "BACKWARD", "FIRST", "FORWARD", "LAST", "NEXT", "PRIOR", "RELATIVE"]),
        ("INTO", &["STRICT"]),
        ("RAISE", &["DEBUG", "EXCEPTION", "INFO", "LOG", "NOTICE", "SQLSTATE", "WARNING"]),
        ("RESIGNAL", &["SQLSTATE"]),
        ("RETURN", &["NEXT", "QUERY"]),
        ("SIGNAL", &["SQLSTATE"]),
        ("STACKED", &["DIAGNOSTICS"]),
        ("UNDO", &["HANDLER"]),
        ("WHEN", &["SQLSTATE"]),
    ];
    let words: Vec<usize> = (0..pieces.len()).filter(|index| !pieces[*index].is_comment()).collect();
    let is = |pieces: &[Piece], index: usize, list: &[&str]| {
        words.get(index).is_some_and(|place| pieces[*place].is_any(list))
    };
    let is_variable = is(pieces, 1, &[":=", "=", ".", "["]);
    let is_declaration = is(pieces, 0, &["DECLARE"]);
    for (index, place) in words.iter().enumerate() {
        let before = index.checked_sub(1);
        let is_start = index == 0 && !is_variable && is(pieces, 0, STARTS)
            || index < 2 && is(pieces, 0, &["START"]) && is(pieces, 1, &["TRANSACTION"])
            || index == 1 && is_declaration && is(pieces, 2, &["HANDLER"]);
        let is_second = before.is_some_and(|before| {
            let mut pairs = PAIRS.iter().filter(|(first, _)| is(pieces, before, &[first]));
            // `RETURN next;` could give back a variable, but not `RETURN NEXT total;`.
            pairs.any(|(_, second)| is(pieces, index, second))
        });
        let is_error = is_declaration && is(pieces, index, &["FOUND", "SQLEXCEPTION", "SQLWARNING", "SQLSTATE"]);
        // `FOR i IN REVERSE 10..1 LOOP`
        let is_loop = index == 3 && is(pieces, 0, &["FOR", "FOREACH"]) && is(pieces, 3, &["REVERSE", "ARRAY"]);
        // `c CURSOR FOR SELECT …`, `total CONSTANT int`, and `label ALIAS FOR $1`
        let is_kind = before.is_some()
            && is(pieces, index, &["ALIAS", "CONSTANT", "CURSOR"])
            && (is_declaration || index == 1)
            && !is(pieces, index + 1, &[":=", "=", ","]);
        // `orders.id%TYPE`
        let is_type = dialect.is_postgres_like() && is(pieces, index, &["%TYPE", "%ROWTYPE"]);
        if is_start || is_second || is_error || is_loop || is_kind || is_type {
            pieces[*place].write(keywords);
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
fn set_type_case(pieces: &mut [Piece], manner: Manner, letters: Letters) {
    if letters == Letters::AsWritten {
        return;
    }
    let is_type = |piece: &Piece| {
        piece.kind != TokenKind::QuotedIdent && TYPES.iter().chain(TYPE_WORDS).any(|name| piece.is(name))
    };
    let head = || pieces.iter().take_while(|piece| !piece.is("("));
    let is_new = pieces.first().is_some_and(|first| first.is_any(&["CREATE", "ALTER"]));
    let is_new_table = is_new && head().any(|piece| piece.is("TABLE"));
    let is_new_routine = is_new && head().any(|piece| piece.is_any(&["FUNCTION", "PROCEDURE", "PROC"]));
    let declares = manner == Manner::Step && pieces.first().is_some_and(|first| first.is("DECLARE"));
    // `total numeric := 0` in PostgreSQL
    let is_declaration = manner == Manner::Step
        && pieces.first().is_some_and(|first| {
            matches!(first.kind, TokenKind::Ident | TokenKind::QuotedIdent)
                && !first.is_any(&["PERFORM", "RAISE", "EXIT", "GET", "OPEN", "CLOSE", "ASSERT", "PRINT", "SIGNAL"])
        });
    // What is in each open parenthesis: the place of the piece in its item, and what types it has.
    let mut open: Vec<(usize, bool)> = Vec::new();
    let mut seen_columns = false;
    let mut index = 0;
    while index < pieces.len() {
        let before = index.checked_sub(1).map(|before| &pieces[before]);
        let follows = |word: &str| before.is_some_and(|before| before.is(word));
        let (place, is_cast) = open.last().copied().unwrap_or((0, false));
        let second = |words: &[&str]| index.checked_sub(2).is_some_and(|second| pieces[second].is_any(words));
        let is_mode = second(&["IN", "OUT", "INOUT", "VARIADIC"]);
        let is_column = is_new_table && open.len() == 1 && place == 1
            || is_new_routine && open.len() == 1 && (place == 1 || place == 2 && is_mode)
            || is_new && open.is_empty() && second(&["ADD", "COLUMN", "MODIFY"])
            || is_new && ["RETURNS", "SETOF", "TYPE"].iter().any(|word| follows(word))
            || (is_new_routine || declares) && before.is_some_and(|before| before.kind == TokenKind::Param)
            || declares && open.is_empty() && second(&["DECLARE", ","])
            || is_declaration && index == 1;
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
