//! Queries in queries.

use ripgrip_sql::{
    Edit,
    outline::{ClauseKind, Origin},
};

use super::{Change, Writer};
use crate::{
    Engine,
    code::{Thing, checks::remove_cte},
    complete::identifier,
};

impl Writer<'_, '_> {
    pub(super) fn to_cte(&self) -> Option<Change> {
        let outline = self.outline;
        let inside = outline.queries.iter().flat_map(|query| &query.sources).filter(|source| {
            let end = source.alias.map_or(source.span.end, |alias| alias + 1);
            matches!(source.origin, Origin::Query(Some(_))) && (source.span.start..end).contains(&self.index)
        });
        let source = inside.min_by_key(|source| source.span.len())?;
        // A lateral one needs what comes before it.
        if source.span.start > 0 && outline.is(source.span.start - 1, "LATERAL") || !source.columns.is_empty() {
            return None;
        }
        let root = outline.queries.iter().find(|query| query.parent.is_none())?;
        let first = if outline.ctes.is_empty() { root.span.start } else { self.with()? };
        // There it only works behind `INSERT INTO`.
        if self.engine == Engine::Mysql && outline.is_any(root.span.start, &["INSERT", "REPLACE"]) {
            return None;
        }
        let label = source.alias.map(|alias| outline.name(alias));
        let is_table = |name: &str| {
            let sources = outline.queries.iter().flat_map(|query| &query.sources);
            let mut names = sources.filter_map(|source| match &source.origin {
                Origin::Table(names) => names.last().map(|name| outline.name(*name)),
                _ => None,
            });
            names.any(|table| table.eq_ignore_ascii_case(name))
        };
        let name = match &label {
            Some(label) if !is_table(label) => label.clone(),
            Some(label) => format!("{label}_rows"),
            None => "part".to_owned(),
        };
        let quoted = identifier(self.engine, &name);
        let inner = outline.slice(&(source.span.start + 1..source.span.end - 1));
        let definition = format!("{quoted} {} ({inner})", self.word("AS"));
        let around = outline.ctes.iter().find(|cte| cte.span.contains(&source.span.start));
        let added = match (around, outline.ctes.iter().rfind(|cte| cte.scope.end >= root.span.end)) {
            (Some(cte), _) => self.insert(self.start(cte.name), format!("{definition}, ")),
            (None, Some(last)) => self.insert(outline.range(&last.span).end, format!(", {definition}")),
            (None, None) => self.insert(self.start(first), format!("{} {definition}\n", self.word("WITH"))),
        };
        let used = match (&label, source.alias) {
            (Some(label), Some(alias)) if *label == name => self.replace(source.span.start..alias + 1, quoted),
            _ => self.replace(source.span.clone(), quoted),
        };
        Some(Change::new(format!("Move the subquery to WITH {name}"), vec![added, used]))
    }

    /// The token of the first `WITH`.
    fn with(&self) -> Option<usize> {
        let first = self.outline.ctes.first()?.name.checked_sub(1)?;
        Some(if self.outline.is(first, "RECURSIVE") { first - 1 } else { first })
    }

    pub(super) fn inline_cte(&self) -> Option<Change> {
        let outline = self.outline;
        let Thing::Cte(position) = self.names.thing(self.index)? else { return None };
        let cte = &outline.ctes[position];
        let query = cte.query?;
        let is_recursive = cte.scope.start == cte.name
            && outline.queries.iter().any(|query| {
                cte.span.contains(&query.span.start)
                    && query.sources.iter().any(|s| self.names.cte(s) == Some(position))
            });
        if is_recursive || !cte.columns.is_empty() || !outline.is_any(outline.queries[query].span.start, &["SELECT"]) {
            return None;
        }
        // From behind the parenthesis after `AS` to the last one.
        let open = (cte.name..cte.span.end).find(|index| outline.is(*index, "("))?;
        let inner = outline.slice(&(open + 1..cte.span.end - 1));
        let sources = outline.queries.iter().flat_map(|query| &query.sources);
        let used: Vec<Edit> = sources
            .filter(|source| self.names.cte(source) == Some(position))
            .map(|source| {
                let name = outline.slice(&source.span);
                let alias = if source.alias.is_some() { String::new() } else { format!(" {} {name}", self.word("AS")) };
                self.replace(source.span.clone(), format!("({inner}){alias}"))
            })
            .collect();
        if used.is_empty() {
            return None;
        }
        let mut edits = vec![remove_cte(outline, position)?];
        edits.extend(used);
        Some(Change::new(format!("Put {} where it is used", outline.name(cte.name)), edits))
    }

    /// Makes a query a part of another one, for a further condition or a count.
    pub(super) fn wrap(&self) -> Option<Change> {
        let outline = self.outline;
        let root = outline.queries.iter().find(|query| query.parent.is_none())?;
        let is_there = self.index == root.span.start && outline.is(self.index, "SELECT") && root.set.is_none();
        // SQL Server refuses an order inside, unless something like `TOP` needs it.
        let has_order = root.clauses.iter().any(|clause| clause.kind == ClauseKind::Order);
        if self.engine == Engine::SqlServer && has_order {
            return None;
        }
        if !is_there || !outline.ctes.is_empty() || outline.is(self.index + 1, "SQL_CALC_FOUND_ROWS") {
            return None;
        }
        let (select, from) = (self.word("SELECT"), self.word("FROM"));
        let edits = vec![
            self.insert(self.start(root.span.start), format!("{select} * {from} (")),
            self.insert(outline.range(&root.span).end, format!(") {} t", self.word("AS"))),
        ];
        Some(Change::new("Wrap it in SELECT * FROM (…)", edits))
    }
}
