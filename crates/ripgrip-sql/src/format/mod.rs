//! Lays out statements anew: a line per clause, and lists broken where they are long.
//!
//! The tokens decide the layout, so this also works for SQL that a parser would
//! reject. Only blank space, the case of some words, and the order of a comma and the comment
//! next to it change. The result is compared with the input, and a statement that would come
//! out different stays as it was. So does one that this does not know.

mod clauses;
mod clickhouse;
mod definitions;
mod pieces;
mod routines;
mod steps;
mod words;
mod writer;

use std::ops::Range;

use serde::{Deserialize, Serialize};

use self::{
    clauses::{Node, QUERY_STARTS, clauses, tree},
    pieces::{Manner, Piece, dress, is_movable, pieces},
    steps::Steps,
    writer::Writer,
};
use crate::{Dialect, Edit, TokenKind, oracle, split, tokenize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Letters {
    Upper,
    Lower,
    #[default]
    AsWritten,
}

/// When the parts of something get a line each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Lines {
    /// When they do not fit in one.
    #[default]
    WhenLong,
    Always,
}

/// What people like differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    pub keywords: Letters,
    /// Those that come with the database.
    pub functions: Letters,
    pub types: Letters,
    pub indent: usize,
    /// Lines break when they would get longer.
    pub width: usize,
    /// What `SELECT`, `SET`, `VALUES` and `RETURNING` list.
    pub lists: Lines,
    /// What stands between `AND` and `OR`.
    pub conditions: Lines,
    pub subqueries: Lines,
    pub cases: Lines,
    /// A list or condition with several lines starts below its keyword, not next to it.
    pub starts_below: bool,
    /// Commas start a line instead of ending one.
    pub commas_first: bool,
    /// `AND` and `OR` end a line instead of starting one.
    pub operators_last: bool,
    /// Joins stand further to the right than `FROM`.
    pub indent_joins: bool,
    /// `ON` and `USING` get a line of their own.
    pub on_below: bool,
    /// The names after `AS` stand below each other.
    pub align_aliases: bool,
    /// So do the types of the columns of a new table.
    pub align_types: bool,
    /// And the values that `SET` assigns.
    pub align_values: bool,
    /// How many blank lines are between two statements. `None` keeps them.
    pub blank_lines: Option<usize>,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            keywords: Letters::Upper,
            functions: Letters::AsWritten,
            types: Letters::AsWritten,
            indent: 4,
            width: 100,
            lists: Lines::WhenLong,
            conditions: Lines::WhenLong,
            subqueries: Lines::WhenLong,
            cases: Lines::WhenLong,
            starts_below: false,
            commas_first: false,
            operators_last: false,
            indent_joins: true,
            on_below: false,
            align_aliases: false,
            align_types: false,
            align_values: false,
            blank_lines: None,
        }
    }
}

impl Style {
    /// Without numbers that make no sense, as somebody may have written them by hand.
    pub fn checked(self) -> Self {
        Self {
            indent: self.indent.min(16),
            width: self.width.max(20),
            blank_lines: self.blank_lines.map(|lines| lines.min(5)),
            ..self
        }
    }
}

