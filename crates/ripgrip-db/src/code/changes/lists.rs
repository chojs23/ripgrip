//! The order and the lines of a list.

use ripgrip_sql::{
    Edit,
    outline::{ClauseKind, Span},
};

use super::{Change, Writer};

impl Writer<'_, '_> {
    /// The parts around the comma at the caret change places. In an `INSERT`, the values of each row
    /// go with their columns.
    pub(super) fn swap(&self) -> Option<Change> {
        let outline = self.outline;
        if !outline.is(self.index, ",") {
            return None;
        }
        let inserted = outline.queries.iter().find_map(|query| {
            let lists: Vec<&Vec<Span>> = std::iter::once(&query.columns).chain(&query.rows).collect();
            let position = lists.iter().find_map(|list| list.iter().position(|part| part.end == self.index))?;
            // Without partners the values would end up in other columns.
            let has_partners = query.rows.iter().all(|row| row.len() == query.columns.len());
            let pair = |list: &Vec<Span>| Some((list.get(position)?.clone(), list.get(position + 1)?.clone()));
            Some(has_partners.then(|| lists.into_iter().map(pair).collect::<Option<Vec<_>>>()).flatten())
        });
        let pairs = match inserted {
            Some(pairs) => pairs?,
            None => {
                let position = outline.query_at(self.index)?;
                let query = &outline.queries[position];
                // Something else counts on the places of these columns.
                let is_counted = query.set.is_some()
                    || self.is_numbered(query)
                    || outline.queries.iter().any(|other| other.select == Some(position));
                let is_result = outline.clause_at(position, self.index).is_some_and(|c| c.kind == ClauseKind::Select);
                if is_result && is_counted {
                    return None;
                }
                let parts = self.list()?;
                let position = parts.iter().position(|part| part.end == self.index)?;
                vec![(parts[position].clone(), parts.get(position + 1)?.clone())]
            }
        };
        // A query that fills the columns has its own order.
        let has_query = outline
            .queries
            .iter()
            .any(|query| query.select.is_some() && query.columns.iter().any(|column| column.end == self.index));
        if has_query {
            return None;
        }
        let (first, second) = pairs.first()?;
        let title = format!("Swap {} and {}", outline.slice(first), outline.slice(second));
        let turn = |(a, b): &(Span, Span)| {
            [self.replace(a.clone(), outline.slice(b)), self.replace(b.clone(), outline.slice(a))]
        };
        Some(Change::new(title, pairs.iter().flat_map(turn).collect()))
    }

    /// Each part of a list on a line of its own, or all of them on one.
    pub(super) fn lines(&self) -> Option<Change> {
        let outline = self.outline;
        let parts = self.list().filter(|parts| parts.len() > 1)?;
        let gaps: Vec<_> = parts.windows(2).map(|pair| self.end(pair[0].end)..self.start(pair[1].start)).collect();
        let text = outline.text;
        // A comment can stand between them.
        if gaps.iter().any(|gap| !text[gap.clone()].trim().is_empty()) {
            return None;
        }
        let is_split = gaps.iter().any(|gap| text[gap.clone()].contains('\n'));
        let start = self.start(parts[0].start);
        let line = text[..start].rfind('\n').map_or(0, |end| end + 1);
        // Below the first one, however wide its signs are.
        let indent = " ".repeat(text[line..start].chars().count());
        let (title, gap) = match is_split {
            true => ("Put the list on one line", " ".to_owned()),
            false => ("Put each part of the list on its own line", format!("\n{indent}")),
        };
        let edits = gaps.into_iter().map(|range| Edit { range, text: gap.clone() }).collect();
        Some(Change::new(title, edits))
    }

    /// The parts of the list whose comma or first word is at the caret.
    fn list(&self) -> Option<Vec<Span>> {
        let outline = self.outline;
        let query = &outline.queries[outline.query_at(self.index)?];
        let lists = [ClauseKind::Select, ClauseKind::Group, ClauseKind::Order, ClauseKind::Set, ClauseKind::Values];
        let clause = query
            .clauses
            .iter()
            .filter(|clause| lists.contains(&clause.kind))
            .find(|clause| (clause.head.start..clause.body.end).contains(&self.index))?;
        let is_own = |parts: &Vec<Span>| {
            clause.head.contains(&self.index)
                || outline.is(self.index, ",") && parts.iter().any(|part| part.end == self.index)
        };
        Some(outline.list(clause.body.clone())).filter(is_own)
    }
}
