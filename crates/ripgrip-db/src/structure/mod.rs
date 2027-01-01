//! Everything in a schema, with the SQL that creates it.
//!
//! The SQL is written as from inside the schema, so the same text works in another one.
//! [`enter`] goes inside. Owners and rights are left out: they belong to one server.

mod cockroach;
mod details;
mod duckdb;
mod mssql;
mod mysql;
mod oracle;
mod postgres;
mod sqlite;

use std::collections::{HashMap, HashSet};

pub use details::Details;
pub(crate) use details::{read_check, read_foreign_key, read_index, read_unique};
pub(crate) use duckdb::on_table;
pub(crate) use mysql::{mysql_checks, without_counter, without_definer, without_versions};
pub(crate) use oracle::as_script as oracle_script;

use ripgrip_sql::{Dialect, Token, TokenKind, tokenize, unquote};

use crate::{
    DbError, Engine, Result, Schema, Session, Value,
    catalog::{Wanted, text},
    change::path,
    complete::identifier,
    edit::literal,
    session::not_relational,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Structure {
    pub engine: Engine,
    /// The name, and the tables as the explorer knows them.
    pub schema: Schema,
    /// What others need comes before them.
    pub objects: Vec<Object>,
    /// What is in the schema and not in `objects`, such as `rule log on orders`.
    pub left_out: Vec<String>,
    /// Somebody has written this in [files](crate::ddl_files), with other words than a server.
    pub is_written: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Type,
    Sequence,
    Table,
    Function,
    Procedure,
    View,
    MaterializedView,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object {
    pub kind: Kind,
    pub name: String,
    /// The types. In PostgreSQL, routines can share a name and differ only in these.
    pub arguments: String,
    /// Creates the object, without the parts that are [`Place::Apart`].
    pub sql: String,
    pub parts: Vec<Part>,
}

/// Something that belongs to an object and can change by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub kind: PartKind,
    pub name: String,
    /// What the server calls it, if nobody gave it a name. SQL Server makes one up, and another one for
    /// the same constraint of the next table, so `name` is the text then.
    pub made_up_name: Option<String>,
    pub sql: String,
    pub place: Place,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PartKind {
    Column,
    /// A primary key, or in PostgreSQL and SQLite any constraint without a kind of its own.
    Key,
    Check,
    ForeignKey,
    Index,
    Trigger,
    Comment,
    /// How a table is stored, partitioned and so on.
    Options,
    /// The column that a sequence belongs to.
    Owner,
    /// The number that the next new row gets. It is data, not structure.
    Counter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// `sql` is a clause, and `CREATE TABLE` already holds it.
    Inside,
    /// `sql` is a clause for `ALTER TABLE … ADD`.
    Added,
    /// `sql` is a statement of its own.
    Apart,
}

impl Structure {
    pub(crate) fn empty(engine: Engine) -> Self {
        Self { engine, schema: Schema::default(), objects: Vec::new(), left_out: Vec::new(), is_written: false }
    }
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Type => "Type",
            Kind::Sequence => "Sequence",
            Kind::Table => "Table",
            Kind::Function => "Function",
            Kind::Procedure => "Procedure",
            Kind::View => "View",
            Kind::MaterializedView => "Materialized View",
        }
    }

    pub fn is_view(self) -> bool {
        matches!(self, Kind::View | Kind::MaterializedView)
    }

    pub fn is_routine(self) -> bool {
        matches!(self, Kind::Function | Kind::Procedure)
    }
}

impl PartKind {
    pub fn label(self) -> &'static str {
        match self {
            PartKind::Column => "column",
            PartKind::Key => "key",
            PartKind::Check => "check",
            PartKind::ForeignKey => "foreign key",
            PartKind::Index => "index",
            PartKind::Trigger => "trigger",
            PartKind::Comment => "comment",
            PartKind::Options => "options",
            PartKind::Owner => "owner",
            PartKind::Counter => "counter",
        }
    }
}

