//! The columns of a result: how many there are, and what they are like in a group.

use std::ops::Range;

use ripgrip_sql::{
    Edit,
    outline::{ClauseKind, Origin, Source},
};

use super::{Change, Check, Checker};
use crate::{
    ColumnInfo, Engine,
    code::{Thing, names::Found},
    complete::identifier,
};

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
    "count_big",
    "stdev",
    "stdevp",
    "var",
    "varp",
    "listagg",
    "median",
];

impl Checker<'_, '_> {
    pub(super) fn sides(&mut self, query: usize) {
        let own = &self.outline.queries[query];
        let Some(first) = own.set.filter(|first| *first != query) else { return };
        if let (Some(expected), Some(own_result)) = (self.names.result(first), self.names.result(query))
            && expected.len() != own_result.len()
        {
            let message = format!("This side has {} columns, and the first one {}.", own_result.len(), expected.len());
            self.add(Check::ValueCount, &(own.span.start..own.span.start + 1), message, Vec::new());
        }
    }

    /// Two columns with one name, where the server needs them to differ, and columns of a view that
    /// have none.
    pub(super) fn same_names(&mut self, query: usize) {
        let outline = self.outline;
        let own = &outline.queries[query];
        let is_first = own.parent.is_none() && own.set.is_none_or(|first| first == query);
        // The list of names in `CREATE VIEW v (a, b) AS` stands for all of this.
        let is_made = outline.is(0, "CREATE") && is_first && !outline.is(own.span.start.wrapping_sub(2), ")");
        let is_read = || {
            let is_origin = |source: &Source| source.origin == Origin::Query(Some(query)) && source.columns.is_empty();
            outline.queries.iter().flat_map(|query| &query.sources).any(is_origin)
                || outline.ctes.iter().any(|cte| cte.query == Some(query) && cte.columns.is_empty())
        };
        let has_to_differ = match self.engine {
            Engine::Mysql | Engine::SqlServer => is_made || is_read(),
            engine if engine.is_postgres_like() => is_made,
            _ => false,
        };
        let mut seen: Vec<String> = Vec::new();
        for item in &own.items {
            let names = match outline.item_name(item) {
                _ if item.is_star => {
                    let columns = self.names.star(query, item.value.clone()).unwrap_or_default();
                    columns.into_iter().filter_map(|(.., field)| field.name).collect()
                }
                Some(name) => vec![outline.name(name)],
                None => Vec::new(),
            };
            // `*` can bring two of them by itself.
            let before = |position: usize| seen.iter().chain(&names[..position]);
            let mut named = names.iter().enumerate();
            let twice = named.find(|(position, name)| before(*position).any(|other| other.eq_ignore_ascii_case(name)));
            if let Some((_, name)) = twice.filter(|_| has_to_differ) {
                let end = outline.range(&item.value).end;
                let is_qualified = !item.is_star && item.alias.is_none() && item.value.len() >= 3;
                let fix = is_qualified.then(|| {
                    let alias = identifier(self.engine, &format!("{}_{name}", outline.name(item.value.end - 3)));
                    let text = format!(" {} {alias}", self.names.word("AS"));
                    Change::new(format!("Add AS {alias}"), vec![Edit { range: end..end, text }])
                });
                let message = format!("{name} is there twice.");
                self.add(Check::SameName, &item.value, message, fix.into_iter().collect());
            }
            if names.is_empty() && !item.is_star && is_made && !item.value.is_empty() {
                let message = match self.engine {
                    Engine::SqlServer => "SQL Server needs a name for this column. Give it one with AS.",
                    _ => "This column gets a name that the server makes up. Give it one with AS.",
                };
                self.hint(Check::MadeUpName, &item.value, message, Vec::new());
            }
            seen.extend(names);
        }
    }

    /// `SELECT lower(name) AS name … GROUP BY name` groups by the column of the table.
    pub(super) fn hidden_columns(&mut self, query: usize) {
        let outline = self.outline;
        let own = &outline.queries[query];
        let Some(group) = own.clauses.iter().find(|clause| clause.kind == ClauseKind::Group) else { return };
        for part in outline.list(group.body.clone()) {
            let index = part.start;
            if part.len() != 1 || !outline.is_name(index) {
                continue;
            }
            let is_same = |alias: usize| outline.name(alias).eq_ignore_ascii_case(&outline.name(index));
            let Some(item) = own.items.iter().find(|item| item.alias.is_some_and(is_same)) else { continue };
            let Found::Field(field) = self.names.column(index) else { continue };
            let is_column = item.value.len() % 2 == 1 && self.names.thing(item.value.end - 1) == field.thing;
            if field.info.is_none() || is_column {
                continue;
            }
            let value = outline.slice(&item.value);
            let message =
                format!("This is the column {} of the table, not the one of the result.", outline.name(index));
            let fix = Change::new(format!("Change to {value}"), self.replace(&part, value));
            self.add(Check::HiddenColumn, &part, message, vec![fix]);
        }
    }

    pub(super) fn is_aggregate(&self, index: usize) -> bool {
        let outline = self.outline;
        let close = outline.close(index + 1);
        // As in `percentile_cont(0.5) WITHIN GROUP (ORDER BY price)`.
        let is_known = AGGREGATES.iter().any(|name| outline.is(index, name)) || outline.is(close + 1, "WITHIN");
        // With two values these are the smaller and the larger one of them in SQLite.
        let is_scalar = outline.is_any(index, &["min", "max"]) && outline.list(index + 2..close).len() > 1;
        is_known && !is_scalar && !outline.is(close + 1, "OVER")
    }

    /// Finds columns next to a group that differ from row to row in it.
    pub(super) fn grouping(&mut self, query: usize) {
        let outline = self.outline;
        let own = &outline.queries[query];
        // SQLite takes any row. MySQL also knows what follows from the conditions of a join.
        let is_strict = match self.engine {
            Engine::Postgres | Engine::Cockroach | Engine::Redshift | Engine::SqlServer => true,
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
        // SQL Server does not care that all other columns follow from the key.
        if self.engine != Engine::SqlServer && (0..own.sources.len()).any(is_key) {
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
                    if outline.is(index, "WITHIN") {
                        index = outline.close(index + 2) + 1;
                    }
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
                    self.add(Check::Grouping, &place, message, fixes);
                }
                index += 1;
            }
        }
    }
}
