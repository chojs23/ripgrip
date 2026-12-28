//! Finds statements that throw data away, or that keep everybody else from working with a table while
//! they run.
//!
//! How bad that is depends on the table: a new index on a hundred rows is done at once. So this only
//! says what a statement does, and [`lines`] leaves out what does no harm to tables of this size.
//!
//! Renaming a table or a column also stops the programs that use the old name. But that is all that such
//! a statement does, so nobody has to be told. The blocks of `DO`, routines and `EXEC` are not looked into.

mod types;

use std::{
    collections::{HashMap, HashSet},
    fmt,
};

use ripgrip_sql::{Token, TokenKind, split, tokenize, tsql::is_module, unquote};

use self::types::keeps_rows;
use crate::{Catalog, Engine, ForeignKey, Schema, Table};

/// With fewer rows, all of this takes less than a second.
const MANY_ROWS: u64 = 100_000;
/// So many rows need more space than this, however short they are.
const MANY_BYTES: u64 = 3_000_000;

const NOT_KEPT: &str = "Undo Executed Changes cannot bring this back.";

/// The schema and the table, or only the table.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TableName(pub(crate) Vec<String>);

/// Something that a statement does to a table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Risk {
    /// `None` if it is not about a single table.
    pub table: Option<TableName>,
    kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    Table,
    Rows,
    Column(String),
    Partition(String),
    Schema(String),
    Database(String),
    /// Others wait until the statement is done.
    Block {
        work: Work,
        /// Not only those who write.
        stops_reading: bool,
        /// How to do it without that.
        instead: Option<&'static str>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Work {
    Index,
    Check,
    Rewrite,
}

/// What a server knows about a table without counting its rows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TableSize {
    /// Roughly, but 0 is certain.
    pub rows: Option<u64>,
    pub bytes: Option<u64>,
}

/// What a server says about the tables of some risks.
#[derive(Debug, Clone, Default)]
pub struct Sizes {
    /// `None` for those that do not exist, and for temporary ones.
    pub tables: HashMap<TableName, Option<TableSize>>,
    /// Since version 11.2, MariaDB lets others go on while it copies a table.
    pub blocks_nobody: bool,
}

/// A risk as the user reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiskLine {
    pub message: String,
    pub rows: Option<u64>,
    pub is_loss: bool,
    /// How to avoid it, or what else to know.
    pub help: Option<&'static str>,
}

impl fmt::Display for TableName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.join("."))
    }
}

impl Risk {
    /// Whether data is gone afterwards. Otherwise others only have to wait.
    pub fn is_loss(&self) -> bool {
        !matches!(self.kind, Kind::Block { .. })
    }

    fn matters(&self, sizes: &Sizes) -> bool {
        if sizes.blocks_nobody && !self.is_loss() {
            return false;
        }
        // Without an answer of the server, the worst is likely.
        let Some(size) = self.table.as_ref().and_then(|table| sizes.tables.get(table)) else { return true };
        let Some(size) = size else { return false };
        let is_small = size.rows.map_or(size.bytes.is_some_and(|bytes| bytes < MANY_BYTES), |rows| rows < MANY_ROWS);
        size.rows != Some(0) && size.bytes != Some(0) && (self.is_loss() || !is_small)
    }

    fn line(&self, sizes: &Sizes) -> RiskLine {
        let table = self.table.as_ref().map(TableName::to_string).unwrap_or_default();
        let message = match &self.kind {
            Kind::Table => format!("Drops {table} with all its rows."),
            Kind::Rows => format!("Removes all rows from {table}."),
            Kind::Column(column) => format!("All values of column {column} of {table} are lost."),
            Kind::Partition(partition) => format!("All rows of partition {partition} of {table} are lost."),
            Kind::Schema(schema) => format!("Drops everything in schema {schema}."),
            Kind::Database(database) => format!("Drops everything in database {database}."),
            Kind::Block { work, stops_reading, .. } => {
                let who = if *stops_reading { "read or write" } else { "write to" };
                let table = if table.is_empty() { "each table" } else { &table };
                let work = match work {
                    Work::Index => "the index is built",
                    Work::Check => "its rows are checked",
                    Work::Rewrite => "all its rows are written again",
                };
                format!("Nobody can {who} {table} while {work}.")
            }
        };
        let help = match self.kind {
            Kind::Block { instead, .. } => instead,
            _ => Some(NOT_KEPT),
        };
        let size = self.table.as_ref().and_then(|table| *sizes.tables.get(table)?);
        RiskLine { message, rows: size.and_then(|size| size.rows), is_loss: self.is_loss(), help }
    }
}