impl Object {
    fn new(kind: Kind, name: String, sql: String) -> Self {
        Self { kind, name, arguments: String::new(), sql, parts: Vec::new() }
    }

    pub fn parts(&self, kind: PartKind) -> impl Iterator<Item = &Part> {
        self.parts.iter().filter(move |part| part.kind == kind)
    }
}

impl Part {
    pub(crate) fn new(kind: PartKind, name: impl Into<String>, sql: impl Into<String>, place: Place) -> Self {
        Self { kind, name: name.into(), made_up_name: None, sql: sql.into(), place }
    }

    /// The name by which it can go away.
    pub(crate) fn known_as(&self) -> &str {
        self.made_up_name.as_deref().unwrap_or(&self.name)
    }

    /// The statement that adds this to an object. `None` if creating the object did it.
    pub fn statement(&self, table: &str) -> Option<String> {
        match self.place {
            Place::Inside => None,
            Place::Added => Some(format!("ALTER TABLE {table} ADD {}", self.sql)),
            Place::Apart => Some(self.sql.clone()),
        }
    }
}

/// The name of an object as its own schema calls it.
pub(crate) fn name_inside(engine: Engine, schema: &str, name: &str) -> String {
    match engine {
        Engine::SqlServer => path(engine, schema, name),
        _ => identifier(engine, name),
    }
}

/// Makes names without a schema mean those in this one. The others have nothing to enter.
pub fn enter(engine: Engine, schema: &str) -> Option<String> {
    let name = identifier(engine, schema);
    match engine {
        Engine::Postgres | Engine::Cockroach | Engine::Redshift => Some(format!("SET search_path = {name}")),
        // `USE shop` could also mean another database.
        Engine::DuckDb => Some(format!("SET schema = {}", literal(engine, &Value::Text(schema.to_owned())))),
        Engine::Mysql | Engine::ClickHouse => Some(format!("USE {name}")),
        Engine::Oracle => Some(format!("ALTER SESSION SET CURRENT_SCHEMA = {name}")),
        Engine::SqlServer | Engine::Sqlite | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => None,
    }
}

impl Session {
    /// What the definitions do not tell about the tables of a schema, or about one of them: what is switched off, and
    /// how SQL Server keeps old rows. Without it, a trigger that never ran would run in a restored database.
    pub(crate) async fn states(&mut self, schema: &str, table: Option<&str>) -> Result<Vec<String>> {
        let sql = match self.engine() {
            Engine::Postgres => postgres::states(schema, table),
            Engine::SqlServer => mssql::states(schema, table),
            Engine::Oracle => oracle::states(schema, table),
            _ => return Ok(Vec::new()),
        };
        Ok(self.rows(&sql).await?.iter().map(|row| text(row, 0)).collect())
    }

    /// Reads a schema. The session stays inside of it.
    pub async fn structure(&mut self, schema: &str) -> Result<Structure> {
        if let Some(structure) = self.structure_of_files(schema).await {
            return structure;
        }
        if let Some(enter) = enter(self.engine(), schema) {
            self.exec(&enter).await?;
        }
        let catalog = self.introspect_with(&Wanted::only(schema)).await?;
        let known = catalog.schemas.into_iter().find(|known| known.name == schema);
        let schema = known.ok_or_else(|| DbError::query(format!("The schema {schema} does not exist")))?;
        let mut structure = Structure { schema, ..Structure::empty(self.engine()) };
        match self.engine() {
            Engine::Postgres => self.postgres_structure(&mut structure).await?,
            Engine::Cockroach => self.cockroach_structure(&mut structure).await?,
            Engine::Mysql => self.mysql_structure(&mut structure).await?,
            Engine::Sqlite => self.sqlite_structure(&mut structure).await?,
            Engine::DuckDb => self.duckdb_structure(&mut structure).await?,
            Engine::SqlServer => self.mssql_structure(&mut structure).await?,
            Engine::Oracle => self.oracle_structure(&mut structure).await?,
            engine @ (Engine::Redshift | Engine::ClickHouse | Engine::Redis | Engine::DynamoDb | Engine::MongoDb) => {
                return Err(not_relational(engine));
            }
        }
        structure.left_out.extend(self.states(&structure.schema.name, None).await?);
        structure.objects = in_order(structure.objects, self.engine().dialect());
        Ok(structure)
    }
}

