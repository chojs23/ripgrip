//! Parts of a statement that do nothing, or that nothing uses.

use ripgrip_sql::{
    Edit, TokenKind, functions,
    outline::{ClauseKind, Item, Origin, Role, Span},
};

use super::{Change, Check, Checker};
use crate::Engine;

impl Checker<'_, '_> {
    /// Names that say again what is there already, as in `id AS id`.
    pub(super) fn aliases(&mut self, query: usize) {
        let outline = self.outline;
        let own = &outline.queries[query];
        let of_items = own.items.iter().filter_map(|item| {
            Some((outline.item_name(&Item { alias: None, ..item.clone() })?, item.value.end - 1, item.alias?))
        });
        let of_sources = own.sources.iter().filter(|source| source.columns.is_empty()).filter_map(|source| {
            let Origin::Table(names) = &source.origin else { return None };
            Some((*names.last()?, source.span.end - 1, source.alias?))
        });
        for (name, end, alias) in of_items.chain(of_sources).collect::<Vec<_>>() {
            // With other letters or quotes, it can be there for the title of the column.
            if outline.str(name) == outline.str(alias) {
                let message = format!("It is called {} without this as well.", outline.name(alias));
                let fixes = vec![Change::new("Remove it", self.cut(end, alias))];
                self.hint(Check::Redundant, &(end + 1..alias + 1), message, fixes);
            }
        }
    }

    pub(super) fn limits(&mut self, query: usize) {
        let outline = self.outline;
        let own = &outline.queries[query];
        let limits: Vec<_> = own
            .clauses
            .iter()
            .filter(|clause| clause.kind == ClauseKind::Limit && outline.is_any(clause.head.start, &["LIMIT", "FETCH"]))
            .collect();
        let has_offset = own.clauses.iter().any(|clause| outline.is(clause.head.start, "OFFSET"));
        match limits[..] {
            [] => {}
            [limit] => {
                let is_plain = !has_offset
                    && outline.is(limit.head.start, "LIMIT")
                    && limit.body.len() == 1
                    && outline.tokens[limit.body.start].kind == TokenKind::Number
                    && outline.str(limit.body.start) != "0";
                let start = own.span.start;
                let in_exists = start >= 2 && outline.is(start - 1, "(") && outline.is(start - 2, "EXISTS");
                let has_group = own.clauses.iter().any(|clause| clause.kind == ClauseKind::Group);
                let calls = |index: usize| {
                    outline.is_name(index) && outline.is(index + 1, "(") && outline.query_at(index) == Some(query)
                };
                let has_aggregate = || {
                    let mut indexes = own.items.iter().flat_map(|item| item.value.clone());
                    indexes.any(|index| calls(index) && self.is_aggregate(index))
                };
                let message = match () {
                    () if !is_plain => return,
                    () if in_exists => "EXISTS stops at the first row anyway.",
                    () if !has_group && own.set.is_none() && has_aggregate() => "There is only one row anyway.",
                    () => return,
                };
                let fixes = vec![Change::new("Remove it", self.cut(limit.head.start - 1, limit.body.start))];
                self.hint(Check::Redundant, &(limit.head.start..limit.body.end), message, fixes);
            }
            [_, second, ..] => {
                let message = "There is a limit already.";
                self.add(Check::RepeatedLimit, &(second.head.start..second.body.end), message, Vec::new());
            }
        }
    }

    /// Checks that only need a few words next to each other.
    pub(super) fn words(&mut self, index: usize) {
        let outline = self.outline;
        if index > 0 && outline.is(index, "ELSE") && outline.is(index + 1, "NULL") && outline.is(index + 2, "END") {
            let fixes = vec![Change::new("Remove it", self.cut(index - 1, index + 1))];
            self.hint(Check::Redundant, &(index..index + 2), "CASE gives NULL without this as well.", fixes);
        }
        if outline.is(index, "ASC")
            && let Some(clause) = outline.query_at(index).and_then(|query| outline.clause_at(query, index))
            && clause.kind == ClauseKind::Order
            && clause.body.start < index
            && outline.top_level(clause.body.clone()).any(|other| other == index)
        {
            let fixes = vec![Change::new("Remove it", self.cut(index - 1, index))];
            self.hint(Check::UsualOrder, &(index..index + 1), "ORDER BY sorts this way without ASC as well.", fixes);
        }
        if outline.is_any(index, &["COALESCE", "IFNULL"]) && outline.is(index + 1, "(") {
            self.substitutes(index);
        }
    }

