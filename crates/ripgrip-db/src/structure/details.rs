//! What a table has besides its columns, so far that each part can be changed.
//!
//! The catalog only knows what the explorer shows. This reads the rest from the SQL that the server has for the
//! parts of a table. Words without a place of their own go to `options`, so that a new definition does not lose them.

use ripgrip_sql::{Token, TokenKind, unquote};

use super::{Object, Part, PartKind, Place, cockroach, mysql, words};
use crate::{
    Check, Engine, ForeignKey, Index, KeyRules, OnChange, Result, Session, Table, Value,
    catalog::{Deferral, optional, text},
    complete::identifier,
    copy::string_value,
    ddl::postgres_index,
    design::primary_index,
    edit::{literal, qualified},
    rebuild::{column_checks, column_reference},
};

/// A table with all that can be changed about it.
#[derive(Debug, Clone)]
pub struct Details {
    pub table: Table,
    /// The names of the parts whose definition says something that this cannot read. They can be kept or dropped.
    pub fixed: Vec<String>,
    /// What SQLite and DuckDB keep about the table.
    pub stored: Option<Object>,
}

impl Session {
    /// Completes a table of the catalog.
    pub async fn details(&mut self, schema: &str, mut table: Table) -> Result<Details> {
        let engine = self.engine();
        let mut stored = None;
        let parts = match engine {
            Engine::Postgres => self.postgres_parts(schema, &table.name).await?,
            Engine::Cockroach => self.cockroach_parts(schema, &table.name).await?,
            Engine::Mysql => self.mysql_parts(schema, &table.name).await?,
            Engine::SqlServer => self.mssql_parts(schema, &table.name).await?,
            Engine::Oracle => self.oracle_parts(schema, &table.name, true).await?,
            Engine::DuckDb => {
                stored = self.duckdb_stored(schema, &mut table).await?;
                self.duckdb_parts(schema, &table.name).await?
            }
            Engine::Sqlite => {
                let structure = self.structure(schema).await?;
                stored = structure.objects.into_iter().find(|object| object.name == table.name);
                stored.as_ref().map(|object| object.parts.clone()).unwrap_or_default()
            }
            // Its constraints are only notes for the planner, and the catalog has all of them.
            Engine::Redshift | Engine::ClickHouse | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => {
                let keys = table.foreign_keys.iter().map(|key| key.name.clone());
                let fixed = keys.chain(table.indexes.iter().map(|index| index.name.clone())).collect();
                return Ok(Details { table, fixed, stored });
            }
        };
        let mut fixed = Vec::new();
        // The columns say enough about this one.
        let primary = primary_index(&table).cloned();
        for index in table.indexes.iter_mut().filter(|index| Some(&**index) != primary.as_ref()) {
            let is_it = |part: &&Part| {
                matches!(part.kind, PartKind::Index | PartKind::Key)
                    && part.known_as().eq_ignore_ascii_case(&index.name)
            };
            // SQLite makes up another name for the index of a constraint.
            let of_constraint = || {
                let is_it = |part: &&Part| {
                    part.kind == PartKind::Key
                        && read_unique(engine, &part.sql).is_some_and(|unique| unique.columns == index.columns)
                };
                parts.iter().find(is_it)
            };
            let part = parts.iter().find(is_it).or_else(|| of_constraint().filter(|_| engine == Engine::Sqlite));
            let read = part.and_then(|part| match part.kind {
                PartKind::Index => read_index(engine, &part.sql),
                _ => read_unique(engine, &part.sql),
            });
            match read {
                Some(read) => {
                    index.columns = read.columns;
                    index.details = read.details;
                    if let Some(comment) = parts.iter().find(|part| is_comment_of(part, &index.name)) {
                        index.details.comment = comment_of(&comment.sql);
                    }
                    if engine == Engine::Sqlite {
                        index.name = read.name;
                    }
                }
                // A rule of a single column in SQLite has no more to say.
                None if engine == Engine::Sqlite && index.constraint => index.name.clear(),
                None => fixed.push(index.name.clone()),
            }
        }
        let references = parts.iter().filter_map(|part| match part.kind {
            PartKind::ForeignKey => Some((part.known_as().to_owned(), part.sql.clone())),
            PartKind::Column if engine == Engine::Sqlite => {
                let reference = column_reference(&part.sql)?;
                Some((String::new(), format!("FOREIGN KEY ({}) {reference}", identifier(engine, &part.name))))
            }
            _ => None,
        });
        let references: Vec<_> = references.collect();
        for key in &mut table.foreign_keys {
            let is_it = |(name, sql): &&(String, String)| match engine {
                Engine::Sqlite => read_foreign_key(engine, sql).is_some_and(|read| read.columns == key.columns),
                _ => *name == key.name,
            };
            match references.iter().find(is_it).and_then(|(_, sql)| read_foreign_key(engine, sql)) {
                Some(read) if read.columns == key.columns => {
                    key.rules = read.rules;
                    // The catalog makes one up.
                    if engine == Engine::Sqlite {
                        key.name = read.name;
                    }
                }
                _ => fixed.push(key.name.clone()),
            }
        }
        for part in &parts {
            let of_column = || column_checks(&part.sql).into_iter().map(|sql| (String::new(), sql)).collect();
            let checks: Vec<(String, String)> = match part.kind {
                PartKind::Check => vec![(part.known_as().to_owned(), part.sql.clone())],
                PartKind::Column if engine == Engine::Sqlite => of_column(),
                _ => continue,
            };
            for (name, sql) in checks {
                match read_check(engine, &sql) {
                    // Without a name, the text stands in for it.
                    Some(check) if name.is_empty() || name == part.sql => table.checks.push(check),
                    Some(check) => table.checks.push(Check { name, ..check }),
                    None => {}
                }
            }
        }
        Ok(Details { table, fixed, stored })
    }