// ----------------------------------------------------------------------------
// Which object needs which
// ----------------------------------------------------------------------------

/// Puts what others need before them.
///
/// The names in the SQL tell. That can find too much, such as a column with the name of
/// a table, but not too little. In a circle, one of the objects has to come too early.
pub(crate) fn in_order(mut objects: Vec<Object>, dialect: Dialect) -> Vec<Object> {
    objects.sort_by(|a, b| (a.kind, &a.name).cmp(&(b.kind, &b.name)));
    let needs = needs(&objects, dialect);
    let mut order = Vec::new();
    let mut seen = HashSet::new();
    // Without recursion, as views can be stacked high. Each entry is an object, and how
    // many of its needs have been looked at.
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for first in 0..objects.len() {
        if seen.insert(first) {
            stack.push((first, 0));
        }
        while let Some((index, looked)) = stack.last_mut() {
            match needs[*index].get(*looked) {
                Some(&need) => {
                    *looked += 1;
                    if seen.insert(need) {
                        stack.push((need, 0));
                    }
                }
                None => {
                    order.push(*index);
                    stack.pop();
                }
            }
        }
    }
    let mut objects: Vec<Option<Object>> = objects.into_iter().map(Some).collect();
    order.into_iter().filter_map(|index| objects[index].take()).collect()
}

/// For each object the positions of those that it names.
pub(crate) fn needs(objects: &[Object], dialect: Dialect) -> Vec<Vec<usize>> {
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, object) in objects.iter().enumerate() {
        by_name.entry(object.name.to_lowercase()).or_default().push(index);
    }
    let find = |index: usize, sql: &str, wanted: &dyn Fn(Kind) -> bool| -> Vec<usize> {
        let mut found: Vec<usize> = names(sql, dialect)
            .iter()
            .filter_map(|name| by_name.get(name))
            .flatten()
            .copied()
            .filter(|&other| other != index && wanted(objects[other].kind))
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    };
    let needs = objects.iter().enumerate().map(|(index, object)| match object.kind {
        Kind::Sequence => Vec::new(),
        Kind::Type => find(index, &object.sql, &|kind| kind == Kind::Type || kind.is_routine()),
        Kind::Table => {
            let mut needs = find(index, &object.sql, &|kind| kind != Kind::Table && !kind.is_view());
            // Foreign keys come last, so only the parents of a partition count here.
            let options =
                object.parts(PartKind::Options).flat_map(|part| find(index, &part.sql, &|k| k == Kind::Table));
            needs.extend(options);
            needs
        }
        _ => find(index, &object.sql, &|_| true),
    });
    needs.collect()
}

/// Every name in the SQL in small letters. Strings can hold names too, as in
/// `nextval('orders_id_seq')` and in the body of a routine.
pub(crate) fn names(sql: &str, dialect: Dialect) -> HashSet<String> {
    let mut names = HashSet::new();
    for token in tokenize(sql, dialect) {
        let text = &sql[token.range()];
        match token.kind {
            TokenKind::Ident | TokenKind::Keyword => _ = names.insert(text.to_lowercase()),
            TokenKind::QuotedIdent => _ = names.insert(unquote(text).to_lowercase()),
            TokenKind::String => {
                let words = text.split(|c: char| !c.is_alphanumeric() && c != '_');
                names.extend(words.filter(|word| !word.is_empty()).map(str::to_lowercase));
            }
            _ => {}
        }
    }
    names
}

// ----------------------------------------------------------------------------
// The text of CREATE TABLE
// ----------------------------------------------------------------------------

