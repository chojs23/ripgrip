use std::{collections::HashMap, ops::Range, sync::Arc};

use crate::{Dialect, Token, TokenKind, lexer, mongo, oracle, outline::Outline, redis, tokenize, tsql};

/// One statement in a script, without its delimiter or surrounding blank space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    pub range: Range<usize>,
}

/// Splits a script into statements.
///
/// A semicolon does not always end a statement: routine and trigger bodies hold
/// statements of their own. Postgres hides those inside dollar quotes, which the
/// lexer already treats as one string. MySQL and SQLite spell the body out, so
/// `BEGIN`/`CASE` and `END` are counted there. In Redis a line is a statement. For the others see
/// [`tsql`], [`oracle`] and [`mongo`].
pub fn split(text: &str, dialect: Dialect) -> Vec<Statement> {
    Splitter::new(dialect).split(text, true).0
}

/// The statements in a part of a script. The part does not say itself what ends a statement if there is a `DELIMITER`
/// above it.
pub fn split_part(text: &str, part: Range<usize>, dialect: Dialect) -> Vec<Statement> {
    let mut splitter = Splitter::new(dialect);
    if dialect == Dialect::Mysql {
        splitter.split(&text[..part.start], true);
    }
    let moved = |Range { start, end }: Range<usize>| Statement { range: start + part.start..end + part.start };
    let (statements, _) = splitter.split(&text[part.clone()], true);
    statements.into_iter().map(|statement| moved(statement.range)).collect()
}

/// Splits a script that comes in pieces, as a large file does.
pub struct Splitter {
    dialect: Dialect,
    /// What ends a statement. A script can change it.
    pub(crate) delimiter: Arc<str>,
}

/// A part of a script: a statement, or a line that is only for the client. It starts where the one
/// before has ended, and what is before that makes no difference to it.
pub(crate) struct Cut {
    pub statement: Option<Range<usize>>,
    /// Behind the delimiter.
    pub end: usize,
    /// The text has ended first, so this part goes on if more comes.
    pub is_open: bool,
    /// Variables do not live beyond this. Only SQL Server has it.
    pub ends_batch: bool,
    /// It makes variables. Then its end depends on what follows up to the end of the batch.
    pub declares: bool,
}

impl Cut {
    pub(crate) fn new(statement: Option<Range<usize>>, end: usize, is_open: bool) -> Self {
        Self { statement, end, is_open, ends_batch: false, declares: false }
    }
}

impl Splitter {
    pub fn new(dialect: Dialect) -> Self {
        Self { dialect, delimiter: ";".into() }
    }

    /// Returns the statements, and where the rest starts that needs more text. With
    /// `is_end` no more text comes, so there is no rest.
    pub fn split(&mut self, text: &str, is_end: bool) -> (Vec<Statement>, usize) {
        let (mut statements, mut rest, mut pieces) = (Vec::new(), 0, HashMap::new());
        while rest < text.len() {
            let cut = match self.dialect {
                Dialect::TSql => tsql::cut(text, rest, &mut pieces),
                _ => self.cut(text, rest),
            };
            if cut.is_open && !is_end {
                break;
            }
            statements.extend(cut.statement.map(|range| Statement { range }));
            rest = cut.end;
        }
        (statements, rest)
    }

