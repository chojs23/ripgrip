//! Looks for mistakes in SQL before a server does.
//!
//! A wrong warning costs more than a missing one. So a check stays silent as soon as the answer
//! depends on something that is not known here, such as a table that the script creates itself.

mod calls;
mod joins;
mod kinds;
mod leftovers;
mod literals;
mod names;
mod results;
mod routines;
mod structure;
mod writes;

use std::{collections::HashSet, ops::Range};

use ripgrip_sql::{
    Edit, StatementKind, Token, Warning, inspect,
    outline::{Outline, Source, Span},
    routine::{Routine, StepKind},
    split, statement_kind, unknown_start,
};

pub use self::kinds::Check;
use self::names::distance;
use super::{Names, units};
use crate::{Catalog, Engine, complete::identifier};

/// Something in the SQL that is probably not what somebody wants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub check: Check,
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
                check: Check::ReadOnly,
                range: statement.range.start..statement.range.start + end,
                message: "This data source is read-only, so this statement fails.".into(),
                is_hint: false,
                fixes: Vec::new(),
            });
        }
        problems.extend(unknown_start(sql, dialect).map(|word| {
            let place = statement.range.start + word.start..statement.range.start + word.end;
            unknown_command(&text[place.clone()], place, engine)
        }));
        problems.extend(structure::check(catalog, engine, text, statement.range.clone()));
        problems.extend(check_names(catalog, engine, text, statement.range, &changed));
    }
    problems.sort_by_key(|problem| (problem.range.start, problem.range.end));
    problems
}

fn unknown_command(typed: &str, place: Range<usize>, engine: Engine) -> Problem {
    let usual: &[&str] = match engine {
        Engine::MongoDb => &["db", "show", "use"],
        Engine::DynamoDb => &["select", "insert", "update", "delete"],
        _ => &[
            "select", "insert", "update", "delete", "with", "create", "alter", "drop", "truncate", "explain", "begin",
            "commit", "rollback", "grant", "revoke",
        ],
    };
    let meant = usual.iter().filter_map(|word| Some((distance(typed, word)?, *word))).min();
    let fix = meant.map(|(_, word)| {
        let in_capitals = typed.chars().all(char::is_uppercase);
        let word = if in_capitals { word.to_uppercase() } else { word.to_owned() };
        Change::new(format!("Change to {word}"), vec![Edit { range: place.clone(), text: word }])
    });
    Problem {
        check: Check::UnknownStatement,
        range: place,
        message: format!("There is no command {typed}."),
        is_hint: false,
        fixes: fix.into_iter().collect(),
    }
}

/// The fixes of all problems of one kind in one change. Only those with a single way to fix them
/// are a part of it, as somebody has to pick one otherwise. `None` if this is not about several.
pub fn fix_all(problems: &[Problem], check: Check) -> Option<Change> {
    let mut edits: Vec<&Edit> = Vec::new();
    let mut count = 0;
    for problem in problems.iter().filter(|problem| problem.check == check) {
        let [fix] = &problem.fixes[..] else { continue };
        let overlaps = |edit: &Edit| {
            edits.iter().any(|other| edit.range.start < other.range.end && other.range.start < edit.range.end)
        };
        // What is left out here is still a problem afterwards, and can be fixed then.
        if !fix.edits.iter().any(overlaps) {
            edits.extend(&fix.edits);
            count += 1;
        }
    }
    (count > 1).then(|| Change::new(format!("Fix all {count} of this kind"), edits.into_iter().cloned().collect()))
}

/// The problems that need no names.
fn warnings(engine: Engine, text: &str) -> Vec<Problem> {
    let problem = |warning: Warning| {
        let fixes = warning.fix.map(|fix| Change::new(format!("Change to {}", fix.text.trim()), vec![fix]));
        let check = match (engine, warning.is_risky) {
            (Engine::Redis | Engine::MongoDb, _) => Check::RiskyCommand,
            (_, true) => Check::EveryRow,
            (_, false) => Check::NullComparison,
        };
        let fixes = fixes.into_iter().collect();
        Problem { check, range: warning.range, message: warning.message, is_hint: false, fixes }
    };
    inspect(text, engine.dialect()).into_iter().map(problem).collect()
}

