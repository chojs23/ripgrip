//! The columns of a result, and how it is grouped and sorted.

use ripgrip_sql::{
    Edit, TokenKind,
    outline::{ClauseKind, Item, Query, Span},
};

use super::{Change, Writer};

impl Writer<'_, '_> {
    /// In `ORDER BY` and `GROUP BY`, a column can have its name or its place.
    pub(super) fn name_to_number(&self) -> Option<Change> {
        let outline = self.outline;
        let query = outline.query_at(self.index)?;
        let clause = outline.clause_at(query, self.index)?;
        let is_list = matches!(clause.kind, ClauseKind::Order | ClauseKind::Group) && clause.body.contains(&self.index);
        let items = &outline.queries[query].items;
        if !is_list || items.iter().any(|item| item.is_star) {
            return None;
        }
        let part = outline.list(clause.body.clone()).into_iter().find(|part| part.contains(&self.index))?;
        if outline.top_level(part.clone()).any(|index| outline.is(index, "COLLATE")) {
            return None;
        }
        let is_word = |index: &usize| outline.is_any(*index, &["ASC", "DESC", "NULLS", "USING"]);
        let end = outline.top_level(part.clone()).find(is_word).unwrap_or(part.end);
        let value = part.start..end;
        let typed = outline.slice(&value);
        if let Ok(number) = typed.parse::<usize>() {
            let item = items.get(number.checked_sub(1)?)?;
            let name = item.alias.map_or(outline.slice(&item.value), |alias| outline.str(alias));
            return Some(Change::new(format!("Replace {number} with {name}"), vec![self.replace(value, name)]));
        }
        let is_same = |item: &Item| {
            let alias = item.alias.map(|alias| outline.str(alias));
            let last = outline.item_name(item).map(|name| outline.str(name));
            [Some(outline.slice(&item.value)), alias, last].into_iter().flatten().any(|n| n.eq_ignore_ascii_case(typed))
        };
        let number = items.iter().position(is_same)? + 1;
        Some(Change::new(format!("Replace {typed} with {number}"), vec![self.replace(value, number.to_string())]))
    }

    /// The query at the caret, if the caret is on its list of columns or its grouping.
    pub(super) fn distinct_to_group(&self) -> Option<Change> {
        let outline = self.outline;
        let own = &outline.queries[outline.query_at(self.index)?];
        let select = own.clauses.iter().find(|clause| clause.kind == ClauseKind::Select)?;
        let distinct = select.head.start + 1;
        let is_there = select.head.contains(&self.index) && outline.is(distinct, "DISTINCT") && select.head.len() == 2;
        let is_grouped = own.clauses.iter().any(|clause| matches!(clause.kind, ClauseKind::Group | ClauseKind::Having));
        let has_call = select.body.clone().any(|index| outline.is(index, "("));
        if !is_there || is_grouped || has_call || own.items.is_empty() || own.items.iter().any(|item| item.is_star) {
            return None;
        }
        let columns: Vec<&str> = own.items.iter().map(|item| outline.slice(&item.value)).collect();
        let from = own.clauses.iter().rfind(|clause| matches!(clause.kind, ClauseKind::From | ClauseKind::Where))?;
        let edits = vec![
            Edit { range: self.start(distinct)..self.start(distinct + 1), text: String::new() },
            self.insert(outline.range(&from.body).end, format!(" {} {}", self.word("GROUP BY"), columns.join(", "))),
        ];
        Some(Change::new("Replace DISTINCT with GROUP BY", edits))
    }

    pub(super) fn group_to_distinct(&self) -> Option<Change> {
        let outline = self.outline;
        let own = &outline.queries[outline.query_at(self.index)?];
        let position = own.clauses.iter().position(|c| c.kind == ClauseKind::Group && c.head.contains(&self.index))?;
        let group = &own.clauses[position];
        let grouped = outline.list(group.body.clone());
        let is_same = own.items.len() == grouped.len()
            && own
                .items
                .iter()
                .zip(&grouped)
                .all(|(item, part)| outline.slice(&item.value).eq_ignore_ascii_case(outline.slice(part)));
        let select = own.clauses.iter().find(|clause| clause.kind == ClauseKind::Select)?;
        let has_having = own.clauses.iter().any(|clause| clause.kind == ClauseKind::Having);
        if !is_same || has_having || select.head.len() > 1 || position == 0 {
            return None;
        }
        let before = outline.range(&own.clauses[position - 1].body).end;
        let edits = vec![
            self.insert(self.end(select.head.start), format!(" {}", self.word("DISTINCT"))),
            Edit { range: before..outline.range(&group.body).end, text: String::new() },
        ];
        Some(Change::new("Replace GROUP BY with DISTINCT", edits))
    }

    /// Shows what the rows are grouped by.
    pub(super) fn show_group(&self) -> Option<Change> {
        let outline = self.outline;
        let own = &outline.queries[outline.query_at(self.index)?];
        let group = own.clauses.iter().find(|clause| clause.kind == ClauseKind::Group)?;
        let first = own.items.first()?;
        let is_there = (group.head.start..group.body.end).contains(&self.index);
        if !is_there || own.items.iter().any(|item| item.is_star) {
            return None;
        }
        let is_shown = |part: &&Span| {
            let text = outline.slice(part);
            let is_same = |item: &Item| {
                let last = outline.item_name(item).map(|name| outline.str(name));
                [Some(outline.slice(&item.value)), last].into_iter().flatten().any(|own| own.eq_ignore_ascii_case(text))
            };
            // The last part of `c.city` is enough, as with an item `city`.
            let short = text.rsplit('.').next().unwrap_or(text);
            let has_name =
                |item: &Item| outline.item_name(item).is_some_and(|name| outline.str(name).eq_ignore_ascii_case(short));
            text.parse::<usize>().is_ok() || own.items.iter().any(|item| is_same(item) || has_name(item))
        };
        let parts = outline.list(group.body.clone());
        // `ROLLUP (…)` and `city WITH ROLLUP` are no values.
        let is_value = |part: &&Span| {
            !outline.is_any(part.start, &["ROLLUP", "CUBE", "GROUPING"])
                && !outline.top_level((*part).clone()).any(|index| outline.is(index, "WITH"))
        };
        let hidden: Vec<&str> =
            parts.iter().filter(|part| !is_shown(part)).filter(is_value).map(|part| outline.slice(part)).collect();
        if hidden.is_empty() || self.is_numbered(own) {
            return None;
        }
        let hidden = hidden.join(", ");
        let edit = self.insert(self.start(first.value.start), format!("{hidden}, "));
        Some(Change::new(format!("Add {hidden} to SELECT"), vec![edit]))
    }

    /// Whether the query sorts or groups by the places of columns, which would then be others.
    pub(super) fn is_numbered(&self, query: &Query) -> bool {
        let clauses = query.clauses.iter().filter(|c| matches!(c.kind, ClauseKind::Group | ClauseKind::Order));
        let mut parts = clauses.flat_map(|clause| self.outline.list(clause.body.clone()));
        parts.any(|part| self.outline.tokens[part.start].kind == TokenKind::Number)
    }
}