/// Formats the statements that `selection` touches, or all of them if it is empty. Comments
/// between statements stay, and so do statements between the comments `@formatter:off` and
/// `@formatter:on`. This only knows the layout of SQL.
pub fn format(text: &str, selection: Range<usize>, dialect: Dialect, style: Style) -> Option<Edit> {
    if !dialect.is_sql() {
        return None;
    }
    let overlaps = |a: &Range<usize>, b: &Range<usize>| a.start < b.end && b.start < a.end;
    let ranges: Vec<_> = split(text, dialect).into_iter().map(|statement| statement.range).collect();
    let mut ranges = ranges.into_iter().filter(|range| selection.is_empty() || overlaps(range, &selection)).peekable();
    let kept = kept_parts(text, dialect);
    // The blanks in front of a statement go too, as all its other lines start at the left.
    let line_start = |at: usize| match text[..at].trim_end_matches([' ', '\t']) {
        before if before.is_empty() || before.ends_with('\n') => before.len(),
        _ => at,
    };
    let start = line_start(ranges.peek()?.start);
    let mut formatted = String::new();
    let mut done = start;
    for statement in ranges {
        let is_kept = kept.iter().any(|kept| overlaps(kept, &statement));
        let gap = &text[done..if is_kept { statement.start } else { line_start(statement.start) }];
        match style.blank_lines {
            Some(lines) if !formatted.is_empty() && matches!(gap.trim(), "" | ";") => {
                formatted.push_str(gap.trim());
                formatted.push_str(&"\n".repeat(lines + 1));
            }
            _ => formatted.push_str(gap),
        }
        let sql = &text[statement.clone()];
        match is_kept {
            true => formatted.push_str(sql),
            false => {
                let new = format_statement(sql, dialect, style);
                // SQL Server needs no `;` between statements. Several on one line are only known as
                // such now that each has its own.
                let can_grow = dialect == Dialect::TSql && style.blank_lines.is_some();
                match can_grow && split(&new, dialect).len() > 1 {
                    true => formatted.push_str(&format(&new, 0..0, dialect, style).map_or(new, |edit| edit.text)),
                    false => formatted.push_str(&new),
                }
            }
        }
        done = statement.end;
    }
    Some(Edit { range: start..done, text: formatted })
}

/// The parts that the user does not want to have formatted.
fn kept_parts(text: &str, dialect: Dialect) -> Vec<Range<usize>> {
    let mut parts: Vec<Range<usize>> = Vec::new();
    let mut is_off = false;
    for token in tokenize(text, dialect).iter().filter(|token| token.kind == TokenKind::Comment) {
        let comment = &text[token.range()];
        if !is_off && comment.contains("@formatter:off") {
            parts.push(token.start..text.len());
            is_off = true;
        } else if is_off && comment.contains("@formatter:on") {
            parts.last_mut().expect("a part has started").end = token.end;
            is_off = false;
        }
    }
    parts
}

fn format_statement(sql: &str, dialect: Dialect, style: Style) -> String {
    // The steps of PL/SQL are not laid out.
    if dialect == Dialect::Oracle && oracle::is_block(sql) {
        return sql.to_owned();
    }
    // The body is a string for all that follows.
    let with_body = routines::with_body(sql, dialect, style);
    let sql = with_body.as_deref().unwrap_or(sql);
    let layout = || {
        let pieces = pieces(sql, dialect);
        if has_split_string(&pieces) {
            return None;
        }
        let writer = match Opening::of(&pieces, dialect)? {
            Opening::Routine => routines::routine(pieces, dialect, style)?,
            Opening::Steps => Steps::new(pieces, 0, Writer::new(style), dialect, style).body()?,
            _ => {
                let mut writer = Writer::new(style);
                lay_out(&mut writer, pieces, 0, None, dialect, style)?;
                writer
            }
        };
        Some(writer.finish())
    };
    // A comma goes in front of a comment. At the end of what is half typed, the comment would then
    // swallow the `;` behind it.
    let ends_with_comment =
        |sql: &str| tokenize(sql, dialect).last().is_some_and(|token| token.kind == TokenKind::Comment);
    // Alone on its line, a name such as `go` would be the end of the batch in SQL Server.
    let batches = |sql: &str| match dialect {
        Dialect::TSql => sql.lines().filter(|line| line.trim().eq_ignore_ascii_case("GO")).count(),
        _ => 0,
    };
    let is_same = |formatted: &String| {
        same_tokens(sql, formatted, dialect)
            && ends_with_comment(formatted) == ends_with_comment(sql)
            && batches(formatted) == batches(sql)
    };
    layout().filter(is_same).unwrap_or_else(|| sql.to_owned())
}

/// PostgreSQL joins two strings only if there is a line break between them.
fn has_split_string(pieces: &[Piece]) -> bool {
    pieces.windows(2).any(|pair| pair.iter().all(|p| p.kind == TokenKind::String) && pair[1].starts_line)
}

