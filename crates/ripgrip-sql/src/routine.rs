//! What is written in a function, a procedure, a trigger or a `DO` block.
//!
//! Like [`outline`](crate::outline) this is no parser that refuses something. It knows the words
//! that start and end a step, so it also reads a body that is half typed. The SQL in the body stays
//! what it is: its places are in [`Routine::pieces`], and everything that understands a statement
//! understands these too.

use std::ops::Range;

use crate::{Dialect, Token, TokenKind, context::is_name, context::significant, lexer::token, name_of, unquote};

#[derive(Debug, Clone)]
pub struct Routine {
    pub kind: RoutineKind,
    pub name: Option<String>,
    pub returns: Returns,
    /// The steps are only queries, as in PostgreSQL with `LANGUAGE sql`.
    pub is_plain_sql: bool,
    /// Without the quotes around it.
    pub body: Range<usize>,
    /// The table of a trigger, with its schema.
    pub table: Option<(Option<String>, String)>,
    pub variables: Vec<Variable>,
    pub pieces: Vec<Piece>,
    /// Names of variables that are not in a piece, or that a query writes to.
    pub mentions: Vec<Range<usize>>,
    /// Such as `NEW.name` in `NEW.name := 'a'`, with the places of both names.
    pub fields: Vec<(Range<usize>, Range<usize>)>,
    pub steps: Vec<Step>,
    /// PostgreSQL refuses a name that is a column and a variable, unless the body says which one
    /// it means.
    pub has_conflict_rule: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoutineKind {
    Function,
    Procedure,
    Trigger,
    Event,
    /// `DO $$ … $$`
    Block,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Returns {
    /// Nobody has written it yet.
    Unknown,
    Nothing,
    Value,
    /// The function of a trigger, which returns a row or nothing.
    Row,
    /// Rows, or the values of `OUT` parameters. Then `RETURN` has no value of its own.
    Outputs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub kind: VariableKind,
    /// The name in its declaration. Nobody declares `NEW` or `FOUND`.
    pub place: Option<Range<usize>>,
    /// Where the name can be used.
    pub scope: Range<usize>,
    pub type_name: String,
    /// The table whose rows it holds, with its schema.
    pub row_of: Option<(Option<String>, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VariableKind {
    Parameter,
    /// `OUT` in PostgreSQL, or a column of `RETURNS TABLE`.
    Output,
    Local,
    /// It belongs to a `FOR` loop.
    Loop,
    Cursor,
    /// A name for an error in MySQL.
    Condition,
    /// The language has it, such as `NEW` and `FOUND`.
    Given,
    /// The name of the function or of a block, which can be in front of its variables.
    Label,
}

/// SQL that stands for itself in a body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub range: Range<usize>,
    /// It is what could follow `SELECT`, as in `IF total > 5`.
    pub is_expression: bool,
}

#[derive(Debug, Clone)]
pub struct Step {
    pub kind: StepKind,
    pub range: Range<usize>,
    /// The steps inside. A block has its body first, and then one for each handler.
    pub parts: Vec<Vec<Step>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepKind {
    Block {
        label: Option<String>,
    },
    If {
        has_else: bool,
    },
    /// Without a branch that fits, this is an error.
    Case,
    Loop {
        label: Option<String>,
        /// Only `EXIT` or `RETURN` end it.
        is_endless: bool,
    },
    Return {
        has_value: bool,
    },
    /// `RETURN NEXT` and `RETURN QUERY` go on.
    Emit,
    /// It stops with an error.
    Fail,
    /// `EXIT` and `LEAVE`.
    Leave {
        label: Option<String>,
        has_condition: bool,
    },
    /// `CONTINUE` and `ITERATE`.
    Next {
        has_condition: bool,
    },
    /// What MySQL runs after an error. Then the block goes on, or it ends.
    Handler {
        ends_block: bool,
    },
    /// A statement of SQL. This is its position in [`Routine::pieces`].
    Query {
        piece: usize,
        /// The variables that take its result.
        into: Vec<Range<usize>>,
    },
    /// A message with the number of its values.
    Raise {
        format: Range<usize>,
        values: usize,
    },
    Other,
}

/// The words of these languages that are no keywords of SQL.
pub const ROUTINE_WORDS: &[&str] = &[
    "ALIAS",
    "ASSERT",
    "CLOSE",
    "CONSTANT",
    "CONTINUE",
    "CURSOR",
    "DIAGNOSTICS",
    "ELSIF",
    "EXCEPTION",
    "EXIT",
    "FOREACH",
    "GET",
    "HANDLER",
    "ITERATE",
    "LEAVE",
    "NEXT",
    "NOTICE",
    "OPEN",
    "PERFORM",
    "QUERY",
    "RAISE",
    "RESIGNAL",
    "REVERSE",
    "ROWTYPE",
    "SIGNAL",
    "SQLSTATE",
    "STRICT",
    "UNTIL",
    "WARNING",
];

/// How the statements of SQL start that are no step of the language around them.
const QUERIES: &[&str] = &["SELECT", "WITH", "INSERT", "UPDATE", "DELETE", "REPLACE", "MERGE", "VALUES"];

impl Routine {
    /// `None` if the statement creates something else, or if the body is in a language that is
    /// not known here.
    pub fn new(text: &str, statement: Range<usize>, dialect: Dialect) -> Option<Self> {
        // Those of SQL Server and Oracle are not taken apart yet.
        if matches!(dialect, Dialect::Redis | Dialect::PartiQl | Dialect::TSql | Dialect::Oracle | Dialect::Mongo) {
            return None;
        }
        // Most statements are something else, and one with a lot of data takes long to read.
        let mut first = token(text, statement.start, dialect);
        while first.is_trivia() && first.end < statement.end {
            first = token(text, first.end, dialect);
        }
        if !["CREATE", "DO"].iter().any(|word| text[first.range()].eq_ignore_ascii_case(word)) {
            return None;
        }
        let reader = Reader::new(text, statement, dialect);
        let kind = reader.kind()?;
        reader.read(kind)
    }

    /// The innermost variable with this name at a place.
    pub fn variable(&self, name: &str, offset: usize) -> Option<usize> {
        let fits = |variable: &Variable| variable.scope.contains(&offset) && variable.name.eq_ignore_ascii_case(name);
        let all = self.variables.iter().enumerate().filter(|(_, variable)| fits(variable));
        all.min_by_key(|(index, variable)| (variable.scope.len(), usize::MAX - index)).map(|(index, _)| index)
    }

    /// The variable that is declared or named at a place outside of the pieces. With its place.
    pub fn variable_at(&self, text: &str, offset: usize) -> Option<(usize, Range<usize>)> {
        let touches = |place: &Range<usize>| place.start <= offset && offset <= place.end;
        let declared = self.variables.iter().position(|variable| variable.place.as_ref().is_some_and(touches));
        if let Some(index) = declared {
            return Some((index, self.variables[index].place.clone()?));
        }
        let place = self.mentions.iter().find(|place| touches(place))?;
        Some((self.variable(&unquote(&text[place.clone()]), place.start)?, place.clone()))
    }

    /// Where a variable is declared, and named outside of the pieces.
    pub fn places_of(&self, text: &str, index: usize) -> Vec<Range<usize>> {
        let is_meant =
            |place: &&Range<usize>| self.variable(&unquote(&text[(*place).clone()]), place.start) == Some(index);
        let mentions = self.mentions.iter().filter(is_meant).cloned();
        self.variables[index].place.iter().cloned().chain(mentions).collect()
    }

    pub fn is_mention(&self, offset: usize) -> bool {
        self.mentions.iter().any(|place| place.start == offset)
    }

    /// The SQL that a place is in, or that ends there.
    pub fn piece_at(&self, offset: usize) -> Option<&Piece> {
        let mut around = self.pieces.iter().filter(|piece| piece.range.start <= offset && offset <= piece.range.end);
        around.next_back()
    }

    /// The tokens of the statement in the way that somebody reads them: with those of the body in
    /// the place of the string that PostgreSQL has it in, and with all words of the language.
    pub(crate) fn opened(&self, text: &str, tokens: Vec<Token>, dialect: Dialect) -> Vec<Token> {
        let mut opened = Vec::with_capacity(tokens.len());
        for token in tokens {
            let holds_body = token.start < self.body.start && self.body.end <= token.end;
            if token.kind != TokenKind::String || !holds_body {
                opened.push(token);
                continue;
            }
            opened.push(Token { end: self.body.start, ..token });
            opened.extend(moved(crate::tokenize(&text[self.body.clone()], dialect), self.body.start));
            if self.body.end < token.end {
                opened.push(Token { start: self.body.end, ..token });
            }
        }
        let is_word = |token: &Token| {
            let words = if token.start < self.body.start { &["LANGUAGE"][..] } else { ROUTINE_WORDS };
            let word = &text[token.range()];
            token.kind == TokenKind::Ident && words.iter().any(|own| own.eq_ignore_ascii_case(word))
        };
        if !self.is_plain_sql {
            let own = opened.iter_mut().filter(|token| is_word(token));
            own.for_each(|token| token.kind = TokenKind::Keyword);
        }
        opened
    }

    /// All steps, also those inside of others.
    pub fn all_steps(&self) -> Vec<&Step> {
        fn add<'a>(steps: &'a [Step], all: &mut Vec<&'a Step>) {
            for step in steps {
                all.push(step);
                step.parts.iter().for_each(|part| add(part, all));
            }
        }
        let mut all = Vec::new();
        add(&self.steps, &mut all);
        all
    }
}

struct Reader<'a> {
    text: &'a str,
    dialect: Dialect,
    /// First those of the statement, and then those of the body if it is quoted.
    tokens: Vec<Token>,
    variables: Vec<Variable>,
    pieces: Vec<Piece>,
    mentions: Vec<Range<usize>>,
    fields: Vec<(Range<usize>, Range<usize>)>,
}

impl<'a> Reader<'a> {
    fn new(text: &'a str, statement: Range<usize>, dialect: Dialect) -> Self {
        let tokens = moved(significant(&text[statement.clone()], dialect), statement.start);
        Self {
            text,
            dialect,
            tokens,
            variables: Vec::new(),
            pieces: Vec::new(),
            mentions: Vec::new(),
            fields: Vec::new(),
        }
    }

    // ------------------------------------------------------------------------
    // Looking at tokens
    // ------------------------------------------------------------------------

    fn str(&self, index: usize) -> &'a str {
        self.tokens.get(index).map_or("", |token| &self.text[token.range()])
    }

    fn is(&self, index: usize, word: &str) -> bool {
        self.str(index).eq_ignore_ascii_case(word)
    }

    fn is_any(&self, index: usize, words: &[&str]) -> bool {
        words.iter().any(|word| self.is(index, word))
    }

    fn is_name(&self, index: usize) -> bool {
        self.tokens.get(index).is_some_and(is_name)
    }

    fn name(&self, index: usize) -> String {
        name_of(self.str(index), self.dialect)
    }

    fn end(&self) -> usize {
        self.tokens.len()
    }

    /// The place of some tokens in the text.
    fn place(&self, span: Range<usize>) -> Range<usize> {
        let last = self.tokens.last().map_or(0, |token| token.end);
        let start = self.tokens.get(span.start).map_or(last, |token| token.start);
        let end = span.end.min(self.end());
        if end <= span.start { start..start } else { start..self.tokens[end - 1].end }
    }

    /// Behind the parenthesis that belongs to the one at `open`.
    fn after_group(&self, open: usize, end: usize) -> usize {
        let mut depth = 0_usize;
        for index in open..end {
            match self.str(index) {
                "(" | "[" => depth += 1,
                ")" | "]" => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return index + 1;
                    }
                }
                _ => {}
            }
        }
        end
    }

    /// The first of some words from here on. A `CASE` in an expression has some of them too, so
    /// what is in one does not count. Without it, this is the end of the step.
    fn find(&self, start: usize, words: &[&str]) -> usize {
        let (mut index, mut cases) = (start, 0_usize);
        while index < self.end() {
            if cases == 0 && (self.is_any(index, words) || self.is(index, ";") || self.ends_part(index)) {
                break;
            }
            match () {
                () if self.is(index, "CASE") => cases += 1,
                () if self.is(index, "END") => cases = cases.saturating_sub(1),
                () if self.is(index, ";") => break,
                () if self.is_any(index, &["(", "["]) => {
                    index = self.after_group(index, self.end());
                    continue;
                }
                () => {}
            }
            index += 1;
        }
        index
    }

    /// Whether a part of the step around ends here. It is where a step without `;` has to stop.
    fn ends_part(&self, index: usize) -> bool {
        let is_last = |index: usize| index >= self.end() || self.is(index, ";");
        self.is_any(index, &["END", "ELSIF", "ELSEIF", "ELSE"])
            || self.is(index, "EXCEPTION") && self.is(index + 1, "WHEN")
            || self.is(index, "UNTIL") && self.dialect == Dialect::Mysql && !is_last(index + 1)
    }

    fn list(&self, span: Range<usize>) -> Vec<Range<usize>> {
        let (mut parts, mut start, mut index) = (Vec::new(), span.start, span.start);
        while index < span.end {
            if self.is(index, ",") {
                parts.push(start..index);
                start = index + 1;
            }
            index = if self.is_any(index, &["(", "["]) { self.after_group(index, span.end) } else { index + 1 };
        }
        parts.push(start..span.end);
        parts.retain(|part| !part.is_empty());
        parts
    }

    // ------------------------------------------------------------------------
    // The head
    // ------------------------------------------------------------------------

    /// What the statement creates, and where its kind is named.
    fn kind(&self) -> Option<(RoutineKind, usize)> {
        if self.is(0, "DO") && self.dialect == Dialect::Postgres {
            return Some((RoutineKind::Block, 0));
        }
        if !self.is(0, "CREATE") {
            return None;
        }
        // `CREATE DEFINER = 'a'@'b' PROCEDURE`
        const BEFORE: &[&str] = &["OR", "REPLACE", "CONSTRAINT", "TEMP", "TEMPORARY", "CURRENT_USER"];
        let is_other = |index: &usize| self.tokens[*index].kind == TokenKind::Keyword && !self.is_any(*index, BEFORE);
        let index = (1..self.end()).find(is_other)?;
        let kind = match self.str(index).to_ascii_uppercase().as_str() {
            "FUNCTION" => RoutineKind::Function,
            "PROCEDURE" => RoutineKind::Procedure,
            "TRIGGER" => RoutineKind::Trigger,
            "EVENT" => RoutineKind::Event,
            _ => return None,
        };
        Some((kind, index))
    }

    fn read(mut self, (kind, at): (RoutineKind, usize)) -> Option<Routine> {
        let mut index = at + 1;
        while self.is_any(index, &["IF", "NOT", "EXISTS"]) {
            index += 1;
        }
        let mut name = None;
        if kind != RoutineKind::Block {
            while self.is(index + 1, ".") {
                index += 2;
            }
            name = self.is_name(index).then(|| self.name(index));
            index += 1;
        }
        let mut returns = Returns::Nothing;
        let mut table = None;
        // Where the variables of the head can be used is only known when the body is found.
        match kind {
            RoutineKind::Function | RoutineKind::Procedure if self.is(index, "(") => {
                let end = self.after_group(index, self.end());
                self.parameters(index + 1..end - 1, VariableKind::Parameter);
                index = end;
                if kind == RoutineKind::Function {
                    (returns, index) = self.returns(index);
                }
            }
            RoutineKind::Trigger => {
                let on = (index..self.end()).find(|i| self.is(*i, "ON"))? + 1;
                let is_long = self.is(on + 1, ".");
                let schema = is_long.then(|| self.name(on));
                table = Some((schema, self.name(on + 2 * usize::from(is_long))));
                index = on + 1;
            }
            _ => {}
        }
        let body = match self.dialect {
            Dialect::Postgres | Dialect::Redshift => self.quoted_body(index)?,
            _ => self.open_body(kind, index)?,
        };
        let is_plain_sql = body.is_plain_sql;
        let has_conflict_rule = self.text[body.range.clone()].contains("#variable_conflict");
        for variable in &mut self.variables {
            variable.scope = body.range.clone();
        }
        if !is_plain_sql {
            self.given(kind, returns == Returns::Row, table.as_ref(), &body.range);
        }
        if let Some(name) = &name
            && self.dialect.is_postgres_like()
        {
            self.give(name, VariableKind::Label, &body.range);
        }
        // `#variable_conflict use_column` is for the server.
        let mut start = body.start;
        while self.is(start, "#") {
            start += 3;
        }
        let steps = if is_plain_sql { self.queries(start) } else { self.steps(start, &[]).0 };
        Some(Routine {
            kind,
            name,
            returns,
            is_plain_sql,
            body: body.range,
            table,
            variables: self.variables,
            pieces: self.pieces,
            mentions: self.mentions,
            fields: self.fields,
            steps,
            has_conflict_rule,
        })
    }

    /// PostgreSQL has the body in quotes, and it can come before or after the language.
    fn quoted_body(&mut self, start: usize) -> Option<Body> {
        let is_string = |index: usize| self.tokens.get(index).is_some_and(|token| token.kind == TokenKind::String);
        let language = (0..self.end()).find(|i| self.is(*i, "LANGUAGE")).map(|i| self.name(i + 1).to_lowercase());
        let language = language.map(|language| language.trim_matches('\'').to_owned());
        let is_block = self.is(0, "DO");
        let at = (start.max(1)..self.end()).find(|i| is_string(*i) && (is_block || self.is(i - 1, "AS")))?;
        let is_plain_sql = match language.as_deref() {
            Some("sql") => true,
            Some("plpgsql") | None => false,
            Some(_) => return None,
        };
        let token = self.tokens[at];
        let literal = &self.text[token.range()];
        let quote = match literal.strip_prefix('$') {
            Some(rest) => rest.find('$')? + 2,
            None => 1,
        };
        // Nobody has closed it yet, or it holds quotes that are written twice.
        let is_closed = literal.len() >= 2 * quote && literal[quote..].ends_with(&literal[..quote]);
        let end = if is_closed { token.end - quote } else { token.end };
        let range = token.start + quote..end;
        if !literal.starts_with(['$', '\'']) || quote == 1 && self.text[range.clone()].contains('\'') {
            return None;
        }
        self.tokens = moved(significant(&self.text[range.clone()], self.dialect), range.start);
        Some(Body { range, start: 0, is_plain_sql })
    }

    /// The others go on with the first step behind the head.
    fn open_body(&mut self, kind: RoutineKind, start: usize) -> Option<Body> {
        let mut index = start;
        match kind {
            RoutineKind::Trigger if self.dialect == Dialect::Sqlite => {
                let when = (index..self.end()).find(|i| self.is_any(*i, &["WHEN", "BEGIN"]))?;
                index = self.find(when, &["BEGIN"]);
                if self.is(when, "WHEN") {
                    self.expression(when + 1..index);
                }
            }
            RoutineKind::Trigger => {
                index = (index..self.end()).find(|i| self.is(*i, "ROW"))? + 1;
                if self.is_any(index, &["FOLLOWS", "PRECEDES"]) {
                    index += 2;
                }
            }
            RoutineKind::Event => index = (index..self.end()).find(|i| self.is(*i, "DO"))? + 1,
            _ => {
                const FACTS: &[&str] = &[
                    "LANGUAGE",
                    "SQL",
                    "NOT",
                    "DETERMINISTIC",
                    "CONTAINS",
                    "NO",
                    "READS",
                    "MODIFIES",
                    "DATA",
                    "SECURITY",
                    "DEFINER",
                    "INVOKER",
                    "COMMENT",
                ];
                while index < self.end() && (self.is_any(index, FACTS) || self.tokens[index].kind == TokenKind::String)
                {
                    index += 1;
                }
            }
        }
        // A condition in front of the body belongs to it here, as it uses the same names.
        let first = self.pieces.first().map_or(self.place(index..self.end()).start, |piece| piece.range.start);
        let end = self.place(0..self.end()).end;
        (index < self.end()).then_some(Body { range: first..end, start: index, is_plain_sql: false })
    }

    fn parameters(&mut self, span: Range<usize>, usual: VariableKind) {
        const MODES: &[&str] = &["IN", "OUT", "INOUT", "VARIADIC"];
        for part in self.list(span) {
            let Range { mut start, end } = part;
            let mut mode = self.is_any(start, MODES).then_some(start);
            start += usize::from(mode.is_some());
            let is_named = !self.dialect.is_postgres_like() || self.is_named(start..end);
            if !is_named || !self.is_word(start) {
                continue;
            }
            // PostgreSQL also takes `a IN integer`.
            let at = start;
            start += 1;
            if mode.is_none() && self.is_any(start, MODES) {
                mode = Some(start);
                start += 1;
            }
            let is_output = mode.is_some_and(|mode| self.is_any(mode, &["OUT", "INOUT"]));
            let kind = if is_output && self.dialect.is_postgres_like() { VariableKind::Output } else { usual };
            let default = (start..end).find(|i| self.is_any(*i, &["DEFAULT", "="])).unwrap_or(end);
            self.declare(at, kind, start..default, 0..0);
        }
    }

    /// Whether a parameter in PostgreSQL has a name, and not only a type.
    fn is_named(&self, part: Range<usize>) -> bool {
        const LONG_TYPES: &[(&str, &str)] = &[
            ("DOUBLE", "PRECISION"),
            ("CHARACTER", "VARYING"),
            ("CHAR", "VARYING"),
            ("BIT", "VARYING"),
            ("TIMESTAMP", "WITH"),
            ("TIMESTAMP", "WITHOUT"),
            ("TIME", "WITH"),
            ("TIME", "WITHOUT"),
        ];
        let next = part.start + 1;
        let is_type = LONG_TYPES.iter().any(|(first, second)| self.is(part.start, first) && self.is(next, second));
        next < part.end && !is_type && !self.is_any(next, &["(", "[", ".", "DEFAULT", "=", "%"])
    }

    /// Many words of SQL are fine as names here, and the lexer does not know which.
    fn is_word(&self, index: usize) -> bool {
        self.is_name(index) || self.tokens.get(index).is_some_and(|token| token.kind == TokenKind::Keyword)
    }

    fn returns(&mut self, index: usize) -> (Returns, usize) {
        let has_outputs = self.variables.iter().any(|variable| variable.kind == VariableKind::Output);
        let usual = if has_outputs { Returns::Outputs } else { Returns::Unknown };
        if !self.is(index, "RETURNS") {
            return (usual, index);
        }
        let start = index + 1;
        if self.is(start, "TABLE") && self.is(start + 1, "(") {
            let end = self.after_group(start + 1, self.end());
            self.parameters(start + 2..end - 1, VariableKind::Output);
            return (Returns::Outputs, end);
        }
        let mut end = start + 1;
        // Up to the facts about a function in MySQL.
        while self.is_any(end, &["(", "UNSIGNED", "CHARACTER", "CHARSET", "COLLATE", "SET"])
            || end > start + 1 && self.is_any(end - 1, &["CHARSET", "COLLATE", "SET"])
        {
            end = if self.is(end, "(") { self.after_group(end, self.end()) } else { end + 1 };
        }
        let returns = match () {
            () if has_outputs || self.is(start, "SETOF") => Returns::Outputs,
            () if self.is_any(start, &["VOID", "EVENT_TRIGGER"]) => Returns::Nothing,
            () if self.is(start, "TRIGGER") => Returns::Row,
            () => Returns::Value,
        };
        (returns, end)
    }

    /// The names that nobody has to declare.
    fn given(
        &mut self,
        kind: RoutineKind,
        is_function_of_trigger: bool,
        table: Option<&(Option<String>, String)>,
        body: &Range<usize>,
    ) {
        if kind == RoutineKind::Trigger || is_function_of_trigger {
            for name in ["NEW", "OLD"] {
                self.give(name, VariableKind::Given, body);
                if let Some(row) = self.variables.last_mut() {
                    row.row_of = table.cloned();
                }
            }
        }
        if !self.dialect.is_postgres_like() {
            return;
        }
        for name in ["FOUND", "SQLSTATE", "SQLERRM"] {
            self.give(name, VariableKind::Given, body);
        }
        if is_function_of_trigger {
            for name in [
                "TG_NAME",
                "TG_WHEN",
                "TG_LEVEL",
                "TG_OP",
                "TG_RELID",
                "TG_RELNAME",
                "TG_TABLE_NAME",
                "TG_TABLE_SCHEMA",
                "TG_NARGS",
                "TG_ARGV",
            ] {
                self.give(name, VariableKind::Given, body);
            }
        }
        if self.is_event_trigger() {
            self.give("TG_EVENT", VariableKind::Given, body);
            self.give("TG_TAG", VariableKind::Given, body);
        }
    }

    /// The head is gone here, but these names say it.
    fn is_event_trigger(&self) -> bool {
        (0..self.end()).any(|index| self.is_any(index, &["TG_EVENT", "TG_TAG"]))
    }

    fn give(&mut self, name: &str, kind: VariableKind, scope: &Range<usize>) {
        let (name, scope) = (name.to_owned(), scope.clone());
        self.variables.push(Variable { name, kind, place: None, scope, type_name: String::new(), row_of: None });
    }

    /// Adds the variable that is named at a token.
    fn declare(&mut self, at: usize, kind: VariableKind, type_name: Range<usize>, scope: Range<usize>) {
        let row_of = self.row_of(type_name.clone());
        self.variables.push(Variable {
            name: self.name(at),
            kind,
            place: Some(self.tokens[at].range()),
            scope,
            type_name: self.text[self.place(type_name)].to_owned(),
            row_of,
        });
    }

    /// The table of `shop.orders%ROWTYPE`, or of a type that is called like a table.
    fn row_of(&self, span: Range<usize>) -> Option<(Option<String>, String)> {
        let is_long = self.is(span.start + 1, ".");
        let last = span.start + 2 * usize::from(is_long);
        let is_row = self.is(last + 1, "%") && self.is(last + 2, "ROWTYPE") || last + 1 == span.end;
        let is_type = crate::TYPES.iter().any(|name| self.is(last, name));
        (is_row && self.is_name(last) && !is_type && last < span.end)
            .then(|| (is_long.then(|| self.name(span.start)), self.name(last)))
    }

    // ------------------------------------------------------------------------
    // Steps
    // ------------------------------------------------------------------------

    /// The statements of a body that has nothing else.
    fn queries(&mut self, mut index: usize) -> Vec<Step> {
        let mut steps = Vec::new();
        while index < self.end() {
            let mut end = index;
            while end < self.end() && !self.is(end, ";") {
                end = if self.is(end, "(") { self.after_group(end, self.end()) } else { end + 1 };
            }
            if end > index {
                let kind = StepKind::Query { piece: self.pieces.len(), into: Vec::new() };
                steps.push(Step { kind, range: self.place(index..end), parts: Vec::new() });
                self.pieces.push(Piece { range: self.place(index..end), is_expression: false });
            }
            index = end + 1;
        }
        steps
    }

    /// Reads steps up to one of these words, and returns where that is.
    fn steps(&mut self, mut index: usize, stops: &[&str]) -> (Vec<Step>, usize) {
        let mut steps = Vec::new();
        while index < self.end() && !self.is_any(index, stops) {
            if self.is(index, ";") {
                index += 1;
                continue;
            }
            let (step, next) = self.step(index);
            steps.push(step);
            // An `END` too many must not keep this from going on.
            index = next.max(index + 1);
        }
        (steps, index)
    }

    fn step(&mut self, start: usize) -> (Step, usize) {
        let mut index = start;
        let mut label = None;
        if self.dialect.is_postgres_like() && self.is(index, "<") && self.is(index + 1, "<") {
            label = self.is_name(index + 2).then(|| self.name(index + 2));
            index += 5;
        } else if self.dialect == Dialect::Mysql && self.is(index + 1, ":") && self.is_name(index) {
            label = Some(self.name(index));
            index += 2;
        }
        let word = self.str(index).to_ascii_uppercase();
        let is_mysql = self.dialect == Dialect::Mysql;
        let (kind, parts, end) = match word.as_str() {
            "DECLARE" if is_mysql => self.declaration(index + 1),
            "DECLARE" | "BEGIN" => self.block(index, label),
            "IF" => self.branches(index),
            "CASE" => self.case(index),
            "LOOP" | "WHILE" | "REPEAT" | "FOR" | "FOREACH" => self.repeated(index, label),
            "RETURN" => self.value(index),
            "EXIT" | "LEAVE" | "CONTINUE" | "ITERATE" => self.jump(index),
            "RAISE" => self.raise(index),
            "SIGNAL" | "RESIGNAL" => {
                let end = self.find(index, &[]);
                let is_warning = self.str(index + 2).starts_with("'01");
                (if is_warning { StepKind::Other } else { StepKind::Fail }, Vec::new(), end)
            }
            "PERFORM" | "CALL" => {
                let end = self.find(index, &[]);
                let is_call = word == "CALL";
                // Only what is in the parentheses of `CALL` is an expression.
                let first = if is_call { (index..end).find(|i| self.is(*i, "(")).unwrap_or(end) } else { index };
                let span = if is_call { first + 1..end.max(first + 2) - 1 } else { index + 1..end };
                self.expression(span);
                (StepKind::Other, Vec::new(), end)
            }
            "EXECUTE" if !is_mysql => self.execute(index),
            "OPEN" | "FETCH" | "CLOSE" | "MOVE" => self.cursor(index),
            "GET" => {
                let end = self.find(index, &[]);
                for part in self.list(self.find(index, &["DIAGNOSTICS"]) + 1..end) {
                    self.mention(part.start);
                }
                (StepKind::Other, Vec::new(), end)
            }
            "ASSERT" => {
                let end = self.find(index, &[]);
                self.list(index + 1..end).into_iter().for_each(|part| self.expression(part));
                (StepKind::Other, Vec::new(), end)
            }
            "SET" if is_mysql => {
                let end = self.find(index, &[]);
                self.list(index + 1..end).into_iter().for_each(|part| self.assignment(part));
                (StepKind::Other, Vec::new(), end)
            }
            _ if self.is_any(index, QUERIES) => self.query(index),
            _ => {
                let end = self.find(index, &[]);
                if self.dialect.is_postgres_like() && self.is_assignment(index, end) {
                    self.assignment(index..end);
                }
                (StepKind::Other, Vec::new(), end)
            }
        };
        (Step { kind, range: self.place(start..end), parts }, end)
    }

    /// `DECLARE … BEGIN … EXCEPTION … END`
    fn block(&mut self, start: usize, label: Option<String>) -> (StepKind, Vec<Vec<Step>>, usize) {
        let first = self.variables.len();
        let mut index = start;
        if self.is(index, "DECLARE") {
            index = self.declarations(index + 1);
        }
        let (body, mut index) = self.steps(index + 1, &["END", "EXCEPTION"]);
        let mut parts = vec![body];
        if self.is(index, "EXCEPTION") {
            index += 1;
            while self.is(index, "WHEN") {
                let then = self.find(index, &["THEN"]);
                let (steps, next) = self.steps(then + 1, &["END", "WHEN"]);
                parts.push(steps);
                index = next;
            }
        }
        // The handlers of MySQL are steps of the block, but they run instead of its rest.
        let body = std::mem::take(&mut parts[0]);
        let (handlers, body): (Vec<_>, Vec<_>) =
            body.into_iter().partition(|step| step.kind == StepKind::Handler { ends_block: true });
        parts[0] = body;
        parts.extend(handlers.into_iter().flat_map(|step| step.parts));
        let end = self.closed(index);
        let scope_end = self.place(index..index + 1).end;
        for variable in &mut self.variables[first..] {
            if variable.scope.is_empty() {
                variable.scope.end = scope_end.max(variable.scope.start);
            }
        }
        if let Some(label) = &label {
            let scope = self.place(start..index);
            self.give(label, VariableKind::Label, &scope);
        }
        (StepKind::Block { label }, parts, end)
    }

    /// Behind `END IF label`.
    fn closed(&self, index: usize) -> usize {
        let mut index = index;
        while index < self.end() && !self.is(index, ";") {
            // The next step can already be there, before somebody writes the `;`.
            let belongs = self.is_any(index, &["END", "IF", "CASE", "LOOP", "WHILE", "REPEAT"]);
            let is_label = self.is_name(index) && self.is_any(index + 1, &[";", ""]);
            if !belongs && !is_label {
                break;
            }
            index += 1;
        }
        index
    }

    /// The variables between `DECLARE` and `BEGIN` in PostgreSQL.
    fn declarations(&mut self, mut index: usize) -> usize {
        while index < self.end() && !self.is(index, "BEGIN") {
            let end = self.find(index, &["BEGIN"]);
            if self.is(index, "DECLARE") {
                index += 1;
                continue;
            }
            if self.is_word(index) && index < end {
                let is_cursor = (index..end).find(|i| self.is(*i, "CURSOR"));
                let default = self.find(index, &["DEFAULT", ":=", "=", ":"]).min(end);
                let mut type_start = index + 1;
                while self.is_any(type_start, &["CONSTANT", "NO", "SCROLL"]) {
                    type_start += 1;
                }
                let scope = self.place(end..end + 1).start;
                if let Some(cursor) = is_cursor {
                    self.declare(index, VariableKind::Cursor, cursor..cursor + 1, scope..scope);
                    let query = self.find(cursor, &["FOR", "IS"]);
                    if self.is(cursor + 1, "(") {
                        let close = self.after_group(cursor + 1, end);
                        let before = self.variables.len();
                        self.parameters(cursor + 2..close - 1, VariableKind::Parameter);
                        let scope = self.place(query..end);
                        self.variables[before..].iter_mut().for_each(|own| own.scope = scope.clone());
                    }
                    self.statement(query + 1..end);
                } else {
                    let type_end = (type_start..default).find(|i| self.is_any(*i, &["NOT", "COLLATE"]));
                    self.declare(index, VariableKind::Local, type_start..type_end.unwrap_or(default), scope..scope);
                    // The lexer has two tokens for `:=`.
                    let value = default + if self.is(default, ":") { 2 } else { 1 };
                    self.expression(value..end);
                }
            }
            index = if self.is(end, ";") { end + 1 } else { end.max(index + 1) };
        }
        index
    }

    /// `DECLARE` in MySQL, which is a step of its own.
    fn declaration(&mut self, start: usize) -> (StepKind, Vec<Vec<Step>>, usize) {
        if self.is(start + 1, "HANDLER") {
            let for_ = self.find(start, &["FOR"]);
            // The conditions, up to the step that runs then.
            let mut index = for_ + 1;
            while index < self.end() {
                index += if self.is(index, "SQLSTATE") { 2 + usize::from(self.is(index + 1, "VALUE")) } else { 1 };
                index += usize::from(self.is(index - 1, "NOT"));
                if !self.is(index, ",") {
                    break;
                }
                index += 1;
            }
            let (step, end) = self.step(index);
            return (StepKind::Handler { ends_block: self.is(start, "EXIT") }, vec![vec![step]], end);
        }
        let end = self.find(start, &[]);
        let scope = self.place(end..end + 1).start;
        if self.is(start + 1, "CURSOR") {
            self.declare(start, VariableKind::Cursor, start + 1..start + 2, scope..scope);
            self.statement(start + 3..end);
        } else if self.is(start + 1, "CONDITION") {
            self.declare(start, VariableKind::Condition, start + 1..start + 2, scope..scope);
        } else {
            let default = self.find(start, &["DEFAULT"]).min(end);
            let mut names = vec![start];
            while self.is(names[names.len() - 1] + 1, ",") {
                names.push(names[names.len() - 1] + 2);
            }
            let type_start = names[names.len() - 1] + 1;
            for name in names {
                if self.is_word(name) && name < end {
                    self.declare(name, VariableKind::Local, type_start..default, scope..scope);
                }
            }
            self.expression(default + 1..end);
        }
        (StepKind::Other, Vec::new(), end)
    }

    fn branches(&mut self, start: usize) -> (StepKind, Vec<Vec<Step>>, usize) {
        let mut parts = Vec::new();
        let mut has_else = false;
        let mut index = start;
        while self.is_any(index, &["IF", "ELSIF", "ELSEIF", "ELSE"]) {
            let mut then = index;
            if self.is(index, "ELSE") {
                has_else = true;
            } else {
                then = self.find(index + 1, &["THEN"]);
                self.expression(index + 1..then);
            }
            let (steps, next) = self.steps(then + 1, &["END", "ELSIF", "ELSEIF", "ELSE"]);
            parts.push(steps);
            index = next;
        }
        (StepKind::If { has_else }, parts, self.closed(index))
    }

    fn case(&mut self, start: usize) -> (StepKind, Vec<Vec<Step>>, usize) {
        let mut parts = Vec::new();
        let mut index = self.find(start + 1, &["WHEN"]);
        self.expression(start + 1..index);
        while self.is_any(index, &["WHEN", "ELSE"]) {
            let mut then = index;
            if self.is(index, "WHEN") {
                then = self.find(index + 1, &["THEN"]);
                self.list(index + 1..then).into_iter().for_each(|part| self.expression(part));
            }
            let (steps, next) = self.steps(then + 1, &["END", "WHEN", "ELSE"]);
            parts.push(steps);
            index = next;
        }
        (StepKind::Case, parts, self.closed(index))
    }

    fn repeated(&mut self, start: usize, label: Option<String>) -> (StepKind, Vec<Vec<Step>>, usize) {
        let mut is_endless = self.is(start, "LOOP");
        let mut own = Vec::new();
        let mut body = start + 1;
        if self.is(start, "WHILE") {
            body = self.find(start + 1, &["LOOP", "DO"]);
            is_endless = body == start + 2 && self.is_any(start + 1, &["TRUE", "1"]);
            self.expression(start + 1..body);
            body += 1;
        } else if self.is_any(start, &["FOR", "FOREACH"]) {
            let end = self.find(start + 1, &["LOOP"]);
            own = self.range_of_loop(start, end);
            body = end + 1;
        }
        let (steps, mut index) = self.steps(body, &["END", "UNTIL"]);
        if self.is(index, "UNTIL") {
            let end = self.find(index + 1, &["END"]);
            self.expression(index + 1..end);
            index = end;
        }
        let scope = self.place(body..index);
        for variable in own {
            self.variables[variable].scope = scope.clone();
        }
        if let Some(label) = &label {
            self.give(label, VariableKind::Label, &scope);
        }
        (StepKind::Loop { label, is_endless }, vec![steps], self.closed(index))
    }

    /// What is between `FOR` and `LOOP`. Returns the variables that the loop declares itself.
    fn range_of_loop(&mut self, start: usize, end: usize) -> Vec<usize> {
        let in_ = (start..end).find(|i| self.is(*i, "IN")).unwrap_or(end);
        let first = in_ + 1 + usize::from(self.is(in_ + 1, "REVERSE"));
        if self.is(start, "FOREACH") {
            self.mention(start + 1);
            let array = (in_..end).find(|i| self.is(*i, "ARRAY")).unwrap_or(in_);
            self.expression(array + 1..end);
            return Vec::new();
        }
        // The lexer takes the dots for a part of a number.
        let has_dots = |index: usize| {
            let is_number = self.tokens[index].kind == TokenKind::Number;
            is_number && self.str(index).contains("..") || self.is(index, ".") && self.is(index + 1, ".")
        };
        let mut index = first;
        while index < end && !has_dots(index) {
            index = if self.is(index, "(") { self.after_group(index, end) } else { index + 1 };
        }
        if index < end {
            let is_number = self.tokens[index].kind == TokenKind::Number;
            let by = (index..end).find(|i| self.is(*i, "BY")).unwrap_or(end);
            self.expression(first..index);
            self.expression(index + 1 + usize::from(!is_number)..by);
            self.expression(by + 1..end);
        } else if self.is_any(first, QUERIES) {
            for target in self.list(start + 1..in_) {
                self.mention(target.start);
            }
            self.statement(first..end);
            return Vec::new();
        } else if self.is(first, "EXECUTE") {
            for target in self.list(start + 1..in_) {
                self.mention(target.start);
            }
            self.dynamic(first, end);
            return Vec::new();
        } else {
            // The rows of a cursor, which can have parameters.
            self.mention(first);
            self.expression(first + 2..end.max(first + 3) - 1);
        }
        if !self.is_word(start + 1) || in_ == start + 1 {
            return Vec::new();
        }
        let kind = VariableKind::Loop;
        self.declare(start + 1, kind, start + 2..start + 2, 0..0);
        if index < end
            && let Some(own) = self.variables.last_mut()
        {
            own.type_name = "integer".into();
        }
        vec![self.variables.len() - 1]
    }

    fn value(&mut self, start: usize) -> (StepKind, Vec<Vec<Step>>, usize) {
        let end = self.find(start, &[]);
        if self.dialect.is_postgres_like() && self.is_any(start + 1, &["NEXT", "QUERY"]) && start + 2 <= end {
            match () {
                () if self.is(start + 1, "NEXT") => self.expression(start + 2..end),
                () if self.is(start + 2, "EXECUTE") => self.dynamic(start + 2, end),
                () => self.statement(start + 2..end),
            }
            return (StepKind::Emit, Vec::new(), end);
        }
        self.expression(start + 1..end);
        (StepKind::Return { has_value: end > start + 1 }, Vec::new(), end)
    }

    fn jump(&mut self, start: usize) -> (StepKind, Vec<Vec<Step>>, usize) {
        let end = self.find(start, &[]);
        let when = (start..end).find(|i| self.is(*i, "WHEN")).unwrap_or(end);
        self.expression(when + 1..end);
        let label = (when > start + 1).then(|| self.name(start + 1));
        let has_condition = when < end;
        let kind = if self.is_any(start, &["EXIT", "LEAVE"]) {
            StepKind::Leave { label, has_condition }
        } else {
            StepKind::Next { has_condition }
        };
        (kind, Vec::new(), end)
    }

    fn raise(&mut self, start: usize) -> (StepKind, Vec<Vec<Step>>, usize) {
        let end = self.find(start, &[]);
        let is_message = self.is_any(start + 1, &["DEBUG", "LOG", "INFO", "NOTICE", "WARNING"]);
        let first = start + 1 + usize::from(is_message || self.is(start + 1, "EXCEPTION"));
        let using = (first..end).find(|i| self.is(*i, "USING")).unwrap_or(end);
        for part in self.list(using + 1..end) {
            self.expression(part.start + 2..part.end);
        }
        let is_format = self.tokens.get(first).is_some_and(|token| token.kind == TokenKind::String) && first < end;
        let mut parts = Vec::new();
        if is_format {
            let values = self.list(first + 1..using);
            let kind = StepKind::Raise { format: self.tokens[first].range(), values: values.len() };
            // The message is about its values, and the step itself is about what happens next.
            parts.push(vec![Step { kind, range: self.place(first..using), parts: Vec::new() }]);
            values.into_iter().for_each(|value| self.expression(value));
        }
        (if is_message { StepKind::Other } else { StepKind::Fail }, parts, end)
    }

    fn execute(&mut self, start: usize) -> (StepKind, Vec<Vec<Step>>, usize) {
        let end = self.find(start, &[]);
        self.dynamic(start, end);
        (StepKind::Other, Vec::new(), end)
    }

    /// `EXECUTE text INTO a, b USING c, d`
    fn dynamic(&mut self, start: usize, end: usize) {
        let is_part = |index: &usize| self.is_any(*index, &["INTO", "USING"]);
        let mut index = (start..end).find(is_part).unwrap_or(end);
        self.expression(start + 1..index);
        while index < end {
            let next = (index + 1..end).find(|i| self.is_any(*i, &["INTO", "USING"])).unwrap_or(end);
            let is_into = self.is(index, "INTO");
            let first = index + 1 + usize::from(self.is(index + 1, "STRICT"));
            for part in self.list(first..next) {
                if is_into { self.mention(part.start) } else { self.expression(part) }
            }
            index = next;
        }
    }

    fn cursor(&mut self, start: usize) -> (StepKind, Vec<Vec<Step>>, usize) {
        let end = self.find(start, &[]);
        let into = (start..end).find(|i| self.is(*i, "INTO")).unwrap_or(end);
        for part in self.list(into + 1..end) {
            self.mention(part.start);
        }
        let for_ = (start..into).find(|i| self.is(*i, "FOR")).unwrap_or(into);
        // `FETCH NEXT FROM c`: the name is the last word.
        let name = if self.is(start, "OPEN") { start + 1 } else { for_ - 1 };
        if name > start {
            self.mention(name);
        }
        if self.is(for_ + 1, "EXECUTE") {
            self.dynamic(for_ + 1, into);
        } else {
            self.statement(for_ + 1..into);
        }
        if self.is(name + 1, "(") {
            let close = self.after_group(name + 1, for_);
            self.list(name + 2..close - 1).into_iter().for_each(|part| self.expression(part));
        }
        (StepKind::Other, Vec::new(), end)
    }

    fn query(&mut self, start: usize) -> (StepKind, Vec<Vec<Step>>, usize) {
        let end = self.find(start, &[]);
        let piece = self.pieces.len();
        self.statement(start..end);
        let mut into = Vec::new();
        // The first one of these is for the table.
        let mut is_table = self.is_any(start, &["INSERT", "REPLACE", "MERGE"]);
        let mut index = start + 1;
        while index < end && self.dialect != Dialect::Sqlite {
            if self.is(index, "INTO") && !std::mem::take(&mut is_table) {
                let mut next = index + 1 + usize::from(self.is(index + 1, "STRICT"));
                let is_file = self.is_any(next, &["OUTFILE", "DUMPFILE"]);
                while next < end && !is_file && (self.is_name(next) || self.str(next).starts_with('@')) {
                    self.mention(next);
                    into.push(self.place(next..next + 1));
                    while self.is(next + 1, ".") {
                        next += 2;
                    }
                    if !self.is(next + 1, ",") {
                        break;
                    }
                    next += 2;
                }
                break;
            }
            index = if self.is(index, "(") { self.after_group(index, end) } else { index + 1 };
        }
        (StepKind::Query { piece, into }, Vec::new(), end)
    }

    // ------------------------------------------------------------------------
    // Pieces
    // ------------------------------------------------------------------------

    fn is_assignment(&self, start: usize, end: usize) -> bool {
        self.is_word(start) && self.equals(start..end).is_some()
    }

    /// The `=` or `:=` behind a variable, a field of it or an element.
    fn equals(&self, span: Range<usize>) -> Option<Range<usize>> {
        let mut index = span.start + 1;
        while index < span.end {
            match self.str(index) {
                "=" => return Some(index..index + 1),
                ":" if self.is(index + 1, "=") => return Some(index..index + 2),
                "." => index += 2,
                "[" => index = self.after_group(index, span.end),
                _ => return None,
            }
        }
        None
    }

    fn assignment(&mut self, span: Range<usize>) {
        let Some(equals) = self.equals(span.clone()) else {
            // Somebody is still writing it.
            if span.len() == 1 {
                self.mention(span.start);
            }
            return;
        };
        self.mention(span.start);
        if self.is(span.start + 1, "[") {
            let close = self.after_group(span.start + 1, equals.start);
            self.expression(span.start + 2..close - 1);
        }
        self.expression(equals.end..span.end);
    }

    fn mention(&mut self, index: usize) {
        if self.is_word(index) {
            self.mentions.push(self.tokens[index].range());
            if self.is(index + 1, ".") && self.is_word(index + 2) {
                self.fields.push((self.tokens[index].range(), self.tokens[index + 2].range()));
            }
        }
    }

    fn expression(&mut self, span: Range<usize>) {
        if span.start < span.end {
            self.pieces.push(Piece { range: self.place(span), is_expression: true });
        }
    }

    fn statement(&mut self, span: Range<usize>) {
        if span.start < span.end {
            self.pieces.push(Piece { range: self.place(span), is_expression: false });
        }
    }
}

struct Body {
    range: Range<usize>,
    /// The token of its first step.
    start: usize,
    is_plain_sql: bool,
}

/// Tokens of a part of the text, with their places in the whole one.
fn moved(mut tokens: Vec<Token>, by: usize) -> Vec<Token> {
    for token in &mut tokens {
        token.start += by;
        token.end += by;
    }
    tokens
}