    /// Values of `coalesce(…)` that never become its result.
    fn substitutes(&mut self, index: usize) {
        let outline = self.outline;
        let close = outline.close(index + 1);
        let values = outline.list(index + 2..close);
        if close >= outline.tokens.len() || values.len() < 2 || outline.is(index.wrapping_sub(1), ".") {
            return;
        }
        let call = index..close + 1;
        // `coalesce(a + b, NULL) * 2` is not `a + b * 2`.
        let stands_alone = outline.is_any(index.wrapping_sub(1), &["SELECT", "(", ","])
            && (close + 1 == outline.tokens.len() || outline.is_any(close + 1, &[")", ",", "FROM", "AS", ";"]));
        let is_one = |value: &Span| {
            let end = (value.start..value.end).find(|index| !outline.is_name(*index) && !outline.is(*index, "."));
            let is_call = |open: usize| outline.is(open, "(") && outline.close(open) + 1 == value.end;
            value.len() == 1 || end.is_none_or(is_call)
        };
        // What is left of a call with a single value is that value.
        let without = |removed: &Span, left: &[Span]| match left {
            [only] if stands_alone || is_one(only) => self.replace(&call, outline.slice(only)),
            [only] => self.replace(&call, format!("({})", outline.slice(only))),
            _ if removed.start == index + 2 => {
                let range = outline.tokens[removed.start].start..outline.tokens[removed.end + 1].start;
                vec![Edit { range, text: String::new() }]
            }
            _ => self.cut(removed.start - 2, removed.end - 1),
        };
        let is_word = |value: &Span, word: &str| value.len() == 1 && outline.is(value.start, word);
        let is_fixed = |value: &Span| {
            let kind = outline.tokens[value.start].kind;
            value.len() == 1 && matches!(kind, TokenKind::Number | TokenKind::String)
        };
        let (span, message, edits) = if let Some(null) = values.iter().position(|value| is_word(value, "NULL")) {
            let left: Vec<Span> =
                values.iter().enumerate().filter(|(i, _)| *i != null).map(|(_, v)| v.clone()).collect();
            (values[null].clone(), "NULL does nothing here.", without(&values[null], &left))
        } else if let Some(last) = values.iter().position(is_fixed).filter(|last| last + 1 < values.len()) {
            let rest = values[last + 1].start..close;
            let edits = without(&rest, &values[..=last]);
            (rest, "This is never used, as the value in front of it is never NULL.", edits)
        } else {
            return;
        };
        self.hint(Check::Redundant, &span, message, vec![Change::new("Remove it", edits)]);
    }

    /// Columns of a subquery that the queries around it do not use.
    pub(super) fn unused_columns(&mut self) {
        let outline = self.outline;
        for query in 0..outline.queries.len() {
            let Some((place, readers)) = self.readers(query) else { continue };
            let own = &outline.queries[query];
            let is_plain = own.set.is_none()
                && outline.is(own.span.start, "SELECT")
                && !outline.is_any(own.span.start + 1, &["DISTINCT", "ALL"])
                && own.items.len() > 1
                && own.items.iter().all(|item| !item.is_star);
            if !is_plain || readers.is_empty() || self.reads_all(&readers) {
                continue;
            }
            let labels: Vec<String> = readers
                .iter()
                .filter_map(|(query, source)| outline.label(&outline.queries[*query].sources[*source]))
                .collect();
            let is_label = |index: usize| labels.iter().any(|label| label.eq_ignore_ascii_case(&outline.name(index)));
            let outside = |index: &usize| !place.contains(index) && outline.is_name(*index);
            let is_read = |index: &usize| match outline.role(*index) {
                // SQL Server can write to a CTE.
                Role::Using(..) | Role::TargetColumn(_) => true,
                Role::Used if self.names.is_qualified(*index) => is_label(index - 2),
                Role::Used => true,
                _ => false,
            };
            let read: Vec<usize> = (0..outline.tokens.len()).filter(outside).filter(is_read).collect();
            // The whole row, as in `row_to_json(t)`.
            if read.iter().any(|index| is_label(*index) && !outline.is(index + 1, ".")) {
                continue;
            }
            let is_used = |item: &Item| {
                let Some(name) = outline.item_name(item) else { return true };
                let is_same = |index: &usize| outline.name(*index).eq_ignore_ascii_case(&outline.name(name));
                // Its own `ORDER BY` can need the name.
                let is_needed = item.alias.is_some()
                    && own.span.clone().any(|index| index != name && outline.is_name(index) && is_same(&index));
                is_needed || read.iter().any(is_same)
            };
            let used: Vec<bool> = own.items.iter().map(is_used).collect();
            // `SELECT count(*) FROM (…)` only wants the rows.
            if !used.contains(&true) {
                continue;
            }
            // `ORDER BY 2` would mean another column afterwards.
            let sorts =
                own.clauses.iter().filter(|clause| matches!(clause.kind, ClauseKind::Group | ClauseKind::Order));
            let has_positions = sorts
                .flat_map(|clause| outline.list(clause.body.clone()))
                .any(|part| outline.tokens[part.start].kind == TokenKind::Number);
            // The only aggregate makes one row out of all, and a function can give several rows.
            let has_group = own.clauses.iter().any(|clause| clause.kind == ClauseKind::Group);
            let calls = |item: &Item| {
                let value = item.value.clone();
                value.filter(|index| outline.is_name(*index) && outline.is(index + 1, "(")).collect::<Vec<_>>()
            };
            let aggregates = |item: &Item| calls(item).into_iter().any(|index| self.is_aggregate(index));
            let has_other_aggregate = |position: usize| {
                let mut others = own.items.iter().enumerate();
                others.any(|(other, item)| other != position && used[other] && aggregates(item))
            };
            let changes_rows = |position: usize, item: &Item| {
                !has_group && aggregates(item) && !has_other_aggregate(position)
                    || calls(item).into_iter().any(|index| self.can_give_rows(index))
            };
            let unused = own.items.iter().enumerate().filter(|(position, _)| !used[*position]);
            for (position, item) in unused.filter(|(position, item)| !changes_rows(*position, item)).collect::<Vec<_>>()
            {
                let span = item.value.start..item.alias.map_or(item.value.end, |alias| alias + 1);
                let edits = match position {
                    0 => {
                        let next = own.items[1].value.start;
                        let range = outline.tokens[span.start].start..outline.tokens[next].start;
                        vec![Edit { range, text: String::new() }]
                    }
                    _ => self.cut(span.start - 2, span.end - 1),
                };
                let fix = (!has_positions).then(|| Change::new("Remove it", edits));
                let name = outline.name(outline.item_name(item).expect("it is not used"));
                self.hint(Check::UnusedColumn, &span, format!("Nothing uses {name}."), fix.into_iter().collect());
            }
        }
    }