/// What to tell the user, without what does no harm to tables of these sizes.
pub fn lines(risks: &[Risk], sizes: &Sizes) -> Vec<RiskLine> {
    let mut lines: Vec<RiskLine> = Vec::new();
    for risk in risks.iter().filter(|risk| risk.matters(sizes)) {
        let line = risk.line(sizes);
        if !lines.iter().any(|other| other.message == line.message) {
            lines.push(line);
        }
    }
    lines
}

/// The risks of statements that run one after the other.
pub fn risks<'a>(
    statements: impl IntoIterator<Item = &'a str>,
    engine: Engine,
    catalog: Option<&Catalog>,
) -> Vec<Risk> {
    if !engine.is_relational() {
        return Vec::new();
    }
    let mut finder = Finder { engine, catalog, made: HashSet::new(), renamed: HashMap::new(), risks: Vec::new() };
    for text in statements {
        for statement in split(text, engine.dialect()) {
            let sql = &text[statement.range];
            let tokens = tokenize(sql, engine.dialect()).into_iter().filter(|token| !token.is_trivia()).collect();
            let words = Words { sql, tokens, at: 0, engine };
            match engine {
                Engine::SqlServer if !is_module(sql) => {
                    words.statements().into_iter().for_each(|words| finder.statement(words));
                }
                _ => finder.statement(words),
            }
        }
    }
    finder.risks
}

/// Reads a statement word by word.
#[derive(Clone)]
struct Words<'a> {
    sql: &'a str,
    tokens: Vec<Token>,
    at: usize,
    engine: Engine,
}

impl<'a> Words<'a> {
    fn word(&self, index: usize) -> &'a str {
        self.tokens.get(index).map_or("", |token| &self.sql[token.range()])
    }

    fn is_at(&self, start: usize, words: &str) -> bool {
        words.split(' ').enumerate().all(|(index, word)| self.word(start + index).eq_ignore_ascii_case(word))
    }

    fn take(&mut self, words: &str) -> bool {
        let is_next = self.is_at(self.at, words);
        if is_next {
            self.at += words.split(' ').count();
        }
        is_next
    }

    /// Takes whichever of these come next, in any order.
    fn skip(&mut self, any: &[&str]) {
        while any.iter().any(|words| self.take(words)) {}
    }

    /// Whether these words are somewhere in the rest.
    fn has(&self, words: &str) -> bool {
        (self.at..self.tokens.len()).any(|start| self.is_at(start, words))
    }

    fn name(&mut self) -> Option<String> {
        let token = self.tokens.get(self.at)?;
        let text = &self.sql[token.range()];
        let name = match token.kind {
            TokenKind::QuotedIdent => unquote(text),
            // Many names are also words of some statement. `#` starts a temporary table of SQL Server.
            TokenKind::Ident | TokenKind::Keyword if self.engine.is_postgres_like() => text.to_lowercase(),
            TokenKind::Ident | TokenKind::Keyword => text.to_owned(),
            _ => return None,
        };
        self.at += 1;
        Some(name)
    }

    fn table(&mut self) -> Option<TableName> {
        let mut path = vec![self.name()?];
        while self.take(".") {
            path.push(self.name()?);
        }
        Some(TableName(path))
    }

    /// `a, b.c, d`
    fn tables(&mut self) -> Vec<TableName> {
        let mut tables = Vec::new();
        while let Some(table) = self.table() {
            tables.push(table);
            self.take("*");
            if !self.take(",") {
                break;
            }
            self.take("ONLY");
        }
        tables
    }

    /// The statements of a batch that can be about a table. In SQL Server, nothing has to stand between two
    /// statements, and one can be the body of an `IF`.
    fn statements(self) -> Vec<Words<'a>> {
        const STARTS: [&str; 12] = [
            "DROP TABLE",
            "DROP SCHEMA",
            "DROP DATABASE",
            "TRUNCATE TABLE",
            "ALTER TABLE",
            "ALTER INDEX",
            "CREATE TABLE",
            "CREATE INDEX",
            "CREATE UNIQUE",
            "CREATE CLUSTERED",
            "CREATE NONCLUSTERED",
            "CREATE COLUMNSTORE",
        ];
        // These also are the names of rights.
        let gives = |index: usize| ["GRANT", "DENY", "REVOKE"].iter().any(|word| self.is_at(index, word));
        if gives(0) {
            return Vec::new();
        }
        let is_start = |index: &usize| STARTS.iter().any(|start| self.is_at(*index, start));
        let mut starts: Vec<usize> = (1..self.tokens.len()).filter(is_start).collect();
        starts.insert(0, 0);
        starts.push(self.tokens.len());
        let part = |pair: &[usize]| Words { tokens: self.tokens[pair[0]..pair[1]].to_vec(), at: 0, ..self.clone() };
        starts.windows(2).map(part).collect()
    }

    /// The rest, taken apart at the commas that are not in parentheses.
    fn parts(self) -> Vec<Words<'a>> {
        let (mut depth, mut start, mut parts) = (0_usize, self.at, Vec::new());
        for index in self.at..=self.tokens.len() {
            match self.word(index) {
                "(" => depth += 1,
                ")" => depth = depth.saturating_sub(1),
                "," if depth == 0 => {}
                "" => {}
                _ => continue,
            }
            if index == self.tokens.len() || self.word(index) == "," && depth == 0 {
                parts.push(Words { tokens: self.tokens[start..index].to_vec(), at: 0, ..self.clone() });
                start = index + 1;
            }
        }
        parts
    }

    /// The SQL up to one of these words, or up to the end.
    fn until(&self, ends: &[&str]) -> &'a str {
        let is_end = |index: &usize| ends.iter().any(|end| self.is_at(*index, end));
        let end = (self.at..self.tokens.len()).find(is_end).unwrap_or(self.tokens.len());
        match self.tokens.get(self.at..end) {
            Some([first, .., last]) => &self.sql[first.start..last.end],
            Some([only]) => &self.sql[only.range()],
            _ => "",
        }
    }
}

