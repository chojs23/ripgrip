//! Mistakes in the body of a routine that are about more than one piece of its SQL.

use std::{collections::HashSet, ops::Range};

use ripgrip_sql::{
    Edit, StatementKind, TYPES, TokenKind,
    outline::{ClauseKind, Role},
    routine::{Returns, Routine, RoutineKind, Step, StepKind, Variable, VariableKind},
    statement_kind, tokenize, unquote,
};

use super::{Change, Check, Checker, Problem, names::distance};
use crate::{
    Catalog, Engine,
    code::{Unit, names::Found},
};

impl Checker<'_, '_> {
    /// A name that is a column and a variable at once. Each server does something else with it.
    pub(super) fn conflict(&mut self, index: usize) {
        let Some(routine) = self.names.routine.filter(|routine| !routine.has_conflict_rule) else { return };
        let outline = self.outline;
        let clause = outline.clause_of(index);
        // Only columns can follow `ON CONFLICT`, but PostgreSQL looks for variables there as well.
        let mut before = (0..index).rev().skip_while(|index| outline.is_name(*index) || outline.is(*index, ","));
        let is_key = before.next().is_some_and(|open| open > 0 && outline.is(open - 1, "CONFLICT"));
        let is_free = outline.role(index) == Role::Used && !self.names.is_qualified(index);
        if !is_free && !is_key || clause.is_none_or(|clause| clause == ClauseKind::Values) {
            return;
        }
        let Some(variable) = self.names.variable(index).map(|index| &routine.variables[index]) else { return };
        if matches!(variable.kind, VariableKind::Given | VariableKind::Label) {
            return;
        }
        let Found::Field(_) = self.names.column_only(index) else { return };
        let Some((query, source)) = self.names.owner(index) else { return };
        // Nobody knows the columns of some tables, and then this was only a guess.
        if self.names.fields(query, source).is_none() {
            return;
        }
        let own = &outline.queries[query];
        let name = outline.name(index);
        let is_insert = |query: usize| outline.is_any(outline.queries[query].span.start, &["INSERT", "REPLACE"]);
        let message = match self.engine {
            Engine::Postgres if routine.is_plain_sql => return,
            // It takes the column, also outside of a query's own clauses. For Redshift, nobody has written down
            // what it does.
            Engine::Cockroach | Engine::Redshift => return,
            // The name of a result column is fine there.
            Engine::Postgres if clause == Some(ClauseKind::Order) => return,
            Engine::Postgres => format!("{name} is a column and a variable here, and PostgreSQL refuses that."),
            // Elsewhere it can well be the variable that is meant.
            _ if !matches!(clause, Some(ClauseKind::Select | ClauseKind::Group | ClauseKind::Order))
                || is_insert(query)
                || own.parent.is_some_and(is_insert) =>
            {
                return;
            }
            _ => format!("{name} is the variable here, and not the column."),
        };
        let mut fixes = Vec::new();
        let at = outline.tokens[index].start;
        let mut offer = |front: &str| {
            let edits = vec![Edit { range: at..at, text: format!("{front}.") }];
            fixes.push(Change::new(format!("Change to {front}.{}", outline.str(index)), edits));
        };
        // A longer name would be an error there.
        if is_key {
            return self.add(Check::VariableConflict, &(index..index + 1), message, Vec::new());
        }
        if let Some(label) = self.label(&own.sources[source]) {
            offer(&label);
        }
        let is_of_routine = matches!(variable.kind, VariableKind::Parameter | VariableKind::Output);
        if let Some(name) = routine.name.as_ref().filter(|_| is_of_routine && self.engine == Engine::Postgres) {
            offer(&crate::complete::identifier(self.engine, name));
        }
        self.add(Check::VariableConflict, &(index..index + 1), message, fixes);
    }

