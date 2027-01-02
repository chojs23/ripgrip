//! The parts of a statement: its queries with their clauses, columns and tables.
//!
//! This is no parser. It only follows parentheses and the words that start a part, so it also
//! has an answer for a statement that is half typed. What it does not know, it leaves out.

use std::ops::Range;

use crate::{Dialect, Token, TokenKind, context::is_name, context::significant, name_of};

/// Positions in [`Outline::tokens`].
pub type Span = Range<usize>;

/// Queries that are nested deeper than this are not read. The threads of macOS that check the SQL
/// have a small stack, and running out of it would end the app.
const MOST_NESTED: usize = 100;

#[derive(Debug, Clone)]
pub struct Outline<'a> {
    pub text: &'a str,
    /// Without blanks and comments. Their places are those in `text`.
    pub tokens: Vec<Token>,
    pub queries: Vec<Query>,
    pub ctes: Vec<Cte>,
    pub values: Vec<Value>,
    dialect: Dialect,
    roles: Vec<Role>,
    /// The innermost query around each token.
    around: Vec<Option<usize>>,
    /// How many queries are around the one that is being read.
    depth: usize,
    is_too_deep: bool,
}

/// One `SELECT`, or a statement that writes. The two sides of a `UNION` are two of them.
#[derive(Debug, Clone, Default)]
pub struct Query {
    /// The query that this one is written in.
    pub parent: Option<usize>,
    pub span: Span,
    pub clauses: Vec<Clause>,
    /// The columns after `SELECT` or `RETURNING`.
    pub items: Vec<Item>,
    pub sources: Vec<Source>,
    /// Position in `sources` of the table that is written to.
    pub target: Option<usize>,
    /// The columns of an `INSERT`, one after the other.
    pub columns: Vec<Span>,
    /// The values of each row of `VALUES`.
    pub rows: Vec<Vec<Span>>,
    /// The query that an `INSERT` takes its rows from.
    pub select: Option<usize>,
    /// The first side of the `UNION` or the like that this is a side of.
    pub set: Option<usize>,
    /// The query whose result its `ORDER BY` sorts, if that is not its own.
    pub sorts: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClauseKind {
    Select,
    From,
    Where,
    Group,
    Having,
    Window,
    Order,
    Limit,
    /// The table that is written to.
    Target,
    Set,
    Values,
    /// What an `INSERT` does with a row that is already there.
    Conflict,
    /// The rows that the next part of a `MERGE` is about.
    When,
    Returning,
    Other,
}

#[derive(Debug, Clone)]
pub struct Clause {
    pub kind: ClauseKind,
    /// The words that start it, such as `ORDER BY`.
    pub head: Span,
    pub body: Span,
}

/// A column of a result.
#[derive(Debug, Clone)]
pub struct Item {
    /// Without the alias.
    pub value: Span,
    pub alias: Option<usize>,
    pub is_star: bool,
    /// What changes the columns of a star in DuckDB and ClickHouse, as in `* EXCLUDE (id)`.
    pub changes: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// The names from the schema to the table.
    Table(Vec<usize>),
    /// Position in [`Outline::queries`]. There is none if nothing is in the parentheses yet.
    Query(Option<usize>),
    Function,
    /// The row that an `INSERT` of MySQL wants to add, as in `VALUES (1) AS new`.
    NewRow,
}

/// A table, or what stands in the place of one.
#[derive(Debug, Clone)]
pub struct Source {
    /// Without the alias.
    pub span: Span,
    pub origin: Origin,
    pub alias: Option<usize>,
    /// Other names for its columns, as in `AS t (a, b)`.
    pub columns: Vec<usize>,
    pub join: Option<Join>,
}

#[derive(Debug, Clone, Default)]
pub struct Join {
    /// From the first word to `JOIN`.
    pub head: Span,
    pub is_natural: bool,
    /// The condition, without `ON`.
    pub on: Option<Span>,
    /// The columns of `USING`.
    pub using: Option<Vec<usize>>,
}

/// A query with a name, from `WITH`.
#[derive(Debug, Clone)]
pub struct Cte {
    pub name: usize,
    pub columns: Vec<usize>,
    /// Those that `SEARCH` and `CYCLE` add behind the ones of the query.
    pub added: Vec<usize>,
    /// From the name to the closing parenthesis, or to the end of what `SEARCH` and `CYCLE` say.
    pub span: Span,
    pub query: Option<usize>,
    /// Where the name can be used.
    pub scope: Span,
}

/// A value of ClickHouse with a name that the rest of the query can use, as in `WITH 5 AS most` or `(a + 1 AS b) * b`.
#[derive(Debug, Clone)]
pub struct Value {
    pub name: usize,
    /// Where the name can be used.
    pub scope: Span,
}

/// What a name is written for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Role {
    /// It is used in an expression, or it is no name.
    #[default]
    Used,
    /// The query and the source that it names.
    Table(usize, usize),
    /// A schema or database in front of a table.
    Schema,
    SourceAlias(usize, usize),
    /// The alias of what a `PIVOT` replaces, which nothing can use, or a word that is no name.
    Hidden,
    /// Another name for a column of a source or of a CTE.
    ColumnAlias,
    Cte(usize),
    ItemAlias(usize, usize),
    /// A column of the table that the query writes to.
    TargetColumn(usize),
    /// A column in `USING`, with the query and the source that is joined.
    Using(usize, usize),
}

impl<'a> Outline<'a> {
    /// `None` if the statement has no query. The body of a [`Routine`](crate::routine::Routine) is
    /// not looked at.
    pub fn new(text: &'a str, statement: Range<usize>, dialect: Dialect) -> Option<Self> {
        Self::read(text, statement, dialect, false)
    }

    /// Of an expression in a routine. It is read like the columns of a `SELECT`, which is also what
    /// the server makes of it.
    pub fn of_expression(text: &'a str, range: Range<usize>, dialect: Dialect) -> Option<Self> {
        Self::read(text, range, dialect, true)
    }

    fn read(text: &'a str, statement: Range<usize>, dialect: Dialect, is_expression: bool) -> Option<Self> {
        if matches!(dialect, Dialect::Redis | Dialect::PartiQl | Dialect::Mongo) {
            return None;
        }
        let mut tokens = significant(&text[statement.clone()], dialect);
        for token in &mut tokens {
            token.start += statement.start;
            token.end += statement.start;
        }
        let roles = vec![Role::Used; tokens.len()];
        let mut outline = Self {
            text,
            tokens,
            queries: Vec::new(),
            ctes: Vec::new(),
            values: Vec::new(),
            dialect,
            roles,
            around: Vec::new(),
            depth: 0,
            is_too_deep: false,
        };
        if is_expression {
            outline.read_side(0..outline.tokens.len(), None, Some(ClauseKind::Select));
        } else {
            let start = outline.start()?;
            outline.read_query(start..outline.tokens.len(), None);
        }
        // The larger ones first, so that the smaller ones in them have the last word.
        let mut spans: Vec<(usize, Span)> =
            outline.queries.iter().map(|query| query.span.clone()).enumerate().rev().collect();
        spans.sort_by_key(|(_, span)| std::cmp::Reverse(span.len()));
        outline.around = vec![None; outline.tokens.len()];
        for (query, span) in spans {
            let end = span.end.min(outline.tokens.len());
            outline.around[span.start.min(end)..end].fill(Some(query));
        }
        outline.hide_words();
        match dialect {
            Dialect::ClickHouse => {
                outline.read_names_of_values();
                outline.hide_arrows();
            }
            Dialect::DuckDb => outline.hide_lambdas(),
            _ => {}
        }
        // With only a part of the queries, names of the others would look unknown.
        (!outline.is_too_deep && !outline.queries.is_empty()).then_some(outline)
    }

