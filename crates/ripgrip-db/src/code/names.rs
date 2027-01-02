//! Finds out what the names in a statement stand for.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

use ripgrip_sql::{
    TokenKind,
    outline::{ClauseKind, Origin, Outline, Query, Role, Source},
    routine::{Routine, VariableKind},
};

use crate::{Catalog, ColumnInfo, Engine, OtherKind, Schema, Table};

/// What a name stands for. Two names with the same one mean the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Thing {
    /// Position in [`Outline::ctes`].
    Cte(usize),
    /// The alias of a source, by the positions of its query and of itself.
    Alias(usize, usize),
    /// A column that gets its name at this token.
    Named(usize),
    /// In lower case, as names are compared without looking at it.
    Table {
        schema: Option<String>,
        name: String,
    },
    Column {
        schema: Option<String>,
        table: String,
        name: String,
    },
    /// Position in [`Routine::variables`].
    Variable(usize),
}

/// A column that a table or a query offers.
#[derive(Debug, Clone)]
pub(crate) struct Field<'a> {
    /// `None` if the server makes one up, as for `SELECT 1 + 1`.
    pub name: Option<String>,
    pub thing: Option<Thing>,
    /// The column of a table that its values come from.
    pub info: Option<&'a ColumnInfo>,
}

impl Field<'_> {
    pub fn is(&self, name: &str) -> bool {
        self.name.as_ref().is_some_and(|own| own.eq_ignore_ascii_case(name))
    }
}

/// The position of a name. The letter case only counts if several differ in nothing else.
fn position(names: impl Iterator<Item = Option<String>>, name: &str) -> Option<usize> {
    let like = names.enumerate().filter_map(|(position, own)| Some((position, own?)));
    let like = like.filter(|(_, own)| own.eq_ignore_ascii_case(name));
    like.min_by_key(|(_, own)| own != name).map(|(position, _)| position)
}

/// The one of several columns with this name.
fn field<'f, 'a>(fields: &'f [Field<'a>], name: &str) -> Option<&'f Field<'a>> {
    let like = || fields.iter().filter(|field| field.is(name));
    like().find(|field| field.name.as_deref() == Some(name)).or_else(|| like().next())
}

pub(crate) type Fields<'a> = Rc<Vec<Field<'a>>>;