    async fn mysql_parts(&mut self, schema: &str, table: &str) -> Result<Vec<Part>> {
        let show = format!("SHOW CREATE TABLE {}", qualified(Engine::Mysql, schema, table));
        let created = self.rows(&show).await?.first().map(|row| text(row, 1)).unwrap_or_default();
        Ok(mysql::table(table.to_owned(), &mysql::without_versions(&created)).parts)
    }

    async fn cockroach_parts(&mut self, schema: &str, table: &str) -> Result<Vec<Part>> {
        let created = self.created(&format!("TABLE {}", qualified(Engine::Cockroach, schema, table))).await?;
        Ok(cockroach::table(table.to_owned(), &created.unwrap_or_default()).parts)
    }

    async fn postgres_parts(&mut self, schema: &str, table: &str) -> Result<Vec<Part>> {
        let engine = Engine::Postgres;
        let name = literal(engine, &Value::Text(qualified(engine, schema, table)));
        let id = format!("{name}::pg_catalog.regclass");
        let constraints = format!(
            "SELECT conname, contype, format('CONSTRAINT %I %s', conname, pg_get_constraintdef(oid, true))
             FROM pg_constraint WHERE conrelid = {id} AND contype IN ('u', 'c', 'x', 'f') ORDER BY conname"
        );
        let mut parts = Vec::new();
        for row in self.rows(&constraints).await? {
            let kind = match text(&row, 1).as_str() {
                "f" => PartKind::ForeignKey,
                "c" => PartKind::Check,
                _ => PartKind::Key,
            };
            parts.push(Part::new(kind, text(&row, 0), text(&row, 2), Place::Added));
        }
        let index = postgres_index("pg_get_indexdef(i.indexrelid)");
        let indexes = format!(
            "SELECT n.relname, {index}, obj_description(n.oid, 'pg_class')
             FROM pg_index i JOIN pg_class n ON n.oid = i.indexrelid
             WHERE i.indrelid = {id} AND NOT EXISTS (
                 SELECT 1 FROM pg_constraint k WHERE k.conindid = i.indexrelid AND k.contype IN ('p', 'u', 'x'))
             ORDER BY 1"
        );
        for row in self.rows(&indexes).await? {
            let name = text(&row, 0);
            if let Some(comment) = optional(&row, 2) {
                let sql = format!("COMMENT ON INDEX x IS {}", literal(engine, &Value::Text(comment)));
                parts.push(Part::new(PartKind::Comment, format!("COMMENT ON INDEX {name}"), sql, Place::Apart));
            }
            parts.push(Part::new(PartKind::Index, name, text(&row, 1), Place::Apart));
        }
        Ok(parts)
    }
}

/// CockroachDB writes `table@index`.
fn is_comment_of(part: &Part, index: &str) -> bool {
    let on = part.name.strip_prefix("COMMENT ON INDEX ").filter(|_| part.kind == PartKind::Comment);
    on.is_some_and(|on| on == index || on.rsplit_once('@').is_some_and(|(_, name)| unquote(name) == index))
}

/// The text behind the last `IS`.
fn comment_of(sql: &str) -> String {
    let engine = Engine::Postgres;
    let last = words(sql, engine.dialect()).into_iter().rfind(|token| token.kind == TokenKind::String);
    last.and_then(|token| string_value(engine, &sql[token.range()])).unwrap_or_default()
}

