//! Names that do not exist, or that could mean several things.

use ripgrip_sql::{
    Edit, TYPES, TokenKind, oracle,
    outline::{ClauseKind, Origin, Role, Source},
};

use super::{Change, Check, Checker, remove_cte};
use crate::{
    Engine,
    code::{Thing, names::Found},
    complete::identifier,
    edit::quote,
};

/// Words with a meaning of their own in some places. The lexer takes them for names.
const WORDS: &[&str] = &[
    "against",
    "any",
    "array",
    "asymmetric",
    "at",
    "binary",
    "boolean",
    "both",
    "century",
    "cube",
    "current",
    "current_catalog",
    "current_role",
    "current_schema",
    "day",
    "days",
    "decade",
    "div",
    "document",
    "dow",
    "doy",
    "epoch",
    "exclude",
    "first",
    "following",
    "geometry",
    "glob",
    "groups",
    "hour",
    "hours",
    "isodow",
    "isoyear",
    "last",
    "leading",
    "localtime",
    "localtimestamp",
    "match",
    "maxvalue",
    "microsecond",
    "microseconds",
    "millennium",
    "milliseconds",
    "minute",
    "minutes",
    "mod",
    "mode",
    "month",
    "months",
    "normalized",
    "nowait",
    "of",
    "ordinality",
    "others",
    "over",
    "preceding",
    "quarter",
    "range",
    "regexp",
    "respect",
    "rlike",
    "rollup",
    "second",
    "seconds",
    "separator",
    "session_user",
    "sets",
    "signed",
    "similar",
    "some",
    "sounds",
    "symmetric",
    "sysdate",
    "system_user",
    "ties",
    "timezone",
    "trailing",
    "unbounded",
    "unknown",
    "unsigned",
    "user",
    "utc_date",
    "utc_time",
    "utc_timestamp",
    "varying",
    "week",
    "weeks",
    "within",
    "xor",
    "year",
    "years",
    "zone",
];

/// The same for ClickHouse.
const WORDS_OF_CLICKHOUSE: &[&str] = &["fill", "interpolate", "staleness", "step", "totals"];

/// Their first argument is a unit, such as `ms`.
const OF_DATES: &[&str] = &[
    "DATE_BUCKET",
    "DATEADD",
    "DATEDIFF",
    "DATEDIFF_BIG",
    "DATENAME",
    "DATEPART",
    "DATETRUNC",
    "TIMESTAMPADD",
    "TIMESTAMPDIFF",
];

/// Columns that every table has without showing them.
fn is_hidden_column(engine: Engine, name: &str) -> bool {
    let hidden: &[&str] = match engine {
        Engine::Postgres => &["ctid", "xmin", "xmax", "cmin", "cmax", "tableoid", "oid"],
        Engine::Cockroach => &["rowid", "tableoid", "crdb_internal_mvcc_timestamp", "crdb_internal_origin_timestamp"],
        Engine::Sqlite => &["rowid", "oid", "_rowid_", "rank"],
        Engine::DuckDb => &["rowid"],
        Engine::SqlServer => &["$identity", "$rowguid"],
        // Such as `_part` and `_file`.
        Engine::ClickHouse => return name.starts_with('_'),
        Engine::Oracle => oracle::PSEUDO_COLUMNS,
        _ => &[],
    };
    hidden.iter().any(|hidden| name.eq_ignore_ascii_case(hidden))
}

