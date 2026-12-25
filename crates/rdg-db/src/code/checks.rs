//! Looks for mistakes in SQL before a server does.
//!
//! A wrong warning costs more than a missing one. So a check stays silent as soon as the answer
//! depends on something that is not known here, such as a table that the script creates itself.

use std::{collections::HashSet, ops::Range};

use rdg_sql::{
    Edit, StatementKind, TYPES, TokenKind, Warning, inspect,
    outline::{ClauseKind, Origin, Outline, Role, Source, Span},
    split, statement_kind,
};

use super::{
    Names, Thing,
    joins::{Side, conditions},
    names::Found,
};
use crate::{Catalog, ColumnInfo, Engine, complete::identifier, edit::quote};

/// Something in the SQL that is probably not what somebody wants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub range: Range<usize>,
    pub message: String,
    /// It works, but a part of it does nothing.
    pub is_hint: bool,
    pub fixes: Vec<Change>,
}

/// Another way to write a part of the SQL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub title: String,
    /// They do not overlap.
    pub edits: Vec<Edit>,
    /// The places in the new text that the user fills in, one after the other. Without any, the
    /// caret stays at its word.
    pub stops: Vec<Range<usize>>,
}

impl Change {
    pub(crate) fn new(title: impl Into<String>, edits: Vec<Edit>) -> Self {
        Self { title: title.into(), edits, stops: Vec::new() }
    }
}

/// The problems of a script, in the order of the text.
pub fn check(catalog: Option<&Catalog>, engine: Engine, text: &str, read_only: bool) -> Vec<Problem> {
    let dialect = engine.dialect();
    let mut problems = warnings(engine, text);
    let statements = split(text, dialect);
    let changed = changed_tables(text, engine);
    for statement in statements {
        let sql = &text[statement.range.clone()];
        if read_only && statement_kind(sql, dialect) == StatementKind::Write {
            let end = sql.find(char::is_whitespace).unwrap_or(sql.len());
            problems.push(Problem {
                range: statement.range.start..statement.range.start + end,
                message: "This data source is read-only, so this statement fails.".into(),
                is_hint: false,
                fixes: Vec::new(),
            });
        }
        problems.extend(check_names(catalog, engine, text, statement.range, &changed));
    }
    problems.sort_by_key(|problem| (problem.range.start, problem.range.end));
    problems
}

/// The problems that need no names.
fn warnings(engine: Engine, text: &str) -> Vec<Problem> {
    let problem = |warning: Warning| {
        let fixes = warning.fix.map(|fix| Change::new(format!("Change to {}", fix.text.trim()), vec![fix]));
        Problem { range: warning.range, message: warning.message, is_hint: false, fixes: fixes.into_iter().collect() }
    };
    inspect(text, engine.dialect()).into_iter().map(problem).collect()
}

/// The problems of one statement.
pub(crate) fn check_statement(
    catalog: Option<&Catalog>,
    engine: Engine,
    text: &str,
    statement: Range<usize>,
    changed: &HashSet<String>,
) -> Vec<Problem> {
    let start = statement.start;
    let mut problems = warnings(engine, &text[statement.clone()]);
    for problem in &mut problems {
        let edits = problem.fixes.iter_mut().flat_map(|fix| &mut fix.edits).map(|edit| &mut edit.range);
        for range in edits.chain([&mut problem.range]) {
            *range = range.start + start..range.end + start;
        }
    }
    problems.extend(check_names(catalog, engine, text, statement, changed));
    problems
}

fn check_names(
    catalog: Option<&Catalog>,
    engine: Engine,
    text: &str,
    statement: Range<usize>,
    changed: &HashSet<String>,
) -> Vec<Problem> {
    let mut problems = Vec::new();
    if let Some(outline) = Outline::new(text, statement, engine.dialect()) {
        let names = Names::new(&outline, engine, catalog).without(changed);
        Checker { names: &names, outline: &outline, engine, problems: &mut problems }.run();
    }
    problems
}

