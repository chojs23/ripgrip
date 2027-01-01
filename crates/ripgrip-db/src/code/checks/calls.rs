//! Calls of functions and procedures.

use ripgrip_sql::{
    Edit, functions,
    outline::{ClauseKind, Role},
};

use super::{Change, Check, Checker};
use crate::{Engine, Routine, RoutineKind, template::split_list};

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

/// With these words between them, the parts in parentheses are no list: `substring(a FROM 1 FOR 2)`.
const BETWEEN: &[&str] = &["AS", "FOR", "FROM", "IN", "ORDER", "PLACING", "SEPARATOR", "USING", "VARIADIC"];

/// Some servers and versions take more or fewer than the description says.
const LOOSE: &[&str] = &[
    "curtime",
    "date_format",
    "iif",
    "json_valid",
    "last_insert_id",
    "last_value",
    "length",
    "lpad",
    "max",
    "md5",
    "min",
    "now",
    "random",
    "rpad",
    "to_char",
    "trim",
    "unnest",
    "utc_timestamp",
];

impl Checker<'_, '_> {
    pub(super) fn call(&mut self, index: usize) {
        let outline = self.outline;
        if !outline.is_name(index) || !outline.is(index + 1, "(") || outline.role(index) != Role::Used {
            return;
        }
        self.arguments(index);
        if outline.is(index.wrapping_sub(1), ".") {
            return;
        }
        if self.engine == Engine::Mysql {
            let gap = outline.tokens[index].end..outline.tokens[index + 1].start;
            if !gap.is_empty() && NO_SPACE.iter().any(|name| outline.is(index, name)) {
                let fix = Change::new("Remove the space", vec![Edit { range: gap, text: String::new() }]);
                let message =
                    format!("MySQL does not accept a space between {} and its parenthesis.", outline.str(index));
                self.add(Check::CallSpace, &(index..index + 2), message, vec![fix]);
            }
        }
        if self.is_aggregate(index)
            && let Some(query) = outline.query_at(index)
            && outline.clause_at(query, index).is_some_and(|clause| clause.kind == ClauseKind::Where)
        {
            let message = "WHERE picks rows before they are grouped. Put this condition into HAVING.";
            self.add(Check::Grouping, &(index..outline.close(index + 1) + 1), message, Vec::new());
        }
    }

    /// How many arguments a call has, and how many it needs.
    fn arguments(&mut self, index: usize) {
        let outline = self.outline;
        let close = outline.close(index + 1);
        let inside = index + 2..close;
        let is_list = close < outline.tokens.len()
            && !outline.top_level(inside.clone()).any(|index| outline.is_any(index, BETWEEN))
            && !["=>", ":="].iter().any(|sign| outline.slice(&inside).contains(sign))
            // `rank(5) WITHIN GROUP (…)` is another function than `rank()`.
            && !outline.is(close + 1, "WITHIN");
        if !is_list {
            return;
        }
        let given = outline.list(inside).len();
        let name = outline.name(index);
        let schema = self.names.is_qualified(index).then(|| outline.name(index - 2));
        let counts = match self.routines(schema.as_deref(), &name)[..] {
            [] if schema.is_some() || LOOSE.iter().any(|loose| name.eq_ignore_ascii_case(loose)) => return,
            // Many have parameters in front of their arguments, as in `quantile(0.9)(price)`.
            [] if self.engine == Engine::ClickHouse => return,
            [] => functions(self.engine.dialect())
                .find(|function| function.name.eq_ignore_ascii_case(&name))
                .and_then(|function| function.counts()),
            ref own if own.iter().all(|routine| routine.kind == RoutineKind::Procedure) => {
                let word = if self.engine == Engine::SqlServer { "EXEC" } else { "CALL" };
                let message = format!("{name} is a procedure, so it needs {word}.");
                let is_alone =
                    word == "CALL" && index == 1 && outline.is(0, "SELECT") && close + 1 >= outline.tokens.len();
                let fix =
                    is_alone.then(|| Change::new("Change to CALL", self.replace(&(0..1), self.names.word("CALL"))));
                return self.add(Check::ProcedureCall, &(index..index + 1), message, fix.into_iter().collect());
            }
            ref own => own_counts(self.engine, own),
        };
        let Some(counts) = counts.filter(|counts| !counts.contains(&given)) else { return };
        let message = match (*counts.start(), *counts.end()) {
            (0, 0) => format!("{name} takes no arguments."),
            (1, 1) => format!("{name} takes 1 argument, not {given}."),
            (0, most) => format!("{name} takes at most {most} arguments, not {given}."),
            (least, most) if least == most => format!("{name} takes {most} arguments, not {given}."),
            (least, most) => format!("{name} takes {least} to {most} arguments, not {given}."),
        };
        self.add(Check::ArgumentCount, &(index..close + 1), message, Vec::new());
    }

    /// The routines of the user with a name.
    fn routines(&self, schema: Option<&str>, name: &str) -> Vec<&Routine> {
        let catalog = self.names.catalog;
        let schema = catalog.and_then(|catalog| catalog.schema(schema.or(catalog.default_schema.as_deref())?));
        let routines = schema.into_iter().flat_map(|schema| &schema.routines);
        routines.filter(|routine| routine.name.eq_ignore_ascii_case(name)).collect()
    }
}

/// How many arguments these take, which all have the same name.
fn own_counts(engine: Engine, routines: &[&Routine]) -> Option<std::ops::RangeInclusive<usize>> {
    if routines.iter().any(|routine| routine.arguments.contains("VARIADIC")) {
        return None;
    }
    let counts = || routines.iter().map(|routine| split_list(&routine.arguments).len());
    let most = counts().max()?;
    match engine {
        // The catalog does not say which of them have a default.
        Engine::Postgres | Engine::Cockroach | Engine::Oracle => Some(0..=most),
        _ => Some(counts().min()?..=most),
    }
}