fn check_names(
    catalog: Option<&Catalog>,
    engine: Engine,
    text: &str,
    statement: Range<usize>,
    changed: &HashSet<String>,
) -> Vec<Problem> {
    let mut problems = Vec::new();
    let (units, routine) = units(text, statement, engine);
    // In each part of a `MERGE` other rows are there, and the checks know nothing of that.
    for unit in units.iter().filter(|unit| !unit.outline.merges()) {
        let names = unit.names(engine, catalog).without(changed);
        Checker { names: &names, outline: &unit.outline, engine, problems: &mut problems }.run();
    }
    if let Some(routine) = routine {
        problems.extend(routines::check(catalog, engine, text, &routine, &units, changed));
    }
    problems
}

/// Tables that the script itself makes or changes. The catalog does not know what they are like
/// at the time a later statement runs.
pub(crate) fn changed_tables(text: &str, engine: Engine) -> HashSet<String> {
    let mut changed = HashSet::new();
    for statement in split(text, engine.dialect()) {
        // A routine often fills a temporary table of its own.
        if let Some(routine) = Routine::new(text, statement.range.clone(), engine.dialect()) {
            for step in routine.all_steps() {
                if matches!(step.kind, StepKind::Other) {
                    changed_by(text, step.range.clone(), engine, &mut changed);
                }
            }
        }
        changed_by(text, statement.range, engine, &mut changed);
    }
    changed
}

fn changed_by(text: &str, statement: Range<usize>, engine: Engine, changed: &mut HashSet<String>) {
    let words = Words::new(text, statement, engine);
    let (word, is) = (|index| words.str(index), |index, any: &[&str]| words.is_any(index, any));
    let tokens = &words.tokens;
    let is_change = is(0, &["CREATE", "ALTER", "DROP", "RENAME"]);
    // `ALTER TABLE a RENAME TO b`, and `RENAME TABLE a TO b, c TO d` in MySQL
    let renames = is(0, &["ALTER", "RENAME"]) && (0..tokens.len()).any(|index| is(index, &["RENAME"]));
    // `CREATE ALGORITHM = MERGE DEFINER = a@b SQL SECURITY INVOKER VIEW v`
    let kind = (0..tokens.len().min(20)).find(|index| is(*index, &["TABLE", "VIEW", "SYNONYM"]));
    for index in 0..tokens.len() {
        let names_table = is_change && kind == Some(index) || renames && is(index, &["TO"]);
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
        changed.insert(ripgrip_sql::unquote(word(name)).to_lowercase());
    }
}

/// The words of a statement that has no [`Outline`].
struct Words<'a> {
    text: &'a str,
    tokens: Vec<Token>,
}

impl<'a> Words<'a> {
    fn new(text: &'a str, statement: Range<usize>, engine: Engine) -> Self {
        let tokens = ripgrip_sql::tokenize(&text[statement.clone()], engine.dialect()).into_iter();
        let moved =
            |token: Token| Token { start: token.start + statement.start, end: token.end + statement.start, ..token };
        Self { text, tokens: tokens.filter(|token| !token.is_trivia()).map(moved).collect() }
    }

    fn str(&self, index: usize) -> &'a str {
        self.tokens.get(index).map_or("", |token| &self.text[token.range()])
    }

    fn is(&self, index: usize, word: &str) -> bool {
        self.str(index).eq_ignore_ascii_case(word)
    }

    fn is_any(&self, index: usize, words: &[&str]) -> bool {
        words.iter().any(|word| self.is(index, word))
    }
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
            self.hidden_columns(query);
            self.sides(query);
            self.same_names(query);
            self.aliases(query);
            self.limits(query);
        }
        for index in 0..self.outline.tokens.len() {
            self.column(index);
            self.comparison(index);
            self.compared_texts(index);
            self.call(index);
            self.words(index);
        }
        self.unused_ctes();
        self.unused_columns();
    }

    fn add(&mut self, check: Check, span: &Span, message: impl Into<String>, fixes: Vec<Change>) {
        let range = self.outline.range(span);
        self.problems.push(Problem { check, range, message: message.into(), is_hint: false, fixes });
    }

    /// For what works, but does nothing.
    fn hint(&mut self, check: Check, span: &Span, message: impl Into<String>, fixes: Vec<Change>) {
        self.add(check, span, message, fixes);
        if let Some(problem) = self.problems.last_mut() {
            problem.is_hint = true;
        }
    }

    /// Takes out everything from the end of one token to the end of another.
    fn cut(&self, after: usize, last: usize) -> Vec<Edit> {
        let range = self.outline.tokens[after].end..self.outline.tokens[last].end;
        vec![Edit { range, text: String::new() }]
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
