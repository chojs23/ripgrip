//! What can be written at a place in a query.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

use ripgrip_sql::{
    CompletionContext, TokenKind,
    outline::{ClauseKind, Origin, Outline, Role, Span},
    statement_at,
};

use super::{
    Candidate, CandidateKind, Case, Wishes, built_in, called, called_in, identifier, keywords, named, relation_name,
    relations, table, templates, words,
};
use crate::{
    Catalog, Engine, RoutineKind,
    code::{
        Names, about,
        changes::{alias, aliases},
        joins::{Side, conditions, related},
        names::{Field, Found, is_aggregate},
    },
};

/// Stands for the word at the caret, so that a statement keeps its shape while it is written.
const WORD: &str = "caret_";

/// The candidates in their order, and for how many letters they help. `None` if the caret is
/// not in a query.
pub(super) fn candidates(
    catalog: Option<&Catalog>,
    wishes: Wishes,
    engine: Engine,
    text: &str,
    context: &CompletionContext,
    case: Case,
) -> Option<(Vec<Candidate>, usize)> {
    let prefix = &context.prefix;
    let whole = format!("{}{WORD}{}", &text[..prefix.start], &text[prefix.end..]);
    let statement = statement_at(&whole, prefix.start, engine.dialect())?.range;
    let outline = Outline::new(&whole, statement, engine.dialect())?;
    let index = outline.tokens.iter().position(|token| token.start == prefix.start)?;
    let query = outline.query_at(index)?;
    let names = Names::new(&outline, engine, catalog);
    let caret = Caret {
        names: &names,
        outline: &outline,
        wishes,
        engine,
        catalog,
        index,
        query,
        case,
        is_typed: !prefix.is_empty(),
    };
    let mut found = Vec::new();
    let before = index.wrapping_sub(1);
    let is_certain = match outline.role(index) {
        _ if outline.is(before, "NULLS") => {
            found.extend(words(&["FIRST", "LAST"], case));
            true
        }
        _ if caret.in_when() => {
            found.extend(words(&["MATCHED", "NOT MATCHED", "NOT MATCHED BY SOURCE"], case));
            true
        }
        _ if outline.is(before, "THEN") && outline.merges() && outline.clause_of(index) == Some(ClauseKind::Other) => {
            found.extend(words(&["UPDATE SET", "INSERT", "DELETE", "DO NOTHING"], case));
            true
        }
        Role::Schema => {
            let schemas = catalog.into_iter().flat_map(|catalog| &catalog.schemas);
            found.extend(schemas.map(|schema| named(engine, &schema.name, CandidateKind::Schema, "")));
            true
        }
        Role::Table(query, source) => {
            caret.tables(&mut found, query, source, context);
            true
        }
        // `SET o.total` in MySQL and SQL Server
        Role::TargetColumn(_) if names.is_qualified(index) => {
            caret.members(&mut found, text, prefix);
            false
        }
        Role::TargetColumn(query) => {
            found.extend(caret.target_columns(query));
            if caret.takes_list(query) {
                let names = found.iter().map(|column| column.insert.clone()).collect();
                caret.add_list(&mut found, names, !caret.is_typed);
            }
            false
        }
        Role::Using(query, source) => {
            found.extend(caret.common_columns(query, source));
            false
        }
        Role::Cte(_) | Role::ColumnAlias | Role::Hidden => false,
        _ if names.is_qualified(index) => {
            caret.members(&mut found, text, prefix);
            false
        }
        Role::SourceAlias(query, source) if outline.is(index - 1, "AS") => {
            found.extend(caret.new_aliases(query, source));
            true
        }
        Role::SourceAlias(..) | Role::ItemAlias(..) if !caret.next_words(&mut found) => {
            // Mostly this is a new short name, and Enter behind it should start a new line.
            let typed = text[prefix.clone()].to_lowercase();
            found.retain(|candidate| candidate.label.to_lowercase().starts_with(&typed));
            return Some((found, 2));
        }
        Role::SourceAlias(..) | Role::ItemAlias(..) => true,
        Role::Used if outline.is(before, "(") && caret.is_window(before) => {
            found.extend(words(&["PARTITION BY", "ORDER BY"], case));
            true
        }
        Role::Used if caret.follows_value() => {
            let is_certain = caret.next_words(&mut found);
            // The word in front can be one that is not known here.
            caret.expressions(&mut found, text, prefix);
            is_certain
        }
        Role::Used => {
            let is_certain = caret.conditions(&mut found);
            caret.expressions(&mut found, text, prefix);
            let groups = caret.ungrouped();
            let is_open = !groups.is_empty();
            match is_open {
                true => caret.add_list(&mut found, groups, !caret.is_typed),
                false => caret.add_list(&mut found, caret.unselected(), !caret.is_typed),
            }
            is_certain || is_open
        }
    };
    Some((found, usize::from(!is_certain)))
}