/// Tables that the script itself makes or changes. The catalog does not know what they are like
/// at the time a later statement runs.
pub(crate) fn changed_tables(text: &str, engine: Engine) -> HashSet<String> {
    let dialect = engine.dialect();
    let mut changed = HashSet::new();
    for statement in split(text, dialect) {
        let sql = &text[statement.range];
        let tokens: Vec<_> = rdg_sql::tokenize(sql, dialect).into_iter().filter(|token| !token.is_trivia()).collect();
        let word = |index: usize| tokens.get(index).map_or("", |token| &sql[token.range()]);
        let is = |index: usize, words: &[&str]| words.iter().any(|other| word(index).eq_ignore_ascii_case(other));
        let is_change = is(0, &["CREATE", "ALTER", "DROP"]);
        for index in 0..tokens.len() {
            let names_table = is_change && index < 8 && is(index, &["TABLE", "VIEW"]);
            // `SELECT … INTO new_table`
            if !names_table && !(is(0, &["SELECT", "WITH"]) && is(index, &["INTO"])) {
                continue;
            }
            let mut name = index + 1;
            while is(name, &["IF", "NOT", "EXISTS", "ONLY", "TEMP", "TEMPORARY", "TABLE", "UNLOGGED"]) {
                name += 1;
            }
            while word(name + 1) == "." {
                name += 2;
            }
            changed.insert(rdg_sql::unquote(word(name)).to_lowercase());
        }
    }
    changed
}

/// Whether the names of tables can mean another schema than the one of the connection.
fn is_elsewhere(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("pg_") || name.starts_with("sqlite_") || name == "dual"
}

const AGGREGATES: &[&str] = &[
    "count",
    "sum",
    "avg",
    "min",
    "max",
    "total",
    "group_concat",
    "string_agg",
    "array_agg",
    "json_agg",
    "jsonb_agg",
    "json_arrayagg",
    "json_objectagg",
    "json_group_array",
    "bool_and",
    "bool_or",
    "every",
    "bit_and",
    "bit_or",
    "stddev",
    "stddev_pop",
    "stddev_samp",
    "variance",
    "var_pop",
    "var_samp",
    "any_value",
];

/// MySQL only knows these as functions if the parenthesis follows without a space.
const NO_SPACE: &[&str] = &[
    "adddate",
    "bit_and",
    "bit_or",
    "bit_xor",
    "count",
    "curdate",
    "curtime",
    "date_add",
    "date_sub",
    "extract",
    "group_concat",
    "max",
    "mid",
    "min",
    "now",
    "position",
    "session_user",
    "std",
    "stddev",
    "stddev_pop",
    "stddev_samp",
    "subdate",
    "substr",
    "substring",
    "sum",
    "sysdate",
    "system_user",
    "trim",
    "variance",
    "var_pop",
    "var_samp",
];

/// Words with a meaning of their own in some places. The lexer takes them for names.
const WORDS: &[&str] = &[
    "against",
    "any",
    "array",
    "at",
    "binary",
    "boolean",
    "both",
    "century",
    "cube",
    "current",
    "current_catalog",
    "current_role",
    "current_schema",
    "day",
    "days",
    "decade",
    "div",
    "dow",
    "doy",
    "epoch",
    "exclude",
    "first",
    "following",
    "geometry",
    "glob",
    "groups",
    "hour",
    "hours",
    "isodow",
    "isoyear",
    "last",
    "leading",
    "localtime",
    "localtimestamp",
    "match",
    "maxvalue",
    "microsecond",
    "microseconds",
    "millennium",
    "milliseconds",
    "minute",
    "minutes",
    "mod",
    "mode",
    "month",
    "months",
    "nowait",
    "of",
    "ordinality",
    "others",
    "over",
    "preceding",
    "quarter",
    "range",
    "regexp",
    "respect",
    "rlike",
    "rollup",
    "second",
    "seconds",
    "separator",
    "session_user",
    "sets",
    "signed",
    "similar",
    "some",
    "sounds",
    "sysdate",
    "ties",
    "timezone",
    "trailing",
    "unbounded",
    "unknown",
    "unsigned",
    "user",
    "utc_date",
    "utc_time",
    "utc_timestamp",
    "varying",
    "week",
    "weeks",
    "within",
    "xor",
    "year",
    "years",
    "zone",
];

/// Columns that every table has without showing them.
fn is_hidden_column(engine: Engine, name: &str) -> bool {
    let hidden: &[&str] = match engine {
        Engine::Postgres => &["ctid", "xmin", "xmax", "cmin", "cmax", "tableoid", "oid"],
        Engine::Sqlite => &["rowid", "oid", "_rowid_", "rank"],
        _ => &[],
    };
    hidden.iter().any(|hidden| name.eq_ignore_ascii_case(hidden))
}

struct Checker<'a, 'b> {
    names: &'b Names<'a>,
    outline: &'b Outline<'a>,
    engine: Engine,
    problems: &'b mut Vec<Problem>,
}