impl Checker<'_, '_> {
    pub(super) fn tables(&mut self, query: usize) {
        let Some(catalog) = self.names.catalog else { return };
        for source in &self.outline.queries[query].sources {
            let Origin::Table(names) = &source.origin else {
                if matches!(source.origin, Origin::Query(Some(_)))
                    && source.alias.is_none()
                    && matches!(self.engine, Engine::Mysql | Engine::SqlServer)
                {
                    let end = self.outline.range(&source.span).end;
                    let fix = Edit { range: end..end, text: " AS t".into() };
                    let fixes = vec![Change::new("Add AS t", vec![fix])];
                    let message = format!("{} needs a name for this subquery.", self.engine.label());
                    self.add(Check::UnnamedSubquery, &source.span, message, fixes);
                }
                continue;
            };
            let Some(&token) = names.last() else { continue };
            if self.names.cte(source).is_none()
                && let Some((_, table)) = self.names.table(source)
            {
                self.spelling(token, &table.name, "table");
            }
            if !self.names.is_missing(source) {
                continue;
            }
            let name = self.outline.name(token);
            let schema = names.iter().rev().nth(1).map(|schema| self.outline.name(*schema));
            let schemas = match &schema {
                Some(schema) => catalog.schema(schema),
                None => catalog.default_schema.as_deref().and_then(|schema| catalog.schema(schema)),
            };
            let tables = schemas.into_iter().flat_map(|schema| schema.tables.iter().map(|table| table.name.clone()));
            let ctes = self.outline.ctes.iter().map(|cte| self.outline.name(cte.name));
            let fixes = self.similar(token, tables.chain(ctes));
            let place = schema.map(|schema| format!(" in {schema}")).unwrap_or_default();
            self.add(
                Check::UnknownName,
                &(token..token + 1),
                format!("There is no table or view {name}{place}."),
                fixes,
            );
        }
    }

    /// PostgreSQL turns names without quotes into lower case, and then does not find these. Oracle does the same
    /// with capitals. ClickHouse looks at the case of each letter.
    fn spelling(&mut self, token: usize, name: &str, what: &str) {
        let typed = self.outline.str(token);
        let is_plain = self.outline.tokens[token].kind == TokenKind::Ident;
        let is_right = match self.engine {
            Engine::ClickHouse | Engine::Oracle => self.outline.name(token) == name,
            engine if engine.is_postgres_like() => {
                typed.to_lowercase() == name || !is_plain && self.outline.name(token) == name
            }
            _ => true,
        };
        if is_right {
            return;
        }
        let quoted = match self.engine {
            Engine::ClickHouse | Engine::Oracle => identifier(self.engine, name),
            _ => quote(self.engine, name),
        };
        let fixes = vec![Change::new(format!("Change to {quoted}"), self.replace(&(token..token + 1), &*quoted))];
        self.add(
            Check::Spelling,
            &(token..token + 1),
            format!("{} only finds this {what} as {quoted}.", self.engine.label()),
            fixes,
        );
    }

    pub(super) fn column(&mut self, index: usize) {
        if !self.outline.is_name(index) || !self.is_column(index) {
            return;
        }
        let name = self.outline.name(index);
        let (found, target) = match self.outline.role(index) {
            Role::TargetColumn(query) => {
                (self.names.target_column(query, index), self.outline.queries[query].target.map(|t| (query, t)))
            }
            Role::Using(query, source) => (self.names.in_source(query, source, &name), Some((query, source))),
            _ if self.names.is_qualified(index) => {
                (self.names.column(index), self.names.source(&self.outline.name(index - 2), index))
            }
            _ => (self.names.column(index), None),
        };
        if let (Role::Using(query, source), Found::Field(_)) = (self.outline.role(index), &found) {
            let before: Option<Vec<_>> = (0..source).map(|other| self.names.fields(query, other)).collect();
            if before.is_some_and(|before| !before.iter().any(|fields| fields.iter().any(|field| field.is(&name)))) {
                let message = format!("No table in front of this join has a column {name}.");
                self.add(Check::UnknownName, &(index..index + 1), message, Vec::new());
            }
        }
        match found {
            Found::Variable(_) => self.conflict(index),
            Found::NoMember(table) => {
                let columns = table.columns.iter().map(|column| column.name.clone());
                let fixes = self.similar(index, columns);
                let message = format!("{} has no column {name}.", table.name);
                self.add(Check::UnknownName, &(index..index + 1), message, fixes);
            }
            Found::Field(field) => {
                self.conflict(index);
                if let (Some(Thing::Column { .. }), Some(info)) = (field.thing, field.info)
                    && info.name.eq_ignore_ascii_case(&name)
                {
                    self.spelling(index, &info.name, "column");
                }
            }
            Found::Several(query, sources) => {
                let sources: Vec<&Source> = sources.iter().map(|s| &self.outline.queries[query].sources[*s]).collect();
                let labels: Vec<String> = sources.into_iter().filter_map(|source| self.label(source)).collect();
                let at = self.outline.tokens[index].start;
                let change = |label: &String| {
                    Change::new(
                        format!("Change to {label}.{}", self.outline.str(index)),
                        vec![Edit { range: at..at, text: format!("{label}.") }],
                    )
                };
                let fixes = labels.iter().map(change).collect();
                self.add(
                    Check::AmbiguousName,
                    &(index..index + 1),
                    format!("{name} could be from {}.", labels.join(" or ")),
                    fixes,
                );
            }
            Found::Missing if is_hidden_column(self.engine, &name) || self.is_whole_row(index) => {}
            Found::Missing => {
                let (message, fixes) = match target {
                    Some((query, source)) => {
                        let fields = self.names.fields(query, source);
                        let columns = fields.iter().flat_map(|fields| fields.iter().filter_map(|f| f.name.clone()));
                        let fixes = self.similar(index, columns);
                        let source = &self.outline.queries[query].sources[source];
                        let owner = match &source.origin {
                            Origin::Table(names) => names.last().map(|name| self.outline.name(*name)),
                            _ => self.outline.label(source),
                        };
                        (format!("{} has no column {name}.", owner.unwrap_or("The subquery".into())), fixes)
                    }
                    None => {
                        let mut known = self.names.visible(index);
                        known.extend(self.names.known_variables(index));
                        let fixes = self.similar(index, known.into_iter());
                        (self.missing(index, &name), fixes)
                    }
                };
                self.add(Check::UnknownName, &(index..index + 1), message, fixes);
            }
            Found::NoSource => {
                let qualifier = index - 2;
                let labels = self.names.labels(index);
                let message = format!("Nothing in FROM is called {}.", self.outline.name(qualifier));
                let fixes = self.similar(qualifier, labels.into_iter());
                self.add(Check::UnknownName, &(qualifier..qualifier + 1), message, fixes);
            }
            Found::Unclear => {}
        }
    }