    pub(crate) fn cut(&mut self, text: &str, start: usize) -> Cut {
        match self.dialect {
            Dialect::Redis => return redis::cut(text, start),
            Dialect::TSql => return tsql::cut(text, start, &mut HashMap::new()),
            Dialect::Oracle => return oracle::cut(text, start),
            Dialect::Mongo => return mongo::cut(text, start),
            _ => {}
        }
        let (mut builder, mut position) = (Builder::default(), start);
        while position < text.len() {
            let token = self.token(text, position);
            position = token.end;
            let word = &text[token.range()];
            if token.is_trivia() && !self.is_run(word) {
                continue;
            }

            // These lines are for the client, the server never sees them.
            let is_delimiter = self.is_delimiter_command(word);
            let is_command = self.dialect.is_postgres_like() && word == "\\";
            if builder.range.is_none() && (is_delimiter || is_command) {
                let line_break = text[token.end..].find('\n').map(|n| token.end + n);
                let end = line_break.unwrap_or(text.len());
                let last = token.end + text[token.end..end].trim_end().len();
                let line = text[token.end..last].trim_start();
                if is_delimiter && !line.is_empty() && line_break.is_some() {
                    self.delimiter = line.into();
                }
                // `pg_dump` writes `\restrict` and `\unrestrict` around each file, as a
                // protection that only matters to `psql`. Others must not be skipped.
                let is_known = is_delimiter || line.starts_with("restrict") || line.starts_with("unrestrict");
                let statement = (!is_known).then_some(token.start..last);
                return Cut::new(statement, end, line_break.is_none());
            }

            if self.is_delimiter(text, &token) && (&*self.delimiter != ";" || builder.depth == 0) {
                return Cut::new(builder.range, token.start + self.delimiter.len(), false);
            }
            builder.push(text, &token);
        }
        Cut::new(builder.range, text.len(), true)
    }

    /// All tokens from here on, up to the next change of the delimiter.
    pub(crate) fn tokens(&self, text: &str, mut start: usize) -> Vec<Token> {
        if self.dialect == Dialect::Redis {
            return redis::Tokens::new(text, start).collect();
        }
        let mut tokens = Vec::new();
        while start < text.len() {
            let token = self.token(text, start);
            start = token.end;
            tokens.push(token);
        }
        tokens
    }

    /// The token that starts here, but only up to the delimiter: `END$$` is one word without it.
    pub(crate) fn token(&self, text: &str, start: usize) -> Token {
        let token = lexer::token(text, start, self.dialect);
        if &*self.delimiter == ";" || is_literal(&token) || self.delimiter.contains(char::is_alphanumeric) {
            return token;
        }
        match text[token.range()].find(&*self.delimiter) {
            Some(length) if length > 0 => lexer::token(&text[..start + length], start, self.dialect),
            _ => token,
        }
    }

    fn is_delimiter(&self, text: &str, token: &Token) -> bool {
        if self.delimiter.contains(char::is_alphanumeric) {
            return text[token.range()] == *self.delimiter;
        }
        !is_literal(token) && text[token.start..].starts_with(&*self.delimiter)
    }

    pub(crate) fn is_delimiter_command(&self, word: &str) -> bool {
        self.dialect == Dialect::Mysql && word.eq_ignore_ascii_case("delimiter")
    }

    /// MySQL runs what is in `/*!40101 … */`. Its dumps are full of these.
    fn is_run(&self, comment: &str) -> bool {
        self.dialect == Dialect::Mysql && (comment.starts_with("/*!") || comment.starts_with("/*M!"))
    }
}

/// It can have any signs inside, also the delimiter.
fn is_literal(token: &Token) -> bool {
    token.is_trivia() || matches!(token.kind, TokenKind::String | TokenKind::QuotedIdent)
}

/// The statement to run when the caret is at `offset`.
///
/// Like DataGrip, a caret just after the semicolon or in the blank space that
/// follows still belongs to the statement before it.
pub fn statement_at(text: &str, offset: usize, dialect: Dialect) -> Option<Statement> {
    let statements = split(text, dialect);
    let next = statements.partition_point(|s| s.range.start <= offset);
    statements.get(next.saturating_sub(1)).cloned()
}

