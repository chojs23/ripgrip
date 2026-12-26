//! Values that do not fit into their columns.

use std::collections::HashSet;

use rdg_sql::{
    TokenKind,
    outline::{ClauseKind, Span},
};

use super::{Check, Checker};
use crate::{ColumnInfo, Engine, code::names::Found};

impl Checker<'_, '_> {
    pub(super) fn values(&mut self, query: usize) {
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
                self.add(
                    Check::ValueCount,
                    &place,
                    format!("{} for {expected}.", count(row.len(), "value")),
                    Vec::new(),
                );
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
            self.add(
                Check::ValueCount,
                &(head..head + 1),
                format!("{} for {expected}.", count(result.len(), "value")),
                Vec::new(),
            );
        }
    }

    pub(super) fn assignments(&mut self, query: usize) {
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
            return self.add(Check::GeneratedColumn, value, message, Vec::new());
        }
        if value.len() == 1 && self.outline.tokens[value.start].kind == TokenKind::String {
            return self.text(value.start, info, true);
        }
        let is_null = value.len() == 1 && self.outline.is(value.start, "NULL");
        // These get a number instead.
        let is_numbered = is_insert && (info.identity || info.primary_key && self.engine == Engine::Sqlite);
        // Some versions of MySQL put the current time there.
        let is_time = self.engine == Engine::Mysql && info.type_name.to_ascii_lowercase().starts_with("timestamp");
        if is_null && info.not_null && !is_numbered && !is_time {
            self.add(Check::MissingValue, value, format!("{} cannot be NULL.", info.name), Vec::new());
        }
    }

    fn repeated(&mut self, columns: &[usize]) {
        let mut seen = HashSet::new();
        for &column in columns {
            let name = self.outline.name(column);
            if !seen.insert(name.to_lowercase()) {
                self.add(Check::RepeatedColumn, &(column..column + 1), format!("{name} is there twice."), Vec::new());
            }
        }
    }
}