    /// Finds words next to a value that name nothing in the tables: the collation in
    /// `name COLLATE "C"`, and operators of SQLite such as `MATCH`.
    fn hide_words(&mut self) {
        for index in 1..self.tokens.len() {
            if self.is(index - 1, "COLLATE") {
                let mut word = index;
                while self.is_name(word) && self.roles[word] != Role::Hidden {
                    self.roles[word] = Role::Hidden;
                    word += if self.is(word + 1, ".") { 2 } else { 0 };
                }
            }
            let is_operator = self.dialect == Dialect::Sqlite
                && self.is_any(index, &["MATCH", "GLOB", "REGEXP"])
                && (self.is_name(index - 1) || self.is_any(index - 1, &[")", "NOT"]))
                && !self.is_any(index + 1, &["(", ")", ",", "."]);
            if is_operator && self.roles[index] == Role::Used {
                self.roles[index] = Role::Hidden;
            }
        }
    }

    /// Any part of an expression can get a name, as in `SELECT (a + 1 AS b) * 2, b`.
    fn read_names_of_values(&mut self) {
        for index in 1..self.tokens.len() {
            let is_named = self.is(index - 1, "AS") && self.is_name(index) && self.roles[index] == Role::Used;
            let Some(query) = self.query_at(index).filter(|_| is_named) else { continue };
            // `CAST(a AS Int32)` has a type there.
            let is_type = self.opening(index).is_some_and(|open| open > 0 && self.is(open - 1, "CAST"));
            if !is_type {
                self.roles[index] = Role::ColumnAlias;
                self.values.push(Value { name: index, scope: self.queries[query].span.clone() });
            }
        }
    }

    /// The names in front of `->` are no columns, as in `arrayMap(x -> x + 1, list)` and `(a, b) -> a * b`.
    fn hide_arrows(&mut self) {
        for arrow in 1..self.tokens.len() {
            let is_arrow = self.is(arrow, "-")
                && self.is(arrow + 1, ">")
                && self.tokens[arrow].end == self.tokens[arrow + 1].start;
            if !is_arrow {
                continue;
            }
            let start = match self.is(arrow - 1, ")") {
                true => self.opening(arrow - 1).map_or(arrow, |open| open + 1),
                false => arrow - 1,
            };
            self.hide_names(start..arrow, start..self.end_of_part(arrow + 2));
        }
    }

    /// The names of `lambda x, y: x + y` and `[x + 1 FOR x IN list]`.
    fn hide_lambdas(&mut self) {
        for index in 0..self.tokens.len() {
            if self.is(index, "LAMBDA")
                && let Some(colon) = (index + 1..self.tokens.len()).find(|index| self.is(*index, ":"))
            {
                self.hide_names(index + 1..colon, index + 1..self.end_of_part(colon + 1));
            } else if self.is(index, "FOR")
                && let Some(word) = (index + 1..self.tokens.len()).take(4).find(|index| self.is(*index, "IN"))
                && let Some(open) = self.open_bracket(index)
            {
                self.hide_names(index + 1..word, open..self.close(open));
            }
        }
    }

    /// Where the argument or the value ends that a token belongs to.
    fn end_of_part(&self, start: usize) -> usize {
        let body = self.top_level(start..self.tokens.len());
        let end = body.take_while(|index| !self.is_any(*index, &[",", ")", "]"])).last().unwrap_or(start);
        let end = if self.is_any(end, &["(", "["]) { self.close(end) } else { end };
        self.tokens.len().min(end + 1)
    }

    /// Names that only mean something in a part of an expression are no columns there.
    fn hide_names(&mut self, names: Span, part: Span) {
        let names: Vec<String> = names.filter(|index| self.is_name(*index)).map(|index| self.name(index)).collect();
        for index in part {
            let is_own =
                self.is_name(index) && (index == 0 || !self.is(index - 1, ".")) && names.contains(&self.name(index));
            if is_own && self.roles[index] == Role::Used {
                self.roles[index] = Role::Hidden;
            }
        }
    }

    fn open_bracket(&self, index: usize) -> Option<usize> {
        (0..index).rev().find(|open| self.is(*open, "[") && self.close(*open) > index)
    }

    /// The parenthesis that is open at a token.
    pub fn opening(&self, index: usize) -> Option<usize> {
        let mut depth = 0_usize;
        (0..index).rev().find(|index| {
            match self.str(*index) {
                ")" => depth += 1,
                "(" if depth == 0 => return true,
                "(" => depth -= 1,
                _ => {}
            }
            false
        })
    }

    /// Where the query starts, which can be after `EXPLAIN` or `CREATE VIEW … AS`.
    fn start(&self) -> Option<usize> {
        if self.starts_query(0) {
            return Some(0);
        }
        let is_view =
            self.is(0, "CREATE") && (1..self.tokens.len().min(8)).any(|i| self.is(i, "VIEW") || self.is(i, "TABLE"));
        if !is_view && !self.is(0, "EXPLAIN") && !self.is(0, "DESCRIBE") {
            return None;
        }
        let mut index = 1;
        while index < self.tokens.len() {
            let is_start = self.is(0, "EXPLAIN") || self.is(0, "DESCRIBE") || self.is(index - 1, "AS");
            if is_start && self.starts_query(index) {
                return Some(index);
            }
            index = if self.is(index, "(") { self.close(index) + 1 } else { index + 1 };
        }
        None
    }

    // ------------------------------------------------------------------------
    // Looking at tokens
    // ------------------------------------------------------------------------