/// The tokens that mean something.
pub(crate) fn words(sql: &str, dialect: Dialect) -> Vec<Token> {
    tokenize(sql, dialect).into_iter().filter(|token| !token.is_trivia()).collect()
}

/// Two pieces of SQL that mean the same, however they are laid out and quoted.
pub(crate) fn same_sql(a: &str, b: &str, dialect: Dialect) -> bool {
    let normal = |sql: &str| -> Vec<String> {
        let word = |token: Token| match (token.kind, &sql[token.range()]) {
            // SQLite does not care about the case, even in quotes.
            (TokenKind::QuotedIdent, text) if dialect == Dialect::Sqlite => unquote(text).to_lowercase(),
            (TokenKind::QuotedIdent, text) => unquote(text),
            (TokenKind::Keyword | TokenKind::Ident, text) => text.to_lowercase(),
            (_, text) => text.to_owned(),
        };
        words(sql, dialect).into_iter().map(word).collect()
    };
    a == b || normal(a) == normal(b)
}

/// The columns and constraints of a `CREATE TABLE`, and what comes after them. MySQL and
/// SQLite keep this text, and it knows more than their catalogs.
pub(crate) fn take_apart(sql: &str, dialect: Dialect) -> Option<(Vec<&str>, &str)> {
    let (mut clauses, mut depth) = (Vec::new(), 0);
    let mut clause: Option<(usize, usize)> = None;
    for token in words(sql, dialect) {
        let text = &sql[token.range()];
        let is_end = match text {
            "," => depth == 1,
            ")" => {
                depth -= 1;
                depth == 0
            }
            "(" => {
                depth += 1;
                if depth == 1 {
                    continue;
                }
                false
            }
            "[" => {
                depth += 1;
                false
            }
            "]" => {
                depth -= 1;
                false
            }
            _ => false,
        };
        if is_end {
            clauses.extend(clause.take().map(|(start, end)| &sql[start..end]));
            if depth == 0 {
                return Some((clauses, sql[token.end..].trim()));
            }
        } else if depth > 0 {
            clause.get_or_insert((token.start, token.end)).1 = token.end;
        }
    }
    None
}

/// Reads one column or constraint of a `CREATE TABLE`.
fn clause(sql: &str, dialect: Dialect) -> Part {
    let tokens = words(sql, dialect);
    let text = |index: usize| tokens.get(index).map_or("", |token| &sql[token.range()]);
    let quoted =
        tokens.iter().find(|token| token.kind == TokenKind::QuotedIdent).map(|token| unquote(&sql[token.range()]));

    let is_constraint = match dialect {
        // MySQL quotes every column, and nothing else comes first in quotes.
        Dialect::Mysql => tokens.first().is_some_and(|token| token.kind != TokenKind::QuotedIdent),
        _ => matches!(text(0).to_uppercase().as_str(), "CONSTRAINT" | "PRIMARY" | "UNIQUE" | "CHECK" | "FOREIGN"),
    };
    if !is_constraint {
        return Part::new(PartKind::Column, unquote(text(0)), sql, Place::Inside);
    }
    let has_name = text(0).eq_ignore_ascii_case("constraint");
    let rest = if has_name { 2 } else { 0 };
    let kind = match text(rest).to_uppercase().as_str() {
        "FOREIGN" => PartKind::ForeignKey,
        "CHECK" => PartKind::Check,
        "PRIMARY" => PartKind::Key,
        "PERIOD" => PartKind::Options,
        _ if dialect == Dialect::Mysql => PartKind::Index,
        _ => PartKind::Key,
    };
    let name = match kind {
        _ if has_name => unquote(text(1)),
        PartKind::Key if dialect == Dialect::Mysql => "PRIMARY".into(),
        PartKind::Index => quoted.unwrap_or_default(),
        // Without a name, the text has to tell it from others.
        _ => sql.to_owned(),
    };
    Part::new(kind, name, sql, Place::Inside)
}