/// Writes a statement that is no routine. Inside of one, it can also be a step such as `RAISE`, and use the variables
/// `names`.
fn lay_out(
    writer: &mut Writer,
    mut pieces: Vec<Piece>,
    at: usize,
    names: Option<&[String]>,
    dialect: Dialect,
    style: Style,
) -> Option<()> {
    if dialect == Dialect::ClickHouse {
        clickhouse::mark_keywords(&mut pieces);
    }
    let opening = Opening::of(&pieces, dialect);
    let manner = match opening {
        Some(Opening::Query | Opening::CreateTable) if names.is_none() => Manner::Query,
        Some(Opening::Definition | Opening::QuotedRoutine) => Manner::Definition,
        Some(Opening::Routine) => return None,
        _ if names.is_some() => Manner::Step,
        _ => return None,
    };
    dress(&mut pieces, manner, names.unwrap_or_default(), dialect, &style);
    let nodes = tree(pieces)?;
    let group = nodes.iter().position(|node| matches!(node, Node::Group { .. }));
    match opening {
        Some(Opening::QuotedRoutine) => writer.quoted_routine(&nodes),
        Some(Opening::Definition) => writer.definition(&nodes, at),
        Some(Opening::CreateTable)
            if let Some(columns) = group
                && clauses(&nodes[..columns]).len() == 1 =>
        {
            writer.create_table(&nodes, columns, at);
        }
        Some(Opening::Query | Opening::CreateTable) => writer.query(&nodes, at),
        _ => writer.step(&nodes, at),
    }
    Some(())
}

fn same_tokens(a: &str, b: &str, dialect: Dialect) -> bool {
    let texts = |sql: &str| {
        let mut texts: Vec<String> = Vec::new();
        // How many comments are at the end, which a comma may stand before or after.
        let mut comments = 0;
        for token in tokenize(sql, dialect).into_iter().filter(|token| token.kind != TokenKind::Whitespace) {
            let text = &sql[token.range()];
            match token.kind {
                TokenKind::Keyword | TokenKind::Ident => texts.push(text.to_ascii_uppercase()),
                _ if text == "," => texts.insert(texts.len() - comments, text.to_owned()),
                TokenKind::Comment => texts.push(text.trim_end().to_owned()),
                _ => texts.push(text.to_owned()),
            }
            comments = if token.kind == TokenKind::Comment && is_movable(text) { comments + 1 } else { 0 };
        }
        texts
    };
    // `<->` and `< ->` have the same characters.
    let operators = |sql: &str| {
        let pieces = pieces(sql, dialect).into_iter().filter(|piece| piece.kind == TokenKind::Operator);
        pieces.map(|piece| piece.text).collect::<Vec<_>>()
    };
    texts(a) == texts(b) && operators(a) == operators(b)
}

/// The statements with a layout. The rest stays as it is.
enum Opening {
    Query,
    CreateTable,
    /// Such as `ALTER TABLE` and `GRANT`
    Definition,
    /// A function of PostgreSQL, which has its body in quotes.
    QuotedRoutine,
    /// A routine or a trigger that has its steps in the open.
    Routine,
    /// Steps without a routine around them, which SQL Server runs too.
    Steps,
}

impl Opening {
    fn of(pieces: &[Piece], dialect: Dialect) -> Option<Self> {
        let mut words = pieces.iter().filter(|p| !p.is_comment());
        let first = words.next()?;
        if first.is_any(&QUERY_STARTS)
            || first.is_any(&["(", "INSERT", "UPDATE", "DELETE", "MERGE", "REPLACE", "EXPLAIN"])
            || matches!(dialect, Dialect::DuckDb | Dialect::ClickHouse) && first.is("FROM")
        {
            return Some(Opening::Query);
        }
        if first.is_any(&["CREATE", "ALTER"]) {
            let modifiers = ["OR", "REPLACE", "ALTER", "TEMP", "TEMPORARY", "UNLOGGED", "MATERIALIZED", "RECURSIVE"];
            let object = words.find(|word| !word.is_any(&modifiers))?;
            if first.is("CREATE") && object.is("TABLE") {
                return Some(Opening::CreateTable);
            }
            if object.is("VIEW") && (first.is("CREATE") || definitions::has_query(pieces)) {
                return Some(Opening::Query);
            }
        }
        match () {
            () if routines::has_steps(pieces, dialect) => Some(Opening::Routine),
            () if dialect.is_postgres_like() && routines::is_quoted(pieces) => Some(Opening::QuotedRoutine),
            () if dialect == Dialect::TSql && steps::starts_steps(pieces) => Some(Opening::Steps),
            () => definitions::is_known(pieces).then_some(Opening::Definition),
        }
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