    fn missing(&self, index: usize, name: &str) -> String {
        let is_alias = self.outline.query_at(index).is_some_and(|query| {
            let mut items = self.outline.queries[query].items.iter().filter_map(|item| item.alias);
            items.any(|alias| self.outline.name(alias).eq_ignore_ascii_case(name))
        });
        if is_alias {
            return format!("{name} is the name of a result column, which only GROUP BY, HAVING and ORDER BY can use.");
        }
        let has_columns = self.outline.queries.iter().any(|query| !query.sources.is_empty());
        match self.names.routine {
            Some(_) if has_columns => format!("There is no column or variable {name}."),
            Some(_) => format!("There is no variable {name}."),
            None => format!("There is no column {name}."),
        }
    }

    /// `SELECT count(t) FROM t` is about whole rows.
    fn is_whole_row(&self, index: usize) -> bool {
        let is_label = self.names.source(&self.outline.name(index), index).is_some();
        is_label && !self.names.is_qualified(index)
    }

    /// Whether a name can only be a column. Many words of SQL look like names here.
    pub(super) fn is_column(&self, index: usize) -> bool {
        let outline = self.outline;
        match outline.role(index) {
            Role::TargetColumn(_) | Role::Using(..) => return true,
            Role::Used => {}
            _ => return false,
        }
        let is_qualified = self.names.is_qualified(index);
        if is_qualified && !outline.is_name(index - 2) || !is_qualified && outline.is(index.wrapping_sub(1), ".") {
            return false;
        }
        // The first name of `schema.table.column`.
        let mut first = index;
        while first >= 2 && outline.is(first - 1, ".") && outline.is_name(first - 2) {
            first -= 2;
        }
        let after = &outline.text[outline.tokens[index].end..];
        let after = after.trim_start();
        if after.starts_with(['(', '.']) || after.starts_with("=>") || after.starts_with(":=") {
            return false;
        }
        let kind = |index: usize| outline.tokens.get(index).map(|token| token.kind);
        let is_used_name = |index: usize| outline.is_name(index) && outline.role(index) == Role::Used;
        // No column stands right next to one of these. Then it is a word of some syntax.
        if is_used_name(index + 1)
            || kind(index + 1) == Some(TokenKind::String) && outline.role(index + 1) == Role::Used
        {
            return false;
        }
        if let Some(before) = first.checked_sub(1) {
            let is_value = matches!(kind(before), Some(TokenKind::Number | TokenKind::String | TokenKind::Param));
            let words =
                ["::", ")", "AS", "COLLATE", "OVER", "USING", "IS", "INTERVAL", "NULLS", "WITH", "CONSTRAINT", "SET"];
            // `NEXT VALUE FOR a_sequence`, and `a_sequence.NEXTVAL`
            let is_sequence = outline.is(before, "FOR") && before > 0 && outline.is(before - 1, "VALUE")
                || self.engine == Engine::Oracle && is_qualified && outline.is_any(index, &["NEXTVAL", "CURRVAL"]);
            if is_value || is_sequence || is_used_name(before) || outline.is_any(before, &words) {
                return false;
            }
            if outline.is(before, "(") && before > 0 {
                let is_unit = outline.is(index + 1, "FROM") && outline.is_name(before - 1)
                    || outline.is(index + 1, ",") && outline.is_any(before - 1, OF_DATES)
                    || outline.is_any(before - 1, &["RAISE", "XMLELEMENT"]);
                if is_unit || outline.is_any(before - 1, &["OVER", "INDEX", "KEY", "PARTITION"]) {
                    return false;
                }
            }
        }
        let name = outline.name(index);
        let more = if self.engine == Engine::ClickHouse { WORDS_OF_CLICKHOUSE } else { &[] };
        if !is_qualified && WORDS.iter().chain(TYPES).chain(more).any(|word| name.eq_ignore_ascii_case(word)) {
            return false;
        }
        let Some(query) = outline.query_at(index) else { return false };
        match outline.clause_at(query, index).map(|clause| clause.kind) {
            // Only its conditions have columns.
            Some(ClauseKind::From) => outline.queries[query].sources.iter().any(|source| {
                let on = source.join.as_ref().and_then(|join| join.on.as_ref());
                on.is_some_and(|on| on.contains(&index))
            }),
            Some(ClauseKind::Window | ClauseKind::Limit | ClauseKind::Other | ClauseKind::Target) | None => false,
            Some(_) => true,
        }
    }