// ----------------------------------------------------------------------------
// Reading the SQL
// ----------------------------------------------------------------------------

struct Words<'a> {
    engine: Engine,
    sql: &'a str,
    tokens: Vec<Token>,
    next: usize,
}

impl<'a> Words<'a> {
    fn of(engine: Engine, sql: &'a str) -> Self {
        Self { engine, sql, tokens: words(sql, engine.dialect()), next: 0 }
    }

    fn text(&self, index: usize) -> &'a str {
        self.tokens.get(index).map_or("", |token| &self.sql[token.range()])
    }

    fn is(&self, word: &str) -> bool {
        self.text(self.next).eq_ignore_ascii_case(word)
    }

    fn is_done(&self) -> bool {
        self.next >= self.tokens.len()
    }

    /// Goes on if all of these words are next.
    fn take(&mut self, wanted: &str) -> bool {
        let is_next = wanted.split(' ').enumerate().all(|(i, w)| self.text(self.next + i).eq_ignore_ascii_case(w));
        self.next += if is_next { wanted.split(' ').count() } else { 0 };
        is_next
    }

    fn word(&mut self) -> &'a str {
        self.next += 1;
        self.text(self.next - 1)
    }

    /// `schema.name`, of which this gives the last part.
    fn path(&mut self) -> String {
        let mut name = unquote(self.word());
        while self.take(".") {
            name = unquote(self.word());
        }
        name
    }

    /// What stands between the parentheses that open here.
    fn group(&mut self) -> Option<Vec<std::ops::Range<usize>>> {
        if !self.take("(") {
            return None;
        }
        let (mut parts, mut depth, mut start) = (Vec::new(), 1, self.next);
        while !self.is_done() {
            let index = self.next;
            self.next += 1;
            match self.text(index) {
                "(" => depth += 1,
                ")" => depth -= 1,
                "," if depth == 1 => {
                    parts.push(start..index);
                    start = index + 1;
                }
                _ => {}
            }
            if depth == 0 {
                if index > start {
                    parts.push(start..index);
                }
                return Some(parts);
            }
        }
        None
    }

    /// The SQL of some words, with quotes only where they are needed.
    fn plain(&self, words: std::ops::Range<usize>) -> String {
        let Some(tokens) = self.tokens.get(words).filter(|tokens| !tokens.is_empty()) else { return String::new() };
        let mut plain = String::new();
        let mut end = tokens[0].start;
        for token in tokens {
            plain += &self.sql[end..token.start];
            end = token.end;
            match &self.sql[token.range()] {
                name if token.kind == TokenKind::QuotedIdent => plain += &identifier(self.engine, &unquote(name)),
                text => plain += text,
            }
        }
        plain
    }

    /// The columns of an index. A name alone is there without its quotes, as in the catalog.
    fn columns(&mut self) -> Option<Vec<String>> {
        let parts = self.group()?;
        let column = |part: std::ops::Range<usize>| {
            // The order that all of them have.
            let is_ascending = part.len() > 1 && self.text(part.end - 1).eq_ignore_ascii_case("asc");
            let part = part.start..part.end - usize::from(is_ascending);
            let is_name = part.len() == 1
                && !matches!(self.tokens[part.start].kind, TokenKind::Number | TokenKind::String | TokenKind::Operator);
            if is_name { unquote(self.text(part.start)) } else { self.plain(part) }
        };
        Some(parts.into_iter().map(column).collect())
    }

    /// The next word, with the parentheses behind it.
    fn option(&mut self) -> String {
        let start = self.next;
        self.next += 1;
        if self.is("(") {
            self.group();
        }
        self.plain(start..self.next.min(self.tokens.len()))
    }
}

fn add(options: &mut String, option: &str) {
    if !options.is_empty() {
        options.push(' ');
    }
    options.push_str(option);
}