    pub fn str(&self, index: usize) -> &'a str {
        self.tokens.get(index).map_or("", |token| &self.text[token.range()])
    }

    /// Compares without looking at the case.
    pub fn is(&self, index: usize, word: &str) -> bool {
        self.str(index).eq_ignore_ascii_case(word)
    }

    pub fn is_any(&self, index: usize, words: &[&str]) -> bool {
        words.iter().any(|word| self.is(index, word))
    }

    pub fn is_name(&self, index: usize) -> bool {
        self.tokens.get(index).is_some_and(is_name)
    }

    /// A name without its quotes. The alias of a column can be a string, as in `id AS 'my id'`.
    pub fn name(&self, index: usize) -> String {
        let text = self.str(index);
        let in_quotes = text.strip_prefix('\'').and_then(|text| text.strip_suffix('\''));
        in_quotes.map_or_else(|| name_of(text, self.dialect), |text| text.replace("''", "'"))
    }

    pub fn role(&self, index: usize) -> Role {
        self.roles.get(index).copied().unwrap_or_default()
    }

    /// The place of these tokens in the text. In SQL that is still being written, what belongs
    /// to a part can end before the part does.
    pub fn range(&self, span: &Span) -> Range<usize> {
        let last = self.tokens.last().map_or(0, |token| token.end);
        let start = self.tokens.get(span.start).map_or(last, |token| token.start);
        let end = span.end.min(self.tokens.len());
        if end <= span.start { start..start } else { start..self.tokens[end - 1].end }
    }

    pub fn slice(&self, span: &Span) -> &'a str {
        &self.text[self.range(span)]
    }

    /// The token at a place in the text. Between two of them it is the one that is a name.
    pub fn token_at(&self, offset: usize) -> Option<usize> {
        let touches = |token: &Token| token.start <= offset && offset <= token.end;
        let first = self.tokens.iter().position(touches)?;
        let next = self.tokens.get(first + 1).is_some_and(touches);
        Some(if next && !self.is_name(first) { first + 1 } else { first })
    }

    /// The parenthesis or bracket that belongs to the one at `open`, or the end if it is missing.
    pub fn close(&self, open: usize) -> usize {
        let (opening, closing) = if self.is(open, "[") { ("[", "]") } else { ("(", ")") };
        let mut depth = 0_usize;
        for index in open..self.tokens.len() {
            match self.str(index) {
                word if word == opening => depth += 1,
                word if word == closing => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return index;
                    }
                }
                _ => {}
            }
        }
        self.tokens.len()
    }

    /// The tokens of a part that are not in parentheses or in brackets, as in `ARRAY[1, 2]`.
    pub fn top_level(&self, span: Span) -> impl Iterator<Item = usize> + '_ {
        let mut index = span.start;
        std::iter::from_fn(move || {
            let current = (index < span.end).then_some(index)?;
            index = if self.is_any(current, &["(", "["]) { self.close(current) + 1 } else { current + 1 };
            Some(current)
        })
    }

    /// Takes a part apart at its commas.
    pub fn list(&self, span: Span) -> Vec<Span> {
        let mut parts = Vec::new();
        let mut start = span.start;
        for index in self.top_level(span.clone()) {
            if self.is(index, ",") {
                parts.push(start..index);
                start = index + 1;
            }
        }
        parts.push(start..span.end);
        parts.retain(|part| !part.is_empty());
        parts
    }

    /// The innermost query around a token.
    pub fn query_at(&self, index: usize) -> Option<usize> {
        self.around.get(index).copied().flatten()
    }

    /// The places of the queries that have no parentheses around them, but can run without the rest: the sides of a
    /// `UNION`, and what an `INSERT` takes its rows from.
    pub fn open_queries(&self) -> Vec<Range<usize>> {
        let selects = self.queries.iter().filter_map(|query| query.select);
        let sides = (0..self.queries.len()).filter(|index| self.queries[*index].set.is_some());
        let mut open: Vec<usize> = selects.chain(sides).collect();
        open.sort_unstable();
        open.dedup();
        // One that can use a `WITH` in front of it needs that too.
        open.retain(|index| !self.ctes.iter().any(|cte| cte.scope.contains(&self.queries[*index].span.start)));
        let place = |index: usize| {
            let Query { span, clauses, sorts, .. } = &self.queries[index];
            // The order at the end is that of the whole `UNION`.
            let is_last =
                |clause: &&Clause| sorts.is_some() && matches!(clause.kind, ClauseKind::Order | ClauseKind::Limit);
            let end = clauses.iter().find(is_last).map_or(span.end, |clause| clause.head.start);
            self.range(&(span.start..end))
        };
        open.into_iter().map(place).collect()
    }

    /// The clause of the innermost query around a token.
    pub fn clause_of(&self, index: usize) -> Option<ClauseKind> {
        Some(self.clause_at(self.query_at(index)?, index)?.kind)
    }

    pub fn clause_at(&self, query: usize, index: usize) -> Option<&Clause> {
        self.queries[query].clauses.iter().find(|clause| clause.head.start <= index && index < clause.body.end)
    }

    /// The CTE that this name stands for at a token.
    pub fn cte(&self, name: &str, index: usize) -> Option<usize> {
        let own = |cte: usize| self.name(self.ctes[cte].name);
        let fits = |cte: &usize| self.ctes[*cte].scope.contains(&index) && own(*cte).eq_ignore_ascii_case(name);
        let all = (0..self.ctes.len()).filter(fits);
        all.min_by_key(|cte| (own(*cte) != name, self.ctes[*cte].scope.len()))
    }

    /// The name that others use for a source. A subquery can be without one.
    pub fn label(&self, source: &Source) -> Option<String> {
        let table = match &source.origin {
            Origin::Table(names) => names.last().copied(),
            Origin::Query(_) | Origin::NewRow => None,
            // The name of the function, as in `FROM generate_series(1, 3)`.
            Origin::Function => self.top_level(source.span.clone()).take_while(|i| !self.is(*i, "(")).last(),
        };
        source.alias.or(table).map(|index| self.name(index))
    }

    /// The name of a column in the result. `None` if the server makes one up.
    pub fn item_name(&self, item: &Item) -> Option<usize> {
        item.alias.or_else(|| {
            let is_chain = item.value.clone().enumerate().all(|(position, index)| match position % 2 {
                0 => self.is_name(index),
                _ => self.is(index, "."),
            });
            (is_chain && item.value.len() % 2 == 1).then(|| item.value.end - 1)
        })
    }

    // ------------------------------------------------------------------------
    // Reading
    // ------------------------------------------------------------------------

    fn starts_query(&self, index: usize) -> bool {
        let first = (index..self.tokens.len()).find(|index| !self.is(*index, "(")).unwrap_or(index);
        let is_word = self.tokens.get(first).is_some_and(|token| token.kind == TokenKind::Keyword);
        // `REPLACE(` is a function.
        is_word
            && (self.is_any(first, &["SELECT", "WITH", "INSERT", "UPDATE", "DELETE"])
                // `FROM orders` is a whole query, and `SELECT` can come after it.
                || matches!(self.dialect, Dialect::DuckDb | Dialect::ClickHouse) && self.is(first, "FROM")
                || self.is(first, "REPLACE") && self.is(first + 1, "INTO")
                || self.is(first, "VALUES") && self.is(first + 1, "(")
                || self.starts_merge(first))
    }

    fn starts_merge(&self, index: usize) -> bool {
        let has_merge = self.dialect.is_postgres_like()
            || matches!(self.dialect, Dialect::TSql | Dialect::Oracle | Dialect::DuckDb);
        // Only SQL Server can leave out `INTO`. `MERGE JOIN` is a way to join there.
        let is_short = self.dialect == Dialect::TSql && (self.is_name(index + 1) || self.is(index + 1, "TOP"));
        has_merge && self.is(index, "MERGE") && (self.is(index + 1, "INTO") || is_short)
    }

    /// Whether it has a `MERGE`. In each part of one, other rows can be seen.
    pub fn merges(&self) -> bool {
        self.queries.iter().any(|query| self.is(query.span.start, "MERGE"))
    }

    /// Reads a query with its `WITH` and all sides of a `UNION`. Returns the first side.
    fn read_query(&mut self, span: Span, parent: Option<usize>) -> Option<usize> {
        if self.depth == MOST_NESTED {
            self.is_too_deep = true;
            return None;
        }
        self.depth += 1;
        let first = self.read_sides(span, parent);
        self.depth -= 1;
        first
    }

    fn read_sides(&mut self, span: Span, parent: Option<usize>) -> Option<usize> {
        let mut start = span.start;
        if self.is(start, "WITH") {
            start = self.read_ctes(span.clone(), parent);
        }
        if self.is_any(start, &["INSERT", "REPLACE", "UPDATE", "DELETE"]) {
            return Some(self.read_side(start..span.end, parent, None));
        }
        if self.starts_merge(start) {
            return Some(self.read_merge(start..span.end, parent));
        }
        let mut sides = Vec::new();
        for index in self.top_level(start..span.end).collect::<Vec<_>>() {
            let is_minus = matches!(self.dialect, Dialect::Redshift | Dialect::Oracle) && self.is(index, "MINUS");
            // `SELECT * EXCEPT (id) FROM orders` leaves out a column.
            if self.dialect == Dialect::ClickHouse && self.is(index, "EXCEPT") {
                let next = index + 1 + usize::from(self.is_any(index + 1, &["ALL", "DISTINCT"]));
                if next < span.end && !self.starts_query(next) {
                    continue;
                }
            }
            if is_minus || self.is_any(index, &["UNION", "INTERSECT", "EXCEPT"]) {
                sides.push(start..index);
                start = index + 1 + usize::from(self.is_any(index + 1, &["ALL", "DISTINCT"]));
            }
        }
        sides.push(start..span.end);
        let (count, mut first) = (sides.len(), None);
        for (position, side) in sides.into_iter().enumerate() {
            let (read, tail) = if self.is(side.start, "(") && self.starts_query(side.start) {
                let close = self.close(side.start).min(side.end);
                let read = self.read_query(side.start + 1..close, parent);
                // What follows in `(SELECT …) ORDER BY a LIMIT 1`
                let tail = close + 1..side.end;
                (read, if tail.is_empty() { None } else { Some(self.read_side(tail, parent, None)) })
            } else {
                let read = self.read_side(side, parent, None);
                (Some(read), (count > 1 && position + 1 == count).then_some(read))
            };
            first = first.or(read);
            if count > 1
                && let Some(read) = read
            {
                self.queries[read].set = first;
            }
            if let Some(tail) = tail {
                self.queries[tail].sorts = first;
            }
        }
        first
    }

    /// Reads `WITH a AS (…), b AS (…)`, and returns where the query itself starts.
    fn read_ctes(&mut self, span: Span, parent: Option<usize>) -> usize {
        let has_word = self.is(span.start + 1, "RECURSIVE");
        // SQL Server and SQLite need no word for it.
        let is_recursive = has_word || matches!(self.dialect, Dialect::TSql | Dialect::Sqlite | Dialect::Oracle);
        // Each can use those after it as well.
        let sees_all = self.dialect == Dialect::Sqlite || has_word && self.dialect == Dialect::Postgres;
        let mut index = span.start + 1 + usize::from(has_word);
        while index < span.end && (self.is_name(index) || self.dialect == Dialect::ClickHouse) {
            if self.dialect == Dialect::ClickHouse && !self.starts_cte(index) {
                let Some(end) = self.read_value(index..span.end, parent) else { break };
                index = end;
                if !self.is(index, ",") {
                    break;
                }
                index += 1;
                continue;
            }
            let name = index;
            let mut columns = Vec::new();
            index += 1;
            if self.is(index, "(") {
                let close = self.close(index);
                columns = (index + 1..close).filter(|i| self.is_name(*i)).collect();
                columns.iter().for_each(|column| self.roles[*column] = Role::ColumnAlias);
                index = close + 1;
            }
            while self.is_any(index, &["AS", "NOT", "MATERIALIZED"]) {
                index += 1;
            }
            if !self.is(index, "(") {
                break;
            }
            let close = self.close(index).min(span.end);
            self.roles[name] = Role::Cte(self.ctes.len());
            // The own query comes later, but it needs to know the name if it is recursive.
            let scope = match () {
                () if sees_all => span.start,
                () if is_recursive => name,
                () => close,
            }..span.end;
            let cte = self.ctes.len();
            let (added, end) = self.read_search(close + 1, span.end);
            self.ctes.push(Cte { name, columns, added, span: name..end.min(span.end), query: None, scope });
            if self.starts_query(index + 1) {
                self.ctes[cte].query = self.read_query(index + 1..close, parent);
            }
            index = end;
            if !self.is(index, ",") {
                break;
            }
            index += 1;
        }
        index.min(span.end)
    }

    fn starts_cte(&self, index: usize) -> bool {
        let next = if self.is(index + 1, "(") { self.close(index + 1) + 1 } else { index + 1 };
        self.is_name(index) && self.is(next, "AS") && self.is(next + 1, "(")
    }

    /// Reads `5 AS most` in a `WITH` of ClickHouse, and returns where that ends.
    fn read_value(&mut self, span: Span, parent: Option<usize>) -> Option<usize> {
        let ends = |index: &usize| self.is(*index, "AS") && self.is_name(index + 1);
        let name = self.top_level(span.clone()).find(ends)? + 1;
        self.roles[name] = Role::ColumnAlias;
        self.values.push(Value { name, scope: span.clone() });
        let mut index = span.start;
        while index < name {
            if self.is(index, "(") && self.starts_query(index + 1) {
                let close = self.close(index);
                self.read_query(index + 1..close, parent);
                index = close;
            }
            index += 1;
        }
        Some(name + 1)
    }

    /// Reads `SEARCH DEPTH FIRST BY id SET position` and `CYCLE id SET is_cycle USING path` behind a
    /// recursive query of PostgreSQL. Returns the new columns, and where the rest goes on.
    fn read_search(&mut self, mut index: usize, end: usize) -> (Vec<usize>, usize) {
        let mut added = Vec::new();
        while matches!(self.dialect, Dialect::Postgres | Dialect::Oracle) && self.is_any(index, &["SEARCH", "CYCLE"]) {
            let last = if self.is(index, "SEARCH") { "SET" } else { "USING" };
            let Some(stop) = (index..end).find(|i| self.is(*i, last)) else { break };
            let words = (index..stop + 1).filter(|i| self.is_any(*i, &["SET", "USING"]));
            added.extend(words.map(|word| word + 1).filter(|name| *name < end));
            index = stop + 2;
        }
        added.iter().for_each(|column| self.roles[*column] = Role::ColumnAlias);
        (added, index)
    }

    /// Reads one query without `WITH`. It can start in a clause whose words are not there.
    fn read_side(&mut self, span: Span, parent: Option<usize>, first: Option<ClauseKind>) -> usize {
        let query = self.queries.len();
        self.queries.push(Query { parent, span: span.clone(), ..Query::default() });
        let writes = self.is_any(span.start, &["INSERT", "REPLACE", "UPDATE", "DELETE"]);

        let mut index = span.start;
        let mut clauses: Vec<Clause> = Vec::new();
        let mut open = first.map(|kind| (kind, span.start..span.start));
        // Where the query of an `INSERT … SELECT` is.
        let mut inner = None;
        while index < span.end {
            let current = open.as_ref().map(|(kind, _)| *kind);
            if let Some((kind, length)) = self.clause(index, span.start, current) {
                if let Some((kind, head)) = open.take() {
                    clauses.push(Clause { kind, body: head.end..index, head });
                }
                let head = index..(index + length).min(span.end);
                index = head.end;
                open = Some((kind, head));
                continue;
            }
            if writes
                && self.starts_query(index)
                && self.is_before_rows(current)
                // In `UPDATE a JOIN (SELECT …) b` it is a source.
                && !self.is(span.start, "UPDATE")
                && !self.is(index, "VALUES")
            {
                let is_end = |i: &usize| *i > index && (self.is(*i, "RETURNING") || self.is_conflict(*i));
                let end = self.top_level(index..span.end).find(is_end).unwrap_or(span.end);
                if let Some((kind, head)) = open.take() {
                    clauses.push(Clause { kind, body: head.end..index, head });
                }
                inner = Some(index..end);
                index = end;
                continue;
            }
            index = if self.is(index, "(") { self.close(index) + 1 } else { index + 1 };
        }
        if let Some((kind, head)) = open {
            clauses.push(Clause { kind, body: head.end..span.end, head });
        }

        // The table that an `UPDATE` of SQL Server names can be an alias from its `FROM`. MySQL has it
        // in `DELETE FROM a USING orders a`.
        let mut in_order = clauses.clone();
        if matches!(self.dialect, Dialect::TSql | Dialect::Mysql) {
            in_order.sort_by_key(|clause| clause.kind == ClauseKind::Target);
        }
        for Clause { kind, body, head } in in_order {
            match kind {
                ClauseKind::Select | ClauseKind::Returning => self.read_items(body, query),
                ClauseKind::From => self.read_sources(body, query),
                ClauseKind::Target => self.read_target(body, query),
                ClauseKind::Set => {
                    let end = self.read_new_row(body.clone(), query);
                    self.read_assignments(body.start..end, query);
                }
                ClauseKind::Values => {
                    let body = body.start..self.read_new_row(body.clone(), query);
                    let rows: Vec<Span> = self
                        .top_level(body.clone())
                        .filter(|index| self.is(*index, "("))
                        .collect::<Vec<_>>()
                        .into_iter()
                        .map(|open| open + 1..self.close(open))
                        .collect();
                    self.queries[query].rows = rows.into_iter().map(|row| self.list(row)).collect();
                    self.read_groups(body, query);
                }
                ClauseKind::Conflict => {
                    let set = self
                        .top_level(body.clone())
                        .find(|index| self.is_any(*index, &["SET", "UPDATE"]) && !self.is(index + 1, "SET"));
                    let first = self.top_level(body.clone()).next();
                    if let Some(open) = first.filter(|index| self.is(*index, "(")) {
                        for index in open + 1..self.close(open) {
                            if self.is_name(index) {
                                self.roles[index] = Role::TargetColumn(query);
                            }
                        }
                    }
                    if let Some(set) = set {
                        let end =
                            self.top_level(set..body.end).find(|index| self.is(*index, "WHERE")).unwrap_or(body.end);
                        self.read_assignments(set + 1..end, query);
                    }
                }
                // The words of `WITH NO DATA`, and of `FOR JSON PATH` in SQL Server, are no names.
                ClauseKind::Other
                    if self.is(head.start, "WITH")
                        || self.dialect == Dialect::TSql && self.is(head.start, "FOR")
                        || self.dialect == Dialect::ClickHouse && self.is_any(head.start, &["SETTINGS", "FORMAT"]) =>
                {
                    self.roles[body].fill(Role::Hidden);
                }
                _ => self.read_groups(body, query),
            }
        }
        self.queries[query].clauses = clauses;
        if let Some(inner) = inner {
            self.queries[query].select = self.read_query(inner, Some(query));
        }
        query
    }

    /// Reads `MERGE INTO a USING b ON … WHEN MATCHED THEN UPDATE SET … WHEN NOT MATCHED THEN INSERT …`.
    fn read_merge(&mut self, span: Span, parent: Option<usize>) -> usize {
        let query = self.queries.len();
        self.queries.push(Query { parent, span: span.clone(), ..Query::default() });
        let mut clauses: Vec<Clause> = Vec::new();
        let mut index = span.start;
        while index < span.end {
            let current = clauses.last().map(|clause| clause.kind);
            if let Some((kind, length)) = self.clause_of_merge(index, span.start, current) {
                let head = index..(index + length).min(span.end);
                if let Some(last) = clauses.last_mut() {
                    last.body.end = index;
                }
                index = head.end;
                clauses.push(Clause { kind, body: head.end..span.end, head });
                continue;
            }
            // `CASE` has a `WHEN` of its own.
            index = match self.str(index) {
                "(" => self.close(index) + 1,
                word if word.eq_ignore_ascii_case("CASE") => self.end_of_case(index) + 1,
                _ => index + 1,
            };
        }
        for Clause { kind, head, body } in clauses.clone() {
            match kind {
                ClauseKind::Target if head.start == span.start => {
                    self.read_sources(body, query);
                    self.queries[query].target = (!self.queries[query].sources.is_empty()).then_some(0);
                }
                ClauseKind::Target => {
                    if self.is(body.start, "(") {
                        for index in body.start + 1..self.close(body.start).min(body.end) {
                            if self.is_name(index) {
                                self.roles[index] = Role::TargetColumn(query);
                            }
                        }
                    }
                }
                ClauseKind::From => {
                    let number = self.queries[query].sources.len();
                    self.read_sources(body.clone(), query);
                    let on = self.top_level(body.clone()).filter(|index| self.is(*index, "ON")).last();
                    if let Some(source) = self.queries[query].sources.get_mut(number) {
                        let on = on.map(|on| on + 1..body.end);
                        source.join = Some(Join { head, on, ..Join::default() });
                    }
                }
                ClauseKind::When => {
                    // `NOT MATCHED BY SOURCE`
                    for index in body.clone().take(4).take_while(|index| !self.is(*index, "AND")).collect::<Vec<_>>() {
                        self.roles[index] = Role::Hidden;
                    }
                    self.read_groups(body, query);
                }
                ClauseKind::Set => self.read_assignments(body, query),
                ClauseKind::Returning => self.read_items(body, query),
                _ => self.read_groups(body, query),
            }
        }
        self.queries[query].clauses = clauses;
        query
    }

    /// The same as [`Self::clause`] for a `MERGE`.
    fn clause_of_merge(&self, index: usize, start: usize, current: Option<ClauseKind>) -> Option<(ClauseKind, usize)> {
        use ClauseKind::*;
        let is = |word: &str| self.is(index, word);
        match () {
            () if index == start => {
                let mut name = if self.is(index + 1, "TOP") { self.top_end(index + 1) } else { index + 1 };
                name += usize::from(self.is(name, "INTO"));
                Some((Target, name + usize::from(self.is(name, "ONLY")) - index))
            }
            () if is("USING") && current == Some(Target) => Some((From, 1)),
            () if is("WHEN") => Some((When, 1)),
            () if is("THEN") => Some(match () {
                () if self.is(index + 1, "UPDATE") => (Set, 2 + usize::from(self.is(index + 2, "SET"))),
                () if self.is(index + 1, "INSERT") => (Target, 2),
                () if self.is(index + 1, "DO") => (Other, 3),
                () => (Other, 1 + usize::from(self.is(index + 1, "DELETE"))),
            }),
            () if is("VALUES") => Some((Values, 1)),
            // Oracle can write both behind what it sets.
            () if is("WHERE") => Some((Where, 1)),
            () if is("DELETE") && self.is(index + 1, "WHERE") => Some((Where, 2)),
            () if is("RETURNING") => Some((Returning, 1)),
            () if self.dialect == Dialect::TSql && (is("OUTPUT") || is("OPTION")) => Some((Other, 1)),
            () => None,
        }
    }

    /// The `END` that belongs to a `CASE`.
    fn end_of_case(&self, case: usize) -> usize {
        let mut depth = 0_usize;
        let mut words = self.top_level(case..self.tokens.len());
        let end = words.find(|index| {
            depth += usize::from(self.is(*index, "CASE"));
            depth -= usize::from(self.is(*index, "END"));
            depth == 0
        });
        end.unwrap_or(self.tokens.len())
    }

    /// Reads the name of the new row behind its values, and returns where those end.
    fn read_new_row(&mut self, values: Span, query: usize) -> usize {
        let is_as = |index: &usize| self.is(*index, "AS") && self.is_name(index + 1);
        let found = self.top_level(values.clone()).find(is_as).filter(|_| self.dialect == Dialect::Mysql);
        let Some(start) = found else { return values.end };
        let place = start + 1..start + 2;
        let mut row = Source { span: place, origin: Origin::NewRow, alias: None, columns: Vec::new(), join: None };
        self.read_alias(start, values.end, &mut row, query);
        self.queries[query].sources.push(row);
        start
    }

    /// Whether the rows of an `INSERT` can come next. In ClickHouse, `SETTINGS` can stand in front of them, and
    /// `OUTPUT` in SQL Server.
    fn is_before_rows(&self, current: Option<ClauseKind>) -> bool {
        current == Some(ClauseKind::Target)
            || matches!(self.dialect, Dialect::ClickHouse | Dialect::TSql) && current == Some(ClauseKind::Other)
    }

    fn is_conflict(&self, index: usize) -> bool {
        self.is(index, "ON") && self.is_any(index + 1, &["CONFLICT", "DUPLICATE"])
    }

    /// The clause that starts at a token, and how many words that takes.
    fn clause(&self, index: usize, start: usize, current: Option<ClauseKind>) -> Option<(ClauseKind, usize)> {
        use ClauseKind::*;
        if self.tokens[index].kind != TokenKind::Keyword {
            return None;
        }
        let is = |word: &str| self.is(index, word);
        // Its `SET` and `UPDATE` belong to it.
        if current == Some(Conflict) && !is("RETURNING") {
            return None;
        }
        let first = |word: &str| index == start && is(word);
        let is_clickhouse = self.dialect == Dialect::ClickHouse;
        let is_late =
            (is_clickhouse || self.dialect == Dialect::DuckDb) && self.is(start, "FROM") && current == Some(From);
        if first("SELECT") || is_late && is("SELECT") {
            let mut length = 1;
            let of_mysql: &[&str] = match self.dialect {
                Dialect::Mysql => &[
                    "DISTINCTROW",
                    "HIGH_PRIORITY",
                    "SQL_BIG_RESULT",
                    "SQL_BUFFER_RESULT",
                    "SQL_CACHE",
                    "SQL_NO_CACHE",
                    "SQL_SMALL_RESULT",
                ],
                _ => &[],
            };
            while self.is_any(index + length, &["ALL", "DISTINCT", "SQL_CALC_FOUND_ROWS", "STRAIGHT_JOIN"])
                || self.is_any(index + length, of_mysql)
            {
                length += 1;
            }
            if matches!(self.dialect, Dialect::TSql | Dialect::Redshift) && self.is(index + length, "TOP") {
                length = self.top_end(index + length) - index;
            }
            // `DISTINCT ON (a, b)` in PostgreSQL
            if self.is(index + length, "ON") && self.is(index + length + 1, "(") {
                length = self.close(index + length + 1) + 1 - index;
            }
            return Some((Select, length));
        }
        if first("INSERT") || first("REPLACE") {
            let into = (index..self.tokens.len().min(index + 6)).find(|i| self.is(*i, "INTO"));
            // Only SQL Server knows an `INSERT` without it.
            let mut length = into.map(|into| into + 1 - index).or((self.dialect == Dialect::TSql).then_some(1))?;
            // `INSERT INTO TABLE FUNCTION file('orders.csv')`
            while is_clickhouse && self.is_any(index + length, &["TABLE", "FUNCTION"]) {
                length += 1;
            }
            return Some((Target, length));
        }
        if first("UPDATE") {
            let mut length = 1;
            while self.is_any(index + length, self.dialect.before_tables()) {
                length += 1;
            }
            if self.dialect == Dialect::TSql && self.is(index + 1, "TOP") {
                length = self.top_end(index + 1) - index;
            }
            // `UPDATE OR IGNORE` in SQLite
            return Some((Target, if self.is(index + 1, "OR") { 3 } else { length }));
        }
        if first("DELETE") && matches!(self.dialect, Dialect::TSql | Dialect::Oracle) {
            let name = if self.is(index + 1, "TOP") { self.top_end(index + 1) } else { index + 1 };
            return Some((Target, name + usize::from(self.is(name, "FROM")) - index));
        }
        if first("DELETE") {
            let is_only = self.dialect.is_postgres_like() && self.is(index + 2, "ONLY");
            return Some(if self.is(index + 1, "FROM") { (Target, 2 + usize::from(is_only)) } else { (Other, 1) });
        }
        match () {
            // `IS DISTINCT FROM` is a comparison, and `ORDER BY day WITH FILL FROM 1 TO 31` fills gaps.
            () if is("FROM")
                && !(is_clickhouse && self.is(index.saturating_sub(1), "FILL"))
                && !(self.is(index.saturating_sub(1), "DISTINCT")
                    && self.is_any(index.saturating_sub(2), &["IS", "NOT"])) =>
            {
                Some((From, 1))
            }
            () if is("USING") && self.is(start, "DELETE") && current == Some(Target) => Some((From, 1)),
            () if is("WHERE") || is_clickhouse && is("PREWHERE") => Some((Where, 1)),
            // The rows of a tree in Oracle.
            () if self.dialect == Dialect::Oracle && is("START") && self.is(index + 1, "WITH") => Some((Where, 2)),
            () if self.dialect == Dialect::Oracle && is("CONNECT") && self.is(index + 1, "BY") => {
                Some((Where, 2 + usize::from(self.is(index + 2, "NOCYCLE"))))
            }
            // `WITHIN GROUP (ORDER BY …)` belongs to a function.
            () if is("GROUP") && !self.is(index.saturating_sub(1), "WITHIN") => {
                Some((Group, 1 + usize::from(self.is(index + 1, "BY"))))
            }
            () if is("HAVING") => Some((Having, 1)),
            // The same for the results of window functions.
            () if is("QUALIFY") && (is_clickhouse || matches!(self.dialect, Dialect::Redshift | Dialect::DuckDb)) => {
                Some((Having, 1))
            }
            () if is_clickhouse && (is("SETTINGS") || is("FORMAT")) => Some((Other, 1)),
            () if is("WINDOW") => Some((Window, 1)),
            () if is("ORDER") => Some((Order, 1 + usize::from(self.is(index + 1, "BY")))),
            () if is("LIMIT") || is("FETCH") || is("OFFSET") => Some((Limit, 1)),
            () if is("RETURNING") => Some((Returning, 1)),
            () if is("SET") && current == Some(Target) => Some((Set, 1)),
            () if is("VALUES") && (index == start || self.is_before_rows(current)) => Some((Values, 1)),
            // What SQL Server returns of the changed rows, and what it is told about the way.
            () if self.dialect == Dialect::TSql && (is("OUTPUT") || is("OPTION")) => Some((Other, 1)),
            // `WITH DATA` and `WITH CHECK OPTION` belong to the view around.
            () if is("WITH")
                && self.is(0, "CREATE")
                && self.is_any(index + 1, &["DATA", "NO", "CHECK", "CASCADED", "LOCAL"]) =>
            {
                Some((Other, 1))
            }
            () if self.is_conflict(index) => Some((Conflict, if self.is(index + 1, "CONFLICT") { 2 } else { 3 })),
            () if is("FOR") && current != Some(Select) || is("INTO") => Some((Other, 1)),
            () => None,
        }
    }

    /// The end of `TOP (10) PERCENT WITH TIES`, which can also be `TOP 10`.
    pub fn top_end(&self, top: usize) -> usize {
        let mut end = if self.is(top + 1, "(") { self.close(top + 1) + 1 } else { top + 2 };
        end += usize::from(self.is(end, "PERCENT"));
        if self.is(end, "WITH") && self.is(end + 1, "TIES") { end + 2 } else { end }
    }

    /// Looks for queries in the parentheses of an expression.
    fn read_groups(&mut self, span: Span, query: usize) {
        let mut index = span.start;
        while index < span.end {
            if self.is(index, "(") && self.starts_query(index + 1) && !self.is(index + 1, "VALUES") {
                let close = self.close(index);
                self.read_query(index + 1..close, Some(query));
                index = close;
            }
            index += 1;
        }
    }

    fn read_items(&mut self, span: Span, query: usize) {
        for part in self.list(span) {
            let last = part.end - 1;
            // `SELECT total = price * count`
            if self.dialect == Dialect::TSql
                && part.len() > 2
                && self.is_name(part.start)
                && self.is(part.start + 1, "=")
            {
                self.roles[part.start] = Role::ItemAlias(query, self.queries[query].items.len());
                let (value, alias) = (part.start + 2..part.end, Some(part.start));
                self.queries[query].items.push(Item { value, alias, is_star: false, changes: 0..0 });
                self.read_groups(part, query);
                continue;
            }
            if matches!(self.dialect, Dialect::DuckDb | Dialect::ClickHouse)
                && let Some(star) = self.changed_star(&part)
            {
                let (value, changes) = (part.start..star + 1, star + 1..part.end);
                self.queries[query].items.push(Item { value, alias: None, is_star: true, changes });
                self.read_groups(part, query);
                continue;
            }
            let alias = (part.len() > 1 && self.is_item_alias(&part)).then_some(last);
            let has_as = alias.is_some() && self.is(last - 1, "AS");
            let value = part.start..if alias.is_some() { last - usize::from(has_as) } else { part.end };
            let is_star = self.is(last, "*") && (part.len() == 1 || self.is(last - 1, "."));
            if let Some(alias) = alias {
                self.roles[alias] = Role::ItemAlias(query, self.queries[query].items.len());
            }
            self.queries[query].items.push(Item { value, alias, is_star, changes: 0..0 });
            self.read_groups(part, query);
        }
    }

    /// The `*` in `* EXCLUDE (id)` or `orders.* REPLACE (upper(name) AS name)`.
    fn changed_star(&self, part: &Span) -> Option<usize> {
        let star = part.start + if self.is(part.start + 1, ".") { 2 } else { 0 };
        let words: &[&str] = match self.dialect {
            Dialect::ClickHouse => &["EXCEPT", "REPLACE", "APPLY"],
            _ => &["EXCLUDE", "REPLACE", "RENAME"],
        };
        let is_changed = self.is_any(star + 1, words);
        (star + 1 < part.end && self.is(star, "*") && is_changed).then_some(star)
    }

    /// Whether the last word of a column is its name. `AS` can be missing.
    fn is_item_alias(&self, part: &Span) -> bool {
        let last = part.end - 1;
        let before = last - 1;
        if self.is(before, "AS") {
            return self.is_name(last) || self.tokens[last].kind == TokenKind::String;
        }
        let ends_value = match self.tokens[before].kind {
            TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::String | TokenKind::Number | TokenKind::Param => {
                true
            }
            TokenKind::Keyword => self.is_any(before, &["END", "NULL", "TRUE", "FALSE"]),
            _ => self.is(before, ")"),
        };
        // Types of two words, and `INTERVAL 1 day`.
        let is_test = |index: usize| {
            self.is(index - 1, "IS") || index >= 2 && self.is(index - 1, "NOT") && self.is(index - 2, "IS")
        };
        // `a IS JSON OBJECT` and `a IS NFC NORMALIZED`
        let belongs_to_value = self.is_any(last, &["PRECISION", "VARYING", "ZONE"])
            || before > part.start && is_test(before)
            || last >= part.start + 2 && self.is(last - 2, "INTERVAL");
        self.is_name(last) && ends_value && !belongs_to_value
    }

    fn read_target(&mut self, span: Span, query: usize) {
        let place = self.queries[query].sources.len();
        // A list of them is only possible in MySQL.
        let known = |part: Span| {
            let is_same = |source: &Source| self.label(source).is_some_and(|label| self.is(part.start, &label));
            let source = self.queries[query].sources.iter().position(is_same);
            source.filter(|_| part.len() == 1 && self.is_name(part.start))
        };
        if let Some(targets) = self.list(span.clone()).into_iter().map(known).collect::<Option<Vec<_>>>()
            && let Some(first) = targets.first()
        {
            self.queries[query].target = Some(*first);
            return;
        }
        self.read_sources(span.clone(), query);
        let Some(source) = self.queries[query].sources.get(place).cloned() else { return };
        self.queries[query].target = Some(place);
        // The columns of an `INSERT` look like those of an alias.
        let open = source.alias.map_or(source.span.end, |alias| alias + 1);
        if self.is_any(self.queries[query].span.start, &["INSERT", "REPLACE"]) && self.is(open, "(") {
            let columns = self.list(open + 1..self.close(open).min(span.end));
            for index in columns.iter().flat_map(|column| column.clone()) {
                if self.is_name(index) {
                    self.roles[index] = Role::TargetColumn(query);
                }
            }
            self.queries[query].sources[place].columns.clear();
            self.queries[query].columns = columns;
        }
    }

    fn read_assignments(&mut self, span: Span, query: usize) {
        for part in self.list(span) {
            let equals = self.top_level(part.clone()).find(|index| self.is(*index, "="));
            let names = part.start..equals.unwrap_or(part.end);
            let is_several = self.is(part.start, "(");
            for index in names {
                // `t.a = 1` in MySQL
                if self.is_name(index) && (is_several || !self.is(index + 1, ".")) {
                    self.roles[index] = Role::TargetColumn(query);
                }
            }
            self.read_groups(equals.unwrap_or(part.end)..part.end, query);
        }
    }

    /// The words from `LEFT` or the like to `JOIN`.
    fn join_head(&self, index: usize) -> Option<Span> {
        if self.is(index, "STRAIGHT_JOIN") {
            return Some(index..index + 1);
        }
        let is_word = |i: &usize| self.is_any(*i, &["NATURAL", "LEFT", "RIGHT", "FULL", "INNER", "CROSS", "OUTER"]);
        let mut join = (index..).find(|i| !is_word(i))?;
        // `INNER HASH JOIN` tells SQL Server how to do it.
        let is_way =
            |i: usize| i > index && self.is_any(i, &["HASH", "LOOP", "MERGE", "REMOTE"]) && self.is(i + 1, "JOIN");
        join += usize::from(self.dialect == Dialect::TSql && is_way(join));
        // `ASOF JOIN` takes the nearest row, and `SEMI` and `ANTI` only ask whether there is one.
        let kinds: &[&str] = match self.dialect {
            Dialect::DuckDb => &["ANTI", "ASOF", "POSITIONAL", "SEMI"],
            Dialect::ClickHouse => &["ALL", "ANTI", "ANY", "ARRAY", "ASOF", "GLOBAL", "LOCAL", "PASTE", "SEMI"],
            _ => &[],
        };
        join = (join..).find(|i| !self.is_any(*i, kinds) && !is_word(i))?;
        let has_apply = matches!(self.dialect, Dialect::TSql | Dialect::Oracle);
        let is_join = self.is(join, "JOIN") || has_apply && self.is(join, "APPLY");
        is_join.then_some(index..join + 1)
    }

    /// Reads the tables of `FROM` with their joins.
    fn read_sources(&mut self, span: Span, query: usize) {
        let mut index = span.start;
        while index < span.end {
            let mut join = None;
            if let Some(head) = self.join_head(index) {
                index = head.end;
                if head.len() > 1 && self.is(head.end - 2, "ARRAY") {
                    index = self.read_arrays(head, span.end, query);
                    continue;
                }
                join = Some(Join { is_natural: self.is(head.start, "NATURAL"), head, ..Join::default() });
            } else if self.is(index, ",") {
                index += 1;
                continue;
            }
            while self.is(index, "LATERAL") || self.dialect.is_postgres_like() && self.is(index, "ONLY") {
                index += 1;
            }
            if index >= span.end {
                break;
            }
            let start = index;
            let number = self.queries[query].sources.len();
            let has_functions = self.is(index, "ROWS") && self.is(index + 1, "FROM") && self.is(index + 2, "(");
            let origin = if has_functions {
                index = self.close(index + 2).min(span.end) + 1;
                Origin::Function
            } else if self.is(index, "(") {
                let close = self.close(index).min(span.end);
                index = close + 1;
                if !self.starts_query(start + 1) && close > start + 1 {
                    // Joins in parentheses. What belongs to them comes next.
                    self.read_sources(start + 1..close, query);
                    // PostgreSQL can give all of it one name, as in `(a JOIN b ON …) AS c`.
                    if self.is(index, "AS") && index < span.end {
                        let place = start..index;
                        let origin = Origin::Function;
                        let mut all = Source { span: place, origin, alias: None, columns: Vec::new(), join: None };
                        index = self.read_alias(index, span.end, &mut all, query);
                        self.queries[query].sources.push(all);
                    }
                    index = self.read_condition(index, span.end, None, query);
                    continue;
                }
                let inner = if close > start + 1 { self.read_query(start + 1..close, Some(query)) } else { None };
                Origin::Query(inner)
            } else if self.dialect == Dialect::Oracle && self.is(index, "TABLE") && self.is(index + 1, "(") {
                // The rows of a list, as in `TABLE(dbms_xplan.display)`.
                let close = self.close(index + 1).min(span.end);
                self.read_groups(index + 1..close, query);
                index = close + 1;
                Origin::Function
            } else if self.is_name(index) {
                let mut names = vec![index];
                index += 1;
                while self.is(index, ".") {
                    // `shop..orders` leaves out the schema.
                    let name = index + 1 + usize::from(self.dialect == Dialect::TSql && self.is(index + 1, "."));
                    if !self.is_name(name) {
                        break;
                    }
                    names.push(name);
                    index = name + 1;
                }
                // MySQL gives a name to the new row before this.
                let is_first = self.queries[query].sources.iter().all(|source| source.origin == Origin::NewRow);
                let is_write = self.is_any(self.queries[query].span.start, &["INSERT", "REPLACE"])
                    && is_first
                    && !(self.dialect == Dialect::ClickHouse && self.is(start - 1, "FUNCTION"));
                if self.is(index, "(") && !is_write {
                    let close = self.close(index).min(span.end);
                    if self.dialect == Dialect::ClickHouse {
                        self.hide_arguments(index..close);
                    }
                    self.read_groups(index..close, query);
                    index = close + 1;
                    Origin::Function
                } else {
                    let (last, schemas) = names.split_last().expect("at least one");
                    self.roles[*last] = Role::Table(query, number);
                    schemas.iter().for_each(|schema| self.roles[*schema] = Role::Schema);
                    Origin::Table(names)
                }
            } else if self.dialect == Dialect::DuckDb && self.tokens[index].kind == TokenKind::String {
                // `FROM 'sales.parquet'`
                index += 1;
                Origin::Function
            } else if self.dialect == Dialect::TSql && self.tokens[index].kind == TokenKind::Param {
                // A variable with rows
                index += 1;
                Origin::Function
            } else {
                index += 1;
                continue;
            };
            let mut source =
                Source { span: start..index.min(span.end), origin, alias: None, columns: Vec::new(), join };
            index = self.read_alias(index, span.end, &mut source, query);
            while matches!(self.dialect, Dialect::TSql | Dialect::DuckDb | Dialect::Oracle)
                && self.is_any(index, &["PIVOT", "UNPIVOT"])
            {
                // It makes new columns of the values, and nothing sees the name from before.
                if let Some(alias) = source.alias {
                    self.roles[alias] = Role::Hidden;
                }
                index = (self.close(index + 1) + 1).min(span.end);
                source.span.end = index;
                (source.origin, source.alias) = (Origin::Function, None);
                index = self.read_alias(index, span.end, &mut source, query);
            }
            self.queries[query].sources.push(source);
            index = self.read_condition(index, span.end, Some(number), query);
        }
    }

    /// Reads `ARRAY JOIN tags AS tag, sizes AS size`, which gives each part of a list a row, and returns where it ends.
    fn read_arrays(&mut self, head: Span, end: usize, query: usize) -> usize {
        let stop = self.top_level(head.end..end).find(|index| self.join_head(*index).is_some()).unwrap_or(end);
        for part in self.list(head.end..stop) {
            let alias = (part.len() > 2 && self.is(part.end - 2, "AS")).then(|| part.end - 1);
            if let Some(alias) = alias {
                self.roles[alias] = Role::SourceAlias(query, self.queries[query].sources.len());
            }
            let value = part.start..alias.map_or(part.end, |alias| alias - 1);
            let join = Some(Join { head: head.clone(), ..Join::default() });
            let source = Source { span: value, origin: Origin::Function, alias, columns: Vec::new(), join };
            self.queries[query].sources.push(source);
            self.read_groups(part, query);
        }
        stop
    }

    /// The names in `remote('host', shop.orders)` and `file('a', CSV)` are no columns.
    fn hide_arguments(&mut self, span: Span) {
        let mut index = span.start;
        while index < span.end {
            if self.is(index, "(") && self.starts_query(index + 1) {
                index = self.close(index);
            } else if self.is_name(index) {
                self.roles[index] = Role::Hidden;
            }
            index += 1;
        }
    }

    fn read_alias(&mut self, mut index: usize, end: usize, source: &mut Source, query: usize) -> usize {
        if self.is(index, "WITH") && self.is(index + 1, "ORDINALITY") {
            index += 2;
        }
        // `OPENJSON(…) WITH (id int) AS t`
        let has_types = self.dialect == Dialect::TSql && matches!(source.origin, Origin::Function);
        if has_types && self.is(index, "WITH") && self.is(index + 1, "(") {
            index = (self.close(index + 1) + 1).min(end);
        }
        // `MERGE INTO orders WITH (HOLDLOCK) AS o`
        if self.dialect == Dialect::TSql && self.is(index, "WITH") && self.is(index + 1, "(") {
            let next = self.close(index + 1) + 1;
            if next < end && (self.is(next, "AS") || self.is_name(next)) {
                index = next;
            }
        }
        let at = index + usize::from(self.is(index, "AS"));
        // These come after a table, and are no names for it.
        let is_hint = self.is_any(at, &["FORCE", "IGNORE"]) && self.is_any(at + 1, &["INDEX", "KEY"])
            || self.is_any(at, &["TABLESAMPLE", "STRAIGHT_JOIN", "INDEXED"])
            || self.is(at, "ARRAY") && self.is(at + 1, "JOIN");
        if at < end && self.is_name(at) && !is_hint {
            source.alias = Some(at);
            self.roles[at] = Role::SourceAlias(query, self.queries[query].sources.len());
            index = at + 1;
            if self.is(index, "(") {
                let close = self.close(index);
                // With types it is `AS t (a integer, b text)`.
                source.columns = self
                    .list(index + 1..close)
                    .into_iter()
                    .map(|part| part.start)
                    .filter(|i| self.is_name(*i))
                    .collect();
                source.columns.iter().for_each(|column| self.roles[*column] = Role::ColumnAlias);
                index = close + 1;
            }
        }
        index
    }

    /// Reads up to the next table: hints, and the condition of a join.
    fn read_condition(&mut self, mut index: usize, end: usize, source: Option<usize>, query: usize) -> usize {
        while index < end && !self.is(index, ",") && self.join_head(index).is_none() {
            if self.is(index, "ON") {
                let is_next =
                    |i: &usize| *i > index && (self.is(*i, ",") || self.is(*i, "ON") || self.join_head(*i).is_some());
                let stop = self.top_level(index..end).find(is_next).unwrap_or(end);
                self.read_groups(index + 1..stop, query);
                self.set_join(query, source, |join| join.on = Some(index + 1..stop));
                index = stop;
            } else if self.is(index, "USING") && self.is(index + 1, "(") {
                let close = self.close(index + 1).min(end);
                let columns: Vec<usize> = (index + 2..close).filter(|i| self.is_name(*i)).collect();
                if let Some(source) = source {
                    columns.iter().for_each(|column| self.roles[*column] = Role::Using(query, source));
                }
                self.set_join(query, source, |join| join.using = Some(columns));
                index = close + 1;
            } else {
                index = if self.is(index, "(") { self.close(index) + 1 } else { index + 1 };
            }
        }
        index
    }

    fn set_join(&mut self, query: usize, source: Option<usize>, change: impl FnOnce(&mut Join)) {
        if let Some(join) = source.and_then(|source| self.queries[query].sources[source].join.as_mut()) {
            change(join);
        }
    }
}