/// The queries around `offset` that are a part of the statement there, the innermost one first.
/// The statement itself is not one of them.
pub fn queries_at(text: &str, offset: usize, dialect: Dialect) -> Vec<Range<usize>> {
    if !dialect.is_sql() {
        return Vec::new();
    }
    let Some(statement) = statement_at(text, offset, dialect) else { return Vec::new() };
    let Range { start: base, end } = statement.range;
    let outline = Outline::new(text, statement.range.clone(), dialect);
    let sql = &text[statement.range];
    let tokens: Vec<Token> = tokenize(sql, dialect).into_iter().filter(|token| !token.is_trivia()).collect();
    let is_query = |index: usize| {
        let word = tokens.get(index).map(|token| &sql[token.range()]);
        word.is_some_and(|word| ["SELECT", "WITH"].iter().any(|start| start.eq_ignore_ascii_case(word)))
    };
    let (mut open, mut found) = (Vec::new(), Vec::new());
    for (index, token) in tokens.iter().enumerate() {
        match &sql[token.range()] {
            "(" => open.push(index),
            ")" => {
                let Some(start) = open.pop() else { continue };
                let around = base + tokens[start].end..=base + token.start;
                if around.contains(&offset) && is_query(start + 1) {
                    found.push(base + tokens[start + 1].start..base + tokens[index - 1].end);
                }
            }
            _ => {}
        }
    }
    let open = outline.map(|outline| outline.open_queries()).unwrap_or_default();
    // Whoever has just typed the last word of the statement means all of it.
    found.extend(open.into_iter().filter(|query| query.start <= offset && offset <= query.end && offset < end));
    found.sort_by_key(Range::len);
    found
}

#[derive(Default)]
struct Builder {
    range: Option<Range<usize>>,
    /// The statement is `CREATE ... TRIGGER/PROCEDURE/FUNCTION/EVENT`.
    creates: bool,
    routine: bool,
    /// The statement is `CREATE RULE`, which can have several commands in parentheses.
    rule: bool,
    depth: usize,
    /// The last word was an `END` that has closed a block.
    after_end: bool,
    /// The next word can say what the statement creates.
    before_kind: bool,
    /// The statement says for whom it runs. Only a few kinds of objects have that.
    definer: bool,
    /// The word can only be a name, as in `NEW.end` or `CREATE FUNCTION f(begin int)`.
    before_name: bool,
    parentheses: usize,
}

impl Builder {
    fn push(&mut self, text: &str, token: &Token) {
        let first = self.range.is_none();
        self.range.get_or_insert(token.range()).end = token.end;
        let after_end = std::mem::take(&mut self.after_end);
        if !first && !self.creates {
            return;
        }
        let word = text[token.range()].to_ascii_uppercase();
        let is_name = std::mem::replace(&mut self.before_name, word == ".");
        match word.as_str() {
            "(" => self.parentheses += 1,
            ")" => self.parentheses = self.parentheses.saturating_sub(1),
            _ => {}
        }
        let before_kind = std::mem::replace(&mut self.before_kind, matches!(word.as_str(), "CREATE" | "REPLACE"));
        match word.as_str() {
            "DEFINER" if !self.routine => self.definer = true,
            // One of MariaDB has several routines up to its own `END`. Other things can have this name.
            "PACKAGE" if !self.routine && (before_kind || self.definer) => {
                (self.routine, self.depth) = (true, 1);
                return;
            }
            _ => {}
        }
        if token.kind != TokenKind::Keyword {
            match word.as_str() {
                "RULE" if !self.routine => self.rule = true,
                "(" if self.rule => self.depth += 1,
                ")" if self.rule => self.depth = self.depth.saturating_sub(1),
                _ => {}
            }
            return;
        }
        match word.as_str() {
            _ if is_name => {}
            "CREATE" if first => self.creates = true,
            // Their columns can have the names `event` and `begin`.
            "TABLE" | "VIEW" | "INDEX" if !self.routine => self.creates = false,
            "TRIGGER" | "PROCEDURE" | "FUNCTION" | "EVENT" if self.creates => self.routine = true,
            "BEGIN" if self.routine && self.parentheses == 0 => self.depth += 1,
            // `END IF`, `END LOOP`... close blocks that were never counted.
            "IF" | "LOOP" | "WHILE" | "REPEAT" if after_end => self.depth += 1,
            // In `END CASE` the keyword closes the block that `END` already closed.
            "CASE" if self.depth > 0 && !after_end => self.depth += 1,
            "END" if self.depth > 0 => {
                self.depth -= 1;
                self.after_end = true;
            }
            _ => {}
        }
    }
}