/// Reads `CREATE INDEX`, or the line of an index in the `CREATE TABLE` of MySQL.
pub(crate) fn read_index(engine: Engine, sql: &str) -> Option<Index> {
    let mut words = Words::of(engine, sql);
    let (mut index, mut kind) = (Index::default(), String::new());
    let is_statement = words.take("CREATE");
    while !words.take("INDEX") && !words.take("KEY") {
        match words.word() {
            "" => return None,
            word if word.eq_ignore_ascii_case("unique") => index.unique = true,
            word => add(&mut kind, &word.to_uppercase()),
        }
    }
    // The usual kind in SQL Server.
    index.details.method = if kind == "NONCLUSTERED" { String::new() } else { kind };
    index.name = words.path();
    if is_statement {
        words.take("ON").then_some(())?;
        words.path();
    }
    let details = &mut index.details;
    if words.take("USING") {
        details.method = method(words.word());
    }
    index.columns = words.columns()?;
    while !words.is_done() {
        if words.take("INCLUDE") || words.take("STORING") {
            details.include = words.columns()?;
        } else if words.take("WHERE") {
            details.filter = condition(&words, words.next..words.tokens.len());
            break;
        } else if engine == Engine::Mysql && words.take("USING") {
            details.method = method(words.word());
        } else if engine == Engine::Mysql && words.take("COMMENT") {
            details.comment = string_value(engine, words.word())?;
        } else {
            add(&mut details.options, &words.option());
        }
    }
    Some(index)
}

/// Empty for the one that all of them take by themselves.
fn method(word: &str) -> String {
    if word.eq_ignore_ascii_case("btree") { String::new() } else { word.to_owned() }
}

/// Without parentheses around the whole of it.
fn condition(words: &Words, mut range: std::ops::Range<usize>) -> String {
    loop {
        let mut inner = Words { next: range.start, tokens: words.tokens.clone(), ..*words };
        let is_wrapped = inner.group().is_some() && inner.next == range.end;
        if !is_wrapped {
            return words.plain(range);
        }
        range = range.start + 1..range.end - 1;
    }
}

/// Skips `CONSTRAINT name`.
fn constraint_name(words: &mut Words) -> String {
    if words.take("CONSTRAINT") { unquote(words.word()) } else { String::new() }
}

pub(crate) fn read_unique(engine: Engine, sql: &str) -> Option<Index> {
    let mut words = Words::of(engine, sql);
    let mut index = Index { name: constraint_name(&mut words), unique: true, constraint: true, ..Index::default() };
    words.take("UNIQUE").then_some(())?;
    while !words.is("(") {
        match words.word() {
            "" => return None,
            word if word.eq_ignore_ascii_case("nonclustered") => {}
            word => add(&mut index.details.method, word),
        }
    }
    index.columns = words.columns()?;
    while !words.is_done() {
        match words.take("INCLUDE") {
            true => index.details.include = words.columns()?,
            false => add(&mut index.details.options, &words.option()),
        }
    }
    Some(index)
}

pub(crate) fn read_check(engine: Engine, sql: &str) -> Option<Check> {
    let mut words = Words::of(engine, sql);
    let name = constraint_name(&mut words);
    words.take("CHECK").then_some(())?;
    // `NOT FOR REPLICATION` of SQL Server.
    let mut options = String::new();
    while !words.is("(") && !words.is_done() {
        add(&mut options, words.word());
    }
    let start = words.next;
    words.group()?;
    let condition = condition(&words, start..words.next);
    while !words.is_done() {
        add(&mut options, &words.option());
    }
    Some(Check { name, condition, options })
}

/// What it refers to is left out, as the catalog knows it.
pub(crate) fn read_foreign_key(engine: Engine, sql: &str) -> Option<ForeignKey> {
    let mut words = Words::of(engine, sql);
    let name = constraint_name(&mut words);
    words.take("FOREIGN KEY").then_some(())?;
    let columns = words.columns()?;
    words.take("REFERENCES").then_some(())?;
    words.path();
    if words.is("(") {
        words.columns()?;
    }
    let mut rules = KeyRules::default();
    while !words.is_done() {
        if words.take("ON DELETE") {
            rules.on_delete = on_change(&mut words)?;
        } else if words.take("ON UPDATE") {
            rules.on_update = on_change(&mut words)?;
        } else if words.take("NOT DEFERRABLE") {
            words.take("INITIALLY IMMEDIATE");
        } else if words.take("DEFERRABLE") {
            let is_late = words.take("INITIALLY DEFERRED");
            words.take("INITIALLY IMMEDIATE");
            rules.deferral = if is_late { Deferral::Deferred } else { Deferral::Immediate };
        } else {
            add(&mut rules.options, &words.option());
        }
    }
    Some(ForeignKey { name, columns, rules, ..ForeignKey::default() })
}

fn on_change(words: &mut Words) -> Option<OnChange> {
    let found = OnChange::ALL.into_iter().find(|rule| words.take(rule.sql()))?;
    // PostgreSQL can name the columns that become `NULL`.
    (!words.is("(")).then_some(found)
}