struct Finder<'a> {
    engine: Engine,
    catalog: Option<&'a Catalog>,
    /// What the statements before have created. Nobody else uses it yet.
    made: HashSet<TableName>,
    /// What the tables with these new names were called before the statements.
    renamed: HashMap<TableName, TableName>,
    risks: Vec<Risk>,
}

impl Finder<'_> {
    fn add(&mut self, table: Option<&TableName>, kind: Kind) {
        // Temporary tables of SQL Server.
        let is_own = table
            .is_some_and(|table| self.made.contains(table) || table.0.last().is_some_and(|name| name.starts_with('#')));
        // The others change a structure without keeping anybody waiting. SQLite has one writer at a time anyway.
        let blocks = matches!(self.engine, Engine::Postgres | Engine::Mysql | Engine::SqlServer);
        if !is_own && (blocks || !matches!(kind, Kind::Block { .. })) {
            let table = table.map(|table| self.renamed.get(table).unwrap_or(table));
            self.risks.push(Risk { table: table.cloned(), kind });
        }
    }

    /// `new` stays in the schema of `old` if it does not name one.
    fn rename(&mut self, old: TableName, mut new: TableName) {
        if let ([schema @ .., _], 1) = (&old.0[..], new.0.len()) {
            new.0.splice(..0, schema.iter().cloned());
        }
        if self.made.remove(&old) {
            self.made.insert(new);
        } else {
            let first = self.renamed.remove(&old).unwrap_or(old);
            self.made.remove(&new);
            self.renamed.insert(new, first);
        }
    }

    fn block(&mut self, table: Option<&TableName>, work: Work, stops_reading: bool, instead: Option<&'static str>) {
        self.add(table, Kind::Block { work, stops_reading, instead });
    }

    fn statement(&mut self, mut words: Words) {
        if words.take("DROP") {
            self.drop(words);
        } else if words.take("TRUNCATE") {
            words.skip(&["TABLE", "ONLY"]);
            let mut tables = words.tables();
            if self.engine.is_postgres_like() && words.has("CASCADE") {
                self.add_referring(&mut tables);
            }
            for table in tables {
                self.add(Some(&table), Kind::Rows);
            }
        } else if words.take("CREATE") {
            self.create(words);
        } else if words.take("ALTER") {
            self.alter(words);
        } else if self.engine == Engine::Mysql && (words.take("RENAME TABLE") || words.take("RENAME TABLES")) {
            for mut part in words.parts() {
                if let Some(old) = part.table()
                    && part.take("TO")
                    && let Some(new) = part.table()
                {
                    self.rename(old, new);
                }
            }
        } else if self.engine == Engine::Postgres {
            self.maintain(words);
        }
    }

    fn drop(&mut self, mut words: Words) {
        if words.take("TABLE") || self.engine == Engine::Mysql && words.take("TABLES") {
            words.take("IF EXISTS");
            for table in words.tables() {
                self.add(Some(&table), Kind::Table);
            }
        } else if words.is_at(words.at, "SCHEMA") || words.is_at(words.at, "DATABASE") {
            // For MySQL both are the same.
            let is_schema = words.take("SCHEMA");
            words.skip(&["DATABASE", "IF EXISTS"]);
            for TableName(path) in words.tables() {
                let name = path.join(".");
                self.add(None, if is_schema { Kind::Schema(name) } else { Kind::Database(name) });
            }
        }
    }

    fn create(&mut self, mut words: Words) {
        let replaces = words.take("OR REPLACE");
        let is_temporary = words.is_at(words.at, "TEMPORARY");
        words.skip(&["GLOBAL", "LOCAL", "TEMP", "TEMPORARY", "UNLOGGED"]);
        if words.take("TABLE") {
            let is_new = !words.take("IF NOT EXISTS");
            let Some(table) = words.table() else { return };
            if replaces && !is_temporary {
                self.add(Some(&table), Kind::Table);
            }
            if is_new {
                self.made.insert(table);
            }
            return;
        }
        let is_plain = !(words.has("FULLTEXT INDEX") || words.has("SPATIAL INDEX"));
        let is_clustered = words.is_at(words.at, "CLUSTERED") || words.is_at(words.at, "UNIQUE CLUSTERED");
        words.skip(&["UNIQUE", "CLUSTERED", "NONCLUSTERED", "COLUMNSTORE", "FULLTEXT", "SPATIAL"]);
        if !words.take("INDEX") || words.is_at(words.at, "CONCURRENTLY") || self.is_online(&words) {
            return;
        }
        let Some(on) = (words.at..words.tokens.len()).find(|index| words.is_at(*index, "ON")) else { return };
        words.at = on + 1;
        words.take("ONLY");
        let Some(table) = words.table() else { return };
        match self.engine {
            Engine::Postgres => {
                self.block(Some(&table), Work::Index, false, Some("CREATE INDEX CONCURRENTLY lets others write."));
            }
            Engine::Mysql if is_plain => {}
            Engine::SqlServer => self.block(Some(&table), Work::Index, is_clustered, Some(ONLINE_INDEX)),
            _ => self.block(Some(&table), Work::Index, false, None),
        }
    }

    /// Whether the statement itself says that others can go on. The server refuses it if they cannot.
    fn is_online(&self, words: &Words) -> bool {
        match self.engine {
            Engine::SqlServer => words.has("ONLINE = ON"),
            Engine::Mysql => {
                let has = |name: &str, value: &str| {
                    words.has(&format!("{name} = {value}")) || words.has(&format!("{name} {value}"))
                };
                has("LOCK", "NONE") || has("ALGORITHM", "INSTANT")
            }
            _ => false,
        }
    }

    /// The statements that put a table in order.
    fn maintain(&mut self, mut words: Words) {
        if words.take("VACUUM") {
            let in_parentheses = words.is_at(words.at, "(");
            let is_full = if in_parentheses { words.has("FULL") } else { words.take("FULL") };
            if !is_full {
                return;
            }
            if in_parentheses {
                while !words.take(")") && words.at < words.tokens.len() {
                    words.at += 1;
                }
            }
            words.skip(&["FREEZE", "VERBOSE", "ANALYZE"]);
        } else if words.take("CLUSTER") {
            words.take("VERBOSE");
        } else if words.take("REINDEX TABLE") {
            if !words.take("CONCURRENTLY")
                && let Some(table) = words.table()
            {
                self.block(Some(&table), Work::Index, true, Some("REINDEX TABLE CONCURRENTLY lets others go on."));
            }
            return;
        } else {
            return;
        }
        match words.tables() {
            tables if tables.is_empty() => self.block(None, Work::Rewrite, true, None),
            tables => tables.iter().for_each(|table| self.block(Some(table), Work::Rewrite, true, None)),
        }
    }

    fn alter(&mut self, mut words: Words) {
        // `ALTER INDEX i ON t REBUILD` of SQL Server.
        if self.engine == Engine::SqlServer && words.take("INDEX") {
            let is_all = words.is_at(words.at, "ALL");
            if words.name().is_some()
                && words.take("ON")
                && let Some(table) = words.table()
                && words.take("REBUILD")
                && !self.is_online(&words)
            {
                self.block(Some(&table), Work::Index, is_all, Some(ONLINE_INDEX));
            }
            return;
        }
        words.skip(&["ONLINE", "IGNORE"]);
        if !words.take("TABLE") {
            return;
        }
        words.skip(&["IF EXISTS", "ONLY"]);
        let Some(table) = words.table() else { return };
        words.take("*");
        // `RENAME COLUMN a TO b` is another one.
        let mut new_name = words.clone();
        if new_name.take("RENAME TO") || self.engine == Engine::Mysql && new_name.take("RENAME AS") {
            if let Some(new) = new_name.table() {
                self.rename(table, new);
            }
            return;
        }
        let first_risk = self.risks.len();
        let is_online = self.is_online(&words);
        match self.engine {
            Engine::SqlServer => self.alter_in_mssql(&table, words),
            Engine::Mysql if words.take("DROP PARTITION") || words.take("TRUNCATE PARTITION") => {
                words.take("IF EXISTS");
                if words.take("ALL") {
                    self.add(Some(&table), Kind::Rows);
                }
                for TableName(partition) in words.tables() {
                    self.add(Some(&table), Kind::Partition(partition.concat()));
                }
            }
            Engine::Mysql => {
                // Without a new key, the server has to copy the table by itself.
                let gets_key = words.has("PRIMARY KEY (");
                let mut parts = words.parts();
                parts.retain(|part| !(gets_key && part.is_at(part.at, "DROP PRIMARY KEY")));
                parts.into_iter().for_each(|part| self.alter_in_mysql(&table, part));
            }
            _ => words.parts().into_iter().for_each(|part| self.alter_in_postgres(&table, part)),
        }
        if is_online {
            let own = self.risks.split_off(first_risk);
            self.risks.extend(own.into_iter().filter(Risk::is_loss));
        }
    }

    /// Also for the engines that change nothing but columns.
    fn alter_in_postgres(&mut self, table: &TableName, mut part: Words) {
        if part.take("DROP") {
            part.take("COLUMN");
            part.take("IF EXISTS");
            if !part.is_at(part.at, "CONSTRAINT")
                && let Some(column) = part.name()
            {
                self.add(Some(table), Kind::Column(column));
            }
        } else if part.take("ALTER") {
            part.take("COLUMN");
            let Some(column) = part.name() else { return };
            part.take("SET DATA");
            if part.take("TYPE") {
                let new = part.until(&["COLLATE", "USING"]);
                if part.has("COLLATE") || part.has("USING") || !self.keeps_rows(table, &column, new) {
                    self.block(Some(table), Work::Rewrite, true, Some(NEW_COLUMN));
                }
            } else if part.take("SET NOT NULL") && !self.is_not_null(table, &column) {
                let instead = "Add CHECK (… IS NOT NULL) NOT VALID and validate it first. Then this checks nothing.";
                self.block(Some(table), Work::Check, true, Some(instead));
            }
        } else if part.take("SET") {
            if ["LOGGED", "UNLOGGED", "TABLESPACE", "ACCESS METHOD"].iter().any(|word| part.is_at(part.at, word)) {
                self.block(Some(table), Work::Rewrite, true, None);
            }
        } else if part.take("ADD") {
            if part.take("CONSTRAINT") {
                part.name();
            }
            let checked = [("FOREIGN KEY", false), ("CHECK", true), ("NOT NULL", true)];
            if let Some((_, stops_reading)) = checked.into_iter().find(|(word, _)| part.is_at(part.at, word)) {
                if !part.has("NOT VALID") {
                    let instead = "Add it with NOT VALID, and run VALIDATE CONSTRAINT later.";
                    self.block(Some(table), Work::Check, stops_reading, Some(instead));
                }
            } else if ["PRIMARY KEY", "UNIQUE", "EXCLUDE"].iter().any(|word| part.is_at(part.at, word)) {
                if !part.has("USING INDEX") {
                    let instead = "Create a unique index CONCURRENTLY, and add the constraint with USING INDEX.";
                    self.block(Some(table), Work::Index, true, Some(instead));
                }
            } else if fills_each_row(&part) {
                let instead = "Add the column without a default, and fill it in parts.";
                self.block(Some(table), Work::Rewrite, true, Some(instead));
            }
        }
    }

    /// Reading goes on during all of these.
    fn alter_in_mysql(&mut self, table: &TableName, mut part: Words) {
        if part.take("DROP") {
            if part.take("PRIMARY KEY") {
                self.block(Some(table), Work::Rewrite, false, Some(ONLINE_TOOLS));
            } else if !["INDEX", "KEY", "FOREIGN KEY", "CHECK", "CONSTRAINT", "SYSTEM", "PERIOD"]
                .iter()
                .any(|word| part.is_at(part.at, word))
            {
                part.take("COLUMN");
                part.take("IF EXISTS");
                if let Some(column) = part.name() {
                    self.add(Some(table), Kind::Column(column));
                }
            }
        } else if part.is_at(part.at, "MODIFY") || part.is_at(part.at, "CHANGE") {
            let is_renamed = part.take("CHANGE");
            part.skip(&["MODIFY", "COLUMN", "IF EXISTS"]);
            let Some(column) = part.name() else { return };
            if is_renamed {
                part.name();
            }
            // Whoever changes a column has to repeat its character set, so that is most likely the old one.
            let ends = [
                "NOT",
                "NULL",
                "DEFAULT",
                "COMMENT",
                "AUTO_INCREMENT",
                "FIRST",
                "AFTER",
                "ON",
                "INVISIBLE",
                "CHARACTER SET",
                "CHARSET",
                "COLLATE",
                "GENERATED",
                "AS",
            ];
            if !self.keeps_rows(table, &column, part.until(&ends)) {
                self.block(Some(table), Work::Rewrite, false, Some(ONLINE_TOOLS));
            }
        } else if part.take("ADD") {
            if part.take("CONSTRAINT") && !part.is_at(part.at, "FOREIGN KEY") && !part.is_at(part.at, "CHECK") {
                part.name();
            }
            if part.is_at(part.at, "FULLTEXT") || part.is_at(part.at, "SPATIAL") {
                self.block(Some(table), Work::Index, false, None);
            } else if part.is_at(part.at, "FOREIGN KEY") {
                let instead = "With SET foreign_key_checks = 0 before it, MySQL adds the key without a check.";
                self.block(Some(table), Work::Check, false, Some(instead));
            } else if part.is_at(part.at, "CHECK") {
                self.block(Some(table), Work::Check, false, Some(ONLINE_TOOLS));
            } else if ["STORED", "PERSISTENT", "AUTO_INCREMENT"].iter().any(|word| part.has(word)) {
                self.block(Some(table), Work::Rewrite, false, Some(ONLINE_TOOLS));
            }
        } else if part.is_at(part.at, "CONVERT TO")
            || part.is_at(part.at, "PARTITION BY")
            || part.is_at(part.at, "REMOVE PARTITIONING")
            || part.is_at(part.at, "ENGINE") && !part.has("InnoDB")
        {
            self.block(Some(table), Work::Rewrite, false, Some(ONLINE_TOOLS));
        }
    }

    /// One verb counts for all that comes after it: `ADD a int, b int`.
    fn alter_in_mssql(&mut self, table: &TableName, mut words: Words) {
        let is_unchecked = words.take("WITH NOCHECK");
        words.take("WITH CHECK");
        if words.take("REBUILD") {
            self.block(Some(table), Work::Rewrite, true, Some(ONLINE_INDEX));
        } else if words.take("ALTER COLUMN") {
            let Some(column) = words.name() else { return };
            let new = words.until(&["COLLATE", "NOT", "NULL", "WITH", "SPARSE"]);
            if words.has("COLLATE") || !self.keeps_rows(table, &column, new) {
                self.block(Some(table), Work::Rewrite, true, Some(NEW_COLUMN));
            } else if words.has("NOT NULL") && !self.is_not_null(table, &column) {
                self.block(Some(table), Work::Check, true, None);
            }
        } else if words.take("DROP") {
            // Without this word, the names are those of constraints.
            let mut drops_columns = false;
            for mut part in words.parts() {
                if part.take("CONSTRAINT") {
                    drops_columns = false;
                } else if part.take("COLUMN") {
                    drops_columns = true;
                }
                part.take("IF EXISTS");
                if drops_columns && let Some(column) = part.name() {
                    self.add(Some(table), Kind::Column(column));
                }
            }
        } else if words.take("ADD") {
            for mut part in words.parts() {
                if part.take("CONSTRAINT") {
                    part.name();
                }
                let is = |word: &&str| part.is_at(part.at, word);
                if ["FOREIGN KEY", "CHECK"].iter().any(is) {
                    if !is_unchecked {
                        let instead = "WITH NOCHECK skips the rows that are there. Queries then cannot rely on it.";
                        self.block(Some(table), Work::Check, true, Some(instead));
                    }
                } else if ["PRIMARY KEY", "UNIQUE"].iter().any(is) {
                    self.block(Some(table), Work::Index, true, Some(ONLINE_INDEX));
                } else if part.has("PERSISTED")
                    || part.has("IDENTITY")
                    || part.has("NEWID (") && (part.has("NOT NULL") || part.has("WITH VALUES"))
                {
                    self.block(Some(table), Work::Rewrite, true, None);
                }
            }
        }
    }

    /// Adds the tables with a foreign key to one of these, and those with one to them.
    fn add_referring(&self, tables: &mut Vec<TableName>) {
        let Some(catalog) = self.catalog else { return };
        let place = |table: &TableName| {
            let [.., schema, name] = &table.0[..] else { return catalog.table(None, table.0.last()?) };
            catalog.table(Some(schema), name)
        };
        let is_same = |(schema, table): &(&Schema, &Table), other: (&Schema, &Table)| {
            schema.name == other.0.name && table.name == other.1.name
        };
        let mut found: Vec<(&Schema, &Table)> = tables.iter().filter_map(place).collect();
        let mut next = 0;
        while let Some((schema, table)) = found.get(next).copied() {
            next += 1;
            for other in
                catalog.schemas.iter().flat_map(|schema| schema.tables.iter().map(move |table| (schema, table)))
            {
                let refers = |key: &ForeignKey| key.target_schema == schema.name && key.target_table == table.name;
                if other.1.foreign_keys.iter().any(refers) && !found.iter().any(|known| is_same(known, other)) {
                    found.push(other);
                    let (schema, name) = (other.0.name.clone(), other.1.name.clone());
                    let is_default = catalog.default_schema.as_ref() == Some(&schema);
                    tables.push(TableName(if is_default { vec![name] } else { vec![schema, name] }));
                }
            }
        }
    }

    fn column(&self, table: &TableName, column: &str) -> Option<&crate::ColumnInfo> {
        let (schema, name) = match &table.0[..] {
            [name] => (None, name),
            [.., schema, name] => (Some(schema.as_str()), name),
            [] => return None,
        };
        let (_, table) = self.catalog?.table(schema, name)?;
        table.columns.iter().find(|info| info.name.eq_ignore_ascii_case(column))
    }

    fn keeps_rows(&self, table: &TableName, column: &str, new: &str) -> bool {
        self.column(table, column).is_some_and(|info| keeps_rows(self.engine, &info.type_name, new))
    }

    fn is_not_null(&self, table: &TableName, column: &str) -> bool {
        self.column(table, column).is_some_and(|info| info.not_null)
    }
}

const NEW_COLUMN: &str = "Add a new column, fill it in parts, and then give it the name of the old one.";
const ONLINE_INDEX: &str = "WITH (ONLINE = ON) lets others go on, in the Enterprise edition and in Azure.";
const ONLINE_TOOLS: &str = "Tools such as gh-ost and pt-online-schema-change do this while others write.";

/// Whether PostgreSQL has to write a value of its own into each row for this new column. It keeps any other
/// default only once.
fn fills_each_row(part: &Words) -> bool {
    const SERIAL: [&str; 6] = ["SERIAL", "BIGSERIAL", "SMALLSERIAL", "SERIAL4", "SERIAL8", "SERIAL2"];
    const CHANGING: [&str; 10] = [
        "random",
        "gen_random_uuid",
        "uuid_generate_v1",
        "uuid_generate_v4",
        "uuidv4",
        "uuidv7",
        "clock_timestamp",
        "timeofday",
        "nextval",
        "gen_random_bytes",
    ];
    SERIAL.iter().chain(&["STORED", "AS IDENTITY"]).any(|word| part.has(word))
        || part.has("DEFAULT") && CHANGING.iter().any(|name| part.has(&format!("{name} (")))
}