struct Caret<'a, 'b> {
    names: &'b Names<'a>,
    outline: &'b Outline<'a>,
    wishes: Wishes<'b>,
    engine: Engine,
    catalog: Option<&'a Catalog>,
    index: usize,
    query: usize,
    case: Case,
    /// Whether a part of the word is there already.
    is_typed: bool,
}

impl<'a> Caret<'a, '_> {
    // ------------------------------------------------------------------------
    // Tables
    // ------------------------------------------------------------------------

    fn tables(&self, found: &mut Vec<Candidate>, query: usize, source: usize, context: &CompletionContext) {
        let Some(catalog) = self.catalog else { return };
        if self.names.is_qualified(self.index) {
            if let Some(schema) = catalog.schema(&self.outline.name(self.index - 2)) {
                found.extend(schema.tables.iter().map(|own| table(self.engine, schema, own)));
            }
        } else {
            self.joins(found, catalog, query, source);
            let ctes = context.ctes.iter().filter(|name| self.outline.cte(name, self.index).is_some());
            found.extend(ctes.map(|name| named(self.engine, name, CandidateKind::View, "CTE")));
            relations(found, catalog, self.wishes.names, self.engine);
        }
        if self.wishes.names.table_aliases && self.outline.queries[query].sources[source].alias.is_none() {
            self.add_aliases(found, query, source);
        }
    }

    /// Writes a new short name behind each table.
    fn add_aliases(&self, found: &mut [Candidate], query: usize, source: usize) {
        let Some(front) = self.before_alias(query, source) else { return };
        let taken = self.taken(query, source);
        // Behind an alias, `customers.name` would not work any more.
        let outline = self.outline;
        let is_used = |index: &usize| outline.role(*index) == Role::Used && outline.is(index + 1, ".");
        let used: HashSet<String> =
            (0..outline.tokens.len()).filter(is_used).map(|index| outline.name(index).to_lowercase()).collect();
        let is_table = |own: &&mut Candidate| matches!(own.kind, CandidateKind::Table | CandidateKind::View);
        for own in found.iter_mut().filter(is_table).filter(|own| !used.contains(&own.label.to_lowercase())) {
            own.insert = format!("{} {front}{}", own.insert, alias(self.engine, &own.label, &taken));
        }
    }

    /// What stands between a table and its short name. `None` if there can be no such name.
    fn before_alias(&self, query: usize, source: usize) -> Option<&'static str> {
        let own = &self.outline.queries[query];
        if own.target != Some(source) {
            return Some("");
        }
        let is_delete = self.outline.is(own.span.start, "DELETE");
        let is_mariadb = self.catalog.is_some_and(|catalog| catalog.is_mariadb);
        match self.engine {
            _ if !is_delete && !self.outline.is(own.span.start, "UPDATE") => None,
            // It names the table in a `FROM` of its own.
            Engine::SqlServer => None,
            Engine::Redshift if is_delete => None,
            // Only its latest versions can do this.
            Engine::Mysql if is_delete && is_mariadb => None,
            Engine::Sqlite => Some(if self.case == Case::Upper { "AS " } else { "as " }),
            _ => Some(""),
        }
    }

    /// All names in the statement that the short name of a table must not have.
    fn taken(&self, query: usize, source: usize) -> Vec<String> {
        let outline = self.outline;
        let sources = outline.queries.iter().enumerate().flat_map(|(own, query)| {
            query.sources.iter().enumerate().map(move |(position, source)| ((own, position), source))
        });
        let others = sources.filter(|(place, _)| *place != (query, source));
        let labels = others.filter_map(|(_, other)| outline.label(other));
        labels.chain(outline.ctes.iter().map(|cte| outline.name(cte.name))).collect()
    }

    /// Short names for the table in front of the caret.
    fn new_aliases(&self, query: usize, source: usize) -> impl Iterator<Item = Candidate> {
        let names = match &self.outline.queries[query].sources[source].origin {
            Origin::Table(names) => names.last().map(|name| self.outline.name(*name)),
            _ => None,
        };
        let front = self.before_alias(query, source);
        let all = names.filter(|_| front.is_some()).map(|name| aliases(self.engine, &name, &self.taken(query, source)));
        let front = front.filter(|_| !self.outline.is(self.index - 1, "AS")).unwrap_or_default();
        let candidate = move |name: String| Candidate::new(&name, format!("{front}{name}"), CandidateKind::Alias);
        all.into_iter().flatten().map(candidate)
    }

    /// Tables that belong together with one that is already there, with the condition.
    fn joins(&self, found: &mut Vec<Candidate>, catalog: &'a Catalog, query: usize, source: usize) {
        let sources = &self.outline.queries[query].sources;
        let join = sources[source].join.as_ref();
        let is_open = join.is_some_and(|join| {
            let is_cross = self.outline.is_any(join.head.start, &["CROSS", "NATURAL", "POSITIONAL"]);
            !is_cross && join.on.is_none() && join.using.is_none()
        });
        // What follows can be meant for this table already, such as its alias.
        if !is_open || sources[source].alias.is_some() {
            return;
        }
        let taken: Vec<String> = (0..sources.len())
            .filter(|own| *own != source)
            .filter_map(|own| self.outline.label(&sources[own]))
            .collect();
        let has_aliases = self.wishes.names.table_aliases || sources.iter().any(|own| own.alias.is_some());
        let all_taken = self.taken(query, source);
        for other in (0..source).flat_map(|other| Side::all(self.names, query, other)) {
            for (schema, joined) in related(catalog, &other) {
                let is_taken = taken.iter().any(|name| name.eq_ignore_ascii_case(&joined.name));
                let relation = relation_name(catalog, self.wishes.names.qualify, self.engine, schema, joined);
                let short = (has_aliases || is_taken).then(|| alias(self.engine, &joined.name, &all_taken));
                let label = short.clone().unwrap_or_else(|| joined.name.clone());
                let short = short.map(|short| format!(" {short}")).unwrap_or_default();
                let side = Side::of_table(schema, joined, label);
                for condition in conditions(self.engine, &side, &other) {
                    let insert = format!("{relation}{short} {} {condition}", self.case.write("ON"));
                    let label = format!("{}{short} {} {condition}", joined.name, self.case.write("ON"));
                    found.push(Candidate {
                        about: Some(about::table_in_short(joined)),
                        ..Candidate::new(label, insert, CandidateKind::Condition)
                    });
                }
            }
        }
    }

    /// At the start of a condition of a join: what its table has in common with the others.
    /// Returns whether nothing else is there yet.
    fn conditions(&self, found: &mut Vec<Candidate>) -> bool {
        let outline = self.outline;
        let sources = &outline.queries[self.query].sources;
        let contains = |source: &usize| {
            let on = sources[*source].join.as_ref().and_then(|join| join.on.as_ref());
            on.is_some_and(|on| on.contains(&self.index))
        };
        let Some(joined) = (0..sources.len()).find(contains) else { return false };
        if !outline.is_any(self.index - 1, &["ON", "AND"]) {
            return false;
        }
        let on = sources[joined].join.as_ref().and_then(|join| join.on.clone()).expect("it contains the caret");
        let written = outline.slice(&on).to_lowercase();
        let all =
            self.conditions_of(joined).into_iter().filter(|condition| !written.contains(&condition.to_lowercase()));
        let start = found.len();
        found.extend(all.map(|condition| Candidate::new(&condition, &condition, CandidateKind::Condition)));
        outline.is(self.index - 1, "ON") && found.len() > start
    }

    fn conditions_of(&self, joined: usize) -> Vec<String> {
        let sides = Side::all(self.names, self.query, joined);
        let others: Vec<_> = (0..joined).flat_map(|other| Side::all(self.names, self.query, other)).collect();
        let pairs = sides.iter().flat_map(|side| others.iter().map(move |other| (side, other)));
        pairs.flat_map(|(side, other)| conditions(self.engine, side, other)).collect()
    }

    // ------------------------------------------------------------------------
    // Columns
    // ------------------------------------------------------------------------

    fn column(&self, field: &Field, label: Option<&str>, detail: Option<&str>) -> Option<Candidate> {
        let name = field.name.as_ref()?;
        let insert = identifier(self.engine, name);
        let insert = match label {
            Some(label) => format!("{}.{insert}", identifier(self.engine, label)),
            None => insert,
        };
        let type_name = field.info.map_or("", |info| info.type_name.as_str());
        let detail = [Some(type_name), detail].into_iter().flatten().filter(|part| !part.is_empty());
        let detail = detail.collect::<Vec<_>>().join(" · ");
        let comment = field.info.and_then(|info| info.comment.clone()).filter(|comment| !comment.is_empty());
        Some(Candidate {
            about: comment.as_deref().map(about::comment),
            ..Candidate::new(name, insert, CandidateKind::Column).detail(detail)
        })
    }

    /// The columns of everything that can be read here. One that is in several tables gets the
    /// name of its table in front.
    fn columns(&self, found: &mut Vec<Candidate>) {
        let mut next = Some(self.query);
        let mut inner: HashMap<String, usize> = HashMap::new();
        while let Some(query) = next {
            let own = &self.outline.queries[query];
            let sources = 0..own.sources.len();
            let all: Vec<_> =
                sources.filter_map(|source| Some((source, self.names.named_fields(query, source)?))).collect();
            let mut count = inner.clone();
            for name in all.iter().flat_map(|(_, fields)| fields.iter()).filter_map(|field| field.name.as_ref()) {
                *count.entry(name.to_lowercase()).or_default() += 1;
            }
            let is_long = all.len() > 1 || query != self.query;
            for (source, fields) in &all {
                let label = self.outline.label(&own.sources[*source]);
                for field in fields.iter() {
                    let is_several = field.name.as_ref().is_some_and(|name| count[&name.to_lowercase()] > 1);
                    let front = label.as_deref().filter(|_| is_several);
                    found.extend(self.column(field, front, label.as_deref().filter(|_| is_long)));
                }
            }
            for (source, _) in &all {
                let own = &own.sources[*source];
                let Some(label) = self.outline.label(own) else { continue };
                let detail = if own.alias.is_some() { self.outline.slice(&own.span) } else { "" };
                let detail = if detail.starts_with('(') { "" } else { detail };
                found.push(named(self.engine, &label, CandidateKind::Table, detail));
            }
            inner = count;
            next = own.parent;
        }
    }

    /// Puts all of these into one more candidate, before or after the single ones.
    fn add_list(&self, found: &mut Vec<Candidate>, names: Vec<String>, is_first: bool) {
        /// The list next to the caret is not wider than this.
        const LETTERS: usize = 60;
        let insert = names.join(", ");
        let is_plain = names.len() == 1 && found.iter().any(|other| other.insert == insert);
        if names.is_empty() || is_plain {
            return;
        }
        let mut label = names[0].clone();
        for name in &names[1..] {
            if label.chars().count() + name.chars().count() > LETTERS {
                label.push_str(", …");
                break;
            }
            label = format!("{label}, {name}");
        }
        let list = Candidate::new(label, insert, CandidateKind::Column);
        let after = found.iter().rposition(|other| other.kind == CandidateKind::Column).map_or(0, |last| last + 1);
        found.insert(if is_first { 0 } else { after }, list);
    }

    /// The columns of all tables that the result does not have yet, where one of its columns starts.
    fn unselected(&self) -> Vec<String> {
        let outline = self.outline;
        let own = &outline.queries[self.query];
        let is_here = |span: &Span| *span == (self.index..self.index + 1);
        let is_start = own.items.iter().any(|item| is_here(&item.value));
        if !is_start || own.items.iter().any(|item| item.is_star) {
            return Vec::new();
        }
        let others = own.items.iter().filter(|item| !is_here(&item.value)).filter_map(|item| outline.item_name(item));
        let others: Vec<String> = others.map(|name| outline.name(name).to_lowercase()).collect();
        let sources = 0..own.sources.len();
        let Some(all) = sources.map(|source| self.names.fields(self.query, source)).collect::<Option<Vec<_>>>() else {
            return Vec::new();
        };
        let mut count: HashMap<String, usize> = HashMap::new();
        let mut names = Vec::new();
        for (source, fields) in own.sources.iter().zip(&all) {
            for name in fields.iter().filter_map(|field| field.name.as_ref()) {
                // Joined with `USING`, two of them are one.
                let is_shared = source.join.as_ref().is_some_and(|join| {
                    let mut using = join.using.iter().flatten();
                    join.is_natural || using.any(|column| outline.name(*column).eq_ignore_ascii_case(name))
                });
                let before = count.entry(name.to_lowercase()).or_default();
                if *before == 0 || !is_shared {
                    *before += 1;
                    names.push((source, name));
                }
            }
        }
        let names = names.into_iter().filter(|(_, name)| !others.contains(&name.to_lowercase()));
        let written = names.map(|(source, name)| {
            let label = outline.label(source).filter(|_| count[&name.to_lowercase()] > 1);
            let name = identifier(self.engine, name);
            match label {
                Some(label) => format!("{}.{name}", identifier(self.engine, &label)),
                None => name,
            }
        });
        written.collect()
    }

    /// What the result shows of each group, where the rows are not grouped by it yet.
    fn ungrouped(&self) -> Vec<String> {
        let outline = self.outline;
        let own = &outline.queries[self.query];
        let group = own.clauses.iter().find(|clause| clause.kind == ClauseKind::Group);
        let parts = group.map(|group| outline.list(group.body.clone())).unwrap_or_default();
        if !parts.contains(&(self.index..self.index + 1)) || own.items.iter().any(|item| item.is_star) {
            return Vec::new();
        }
        let is_grouped = |text: &str| parts.iter().any(|part| outline.slice(part).eq_ignore_ascii_case(text));
        let is_same = |span: &Span| {
            // A fixed value is the same in all rows, and a window looks at the finished groups.
            let is_call = |index: &usize| outline.is_name(*index) && outline.is(index + 1, "(");
            span.clone().any(|index| outline.is_name(index))
                && !span.clone().any(|index| outline.is(index, "OVER"))
                && !span.clone().filter(is_call).any(|index| is_aggregate(outline, index))
        };
        let values = own.items.iter().map(|item| &item.value).filter(|value| is_same(value));
        let mut names: Vec<String> = Vec::new();
        for text in values.map(|value| outline.slice(value)).filter(|text| !is_grouped(text)) {
            if !names.iter().any(|name| name == text) {
                names.push(text.to_owned());
            }
        }
        names
    }

    /// Whether the caret is in a list of columns that get a value.
    fn takes_list(&self, query: usize) -> bool {
        let own = &self.outline.queries[query];
        let clause = self.outline.clause_at(query, self.index).map(|clause| clause.kind);
        let is_open = self.outline.opening(self.index).is_some_and(|open| open >= own.span.start);
        is_open && clause != Some(ClauseKind::Conflict)
    }

    /// The columns of the table that is written to, without those that are already there.
    fn target_columns(&self, query: usize) -> Vec<Candidate> {
        let own = &self.outline.queries[query];
        // `UPDATE a JOIN b` of MySQL can write to both.
        let is_any = self.engine == Engine::Mysql && self.outline.is(own.span.start, "UPDATE");
        let targets = if is_any { 0..own.sources.len() } else { own.target.map_or(0..0, |target| target..target + 1) };
        if targets.len() > 1 {
            let mut found = Vec::new();
            self.columns(&mut found);
            return found;
        }
        let fields = targets.last().and_then(|target| self.names.fields(query, target));
        let is_new_row = self.outline.clause_at(query, self.index).is_some_and(|c| c.kind == ClauseKind::Target);
        let written = |field: &&Field| {
            let mut columns = own.columns.iter().filter(|column| is_new_row && !column.contains(&self.index));
            columns.any(|column| field.is(&self.outline.name(column.start)))
        };
        let fields = fields.iter().flat_map(|fields| fields.iter()).filter(|field| !written(field));
        // The server fills in the others.
        let fields = fields.filter(|field| field.info.is_none_or(|info| !info.generated));
        fields.filter_map(|field| self.column(field, None, None)).collect()
    }

    /// The columns that a joined table shares with the tables before it.
    fn common_columns(&self, query: usize, source: usize) -> Vec<Candidate> {
        let before: Vec<_> = (0..source).filter_map(|other| self.names.fields(query, other)).collect();
        let is_shared = |field: &&Field| {
            let name = field.name.as_ref();
            name.is_some_and(|name| before.iter().any(|fields| fields.iter().any(|other| other.is(name))))
        };
        let fields = self.names.fields(query, source);
        let fields = fields.iter().flat_map(|fields| fields.iter()).filter(is_shared);
        fields.filter_map(|field| self.column(field, None, None)).collect()
    }

    /// What comes after `name.`
    fn members(&self, found: &mut Vec<Candidate>, text: &str, prefix: &Range<usize>) {
        let outline = self.outline;
        let label = outline.name(self.index - 2);
        if let Some((query, source)) = self.names.source(&label, self.index) {
            let fields = self.names.named_fields(query, source);
            let fields = fields.iter().flat_map(|fields| fields.iter());
            found.extend(fields.filter_map(|field| self.column(field, None, None)));
            let place = self.index - 2..self.index + 1;
            if outline.queries[self.query].items.iter().any(|item| item.value == place) {
                let label = outline.str(self.index - 2);
                let names = found.iter().enumerate().map(|(position, column)| match position {
                    // The name of the table is in front of the caret.
                    0 => column.insert.clone(),
                    _ => format!("{label}.{}", column.insert),
                });
                self.add_list(found, names.collect(), false);
            }
            return;
        }
        if let Some(schema) = self.catalog.and_then(|catalog| catalog.schema(&label)) {
            found.extend(schema.tables.iter().map(|own| table(self.engine, schema, own)));
            found.extend(called_in(schema, "", self.engine, RoutineKind::Function, text, prefix.end));
            return;
        }
        // `total.cast` becomes `CAST(total AS …)`, and `o.total.cast` too.
        let last = self.index - 2;
        let mut first = last;
        while self.names.is_qualified(first) {
            first -= 2;
        }
        let is_column = first < last || matches!(self.names.column(last), Found::Field(_));
        let start = outline.range(&(first..last)).start;
        found.extend(templates::for_value(outline.slice(&(first..last + 1)), start, is_column, self.case));
    }

    fn expressions(&self, found: &mut Vec<Candidate>, text: &str, prefix: &Range<usize>) {
        let own = &self.outline.queries[self.query];
        let clause = self.outline.clause_at(self.query, self.index).map(|clause| clause.kind);
        // Behind a `UNION`, only its result can be sorted.
        if let Some(sorted) = own.sorts.filter(|_| clause == Some(ClauseKind::Order)) {
            let fields = self.names.result(sorted);
            let fields = fields.iter().flat_map(|fields| fields.iter());
            found.extend(fields.filter_map(|field| self.column(field, None, Some("of the result"))));
            return found.extend(keywords(self.engine, self.case));
        }
        let sees_aliases = match clause {
            Some(ClauseKind::Order) => true,
            // Oracle only knows them there from version 23.
            Some(ClauseKind::Group) => !matches!(self.engine, Engine::SqlServer | Engine::Oracle),
            Some(ClauseKind::Having) => {
                let others = [Engine::Mysql, Engine::Sqlite, Engine::Redshift, Engine::DuckDb, Engine::ClickHouse];
                others.contains(&self.engine)
            }
            Some(ClauseKind::Where) => matches!(self.engine, Engine::DuckDb | Engine::ClickHouse),
            _ => false,
        };
        if sees_aliases {
            let aliases = own.items.iter().filter_map(|item| item.alias);
            found
                .extend(aliases.map(|alias| {
                    named(self.engine, &self.outline.name(alias), CandidateKind::Column, "of the result")
                }));
        }
        let rows: &[&str] = match clause {
            Some(ClauseKind::Conflict) if self.engine != Engine::Mysql => &["excluded"],
            _ if self.names.is_output(self.query, self.index) => &["inserted", "deleted"],
            _ => &[],
        };
        found.extend(rows.iter().map(|row| named(self.engine, row, CandidateKind::Table, "")));
        // The values of a new row cannot look at the table.
        let is_new_row = clause == Some(ClauseKind::Values) && !self.outline.merges();
        if !is_new_row && clause != Some(ClauseKind::Limit) {
            self.columns(found);
        }
        if self.outline.is(self.index.wrapping_sub(1), "(") {
            found.extend(words(&["SELECT"], self.case));
        }
        found.extend(called(self.catalog, self.wishes.names, self.engine, RoutineKind::Function, text, prefix.end));
        found.extend(built_in(self.engine, text, prefix.end, self.case));
        found.extend(keywords(self.engine, self.case));
    }

    // ------------------------------------------------------------------------
    // Words
    // ------------------------------------------------------------------------

    /// Whether the token before the caret ends a value, so that an operator or the next part of
    /// the statement comes here.
    fn follows_value(&self) -> bool {
        let Some(before) = self.index.checked_sub(1) else { return false };
        let outline = self.outline;
        match outline.tokens[before].kind {
            TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::Number | TokenKind::String => true,
            TokenKind::Keyword => outline.is_any(before, &["NULL", "TRUE", "FALSE", "END"]),
            _ if outline.is(before, "*") => {
                before == 0 || outline.is_any(before - 1, &["SELECT", ".", ",", "DISTINCT", "ALL"])
            }
            _ => outline.is(before, ")"),
        }
    }

    /// The words that can follow here come first, then all others. Returns whether an `INSERT`
    /// needs its columns.
    fn next_words(&self, found: &mut Vec<Candidate>) -> bool {
        let outline = self.outline;
        let own = &outline.queries[self.query];
        let clause = outline.clause_at(self.query, self.index).map(|clause| clause.kind);
        let is_mysql = self.engine == Engine::Mysql;
        let start = own.span.start;
        let is_insert = outline.is_any(start, &["INSERT", "REPLACE"]);
        let mut is_certain = false;
        if let Some(open) = self.outline.opening(self.index).filter(|open| *open >= start)
            && !(clause == Some(ClauseKind::From) && !self.in_join_condition())
        {
            let next = self.inner_words(open);
            found.extend(words(next, self.case));
            found.extend(words(OPERATORS, self.case));
            found.extend(keywords(self.engine, self.case));
            return false;
        }
        let aliases = || match outline.role(self.index) {
            Role::SourceAlias(query, source) => self.new_aliases(query, source).collect(),
            _ => Vec::new(),
        };
        let next: &[&str] = match clause {
            _ if outline.is(start, "MERGE") => {
                if clause == Some(ClauseKind::From) {
                    self.join_condition(found);
                }
                match clause {
                    Some(ClauseKind::Target) if self.names.outline.queries[self.query].clauses.len() < 2 => &["USING"],
                    Some(ClauseKind::Target) => &["VALUES"],
                    Some(ClauseKind::When) => &["AND", "THEN"],
                    Some(ClauseKind::From | ClauseKind::Set | ClauseKind::Values | ClauseKind::Other) => AFTER_MERGED,
                    _ => &[],
                }
            }
            _ if is_insert && matches!(clause, Some(ClauseKind::Target | ClauseKind::Other) | None) => {
                is_certain = self.row(found);
                &["VALUES", "SELECT", "DEFAULT VALUES"]
            }
            _ if is_insert && is_mysql => &["ON DUPLICATE KEY UPDATE"],
            _ if is_insert => &["ON CONFLICT", "RETURNING"],
            Some(ClauseKind::Target) if outline.is(start, "UPDATE") => &["SET"],
            Some(ClauseKind::Target) => &["WHERE", "USING", "RETURNING"],
            Some(ClauseKind::Set) if is_mysql => &["WHERE", "ORDER BY", "LIMIT"],
            Some(ClauseKind::Set) => &["WHERE", "FROM", "RETURNING"],
            Some(ClauseKind::Select) => &["FROM", "AS", "OVER"],
            Some(ClauseKind::From) => {
                self.join_condition(found);
                found.extend(aliases());
                AFTER_TABLE
            }
            Some(ClauseKind::Where | ClauseKind::Having) => AFTER_CONDITION,
            Some(ClauseKind::Group) => &["HAVING", "ORDER BY", "LIMIT"],
            Some(ClauseKind::Order) => &["ASC", "DESC", "NULLS FIRST", "NULLS LAST", "LIMIT", "OFFSET"],
            Some(ClauseKind::Limit) => &["OFFSET"],
            _ => &[],
        };
        match self.engine {
            Engine::SqlServer => {
                found.extend(words(&next.iter().copied().filter(|word| is_tsql(word)).collect::<Vec<_>>(), self.case));
                found.extend(words(mssql_words(clause), self.case));
            }
            Engine::Redshift => {
                let is_there = |word: &&str| !matches!(*word, "RETURNING" | "ON CONFLICT");
                found.extend(words(&next.iter().copied().filter(is_there).collect::<Vec<_>>(), self.case));
                if matches!(clause, Some(ClauseKind::From | ClauseKind::Where | ClauseKind::Group)) {
                    found.extend(words(&["QUALIFY"], self.case));
                }
            }
            Engine::Oracle => {
                let is_delete = outline.is(start, "DELETE");
                let is_there = |word: &&str| match *word {
                    "LIMIT" | "ON CONFLICT" | "DEFAULT VALUES" => false,
                    "USING" => !is_delete,
                    _ => true,
                };
                found.extend(words(&next.iter().copied().filter(is_there).collect::<Vec<_>>(), self.case));
                found.extend(words(oracle_words(clause), self.case));
            }
            _ => found.extend(words(next, self.case)),
        }
        // In front of it, they would only be in the way of `SET`.
        if clause == Some(ClauseKind::Target) {
            found.extend(aliases());
        }
        if clause != Some(ClauseKind::Where) {
            found.extend(words(OPERATORS, self.case));
        }
        found.extend(keywords(self.engine, self.case));
        is_certain
    }

    fn in_join_condition(&self) -> bool {
        let sources = &self.outline.queries[self.query].sources;
        let conditions = sources.iter().filter_map(|source| source.join.as_ref()?.on.as_ref());
        conditions.into_iter().any(|on| on.contains(&self.index))
    }

    /// Whether the word behind a `WHEN` of a `MERGE` is at the caret.
    fn in_when(&self) -> bool {
        let clause = self.outline.clause_at(self.query, self.index);
        clause.is_some_and(|clause| clause.kind == ClauseKind::When && clause.body.start == self.index)
    }

    /// Whether a parenthesis belongs to an `OVER` or a `WINDOW`.
    fn is_window(&self, open: usize) -> bool {
        let before = open.wrapping_sub(1);
        let clause = self.outline.clause_at(self.query, open).map(|clause| clause.kind);
        self.outline.is(before, "OVER") || clause == Some(ClauseKind::Window) && self.outline.is(before, "AS")
    }

    /// What can follow a value in these parentheses, but not outside of them.
    fn inner_words(&self, open: usize) -> &'static [&'static str] {
        let outline = self.outline;
        let is_start = |index: &usize| outline.is_any(*index, &["ORDER", "PARTITION"]);
        let start = outline.top_level(open + 1..self.index).filter(is_start).last();
        let before = open.wrapping_sub(1);
        match start {
            Some(start) if outline.is(start, "PARTITION") => &["ORDER BY"],
            Some(_) if matches!(self.engine, Engine::Mysql | Engine::SqlServer) => &["ASC", "DESC"],
            Some(_) => &["ASC", "DESC", "NULLS FIRST", "NULLS LAST"],
            None if outline.is_any(before, &["CAST", "TRY_CAST"]) => &["AS"],
            None if outline.is(before, "EXTRACT") => &["FROM"],
            None => &[],
        }
    }

    /// `ON …` behind a joined table that has no condition yet.
    fn join_condition(&self, found: &mut Vec<Candidate>) {
        let sources = &self.outline.queries[self.query].sources;
        let is_before = |source: &usize| sources[*source].span.end <= self.index;
        let Some(joined) = (0..sources.len()).rfind(is_before) else { return };
        let is_open = sources[joined].join.as_ref().is_some_and(|join| join.on.is_none() && join.using.is_none());
        if !is_open {
            return;
        }
        for mut side in Side::all(self.names, self.query, joined) {
            // The word at the caret is no alias yet.
            if sources[joined].alias == Some(self.index) {
                let Origin::Table(names) = &sources[joined].origin else { continue };
                side.label = names.last().map(|name| self.outline.name(*name)).unwrap_or_default();
            }
            for other in (0..joined).flat_map(|other| Side::all(self.names, self.query, other)) {
                for condition in conditions(self.engine, &side, &other) {
                    let text = format!("{} {condition}", self.case.write("ON"));
                    found.push(Candidate::new(&text, &text, CandidateKind::Condition));
                }
            }
        }
        found.extend(words(if self.engine == Engine::SqlServer { &["ON"] } else { &["ON", "USING"] }, self.case));
    }

    /// The columns and the values of a new row.
    fn row(&self, found: &mut Vec<Candidate>) -> bool {
        let own = &self.outline.queries[self.query];
        let is_new = own.columns.is_empty() && own.rows.is_empty() && own.select.is_none();
        let target = own.target.filter(|target| is_new && own.sources[*target].span.end == self.index);
        let Some(fields) = target.and_then(|target| self.names.fields(self.query, target)) else { return false };
        let is_given = |field: &&Field| field.info.is_some_and(|info| templates::is_given(self.engine, info));
        let names = fields.iter().filter(is_given).filter_map(|field| field.name.as_ref());
        let names: Vec<String> = names.map(|name| identifier(self.engine, name)).collect();
        if names.is_empty() {
            return false;
        }
        let mut insert = format!("({}) {} (", names.join(", "), self.case.write("VALUES"));
        let mut stops = Vec::new();
        for (position, name) in names.iter().enumerate() {
            if position > 0 {
                insert.push_str(", ");
            }
            stops.push(insert.len()..insert.len() + name.len());
            insert.push_str(name);
        }
        insert.push(')');
        stops.push(insert.len()..insert.len());
        let label = format!("({}) {} (…)", names.join(", "), self.case.write("VALUES"));
        found.push(Candidate { stops, ..Candidate::new(label, insert, CandidateKind::Template) });
        true
    }
}