impl<'a> Checker<'a, '_> {
    fn run(&mut self) {
        for query in 0..self.outline.queries.len() {
            self.tables(query);
            self.joins(query);
            self.values(query);
            self.assignments(query);
            self.grouping(query);
            self.sides(query);
        }
        for index in 0..self.outline.tokens.len() {
            self.column(index);
            self.words(index);
        }
        self.unused_ctes();
    }

    fn add(&mut self, span: &Span, message: impl Into<String>, fixes: Vec<Change>) {
        let range = self.outline.range(span);
        self.problems.push(Problem { range, message: message.into(), is_hint: false, fixes });
    }

    fn replace(&self, span: &Span, text: impl Into<String>) -> Vec<Edit> {
        vec![Edit { range: self.outline.range(span), text: text.into() }]
    }

    /// The label of a source, as SQL.
    fn label(&self, source: &Source) -> Option<String> {
        Some(identifier(self.engine, &self.outline.label(source)?))
    }

    fn similar(&self, token: usize, names: impl Iterator<Item = String>) -> Vec<Change> {
        let typed = self.outline.name(token);
        let mut close: Vec<(usize, String)> = names.filter_map(|name| Some((distance(&typed, &name)?, name))).collect();
        close.sort();
        close.dedup();
        let change = |(_, name): (usize, String)| {
            let name = identifier(self.engine, &name);
            Change::new(format!("Change to {name}"), self.replace(&(token..token + 1), name))
        };
        close.into_iter().take(3).map(change).collect()
    }

    // ------------------------------------------------------------------------
    // Names
    // ------------------------------------------------------------------------

    fn tables(&mut self, query: usize) {
        let Some(catalog) = self.names.catalog else { return };
        for source in &self.outline.queries[query].sources {
            let Origin::Table(names) = &source.origin else {
                if matches!(source.origin, Origin::Query(Some(_)))
                    && source.alias.is_none()
                    && self.engine == Engine::Mysql
                {
                    let end = self.outline.range(&source.span).end;
                    let fix = Edit { range: end..end, text: " AS t".into() };
                    let fixes = vec![Change::new("Add AS t", vec![fix])];
                    self.add(&source.span, "MySQL needs a name for this subquery.", fixes);
                }
                continue;
            };
            let Some(&token) = names.last() else { continue };
            if self.names.cte(source).is_some() {
                continue;
            }
            if let Some((_, table)) = self.names.table(source) {
                self.spelling(token, &table.name, "table");
                continue;
            }
            let name = self.outline.name(token);
            let schema = names.iter().rev().nth(1).map(|schema| self.outline.name(*schema));
            // The catalog leaves out the schemas of the server itself.
            let is_known = schema.as_ref().is_none_or(|schema| catalog.schema(schema).is_some());
            if !is_known || self.names.is_changed(&name) || is_elsewhere(&name) || catalog.schemas.is_empty() {
                continue;
            }
            let schemas = match &schema {
                Some(schema) => catalog.schema(schema),
                None => catalog.default_schema.as_deref().and_then(|schema| catalog.schema(schema)),
            };
            let tables = schemas.into_iter().flat_map(|schema| schema.tables.iter().map(|table| table.name.clone()));
            let ctes = self.outline.ctes.iter().map(|cte| self.outline.name(cte.name));
            let fixes = self.similar(token, tables.chain(ctes));
            let place = schema.map(|schema| format!(" in {schema}")).unwrap_or_default();
            self.add(&(token..token + 1), format!("There is no table or view {name}{place}."), fixes);
        }
    }

    /// PostgreSQL turns names without quotes into lower case, and then does not find these.
    fn spelling(&mut self, token: usize, name: &str, what: &str) {
        let typed = self.outline.str(token);
        let is_plain = self.outline.tokens[token].kind == TokenKind::Ident;
        if self.engine != Engine::Postgres
            || typed.to_lowercase() == name
            || !is_plain && self.outline.name(token) == name
        {
            return;
        }
        let quoted = quote(self.engine, name);
        let fixes = vec![Change::new(format!("Change to {quoted}"), self.replace(&(token..token + 1), &*quoted))];
        self.add(&(token..token + 1), format!("PostgreSQL only finds this {what} as {quoted}."), fixes);
    }

    fn column(&mut self, index: usize) {
        if !self.outline.is_name(index) || !self.is_column(index) {
            return;
        }
        let name = self.outline.name(index);
        let (found, target) = match self.outline.role(index) {
            Role::TargetColumn(query) => {
                (self.names.target_column(query, index), self.outline.queries[query].target.map(|t| (query, t)))
            }
            Role::Using(query, source) => (self.names.in_source(query, source, &name), Some((query, source))),
            _ if self.names.is_qualified(index) => {
                (self.names.column(index), self.names.source(&self.outline.name(index - 2), index))
            }
            _ => (self.names.column(index), None),
        };
        match found {
            Found::Field(field) => {
                if let (Some(Thing::Column { .. }), Some(info)) = (field.thing, field.info)
                    && info.name.eq_ignore_ascii_case(&name)
                {
                    self.spelling(index, &info.name, "column");
                }
            }
            Found::Several(query, sources) => {
                let sources: Vec<&Source> = sources.iter().map(|s| &self.outline.queries[query].sources[*s]).collect();
                let labels: Vec<String> = sources.into_iter().filter_map(|source| self.label(source)).collect();
                let at = self.outline.tokens[index].start;
                let change = |label: &String| {
                    Change::new(
                        format!("Change to {label}.{}", self.outline.str(index)),
                        vec![Edit { range: at..at, text: format!("{label}.") }],
                    )
                };
                let fixes = labels.iter().map(change).collect();
                self.add(&(index..index + 1), format!("{name} could be from {}.", labels.join(" or ")), fixes);
            }
            Found::Missing if is_hidden_column(self.engine, &name) || self.is_whole_row(index) => {}
            Found::Missing => {
                let (message, fixes) = match target {
                    Some((query, source)) => {
                        let fields = self.names.fields(query, source);
                        let columns = fields.iter().flat_map(|fields| fields.iter().filter_map(|f| f.name.clone()));
                        let fixes = self.similar(index, columns);
                        let source = &self.outline.queries[query].sources[source];
                        let owner = match &source.origin {
                            Origin::Table(names) => names.last().map(|name| self.outline.name(*name)),
                            _ => self.outline.label(source),
                        };
                        (format!("{} has no column {name}.", owner.unwrap_or("The subquery".into())), fixes)
                    }
                    None => {
                        let fixes = self.similar(index, self.names.visible(index).into_iter());
                        (self.missing(index, &name), fixes)
                    }
                };
                self.add(&(index..index + 1), message, fixes);
            }
            Found::NoSource => {
                let qualifier = index - 2;
                let labels = self.names.labels(index);
                let message = format!("Nothing in FROM is called {}.", self.outline.name(qualifier));
                let fixes = self.similar(qualifier, labels.into_iter());
                self.add(&(qualifier..qualifier + 1), message, fixes);
            }
            Found::Unclear => {}
        }
    }

    fn missing(&self, index: usize, name: &str) -> String {
        let is_alias = self.outline.query_at(index).is_some_and(|query| {
            let mut items = self.outline.queries[query].items.iter().filter_map(|item| item.alias);
            items.any(|alias| self.outline.name(alias).eq_ignore_ascii_case(name))
        });
        if is_alias {
            return format!("{name} is the name of a result column, which only GROUP BY, HAVING and ORDER BY can use.");
        }
        format!("There is no column {name}.")
    }

    /// `SELECT count(t) FROM t` is about whole rows.
    fn is_whole_row(&self, index: usize) -> bool {
        let is_label = self.names.source(&self.outline.name(index), index).is_some();
        is_label && !self.names.is_qualified(index)
    }

    /// Whether a name can only be a column. Many words of SQL look like names here.
    fn is_column(&self, index: usize) -> bool {
        let outline = self.outline;
        match outline.role(index) {
            Role::TargetColumn(_) | Role::Using(..) => return true,
            Role::Used => {}
            _ => return false,
        }
        let is_qualified = self.names.is_qualified(index);
        if is_qualified && !outline.is_name(index - 2) || !is_qualified && outline.is(index.wrapping_sub(1), ".") {
            return false;
        }
        // The first name of `schema.table.column`.
        let mut first = index;
        while first >= 2 && outline.is(first - 1, ".") && outline.is_name(first - 2) {
            first -= 2;
        }
        let after = &outline.text[outline.tokens[index].end..];
        let after = after.trim_start();
        if after.starts_with(['(', '.']) || after.starts_with("=>") || after.starts_with(":=") {
            return false;
        }
        let kind = |index: usize| outline.tokens.get(index).map(|token| token.kind);
        let is_used_name = |index: usize| outline.is_name(index) && outline.role(index) == Role::Used;
        // No column stands right next to one of these. Then it is a word of some syntax.
        if is_used_name(index + 1)
            || kind(index + 1) == Some(TokenKind::String) && outline.role(index + 1) == Role::Used
        {
            return false;
        }
        if let Some(before) = first.checked_sub(1) {
            let is_value = matches!(kind(before), Some(TokenKind::Number | TokenKind::String | TokenKind::Param));
            let words =
                ["::", ")", "AS", "COLLATE", "OVER", "USING", "IS", "INTERVAL", "NULLS", "WITH", "CONSTRAINT", "SET"];
            if is_value || is_used_name(before) || outline.is_any(before, &words) {
                return false;
            }
            if outline.is(before, "(") && before > 0 {
                let is_unit = outline.is(index + 1, "FROM") && outline.is_name(before - 1);
                if is_unit || outline.is_any(before - 1, &["OVER", "INDEX", "KEY", "PARTITION"]) {
                    return false;
                }
            }
        }
        let name = outline.name(index);
        if !is_qualified && WORDS.iter().chain(TYPES).any(|word| name.eq_ignore_ascii_case(word)) {
            return false;
        }
        let Some(query) = outline.query_at(index) else { return false };
        match outline.clause_at(query, index).map(|clause| clause.kind) {
            // Only its conditions have columns.
            Some(ClauseKind::From) => outline.queries[query].sources.iter().any(|source| {
                let on = source.join.as_ref().and_then(|join| join.on.as_ref());
                on.is_some_and(|on| on.contains(&index))
            }),
            Some(ClauseKind::Window | ClauseKind::Limit | ClauseKind::Other | ClauseKind::Target) | None => false,
            Some(_) => true,
        }
    }

    fn unused_ctes(&mut self) {
        let outline = self.outline;
        for (position, cte) in outline.ctes.iter().enumerate() {
            let Some(query) = cte.query else { continue };
            // A write happens in any case.
            let is_write = !outline.is_any(outline.queries[query].span.start, &["SELECT", "VALUES", "WITH"]);
            let mut sources = outline.queries.iter().flat_map(|query| &query.sources);
            if is_write || sources.any(|source| self.names.cte(source) == Some(position)) {
                continue;
            }
            let place = cte.name..cte.name + 1;
            let fixes = remove_cte(outline, position).map(|edit| Change::new("Remove it", vec![edit]));
            self.problems.push(Problem {
                range: outline.range(&place),
                message: format!("Nothing uses {}.", outline.name(cte.name)),
                is_hint: true,
                fixes: fixes.into_iter().collect(),
            });
        }
    }

    // ------------------------------------------------------------------------
    // Joins and conditions
    // ------------------------------------------------------------------------

    fn joins(&mut self, query: usize) {
        let own = &self.outline.queries[query];
        let needs_condition = |source: &Source| {
            source.join.as_ref().is_some_and(|join| {
                let is_free = join.is_natural
                    || self.outline.is_any(join.head.start, &["CROSS", "STRAIGHT_JOIN"])
                    || join.on.is_some()
                    || join.using.is_some();
                !is_free
            })
        };
        // In `a JOIN b JOIN c ON … ON …` every condition comes at the end.
        let Some(from) = own.clauses.iter().find(|clause| matches!(clause.kind, ClauseKind::From | ClauseKind::Target))
        else {
            return;
        };
        let conditions_written =
            from.body.clone().filter(|index| self.outline.is_any(*index, &["ON", "USING"])).count();
        let read = own.sources.iter().filter_map(|source| source.join.as_ref());
        let conditions_read = read.filter(|join| join.on.is_some() || join.using.is_some()).count();
        if conditions_written != conditions_read {
            return;
        }
        for (position, source) in own.sources.iter().enumerate().filter(|(_, source)| needs_condition(source)) {
            let end = self.outline.range(&(source.span.start..source.alias.map_or(source.span.end, |a| a + 1))).end;
            let joined = Side::new(self.names, query, position);
            let others = (0..position).filter_map(|other| Side::new(self.names, query, other));
            let found = others.filter_map(|other| Some(conditions(self.engine, joined.as_ref()?, &other))).flatten();
            let on = self.names.word("ON");
            let change = |condition: String| {
                Change::new(
                    format!("Add ON {condition}"),
                    vec![Edit { range: end..end, text: format!(" {on} {condition}") }],
                )
            };
            let fixes = found.map(change).collect();
            let message = match self.engine {
                Engine::Postgres => "This join needs a condition: ON or USING.".to_owned(),
                _ => "Without ON, this joins every row with every other one.".to_owned(),
            };
            let head = source.join.as_ref().expect("it is a join").head.clone();
            self.add(&(head.start..source.span.end), message, fixes);
        }
    }

    /// Checks that only need a few words next to each other.
    fn words(&mut self, index: usize) {
        let outline = self.outline;
        if outline.is(index, "ELSE") && outline.is(index + 1, "NULL") && outline.is(index + 2, "END") {
            let start = outline.tokens[index].start;
            let edit = Edit { range: start..outline.tokens[index + 2].start, text: String::new() };
            self.problems.push(Problem {
                range: outline.range(&(index..index + 2)),
                message: "CASE gives NULL without this as well.".into(),
                is_hint: true,
                fixes: vec![Change::new("Remove it", vec![edit])],
            });
        }
        let is_call = outline.is_name(index) && outline.is(index + 1, "(") && !outline.is(index.wrapping_sub(1), ".");
        if is_call && self.engine == Engine::Mysql {
            let gap = outline.tokens[index].end..outline.tokens[index + 1].start;
            if !gap.is_empty() && NO_SPACE.iter().any(|name| outline.is(index, name)) {
                let fix = Change::new("Remove the space", vec![Edit { range: gap, text: String::new() }]);
                let message =
                    format!("MySQL does not accept a space between {} and its parenthesis.", outline.str(index));
                self.add(&(index..index + 2), message, vec![fix]);
            }
        }
        if is_call
            && self.is_aggregate(index)
            && let Some(query) = outline.query_at(index)
            && outline.clause_at(query, index).is_some_and(|clause| clause.kind == ClauseKind::Where)
        {
            let message = "WHERE picks rows before they are grouped. Put this condition into HAVING.";
            self.add(&(index..outline.close(index + 1) + 1), message, Vec::new());
        }
        self.comparison(index);
    }

    /// `a = a`, which is easy to write by accident when a table is joined with itself.
    fn comparison(&mut self, index: usize) {
        let outline = self.outline;
        let is_operator = |index: usize| {
            outline.tokens.get(index).is_some_and(|token| token.kind == TokenKind::Operator && !outline.is(index, "."))
        };
        if !outline.is(index, "=") || index == 0 || is_operator(index - 1) || is_operator(index + 1) {
            return;
        }
        let Some(query) = outline.query_at(index) else { return };
        let clause = outline.clause_at(query, index).map(|clause| clause.kind);
        if !matches!(clause, Some(ClauseKind::Where | ClauseKind::From | ClauseKind::Having)) {
            return;
        }
        let (mut start, mut end) = (index - 1, index + 1);
        while start >= 2 && outline.is(start - 1, ".") {
            start -= 2;
        }
        while outline.is(end + 1, ".") {
            end += 2;
        }
        let starts = ["WHERE", "ON", "HAVING", "AND", "OR", "NOT", "("];
        let ends = ["AND", "OR", ")", "GROUP", "ORDER", "LIMIT", "HAVING", ""];
        if start == 0 || !outline.is_any(start - 1, &starts) || !outline.is_any(end + 1, &ends) {
            return;
        }
        let (left, right) = (outline.slice(&(start..index)), outline.slice(&(index + 1..end + 1)));
        let kinds = (outline.tokens[index - 1].kind, outline.tokens.get(index + 1).map(|token| token.kind));
        let is_literal = |kind: TokenKind| matches!(kind, TokenKind::Number | TokenKind::String);
        let message = match kinds {
            // `1 = 1` is often written on purpose.
            (TokenKind::Number, _) if left == "1" && right == "1" => return,
            (a, Some(b)) if is_literal(a) && is_literal(b) => {
                "This compares two fixed values, so it is the same for every row."
            }
            (a, Some(_)) if !is_literal(a) && left.eq_ignore_ascii_case(right) => "This compares a value with itself.",
            _ => return,
        };
        if outline.is_name(index - 1) || is_literal(outline.tokens[index - 1].kind) {
            self.add(&(start..end + 1), message, Vec::new());
        }
    }

    // ------------------------------------------------------------------------
    // Writes
    // ------------------------------------------------------------------------

    fn values(&mut self, query: usize) {
        let own = &self.outline.queries[query];
        if !self.outline.is_any(own.span.start, &["INSERT", "REPLACE"]) {
            return;
        }
        let Some(target) = own.target else { return };
        let fields = self.names.fields(query, target);
        self.repeated(&own.columns.iter().filter(|column| column.len() == 1).map(|c| c.start).collect::<Vec<_>>());

        let columns: Option<Vec<Option<&ColumnInfo>>> = if own.columns.is_empty() {
            // How many values a row needs without a list of columns depends on the server.
            let all = fields.map(|fields| fields.iter().map(|field| field.info).collect::<Vec<_>>());
            all.map(|mut all| {
                all.retain(|info| self.engine != Engine::Sqlite || info.is_none_or(|info| !info.generated));
                all
            })
        } else {
            let info = |column: &Span| {
                let name = self.outline.name(column.end - 1);
                fields.as_ref()?.iter().find(|field| field.is(&name))?.info
            };
            Some(own.columns.iter().map(info).collect())
        };
        let Some(columns) = columns else { return };
        // PostgreSQL fills in what is missing at the end.
        let can_be_short = own.columns.is_empty() && self.engine == Engine::Postgres;
        let fits = |count: usize| count == columns.len() || can_be_short && count < columns.len();
        let count = |count: usize, what: &str| format!("{count} {what}{}", if count == 1 { "" } else { "s" });
        let expected = count(columns.len(), "column");
        for row in &own.rows {
            if row.is_empty() {
                continue;
            }
            if !fits(row.len()) {
                let place = row[0].start..row[row.len() - 1].end;
                self.add(&place, format!("{} for {expected}.", count(row.len(), "value")), Vec::new());
                continue;
            }
            for (value, info) in row.iter().zip(&columns) {
                if let Some(info) = info {
                    self.assigned(value, info, true);
                }
            }
        }
        if let Some(select) = own.select
            && let Some(result) = self.names.result(select)
            && !fits(result.len())
        {
            let head = self.outline.queries[select].span.start;
            self.add(&(head..head + 1), format!("{} for {expected}.", count(result.len(), "value")), Vec::new());
        }
    }

    fn assignments(&mut self, query: usize) {
        let own = &self.outline.queries[query];
        let mut written = Vec::new();
        for clause in own.clauses.iter().filter(|clause| clause.kind == ClauseKind::Set) {
            for part in self.outline.list(clause.body.clone()) {
                let Some(equals) = self.outline.top_level(part.clone()).find(|index| self.outline.is(*index, "="))
                else {
                    continue;
                };
                let column = equals - 1;
                if !self.outline.is_name(column) {
                    continue;
                }
                if equals - part.start == 1 {
                    written.push(column);
                }
                if let Found::Field(field) = self.names.target_column(query, column)
                    && let Some(info) = field.info
                {
                    self.assigned(&(equals + 1..part.end), info, false);
                }
            }
        }
        self.repeated(&written);
    }

    /// Checks a value that goes into a column.
    fn assigned(&mut self, value: &Span, info: &ColumnInfo, is_insert: bool) {
        if value.is_empty() || self.outline.is(value.start, "DEFAULT") {
            return;
        }
        if info.generated {
            let message = format!("The database computes {} itself.", info.name);
            return self.add(value, message, Vec::new());
        }
        let is_null = value.len() == 1 && self.outline.is(value.start, "NULL");
        // These get a number instead.
        let is_numbered = is_insert && (info.identity || info.primary_key && self.engine == Engine::Sqlite);
        // Some versions of MySQL put the current time there.
        let is_time = self.engine == Engine::Mysql && info.type_name.to_ascii_lowercase().starts_with("timestamp");
        if is_null && info.not_null && !is_numbered && !is_time {
            self.add(value, format!("{} cannot be NULL.", info.name), Vec::new());
        }
    }

    fn repeated(&mut self, columns: &[usize]) {
        let mut seen = HashSet::new();
        for &column in columns {
            let name = self.outline.name(column);
            if !seen.insert(name.to_lowercase()) {
                self.add(&(column..column + 1), format!("{name} is there twice."), Vec::new());
            }
        }
    }

    // ------------------------------------------------------------------------
    // Results
    // ------------------------------------------------------------------------

    fn sides(&mut self, query: usize) {
        let own = &self.outline.queries[query];
        let Some(first) = own.set.filter(|first| *first != query) else { return };
        if let (Some(expected), Some(own_result)) = (self.names.result(first), self.names.result(query))
            && expected.len() != own_result.len()
        {
            let message = format!("This side has {} columns, and the first one {}.", own_result.len(), expected.len());
            self.add(&(own.span.start..own.span.start + 1), message, Vec::new());
        }
    }

    fn is_aggregate(&self, index: usize) -> bool {
        let outline = self.outline;
        let close = outline.close(index + 1);
        let is_known = AGGREGATES.iter().any(|name| outline.is(index, name));
        // With two values these are the smaller and the larger one of them in SQLite.
        let is_scalar = outline.is_any(index, &["min", "max"]) && outline.list(index + 2..close).len() > 1;
        is_known && !is_scalar && !outline.is(close + 1, "OVER")
    }

    /// Finds columns next to a group that differ from row to row in it.
    fn grouping(&mut self, query: usize) {
        let outline = self.outline;
        let own = &outline.queries[query];
        // SQLite takes any row. MySQL also knows what follows from the conditions of a join.
        let is_strict = match self.engine {
            Engine::Postgres => true,
            Engine::Mysql => own.sources.len() == 1,
            _ => false,
        };
        let select = own.clauses.iter().find(|clause| clause.kind == ClauseKind::Select);
        let (true, Some(select)) = (is_strict, select) else { return };
        let is_own = |index: &usize| outline.query_at(*index) == Some(query);
        let group = own.clauses.iter().find(|clause| clause.kind == ClauseKind::Group);
        let calls = |index: &usize| is_own(index) && outline.is_name(*index) && outline.is(index + 1, "(");
        let has_aggregate = select.body.clone().filter(calls).any(|index| self.is_aggregate(index));
        if group.is_none() && !has_aggregate || select.body.clone().any(|index| outline.is(index, "OVER")) {
            return;
        }
        let body = group.map(|group| group.body.clone()).unwrap_or_default();
        let grouped: Vec<Thing> = body.clone().filter_map(|index| self.names.thing(index)).collect();
        let is_key = |source: usize| {
            let table = self.names.table(&own.sources[source]);
            let is_grouped = |column: &&ColumnInfo| {
                let named =
                    |thing: &Thing| matches!(thing, Thing::Column { name, .. } if *name == column.name.to_lowercase());
                grouped.iter().any(named)
            };
            // Without knowing the table, it could be grouped by its key.
            table.is_none_or(|(_, table)| {
                let mut keys = table.columns.iter().filter(|column| column.primary_key).peekable();
                keys.peek().is_some() && keys.all(|key| is_grouped(&key))
            })
        };
        if (0..own.sources.len()).any(is_key) {
            return;
        }
        for (position, item) in own.items.iter().enumerate() {
            let is_named = item.alias.is_some_and(|alias| grouped.contains(&Thing::Named(alias)));
            let number = (position + 1).to_string();
            if is_named || outline.list(body.clone()).iter().any(|part| outline.slice(part) == number) {
                continue;
            }
            let mut index = item.value.start;
            while index < item.value.end {
                if outline.is_name(index) && outline.is(index + 1, "(") && self.is_aggregate(index) {
                    index = outline.close(index + 1) + 1;
                    if outline.is(index, "FILTER") {
                        index = outline.close(index + 1) + 1;
                    }
                    continue;
                }
                let is_column = is_own(&index) && outline.is_name(index) && self.is_column(index);
                if is_column
                    && let Found::Field(field) = self.names.column(index)
                    && let Some(thing) = field.thing
                    && !grouped.contains(&thing)
                {
                    let start = if self.names.is_qualified(index) { index - 2 } else { index };
                    let place = start..index + 1;
                    let fix = |group: &Range<usize>| {
                        let end = outline.range(group).end;
                        let text = format!(", {}", outline.slice(&place));
                        Change::new(
                            format!("Add {} to GROUP BY", outline.slice(&place)),
                            vec![Edit { range: end..end, text }],
                        )
                    };
                    let fixes = group.map(|group| fix(&group.body)).into_iter().collect();
                    let message = match group {
                        Some(_) => "This is neither in GROUP BY nor in a function such as max().",
                        None => "This needs GROUP BY, as another column is about all rows together.",
                    };
                    self.add(&place, message, fixes);
                }
                index += 1;
            }
        }
    }
}