    pub(super) fn unused_ctes(&mut self) {
        let outline = self.outline;
        for (position, cte) in outline.ctes.iter().enumerate() {
            let Some(query) = cte.query else { continue };
            // A write happens in any case.
            let is_write = !outline.is_any(outline.queries[query].span.start, &["SELECT", "VALUES", "WITH"]);
            let mut sources = outline.queries.iter().flat_map(|query| &query.sources);
            if is_write || sources.any(|source| self.names.cte(source) == Some(position)) {
                continue;
            }
            let place = cte.name..cte.name + 1;
            let fixes = remove_cte(outline, position).map(|edit| Change::new("Remove it", vec![edit]));
            self.hint(
                Check::UnusedCte,
                &place,
                format!("Nothing uses {}.", outline.name(cte.name)),
                fixes.into_iter().collect(),
            );
        }
    }
}

/// How many letters have to change to get from one name to the other, if that is only a few.
pub(super) fn distance(a: &str, b: &str) -> Option<usize> {
    let (a, b): (Vec<char>, Vec<char>) = (a.to_lowercase().chars().collect(), b.to_lowercase().chars().collect());
    let limit = (a.len().max(b.len()) / 3).min(3);
    if a.len().abs_diff(b.len()) > limit {
        return None;
    }
    let mut before: Vec<usize> = (0..=b.len()).collect();
    let mut last: Vec<usize> = Vec::new();
    for (i, letter) in a.iter().enumerate() {
        let mut row = vec![i + 1];
        for (j, other) in b.iter().enumerate() {
            let mut cost = (before[j] + usize::from(letter != other)).min(before[j + 1] + 1).min(row[j] + 1);
            // Two letters in the wrong order are one mistake.
            if i > 0 && j > 0 && *letter == b[j - 1] && a[i - 1] == *other {
                cost = cost.min(last[j - 1] + 1);
            }
            row.push(cost);
        }
        last = std::mem::replace(&mut before, row);
    }
    Some(before[b.len()]).filter(|cost| *cost <= limit)
}