    /// `id = id` where one of them was meant to be the parameter. Both sides are single names.
    pub(super) fn both_the_same(&self, left: usize, right: usize) -> Option<(&'static str, Vec<Change>)> {
        let routine = self.names.routine?;
        let is_same = self.outline.name(left).eq_ignore_ascii_case(&self.outline.name(right));
        self.names.variable(right).filter(|_| is_same && !self.names.is_qualified(right))?;
        let (message, index, front) = match self.engine {
            Engine::Postgres if !routine.is_plain_sql => return None,
            Engine::Postgres => ("Both are the column here, and not the parameter.", right, routine.name.clone()),
            _ if self.names.is_qualified(left) => return None,
            _ => {
                let owner = self.names.owner(left);
                let label = owner.and_then(|(query, source)| self.label(&self.outline.queries[query].sources[source]));
                ("Both are the variable here, and not the column.", left, label)
            }
        };
        let at = self.outline.tokens[index].start;
        let fix = front.map(|front| {
            let edits = vec![Edit { range: at..at, text: format!("{front}.") }];
            Change::new(format!("Change to {front}.{}", self.outline.str(index)), edits)
        });
        Some((message, fix.into_iter().collect()))
    }
}

pub(super) fn check(
    catalog: Option<&Catalog>,
    engine: Engine,
    text: &str,
    routine: &Routine,
    units: &[Unit],
    changed: &HashSet<String>,
) -> Vec<Problem> {
    let mut checker = RoutineChecker { engine, text, routine, problems: Vec::new() };
    checker.names();
    if let Some(catalog) = catalog {
        checker.fields(catalog, changed);
    }
    checker.repeated();
    checker.unused();
    checker.steps(units);
    if !routine.is_plain_sql {
        let falls = checker.falls(&routine.steps);
        checker.returns(falls);
    }
    checker.problems
}

struct RoutineChecker<'a> {
    engine: Engine,
    text: &'a str,
    routine: &'a Routine,
    problems: Vec<Problem>,
}