/// Takes a CTE out of a statement, with `WITH` if it is the only one there.
pub(crate) fn remove_cte(outline: &Outline, position: usize) -> Option<Edit> {
    let cte = &outline.ctes[position];
    let start = outline.tokens[cte.name].start;
    if outline.is(cte.span.end, ",") {
        return Some(Edit { range: start..outline.tokens.get(cte.span.end + 1)?.start, text: String::new() });
    }
    let before = cte.name.checked_sub(1)?;
    if outline.is(before, ",") {
        return Some(Edit { range: outline.tokens[before].start..outline.range(&cte.span).end, text: String::new() });
    }
    let with = if outline.is(before, "RECURSIVE") { before - 1 } else { before };
    let next = outline.tokens.get(cte.span.end)?.start;
    Some(Edit { range: outline.tokens[with].start..next, text: String::new() })
}

/// How many letters have to change to get from one name to the other, if that is only a few.
fn distance(a: &str, b: &str) -> Option<usize> {
    let (a, b): (Vec<char>, Vec<char>) = (a.to_lowercase().chars().collect(), b.to_lowercase().chars().collect());
    let limit = (a.len().max(b.len()) / 3).min(3);
    if a.len().abs_diff(b.len()) > limit {
        return None;
    }
    let mut before: Vec<usize> = (0..=b.len()).collect();
    let mut last: Vec<usize> = Vec::new();
    for (i, letter) in a.iter().enumerate() {
        let mut row = vec![i + 1];
        for (j, other) in b.iter().enumerate() {
            let mut cost = (before[j] + usize::from(letter != other)).min(before[j + 1] + 1).min(row[j] + 1);
            // Two letters in the wrong order are one mistake.
            if i > 0 && j > 0 && *letter == b[j - 1] && a[i - 1] == *other {
                cost = cost.min(last[j - 1] + 1);
            }
            row.push(cost);
        }
        last = std::mem::replace(&mut before, row);
    }
    Some(before[b.len()]).filter(|cost| *cost <= limit)
}