/// The answer to the question which column a name means.
#[derive(Debug, Clone)]
pub(crate) enum Found<'a> {
    Field(Field<'a>),
    /// Something of the routine around, by its position in [`Routine::variables`].
    Variable(usize),
    /// The variable has a row of this table, which has no such column.
    NoMember(&'a Table),
    /// More than one source has it. These are their positions in the query.
    Several(usize, Vec<usize>),
    Missing,
    /// Nothing in the statement is called like what is in front of the dot.
    NoSource,
    /// It could come from a table that is not known.
    Unclear,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Place {
    Source(usize, usize),
    Query(usize),
}

pub(crate) struct Names<'a> {
    pub outline: &'a Outline<'a>,
    pub engine: Engine,
    pub catalog: Option<&'a Catalog>,
    /// Tables for which the catalog does not count.
    changed: Option<&'a HashSet<String>>,
    pub routine: Option<&'a Routine>,
    /// Queries in queries ask for the same columns again and again.
    known: RefCell<HashMap<Place, Option<Fields<'a>>>>,
    /// The CTEs that the names of tables stand for, by their tokens.
    ctes: RefCell<HashMap<usize, Option<usize>>>,
}

impl<'a> Names<'a> {
    pub fn new(outline: &'a Outline<'a>, engine: Engine, catalog: Option<&'a Catalog>) -> Self {
        Self {
            outline,
            engine,
            catalog,
            changed: None,
            routine: None,
            known: RefCell::default(),
            ctes: RefCell::default(),
        }
    }

    /// Takes these tables, in lower case, for unknown.
    pub fn without(self, changed: &'a HashSet<String>) -> Self {
        Self { changed: Some(changed), ..self }
    }

    /// Also knows the variables of this routine.
    pub fn inside(self, routine: Option<&'a Routine>) -> Self {
        Self { routine, ..self }
    }

    /// The variable that a name would be, if no column hides it.
    pub fn variable(&self, index: usize) -> Option<usize> {
        self.routine?.variable(&self.outline.name(index), self.outline.tokens.get(index)?.start)
    }

    /// The table whose rows a variable has.
    pub fn row_of(&self, variable: usize) -> Option<(&'a Schema, &'a Table)> {
        let (schema, name) = self.routine?.variables[variable].row_of.as_ref()?;
        if self.is_changed(name) { None } else { self.catalog?.table(schema.as_deref(), name) }
    }

    /// What `row.name` stands for if `row` is a variable.
    fn member(&self, variable: usize, name: &str) -> Found<'a> {
        let Some((schema, table)) = self.row_of(variable) else { return Found::Variable(variable) };
        let Some(info) = table.columns.iter().find(|column| column.name.eq_ignore_ascii_case(name)) else {
            return Found::NoMember(table);
        };
        let (schema, table, name) = (Some(lower(&schema.name)), lower(&table.name), lower(&info.name));
        let thing = Some(Thing::Column { schema, table, name });
        Found::Field(Field { name: Some(info.name.clone()), thing, info: Some(info) })
    }

    /// Whether a source is a table that should be in the catalog, but is not.
    pub fn is_missing(&self, source: &Source) -> bool {
        let (Some(catalog), Origin::Table(names)) = (self.catalog, &source.origin) else { return false };
        let Some(name) = names.last().map(|name| self.outline.name(*name).to_ascii_lowercase()) else { return false };
        // The catalog leaves out the schemas of the server itself. One without any table can be a data
        // source that is not loaded yet.
        let schema = names.iter().rev().nth(1).map(|schema| self.outline.name(*schema));
        let has_tables = |schema: String| catalog.schema(&schema).is_some_and(|schema| !schema.tables.is_empty());
        let is_loaded = |schema: &String| !catalog.left_out.contains(schema) && !catalog.hidden.contains(schema);
        let is_known = schema.map_or(catalog.default_schema.as_ref().is_none_or(is_loaded), has_tables)
            && !catalog.schemas.is_empty();
        let is_of_server = match self.engine {
            // Everybody finds these without a schema, such as `user_tables` and `v$session`.
            Engine::Oracle => {
                name.contains('$')
                    || ["user_", "all_", "dba_", "cdb_", "nls_", "session_"].iter().any(|start| name.starts_with(start))
                    || ["dual", "dictionary", "dict", "dict_columns", "cat", "tab", "cols", "plan_table"]
                        .contains(&name.as_str())
            }
            _ => ["pg_", "pragma_", "sqlite_", "#"].iter().any(|start| name.starts_with(start)) || name == "dual",
        };
        let is_synonym = || {
            let others = catalog.schemas.iter().flat_map(|schema| &schema.others);
            others.filter(|other| other.kind == OtherKind::Synonym).any(|other| other.name.eq_ignore_ascii_case(&name))
        };
        is_known
            && !self.is_elsewhere(source)
            && !is_of_server
            && !self.is_changed(&name)
            && self.cte(source).is_none()
            && self.table(source).is_none()
            && !is_synonym()
    }

    /// Whether it is in another database of SQL Server, as `shop.dbo.orders` can be.
    fn is_elsewhere(&self, source: &Source) -> bool {
        self.engine == Engine::SqlServer && matches!(&source.origin, Origin::Table(names) if names.len() > 2)
    }

    pub fn is_changed(&self, table: &str) -> bool {
        self.changed.is_some_and(|changed| changed.contains(&table.to_lowercase()))
    }

    /// What the name at a token stands for.
    pub fn thing(&self, index: usize) -> Option<Thing> {
        let outline = self.outline;
        // `id AS 'my id'`
        let is_text = matches!(outline.role(index), Role::ItemAlias(..));
        if !outline.is_name(index) && !is_text {
            return None;
        }
        if self.routine.is_some_and(|routine| routine.is_mention(outline.tokens[index].start)) {
            return self.variable(index).map(Thing::Variable);
        }
        match outline.role(index) {
            Role::Cte(cte) => Some(Thing::Cte(cte)),
            Role::Table(query, source) => self.table_thing(&outline.queries[query].sources[source]),
            Role::Schema | Role::Hidden => None,
            Role::SourceAlias(query, source) => Some(Thing::Alias(query, source)),
            Role::ColumnAlias if self.is_key(index) => None,
            Role::ColumnAlias | Role::ItemAlias(..) => Some(Thing::Named(index)),
            Role::TargetColumn(query) => match self.target_column(query, index) {
                Found::Field(field) => field.thing,
                _ => None,
            },
            Role::Using(query, source) => self.column_of(query, source, &outline.name(index)),
            Role::Used if outline.is(index + 1, "(") => None,
            Role::Used if outline.is(index + 1, ".") => match self.source(&outline.name(index), index) {
                // `excluded` is a word of its own, and no other name of the table.
                Some((query, source)) if !self.is_label(query, source, index) => None,
                Some((query, source)) => self.source_thing(query, source),
                None => self.variable(index).map(Thing::Variable),
            },
            Role::Used => match self.column(index) {
                Found::Field(field) => field.thing,
                // The part of a row whose table is not known has no declaration.
                Found::Variable(_) if self.is_qualified(index) && !self.is_labelled(index) => None,
                Found::Variable(variable) => Some(Thing::Variable(variable)),
                Found::Several(query, sources) => self.column_of(query, sources[0], &outline.name(index)),
                // A whole row, as in `SELECT count(t) FROM t`.
                Found::Missing if !self.is_qualified(index) => {
                    let (query, source) = self.source(&outline.name(index), index)?;
                    self.source_thing(query, source)
                }
                _ => None,
            },
        }
    }

    fn is_label(&self, query: usize, source: usize, index: usize) -> bool {
        let label = self.outline.label(&self.outline.queries[query].sources[source]);
        label.is_some_and(|label| label.eq_ignore_ascii_case(&self.outline.name(index)))
    }

    /// A keyword in the case that the statement uses.
    pub fn word(&self, word: &str) -> String {
        let mut keywords = self.outline.tokens.iter().filter(|token| token.kind == TokenKind::Keyword);
        let is_small =
            keywords.next().is_some_and(|token| self.outline.text[token.range()].starts_with(char::is_lowercase));
        if is_small { word.to_lowercase() } else { word.to_owned() }
    }

    /// The source of a column that is named without one.
    pub fn owner(&self, index: usize) -> Option<(usize, usize)> {
        let name = self.outline.name(index);
        let mut next = self.outline.query_at(index);
        while let Some(query) = next {
            let own = &self.outline.queries[query];
            let has = |source: &usize| matches!(self.in_source(query, *source, &name), Found::Field(_));
            if let Some(source) = (0..own.sources.len()).find(has) {
                return Some((query, source));
            }
            next = own.parent;
        }
        None
    }

    /// The column that gets a new value.
    pub fn target_column(&self, query: usize, index: usize) -> Found<'a> {
        let own = &self.outline.queries[query];
        // `UPDATE a JOIN b` in MySQL can write to both.
        let is_any = self.engine == Engine::Mysql && own.sources.len() > 1 && self.outline.is(own.span.start, "UPDATE");
        match own.target {
            Some(target) if !is_any && !self.is_qualified(index) => {
                self.in_source(query, target, &self.outline.name(index))
            }
            _ => self.column(index),
        }
    }

    /// The names of all sources that can be seen from a token.
    pub fn labels(&self, index: usize) -> Vec<String> {
        let mut labels = Vec::new();
        let mut next = self.outline.query_at(index);
        while let Some(query) = next {
            let own = &self.outline.queries[query];
            labels.extend(own.sources.iter().filter_map(|source| self.outline.label(source)));
            next = own.parent;
        }
        labels
    }

    /// The names of all columns that can be seen from a token.
    pub fn visible(&self, index: usize) -> Vec<String> {
        let mut columns = Vec::new();
        let mut next = self.outline.query_at(index);
        while let Some(query) = next {
            let own = &self.outline.queries[query];
            let fields = (0..own.sources.len()).filter_map(|source| self.fields(query, source));
            columns.extend(fields.flat_map(|fields| fields.iter().filter_map(|f| f.name.clone()).collect::<Vec<_>>()));
            next = own.parent;
        }
        columns
    }

    /// The names of all variables that can be seen from a token.
    pub fn known_variables(&self, index: usize) -> Vec<String> {
        let at = self.outline.tokens[index].start;
        let all = self.routine.into_iter().flat_map(|routine| &routine.variables);
        all.filter(|own| own.scope.contains(&at) && own.kind != VariableKind::Label)
            .map(|own| own.name.clone())
            .collect()
    }

    pub fn is_qualified(&self, index: usize) -> bool {
        index >= 2 && self.outline.is(index - 1, ".")
    }

    /// Whether the name of the routine or of a block is in front, as in `add_up.total`.
    fn is_labelled(&self, index: usize) -> bool {
        let label = self.variable(index - 2);
        label.is_some_and(|label| {
            self.routine.is_some_and(|routine| routine.variables[label].kind == VariableKind::Label)
        })
    }

    /// Whether a variable is meant wherever both are possible. PostgreSQL refuses such a name, or
    /// takes the column if the body is only SQL.
    pub fn prefers_variables(&self) -> bool {
        !self.engine.is_postgres_like()
    }

    /// What is meant by a name in an expression.
    pub fn column(&self, index: usize) -> Found<'a> {
        self.column_or(index, self.variable(index))
    }

    /// The same if there were no variables.
    pub fn column_only(&self, index: usize) -> Found<'a> {
        self.column_or(index, None)
    }

    fn column_or(&self, index: usize, variable: Option<usize>) -> Found<'a> {
        let outline = self.outline;
        let name = outline.name(index);
        if self.is_qualified(index) {
            let qualifier = outline.name(index - 2);
            return match (self.source(&qualifier, index), self.variable(index - 2)) {
                (Some((query, source)), _) => self.in_source(query, source, &name),
                (None, Some(_)) if self.is_labelled(index) => {
                    self.variable(index).map_or(Found::Unclear, Found::Variable)
                }
                (None, Some(variable)) => self.member(variable, &name),
                (None, None) => self.part_of_column(index).unwrap_or(Found::NoSource),
            };
        }
        if let Some(field) = self.named_value(index, &name) {
            return Found::Field(field);
        }
        if let Some(variable) = variable.filter(|_| self.prefers_variables()) {
            return Found::Variable(variable);
        }
        let mut next = outline.query_at(index);
        while let Some(query) = next {
            let own = &outline.queries[query];
            // The values of a new row cannot look at the table.
            let is_insert = outline.is_any(own.span.start, &["INSERT", "REPLACE"]);
            let clause = outline.clause_at(query, index).map(|clause| clause.kind);
            if let Some(sorted) = own.sorts.filter(|_| clause == Some(ClauseKind::Order)) {
                return self.in_result(sorted, &name);
            }
            if variable.is_some() && is_insert && matches!(clause, None | Some(ClauseKind::Values)) {
                next = own.parent;
                continue;
            }
            let by_alias = || {
                let aliases = || own.items.iter().filter_map(|item| item.alias).filter(|alias| *alias != index);
                let alias = aliases().nth(position(aliases().map(|alias| Some(outline.name(alias))), &name)?)?;
                Some(Field { name: Some(name.clone()), thing: Some(Thing::Named(alias)), info: None })
            };
            // Only `ORDER BY` looks at the names of the result before those of the tables.
            if clause == Some(ClauseKind::Order)
                && let Some(field) = by_alias()
            {
                return Found::Field(field);
            }
            // `VALUES(name)` in `ON DUPLICATE KEY UPDATE` is about the new row.
            if clause == Some(ClauseKind::Conflict)
                && let Some(target) = own.target
                && outline.is(index - 1, "(")
                && outline.is(index - 2, "VALUES")
            {
                return self.in_source(query, target, &name);
            }
            let mut found = Vec::new();
            // The server names the columns of `VALUES` itself.
            let mut is_clear = is_insert || own.rows.is_empty() || clause != Some(ClauseKind::Order);
            for source in 0..own.sources.len() {
                match self.in_source(query, source, &name) {
                    // Of a table that nobody knows, it is only a guess that it has the column.
                    Found::Field(_) if variable.is_some() && self.fields(query, source).is_none() => is_clear = false,
                    Found::Field(field) => found.push((source, field)),
                    Found::Missing => {}
                    _ => is_clear = false,
                }
            }
            let is_merged = own.sources.iter().filter_map(|source| source.join.as_ref()).any(|join| {
                let mut using = join.using.iter().flatten();
                join.is_natural || using.any(|column| outline.name(*column).eq_ignore_ascii_case(&name))
            });
            match found.len() {
                0 => {}
                1 => return Found::Field(found.remove(0).1),
                _ if is_merged => return Found::Field(found.remove(0).1),
                _ => return Found::Several(query, found.into_iter().map(|(source, _)| source).collect()),
            }
            let sees_aliases = match self.engine {
                Engine::Sqlite | Engine::DuckDb | Engine::ClickHouse => true,
                Engine::SqlServer => clause == Some(ClauseKind::Order),
                // A column of the result can use those before it.
                Engine::Redshift => clause != Some(ClauseKind::Where),
                _ => matches!(clause, Some(ClauseKind::Group | ClauseKind::Having | ClauseKind::Order)),
            };
            if sees_aliases && let Some(field) = by_alias() {
                return Found::Field(field);
            }
            if let Some(variable) = variable.filter(|_| !is_clear) {
                return Found::Variable(variable);
            }
            if !is_clear {
                // With only one table there is no doubt, even if it is not known.
                if own.sources.len() == 1
                    && let Some(thing) = self.column_of(query, 0, &name)
                {
                    return Found::Field(Field { name: Some(name), thing: Some(thing), info: None });
                }
                return Found::Unclear;
            }
            if self.select_of_conflict(query, index).is_some() {
                return Found::Unclear;
            }
            next = own.parent;
        }
        variable.map_or(Found::Missing, Found::Variable)
    }

    /// What `address.city` means if `address` is a column: a part of its value, or a column with this whole name.
    fn part_of_column(&self, index: usize) -> Option<Found<'a>> {
        if !matches!(self.engine, Engine::DuckDb | Engine::ClickHouse | Engine::Oracle) {
            return None;
        }
        let whole = format!("{}.{}", self.outline.name(index - 2), self.outline.name(index));
        let mut next = self.outline.query_at(index);
        while let Some(query) = next {
            let own = &self.outline.queries[query];
            let fields = (0..own.sources.len()).filter_map(|source| self.fields(query, source));
            if let Some(field) = fields.into_iter().find_map(|fields| field(&fields, &whole).cloned()) {
                return Some(Found::Field(field));
            }
            next = own.parent;
        }
        let is_known = matches!(self.column(index - 2), Found::Missing | Found::NoSource);
        (!is_known).then_some(Found::Unclear)
    }

    /// The name of a value of ClickHouse, which goes before the columns.
    fn named_value(&self, index: usize, name: &str) -> Option<Field<'a>> {
        let values = self.outline.values.iter();
        let values = values.filter(|value| value.scope.contains(&index) && self.outline.name(value.name) == name);
        let value = values.min_by_key(|value| value.scope.len())?;
        Some(Field { name: Some(name.to_owned()), thing: Some(Thing::Named(value.name)), info: None })
    }

    /// The `ORDER BY` behind a `UNION` only sees the names of its result.
    fn in_result(&self, query: usize, name: &str) -> Found<'a> {
        let Some(fields) = self.result(query) else { return Found::Unclear };
        match field(&fields, name) {
            Some(field) => Found::Field(field.clone()),
            // SQLite also looks at those of the other sides.
            None if self.engine == Engine::Sqlite => Found::Unclear,
            None => Found::Missing,
        }
    }

    /// The column in a list of names, as in `generate_series(1, 3) AS g(day)` and `WITH t(n) AS (…)`.
    fn listed(&self, query: usize, source: usize, name: &str) -> Option<usize> {
        let columns = self.list_of(query, source);
        let names = columns.iter().map(|column| (!self.is_key(*column)).then(|| self.outline.name(*column)));
        Some(columns[position(names, name)?])
    }

    fn list_of(&self, query: usize, source: usize) -> &'a [usize] {
        let own = &self.outline.queries[query].sources[source];
        match self.cte(own) {
            Some(cte) if own.columns.is_empty() => &self.outline.ctes[cte].columns,
            _ => &own.columns,
        }
    }

    /// Whether the name of a column chooses what it has, as in `json_to_recordset('…') AS x(id int)`.
    fn is_key(&self, column: usize) -> bool {
        !self.outline.is_any(column + 1, &[",", ")"])
    }

    pub fn in_source(&self, query: usize, source: usize, name: &str) -> Found<'a> {
        match self.fields(query, source) {
            None if let Some(column) = self.listed(query, source, name) => {
                Found::Field(Field { name: Some(name.to_owned()), thing: Some(Thing::Named(column)), info: None })
            }
            None => match self.column_of(query, source, name) {
                // Several tables could have it, so it is up to the caller to believe this.
                Some(thing) if self.outline.queries[query].sources.len() == 1 => {
                    Found::Field(Field { name: Some(name.to_owned()), thing: Some(thing), info: None })
                }
                _ => Found::Unclear,
            },
            Some(fields) => match field(&fields, name) {
                Some(field) => Found::Field(field.clone()),
                // PostgreSQL makes up names that can be used like any other.
                None if self.engine.is_postgres_like() && fields.iter().any(|field| field.name.is_none()) => {
                    Found::Unclear
                }
                None => Found::Missing,
            },
        }
    }

    /// `ON DUPLICATE KEY UPDATE` also sees the tables that the rows come from.
    fn select_of_conflict(&self, query: usize, index: usize) -> Option<usize> {
        let is_conflict =
            || self.outline.clause_at(query, index).is_some_and(|clause| clause.kind == ClauseKind::Conflict);
        self.outline.queries[query].select.filter(|_| self.engine == Engine::Mysql && is_conflict())
    }

    /// The source with this name that can be seen from a token.
    pub fn source(&self, label: &str, index: usize) -> Option<(usize, usize)> {
        let outline = self.outline;
        let mut next = outline.query_at(index);
        while let Some(query) = next {
            let own = &outline.queries[query];
            let find = |query: &Query| position(query.sources.iter().map(|source| outline.label(source)), label);
            if let Some(source) = find(own) {
                return Some((query, source));
            }
            // The row that an `INSERT` could not add, and those before and after a change of SQL Server.
            if let Some(target) = own.target
                && (label.eq_ignore_ascii_case("excluded")
                    || self.is_output(query, index)
                        && ["inserted", "deleted"].iter().any(|row| label.eq_ignore_ascii_case(row)))
            {
                return Some((query, target));
            }
            if let Some(select) = self.select_of_conflict(query, index)
                && let Some(source) = find(&outline.queries[select])
            {
                return Some((select, source));
            }
            next = own.parent;
        }
        None
    }

    /// Whether a token is in the `OUTPUT` of SQL Server.
    pub fn is_output(&self, query: usize, index: usize) -> bool {
        let clause = self.outline.clause_at(query, index);
        self.engine == Engine::SqlServer && clause.is_some_and(|clause| self.outline.is(clause.head.start, "OUTPUT"))
    }

    pub fn table(&self, source: &Source) -> Option<(&'a Schema, &'a Table)> {
        let Origin::Table(names) = &source.origin else { return None };
        if self.cte(source).is_some() || self.is_elsewhere(source) {
            return None;
        }
        let (name, schema) = (names.last()?, names.iter().rev().nth(1));
        let (name, schema) = (self.outline.name(*name), schema.map(|schema| self.outline.name(*schema)));
        if self.is_changed(&name) {
            return None;
        }
        self.catalog?.table(schema.as_deref(), &name)
    }

    /// The CTE that a source reads from.
    pub fn cte(&self, source: &Source) -> Option<usize> {
        match &source.origin {
            Origin::Table(names) if names.len() == 1 => {
                let find = || self.outline.cte(&self.outline.name(names[0]), names[0]);
                *self.ctes.borrow_mut().entry(names[0]).or_insert_with(find)
            }
            _ => None,
        }
    }

    fn source_thing(&self, query: usize, source: usize) -> Option<Thing> {
        let own = &self.outline.queries[query].sources[source];
        if own.alias.is_some() { Some(Thing::Alias(query, source)) } else { self.table_thing(own) }
    }

    fn table_thing(&self, source: &Source) -> Option<Thing> {
        if let Some(cte) = self.cte(source) {
            return Some(Thing::Cte(cte));
        }
        if let Some((schema, table)) = self.table(source) {
            return Some(Thing::Table { schema: Some(lower(&schema.name)), name: lower(&table.name) });
        }
        let Origin::Table(names) = &source.origin else { return None };
        let name = |index: &usize| lower(&self.outline.name(*index));
        Some(Thing::Table { schema: names.iter().rev().nth(1).map(name), name: name(names.last()?) })
    }

    /// The column of a source with this name. If the table is not known, it is taken for granted.
    fn column_of(&self, query: usize, source: usize, name: &str) -> Option<Thing> {
        if let Some(fields) = self.fields(query, source) {
            return field(&fields, name)?.thing.clone();
        }
        if let Some(column) = self.listed(query, source, name) {
            return Some(Thing::Named(column));
        }
        match self.table_thing(&self.outline.queries[query].sources[source])? {
            Thing::Table { schema, name: table } => Some(Thing::Column { schema, table, name: lower(name) }),
            _ => None,
        }
    }

    /// The columns of a source, or `None` if they are not known.
    pub fn fields(&self, query: usize, source: usize) -> Option<Fields<'a>> {
        self.remember(Place::Source(query, source), || {
            let own = &self.outline.queries[query].sources[source];
            let fields = match (&own.origin, self.cte(own)) {
                (_, Some(cte)) => {
                    let cte = &self.outline.ctes[cte];
                    let fields = self.renamed(self.result(cte.query?)?, &cte.columns);
                    let named = |name: &usize| Field {
                        name: Some(self.outline.name(*name)),
                        thing: Some(Thing::Named(*name)),
                        info: None,
                    };
                    match cte.added.is_empty() {
                        true => fields,
                        false => Rc::new(fields.iter().cloned().chain(cte.added.iter().map(named)).collect()),
                    }
                }
                (Origin::Table(_), _) => {
                    let (schema, table) = self.table(own).filter(|(_, table)| !table.is_brief)?;
                    let thing = |column: &ColumnInfo| Thing::Column {
                        schema: Some(lower(&schema.name)),
                        table: lower(&table.name),
                        name: lower(&column.name),
                    };
                    let field = |column: &'a ColumnInfo| Field {
                        name: Some(column.name.clone()),
                        thing: Some(thing(column)),
                        info: Some(column),
                    };
                    Rc::new(table.columns.iter().map(field).collect())
                }
                (Origin::Query(inner), _) => self.result((*inner)?)?,
                (Origin::Function, _) => return None,
                (Origin::NewRow, _) => {
                    let target = self.fields(query, self.outline.queries[query].target?)?;
                    let columns = &self.outline.queries[query].columns;
                    let named = |column: &std::ops::Range<usize>| {
                        let name = self.outline.name(column.end - 1);
                        target.iter().find(|field| field.is(&name)).cloned()
                    };
                    match columns.is_empty() {
                        true => target,
                        false => Rc::new(columns.iter().map(named).collect::<Option<_>>()?),
                    }
                }
            };
            Some(self.renamed(fields, &own.columns))
        })
    }

    /// The same, or only the columns with a name in the statement, as in `generate_series(1, 3) AS g(day)`.
    pub fn named_fields(&self, query: usize, source: usize) -> Option<Fields<'a>> {
        self.fields(query, source).or_else(|| {
            let listed = self.list_of(query, source);
            let named = |column: &usize| Field {
                name: Some(self.outline.name(*column)),
                thing: Some(Thing::Named(*column)),
                info: None,
            };
            (!listed.is_empty()).then(|| Rc::new(listed.iter().map(named).collect()))
        })
    }

    /// The columns of the result of a query, or `None` if they are not known.
    pub fn result(&self, query: usize) -> Option<Fields<'a>> {
        self.remember(Place::Query(query), || {
            let outline = self.outline;
            let own = &outline.queries[query];
            let mut fields = Vec::new();
            // `FROM orders` of DuckDB shows everything.
            if own.items.is_empty() && outline.is(own.span.start, "FROM") {
                let all = self.star(query, own.span.start..own.span.start + 1)?;
                return Some(Rc::new(all.into_iter().map(|(.., field)| field).collect()));
            }
            for item in &own.items {
                if item.is_star {
                    let all = self.star(query, item.value.clone())?.into_iter().map(|(.., field)| field).collect();
                    fields.extend(self.changed(all, item.changes.clone())?);
                    continue;
                }
                let name = outline.item_name(item);
                // An alias does not change where the values come from.
                let is_column =
                    outline.item_name(&ripgrip_sql::outline::Item { alias: None, ..item.clone() }).is_some();
                let column = is_column.then(|| self.column(item.value.end - 1));
                let field = match column {
                    Some(Found::Field(field)) => field,
                    _ => Field { name: None, thing: None, info: None },
                };
                fields.push(Field {
                    name: name.map(|name| outline.name(name)).or_else(|| self.made_up(&item.value)),
                    thing: item.alias.map(Thing::Named).or(field.thing),
                    info: field.info,
                });
            }
            // Without `SELECT` there are values, and their columns have no names here.
            (!fields.is_empty()).then(|| Rc::new(fields))
        })
    }

    /// The name that PostgreSQL gives to a column without one, which is that of the function or of what a cast changes.
    fn made_up(&self, value: &ripgrip_sql::outline::Span) -> Option<String> {
        let outline = self.outline;
        if !self.engine.is_postgres_like() {
            return None;
        }
        let cast = outline.top_level(value.clone()).find(|index| outline.is(*index, "::"));
        let end = cast.unwrap_or(value.end);
        let is_type = |index: usize| outline.is(index, "::") || outline.tokens[index].kind != TokenKind::Operator;
        let name = (value.start..end).take_while(|index| match (index - value.start) % 2 {
            0 => outline.is_name(*index),
            _ => outline.is(*index, "."),
        });
        let name = name.last().filter(|name| outline.is_name(*name) && (end..value.end).all(is_type))?;
        let is_call = || {
            let close = outline.close(name + 1);
            outline.is(name + 1, "(")
                && (close + 1 == end || outline.is_any(close + 1, &["OVER", "FILTER", "WITHIN"]) && cast.is_none())
        };
        (name + 1 == end || is_call()).then(|| lower_unless_quoted(outline, name))
    }

    /// What `EXCLUDE (id)`, `REPLACE (upper(name) AS name)` and `RENAME (id AS number)` leave of these columns.
    fn changed(&self, mut fields: Vec<Field<'a>>, changes: ripgrip_sql::outline::Span) -> Option<Vec<Field<'a>>> {
        let (outline, mut index) = (self.outline, changes.start);
        while index < changes.end {
            let (word, open) = (index, outline.is(index + 1, "("));
            let end = if open { outline.close(index + 1) } else { index + 2 };
            let parts = outline.list(if open { index + 2..end } else { index + 1..end });
            for part in parts {
                let last = outline.name(part.end.checked_sub(1)?);
                if outline.is_any(word, &["EXCLUDE", "EXCEPT"]) {
                    fields.retain(|field| !field.is(&last));
                } else if outline.is(word, "REPLACE") {
                    let field = fields.iter_mut().find(|field| field.is(&last))?;
                    (field.thing, field.info) = (None, None);
                } else if outline.is(word, "RENAME") {
                    let old = outline.name(part.end.checked_sub(3)?);
                    fields.iter_mut().find(|field| field.is(&old))?.name = Some(last);
                } else {
                    return None;
                }
            }
            index = end + usize::from(open);
        }
        Some(fields)
    }

    /// The columns that `*` or `t.*` stands for, each with its query and source.
    pub fn star(&self, query: usize, value: ripgrip_sql::outline::Span) -> Option<Vec<(usize, usize, Field<'a>)>> {
        let outline = self.outline;
        if value.len() > 1 {
            let (query, source) = self.source(&outline.name(value.end - 3), value.start)?;
            return Some(self.fields(query, source)?.iter().map(|field| (query, source, field.clone())).collect());
        }
        let mut all: Vec<(usize, usize, Field<'a>)> = Vec::new();
        for (source, own) in outline.queries[query].sources.iter().enumerate() {
            let join = own.join.as_ref();
            // Such a join only asks whether there is a row.
            if join.is_some_and(|join| join.head.clone().any(|index| outline.is_any(index, &["ANTI", "SEMI"]))) {
                continue;
            }
            // `USING` leaves only one of the columns.
            let merges = |field: &Field| {
                let using = join.and_then(|join| join.using.as_ref());
                let natural = join.is_some_and(|join| join.is_natural);
                let has =
                    |name: &String| using.into_iter().flatten().any(|c| outline.name(*c).eq_ignore_ascii_case(name));
                field
                    .name
                    .as_ref()
                    .is_some_and(|name| has(name) || natural && all.iter().any(|(.., other)| other.is(name)))
            };
            let fields: Vec<_> = self.fields(query, source)?.iter().filter(|field| !merges(field)).cloned().collect();
            all.extend(fields.into_iter().map(|field| (query, source, field)));
        }
        (!all.is_empty()).then_some(all)
    }

    fn renamed(&self, fields: Fields<'a>, names: &[usize]) -> Fields<'a> {
        if names.is_empty() {
            return fields;
        }
        let mut fields = fields.to_vec();
        for (field, name) in fields.iter_mut().zip(names) {
            field.name = Some(self.outline.name(*name));
            field.thing = Some(Thing::Named(*name));
        }
        Rc::new(fields)
    }

    fn remember(&self, place: Place, find: impl FnOnce() -> Option<Fields<'a>>) -> Option<Fields<'a>> {
        if let Some(known) = self.known.borrow().get(&place) {
            return known.clone();
        }
        // A recursive query asks for itself.
        self.known.borrow_mut().insert(place, None);
        let found = find();
        self.known.borrow_mut().insert(place, found.clone());
        found
    }
}

fn lower(name: &str) -> String {
    name.to_lowercase()
}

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

/// Whether the function at this place makes one value out of many rows.
pub(crate) fn is_aggregate(outline: &Outline, index: usize) -> bool {
    let close = outline.close(index + 1);
    // As in `percentile_cont(0.5) WITHIN GROUP (ORDER BY price)`.
    let is_known = AGGREGATES.iter().any(|name| outline.is(index, name)) || outline.is(close + 1, "WITHIN");
    // With two values these are the smaller and the larger one of them in SQLite.
    let is_scalar = outline.is_any(index, &["min", "max"]) && outline.list(index + 2..close).len() > 1;
    is_known && !is_scalar && !outline.is(close + 1, "OVER")
}

/// How PostgreSQL stores a name.
fn lower_unless_quoted(outline: &Outline, index: usize) -> String {
    let is_quoted = outline.tokens[index].kind == TokenKind::QuotedIdent;
    if is_quoted { outline.name(index) } else { outline.name(index).to_lowercase() }
}