/// What can follow in Oracle only.
fn oracle_words(clause: Option<ClauseKind>) -> &'static [&'static str] {
    match clause {
        Some(ClauseKind::From) => &["FETCH FIRST", "START WITH", "CONNECT BY", "MINUS"],
        Some(ClauseKind::Where) => &["FETCH FIRST", "CONNECT BY", "MINUS"],
        Some(ClauseKind::Group | ClauseKind::Having | ClauseKind::Order) => &["FETCH FIRST"],
        _ => &[],
    }
}

fn is_tsql(word: &str) -> bool {
    let others = ["LIMIT", "RETURNING", "ON CONFLICT", "USING", "NULLS FIRST", "NULLS LAST"];
    !others.contains(&word)
}

/// What only SQL Server has in these places.
fn mssql_words(clause: Option<ClauseKind>) -> &'static [&'static str] {
    match clause {
        Some(ClauseKind::From) => &["CROSS APPLY", "OUTER APPLY", "WITH (NOLOCK)"],
        Some(ClauseKind::Target | ClauseKind::Set) => &["OUTPUT"],
        Some(ClauseKind::Limit) => &["ROWS", "FETCH NEXT"],
        _ => &[],
    }
}

const AFTER_TABLE: &[&str] = &[
    "JOIN",
    "LEFT JOIN",
    "WHERE",
    "GROUP BY",
    "ORDER BY",
    "LIMIT",
    "INNER JOIN",
    "RIGHT JOIN",
    "CROSS JOIN",
    "UNION",
    "UNION ALL",
];

/// Between the parts of a `MERGE`.
const AFTER_MERGED: &[&str] = &["WHEN MATCHED THEN", "WHEN NOT MATCHED THEN"];

const AFTER_CONDITION: &[&str] = &[
    "AND",
    "OR",
    "IS NULL",
    "IS NOT NULL",
    "IN",
    "NOT IN",
    "LIKE",
    "NOT LIKE",
    "BETWEEN",
    "GROUP BY",
    "ORDER BY",
    "LIMIT",
];

const OPERATORS: &[&str] =
    &["AND", "OR", "IS NULL", "IS NOT NULL", "IN", "NOT IN", "LIKE", "NOT LIKE", "BETWEEN", "ORDER BY", "GROUP BY"];