impl RoutineChecker<'_> {
    fn add(&mut self, check: Check, range: Range<usize>, message: impl Into<String>, fixes: Vec<Change>) {
        self.problems.push(Problem { check, range, message: message.into(), is_hint: false, fixes });
    }

    fn hint(&mut self, check: Check, range: Range<usize>, message: impl Into<String>) {
        self.problems.push(Problem { check, range, message: message.into(), is_hint: true, fixes: Vec::new() });
    }

    /// Variables that get a value without being there.
    fn names(&mut self) {
        let routine = self.routine;
        let steps = routine.all_steps();
        let is_target = |place: &Range<usize>| {
            steps.iter().any(|step| matches!(&step.kind, StepKind::Query { into, .. } if into.contains(place)))
        };
        for place in &routine.mentions {
            let name = unquote(&self.text[place.clone()]);
            if routine.variable(&name, place.start).is_some() {
                continue;
            }
            let own = routine.variables.iter().filter(|variable| variable.scope.contains(&place.start));
            let fixes = similar(place, &name, own.map(|variable| variable.name.as_str()));
            // MySQL has hundreds of settings that `SET` can change as well.
            if self.engine != Engine::Postgres && !is_target(place) && fixes.is_empty() {
                continue;
            }
            self.add(Check::UnknownName, place.clone(), format!("There is no variable {name}."), fixes);
        }
    }

    /// Columns that get a value, but that the row of the variable does not have.
    fn fields(&mut self, catalog: &Catalog, changed: &HashSet<String>) {
        for (row, place) in &self.routine.fields {
            let variable = self.routine.variable(&unquote(&self.text[row.clone()]), row.start);
            let table = variable.and_then(|variable| self.routine.variables[variable].row_of.as_ref());
            let Some((schema, table)) = table.filter(|(_, table)| !changed.contains(&table.to_lowercase())) else {
                continue;
            };
            let known = catalog.table(schema.as_deref(), table).filter(|(_, table)| !table.is_brief);
            let Some((_, table)) = known else { continue };
            let name = unquote(&self.text[place.clone()]);
            if table.columns.iter().all(|column| !column.name.eq_ignore_ascii_case(&name)) {
                let fixes = similar(place, &name, table.columns.iter().map(|column| column.name.as_str()));
                let message = format!("{} has no column {name}.", table.name);
                self.add(Check::UnknownName, place.clone(), message, fixes);
            }
        }
    }

    fn repeated(&mut self) {
        let is_own = |variable: &&Variable| {
            variable.place.is_some() && !matches!(variable.kind, VariableKind::Loop | VariableKind::Condition)
        };
        let mut seen = HashSet::new();
        for variable in self.routine.variables.iter().filter(is_own) {
            // Two of the same block end at the same place.
            let is_of_head = matches!(variable.kind, VariableKind::Parameter | VariableKind::Output);
            if !seen.insert((variable.name.to_lowercase(), variable.scope.end, is_of_head)) {
                let message = format!("{} is declared twice.", variable.name);
                self.add(Check::RepeatedVariable, variable.place.clone().expect("a declared one"), message, Vec::new());
            }
        }
    }

    fn unused(&mut self) {
        let routine = self.routine;
        let body = &self.text[routine.body.clone()];
        let words: Vec<(usize, String)> = tokenize(body, self.engine.dialect())
            .into_iter()
            .filter(|token| matches!(token.kind, TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::Keyword))
            .map(|token| (routine.body.start + token.start, unquote(&body[token.range()]).to_lowercase()))
            .collect();
        // `$1` and a query that is put together from texts can use a parameter without its name.
        let uses_numbers = body.contains("$1") || body.contains("$2");
        for variable in &routine.variables {
            let Some(place) = &variable.place else { continue };
            let is_parameter = variable.kind == VariableKind::Parameter;
            // Rows can be put into an output as a whole, and a loop needs its variable.
            let is_optional = matches!(variable.kind, VariableKind::Output | VariableKind::Loop);
            if is_optional || is_parameter && (uses_numbers || !is_complete(self.text, routine)) {
                continue;
            }
            let name = variable.name.to_lowercase();
            let is_used = |(at, word): &(usize, String)| {
                *word == name && *at != place.start && (variable.scope.contains(at) || is_parameter)
            };
            if !words.iter().any(is_used) {
                self.hint(Check::UnusedVariable, place.clone(), format!("Nothing uses {}.", variable.name));
            }
        }
    }

    fn steps(&mut self, units: &[Unit]) {
        let routine = self.routine;
        for step in routine.all_steps() {
            match &step.kind {
                StepKind::Query { piece, into } => self.query(&routine.pieces[*piece].range, into, units),
                StepKind::Raise { format, values } => {
                    // `%%` is a percent sign.
                    let expected = self.text[format.clone()].replace("%%", "").matches('%').count();
                    if expected != *values {
                        let message = format!("Places for values in the text: {expected}. Values: {values}.");
                        self.add(Check::ArgumentCount, step.range.clone(), message, Vec::new());
                    }
                }
                StepKind::Return { has_value } => self.value(step, *has_value),
                _ => {}
            }
        }
    }

    fn query(&mut self, range: &Range<usize>, into: &[Range<usize>], units: &[Unit]) {
        let routine = self.routine;
        let sql = &self.text[range.clone()];
        let first = range.start..range.start + sql.find(|c: char| !c.is_alphanumeric()).unwrap_or(sql.len());
        let is_query = statement_kind(sql, self.engine.dialect()) == StatementKind::Query;
        // Those are sent to the client, or they are the result.
        let can_answer = routine.is_plain_sql
            || self.engine == Engine::Sqlite
            || self.engine == Engine::Mysql && matches!(routine.kind, RoutineKind::Procedure | RoutineKind::Event);
        let unit = units.iter().find(|unit| unit.range().is_some_and(|own| own.start == range.start));
        let Some(outline) = unit.map(|unit| &unit.outline) else { return };
        let answers = |kind: ClauseKind| {
            let mut outer = outline.queries.iter().filter(|query| query.parent.is_none());
            outer.any(|query| {
                query.clauses.iter().any(|clause| clause.kind == kind) && query.span.end == outline.tokens.len()
            })
        };
        let has_result = is_query || self.engine == Engine::Postgres && answers(ClauseKind::Returning);
        // Somebody can be about to write the name behind it.
        let is_open = is_query && (0..outline.tokens.len()).any(|index| outline.is(index, "INTO"));
        // CockroachDB runs such a query, and has no `PERFORM`. Neither do the documents of Redshift.
        let is_refused = !matches!(self.engine, Engine::Cockroach | Engine::Redshift);
        if has_result && into.is_empty() && !can_answer && !is_open && is_refused {
            let is_select = sql[..first.len()].eq_ignore_ascii_case("select");
            if !is_select && self.engine == Engine::Mysql {
                return;
            }
            let (message, fix) = match self.engine {
                Engine::Postgres if is_select => {
                    let word = if sql.starts_with('s') { "perform" } else { "PERFORM" };
                    let edit = Edit { range: first.clone(), text: word.into() };
                    let message = "The result of this query goes nowhere, so PostgreSQL stops here. INTO keeps it, and \
                                   PERFORM drops it.";
                    (message, Some(Change::new(format!("Change to {word}"), vec![edit])))
                }
                Engine::Postgres => {
                    ("The result of this query goes nowhere, so PostgreSQL stops here. INTO keeps it.", None)
                }
                _ => ("Only a procedure can return the rows of a query. INTO keeps them in variables.", None),
            };
            self.add(Check::LostResult, first, message, fix.into_iter().collect());
            return;
        }
        // One that is no simple value can take a whole row.
        let is_simple = |place: &Range<usize>| {
            let variable = routine.variable(&unquote(&self.text[place.clone()]), place.start);
            variable.is_some_and(|variable| {
                let type_name = routine.variables[variable].type_name.to_lowercase();
                let word = type_name.split(|c: char| !c.is_alphanumeric()).next().unwrap_or_default();
                TYPES.contains(&word) && !type_name.contains('[')
            })
        };
        let mut outer = outline.queries.iter().filter(|query| query.parent.is_none() && query.set.is_none());
        let Some(query) =
            outer.find(|query| outline.is(query.span.start, "SELECT") && query.span.end == outline.tokens.len())
        else {
            return;
        };
        let count = query.items.len();
        let has_star = query.items.iter().any(|item| item.is_star);
        if count == 0 || has_star || into.is_empty() || count == into.len() || !into.iter().all(is_simple) {
            return;
        }
        let plural = |count: usize, what: &str| format!("{count} {what}{}", if count == 1 { "" } else { "s" });
        let message = format!("{} for {}.", plural(count, "column"), plural(into.len(), "variable"));
        self.add(Check::ValueCount, into[0].start..into[into.len() - 1].end, message, Vec::new());
    }

    fn value(&mut self, step: &Step, has_value: bool) {
        let routine = self.routine;
        let is_function = routine.kind == RoutineKind::Function;
        let message = match (self.engine, routine.returns) {
            (Engine::Mysql, _) if !is_function => "Only a function can use RETURN. LEAVE ends a block.",
            (Engine::Postgres, Returns::Nothing) if has_value && !is_function => "Only a function returns a value.",
            (Engine::Postgres, Returns::Nothing) if has_value => "This function returns nothing.",
            (Engine::Postgres, Returns::Outputs) if has_value => {
                "This function returns its outputs or rows. RETURN has no value here, and RETURN NEXT and RETURN QUERY \
                 add rows."
            }
            (Engine::Postgres, Returns::Value | Returns::Row) if !has_value => "RETURN needs a value here.",
            _ => return,
        };
        self.add(Check::ReturnValue, first_line(self.text, &step.range), message, Vec::new());
    }

    // ------------------------------------------------------------------------
    // The way through the steps
    // ------------------------------------------------------------------------

    /// Whether what follows these steps can run.
    fn falls(&mut self, steps: &[Step]) -> bool {
        let mut falls = true;
        let mut is_told = false;
        for step in steps {
            if !falls && !is_told {
                self.hint(Check::Unreachable, first_line(self.text, &step.range), "This never runs.");
                is_told = true;
            }
            falls &= self.falls_behind(step);
        }
        falls
    }

    fn falls_behind(&mut self, step: &Step) -> bool {
        let mut any = false;
        if !matches!(step.kind, StepKind::Fail) {
            for part in &step.parts {
                any |= self.falls(part);
            }
        }
        match &step.kind {
            StepKind::Block { label } => any || label.is_some() && leaves(&step.parts, label.as_deref(), false),
            StepKind::If { has_else } => any || !has_else,
            StepKind::Case => any || step.parts.is_empty(),
            StepKind::Loop { label, is_endless } => !is_endless || leaves(&step.parts, label.as_deref(), true),
            StepKind::Return { .. } | StepKind::Fail => false,
            StepKind::Leave { has_condition, .. } | StepKind::Next { has_condition } => *has_condition,
            _ => true,
        }
    }

    fn returns(&mut self, falls: bool) {
        let needs_value = matches!(self.routine.returns, Returns::Value | Returns::Row);
        if !falls || !needs_value || !is_complete(self.text, self.routine) {
            return;
        }
        let Some(block) = self.routine.steps.last() else { return };
        let sql = self.text[block.range.clone()].to_ascii_uppercase();
        let Some(end) = sql.rfind("END").map(|end| block.range.start + end) else { return };
        let message = "The function can get here without a RETURN, and then it fails.";
        self.add(Check::MissingReturn, end..end + 3, message, Vec::new());
    }
}