    /// Whether a function in the place of a column can make several rows out of one. That of a user can.
    fn can_give_rows(&self, call: usize) -> bool {
        const ROWS: &[&str] = &[
            "arrayjoin",
            "generate_series",
            "generate_subscripts",
            "json_array_elements",
            "json_array_elements_text",
            "json_each",
            "json_object_keys",
            "jsonb_array_elements",
            "jsonb_array_elements_text",
            "jsonb_each",
            "jsonb_object_keys",
            "jsonb_path_query",
            "range",
            "regexp_matches",
            "regexp_split_to_table",
            "string_to_table",
            "unnest",
        ];
        if !self.engine.is_postgres_like() && !matches!(self.engine, Engine::DuckDb | Engine::ClickHouse) {
            return false;
        }
        let name = self.outline.name(call);
        let is_known = || functions(self.engine.dialect()).any(|known| known.name.eq_ignore_ascii_case(&name));
        ROWS.iter().any(|row| name.eq_ignore_ascii_case(row)) || !self.is_aggregate(call) && !is_known()
    }

    /// The sources that read a query, each with its own query, and the place of the query itself.
    /// `None` if it is not one that others read by the names of its columns.
    fn readers(&self, query: usize) -> Option<(Span, Vec<(usize, usize)>)> {
        let outline = self.outline;
        let sources = || {
            let all = outline.queries.iter().enumerate();
            all.flat_map(|(query, own)| own.sources.iter().enumerate().map(move |(s, source)| (query, s, source)))
        };
        if let Some(cte) = outline.ctes.iter().position(|cte| cte.query == Some(query)) {
            let own = &outline.ctes[cte];
            let readers: Vec<_> =
                sources().filter(|(.., source)| self.names.cte(source) == Some(cte)).map(|(q, s, _)| (q, s)).collect();
            let is_recursive =
                readers.iter().any(|(reader, _)| own.span.contains(&outline.queries[*reader].span.start));
            return (own.columns.is_empty() && !is_recursive).then(|| (own.span.clone(), readers));
        }
        let (reader, source, own) = sources().find(|(.., source)| source.origin == Origin::Query(Some(query)))?;
        own.columns.is_empty().then(|| (own.span.clone(), vec![(reader, source)]))
    }

    /// Whether one of these is read with `*`, or in a way that depends on all of its columns.
    fn reads_all(&self, readers: &[(usize, usize)]) -> bool {
        let outline = self.outline;
        readers.iter().any(|(query, source)| {
            let own = &outline.queries[*query];
            let label = outline.label(&own.sources[*source]);
            let is_natural = own.sources.iter().filter_map(|source| source.join.as_ref()).any(|join| join.is_natural);
            let renames = !own.sources[*source].columns.is_empty();
            let is_star = |item: &&Item| {
                let has_label =
                    || label.as_ref().is_some_and(|l| l.eq_ignore_ascii_case(&outline.name(item.value.end - 3)));
                item.is_star && (item.value.len() < 3 || has_label())
            };
            is_natural || renames || outline.queries.iter().flat_map(|query| &query.items).any(|item| is_star(&item))
        })
    }
}