/// Changes a name to one that looks like it.
fn similar<'a>(place: &Range<usize>, typed: &str, names: impl Iterator<Item = &'a str>) -> Vec<Change> {
    let mut close: Vec<_> = names.filter_map(|name| Some((distance(typed, name)?, name))).collect();
    close.sort();
    close.dedup();
    let change = |(_, name): (usize, &str)| {
        Change::new(format!("Change to {name}"), vec![Edit { range: place.clone(), text: name.into() }])
    };
    close.into_iter().take(3).map(change).collect()
}

/// Whether a loop or a block with this label is left from the inside.
fn leaves(parts: &[Vec<Step>], label: Option<&str>, is_loop: bool) -> bool {
    parts.iter().flatten().any(|step| {
        if let StepKind::Leave { label: target, .. } = &step.kind {
            return match (target, label) {
                (Some(target), Some(label)) => target.eq_ignore_ascii_case(label),
                (Some(_), None) => false,
                (None, _) => is_loop,
            };
        }
        let is_inner = matches!(step.kind, StepKind::Loop { .. });
        leaves(&step.parts, label, is_loop && !is_inner)
    })
}

/// Whether somebody has written the body up to its end.
fn is_complete(text: &str, routine: &Routine) -> bool {
    match routine.steps.last() {
        Some(Step { kind: StepKind::Block { .. }, range, .. }) => {
            let last = text[range.clone()].rsplit(|c: char| c.is_whitespace() || c == ';').next().unwrap_or_default();
            let is_label = |variable: &Variable| variable.name.eq_ignore_ascii_case(last);
            last.eq_ignore_ascii_case("end") || routine.variables.iter().any(is_label)
        }
        Some(_) => true,
        None => false,
    }
}

/// More than that would underline half of the body.
fn first_line(text: &str, range: &Range<usize>) -> Range<usize> {
    let length = text[range.clone()].lines().next().map_or(0, |line| line.trim_end().len());
    range.start..range.start + length
}
