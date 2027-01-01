//! Changes of a SQLite table that SQLite has no statement for.
//!
//! The way around this is a new table that gets the rows and the name of the old one:
//! <https://www.sqlite.org/lang_altertable.html#otheralter>. The catalog knows neither checks and
//! collations nor what a foreign key does on a delete, so the new table is made from the text of
//! the old one, and only what changes is written anew.

use std::ops::Range;

use ripgrip_sql::{Dialect, Token, TokenKind, unquote};

use crate::{
    Check, ColumnInfo, Engine, ForeignKey, Index, Table, Value,
    change::{self, Item, path},
    complete::identifier,
    design::{Design, DesignedColumn, check_sql, definition, foreign_key, is_constraint},
    edit::literal,
    structure::{Object, PartKind, read_check, same_sql, words},
};

pub(crate) mod duckdb;

const ENGINE: Engine = Engine::Sqlite;
const DIALECT: Dialect = Dialect::Sqlite;

/// Otherwise `DROP TABLE` first deletes the rows, and with them those of other tables that refer
/// to them. SQLite ignores this inside of a transaction.
pub(crate) const KEYS_OFF: &str = "PRAGMA foreign_keys = OFF";
pub(crate) const KEYS_ON: &str = "PRAGMA foreign_keys = ON";
/// Otherwise the new table cannot take the name of the old one while a view reads it.
const LEGACY_ON: &str = "PRAGMA legacy_alter_table = ON";
pub(crate) const LEGACY_OFF: &str = "PRAGMA legacy_alter_table = OFF";

/// The statements that put a new table in the place of the old one, without its indexes and triggers.
/// `copied` are the columns that get the values of the old ones with the same name.
pub(crate) fn replace_table(
    schema: &str,
    table: &str,
    create: &str,
    before: &[ColumnInfo],
    copied: &[&str],
) -> Vec<String> {
    let new_name = format!("ripgrip_new_{table}");
    let (old, new) = (path(ENGINE, schema, table), path(ENGINE, schema, &new_name));
    let names = |names: &mut dyn Iterator<Item = &str>| {
        names.map(|name| identifier(ENGINE, name)).collect::<Vec<_>>().join(", ")
    };
    let (all, copied) = (names(&mut before.iter().map(|info| info.name.as_str())), names(&mut copied.iter().copied()));
    let mut statements = vec![
        with_name(create, 2, &new),
        // `*` makes this fail if somebody else has added a column by now. Its values would be lost.
        format!(
            "WITH old_rows ({all}) AS (SELECT * FROM {old})\nINSERT INTO {new} ({copied})\nSELECT {copied} FROM old_rows"
        ),
    ];
    if words(create, DIALECT).iter().any(|token| create[token.range()].eq_ignore_ascii_case("autoincrement")) {
        let numbers = path(ENGINE, schema, "sqlite_sequence");
        let [old, new] = [table, &new_name].map(|name| literal(ENGINE, &Value::Text(name.to_owned())));
        // The numbers of deleted rows must not come back.
        statements.push(format!("DELETE FROM {numbers} WHERE name = {new}"));
        statements
            .push(format!("INSERT INTO {numbers} (name, seq) SELECT {new}, seq FROM {numbers} WHERE name = {old}"));
    }
    statements.push(format!("DROP TABLE {old}"));
    statements.push(LEGACY_ON.into());
    statements.push(format!("ALTER TABLE {new} RENAME TO {}", identifier(ENGINE, table)));
    statements.push(LEGACY_OFF.into());
    statements
}

pub(crate) fn is_virtual(create: &str) -> bool {
    words(create, DIALECT).get(1).is_some_and(|token| create[token.range()].eq_ignore_ascii_case("virtual"))
}

/// The statement with another name for what it creates. SQLite keeps none of the words that can come
/// before the name, so its place is known.
fn with_name(create: &str, word: usize, name: &str) -> String {
    match words(create, DIALECT).get(word) {
        Some(token) => format!("{}{name}{}", &create[..token.start], &create[token.end..]),
        None => create.to_owned(),
    }
}

/// An expression has to be in parentheses, but the catalog does not show them.
pub(crate) fn default_value(sql: &str) -> String {
    let tokens = words(sql, DIALECT);
    let text = |index: usize| tokens.get(index).map_or("", |token| &sql[token.range()]);
    let is_group = text(0) == "(" && group_end(sql, &tokens, 0) == tokens.len();
    let is_signed = tokens.len() == 2 && matches!(text(0), "+" | "-") && tokens[1].kind == TokenKind::Number;
    if tokens.len() < 2 || is_group || is_signed { sql.to_owned() } else { format!("({sql})") }
}

/// Whether `ALTER TABLE … ADD COLUMN` takes the column.
pub(crate) fn can_be_added(info: &ColumnInfo) -> bool {
    match &info.default {
        None => !info.not_null,
        Some(sql) => {
            let value = default_value(sql);
            !value.starts_with('(')
                && !value.to_uppercase().starts_with("CURRENT_")
                && !value.eq_ignore_ascii_case("null")
        }
    }
}

impl Design {
    /// Whether the database can only get there with a new table.
    pub fn needs_rebuild(&self, engine: Engine, old: &Table) -> bool {
        match engine {
            Engine::Sqlite => self.sqlite_needs_table(old),
            Engine::DuckDb => self.duckdb_needs_table(old),
            _ => false,
        }
    }

    /// The statements that turn `old` into this with a new table, or what is in the way. `stored` is
    /// what the database keeps about the old one.
    pub fn rebuild(&self, engine: Engine, old: &Table, stored: &Object) -> Result<Vec<String>, String> {
        match engine {
            Engine::DuckDb => self.duckdb_rebuild(old, stored),
            _ => self.sqlite_rebuild(old, stored),
        }
    }

    fn sqlite_needs_table(&self, old: &Table) -> bool {
        let before = Self::of(&self.schema, old);
        let is_key = |column: &DesignedColumn| column.info.primary_key;
        let key = |design: &Self| -> Vec<Option<String>> {
            design.columns.iter().filter(|column| is_key(column)).map(|column| column.origin.clone()).collect()
        };
        let rules = |info: &ColumnInfo| (info.type_name.clone(), info.not_null, info.default.clone());
        let is_kept = |index: &Index| !index.constraint || self.indexes.contains(index);
        let is_dropped = |name: &String| !self.columns.iter().any(|column| column.origin.as_ref() == Some(name));
        key(self) != key(&before)
            || self.foreign_keys != before.foreign_keys
            || self.checks != before.checks
            || self.indexes.iter().any(|index| is_constraint(ENGINE, index) && !before.indexes.contains(index))
            || !before
                .indexes
                .iter()
                .all(|index| is_kept(index) && !(index.constraint && index.columns.iter().any(is_dropped)))
            || before.foreign_keys.iter().any(|key| key.columns.iter().any(is_dropped))
            || self.columns.iter().any(|column| match &column.origin {
                None => !can_be_added(&column.info),
                Some(origin) => {
                    old.columns.iter().any(|info| info.name == *origin && rules(info) != rules(&column.info))
                }
            })
    }

    /// The new table still has the old names and columns. Renaming and dropping them is then left to
    /// SQLite, as this also changes the views and triggers that use them.
    fn sqlite_rebuild(&self, old: &Table, stored: &Object) -> Result<Vec<String>, String> {
        self.check(ENGINE)?;
        let before = Self::of(&self.schema, old);
        let origin = |name: &str| self.columns.iter().find(|column| column.origin.as_deref() == Some(name));
        let is_dropped = |name: &String| origin(name).is_none();

        let mut middle = Table { indexes: Vec::new(), ..old.clone() };
        for info in &mut middle.columns {
            let Some(DesignedColumn { info: wanted, .. }) = origin(&info.name) else {
                info.primary_key = false;
                continue;
            };
            let changed = (&info.type_name, info.not_null, &info.default)
                != (&wanted.type_name, wanted.not_null, &wanted.default);
            if info.generated && (changed || info.primary_key != wanted.primary_key) {
                return Err(format!("{} is computed, so only its name can change here", info.name));
            }
            *info = ColumnInfo { name: info.name.clone(), ..wanted.clone() };
        }
        middle.columns.extend(self.columns.iter().filter(|column| column.origin.is_none()).map(|new| new.info.clone()));

        // The user names the columns of a new key as they will be called.
        let old_name = |name: &String| {
            let renamed = self.columns.iter().find(|column| column.info.name.eq_ignore_ascii_case(name));
            renamed.and_then(|column| column.origin.clone()).unwrap_or_else(|| name.clone())
        };
        let is_old = |key: &&ForeignKey| before.foreign_keys.contains(key);
        let kept = self.foreign_keys.iter().filter(is_old).filter(|key| !key.columns.iter().any(is_dropped));
        let added = self.foreign_keys.iter().filter(|key| !is_old(key)).map(|key| {
            let to_itself = key.target_table.eq_ignore_ascii_case(&old.name);
            let targets = key.target_columns.iter().map(|name| if to_itself { old_name(name) } else { name.clone() });
            ForeignKey {
                columns: key.columns.iter().map(old_name).collect(),
                target_columns: targets.collect(),
                ..key.clone()
            }
        });
        let added: Vec<ForeignKey> = added.collect();
        middle.foreign_keys = kept.chain(&added).cloned().collect();

        let is_gone =
            |index: &&Index| !self.indexes.contains(index) || index.constraint && index.columns.iter().any(is_dropped);
        let gone: Vec<&Index> = before.indexes.iter().filter(is_gone).collect();

        let mut create = Create::read(&stored.sql)
            .ok_or_else(|| format!("{} is a virtual table, which can only be made again", old.name))?;
        create.change_columns(&old.columns, &middle.columns);
        create.change_key(&old.columns, &middle.columns);
        for key in before.foreign_keys.iter().filter(|key| !middle.foreign_keys.contains(key)) {
            create.drop_foreign_key(key);
        }
        for index in gone.iter().filter(|index| index.constraint) {
            create.drop_unique(&index.columns);
        }
        for check in before.checks.iter().filter(|check| !self.checks.contains(check)) {
            create.drop_check(check);
        }
        for index in self.indexes.iter().filter(|index| is_constraint(ENGINE, index) && !before.indexes.contains(index))
        {
            let columns = index.columns.iter().map(|name| match self.columns.iter().any(|c| c.info.name == *name) {
                true => identifier(ENGINE, &old_name(name)),
                false => name.clone(),
            });
            let columns = columns.collect();
            create.clauses.push(Clause::new(self.unique(ENGINE, &Index { columns, ..index.clone() })));
        }
        for check in self.checks.iter().filter(|check| !before.checks.contains(check)) {
            let condition = self.with_old_names(&check.condition);
            create.clauses.push(Clause::new(check_sql(ENGINE, &Check { condition, ..check.clone() })));
        }
        create.clauses.extend(added.iter().map(|key| Clause::new(foreign_key(ENGINE, &self.schema, key))));
        let create = create.write();
        check(&create, &middle)?;

        let copied: Vec<&str> =
            old.columns.iter().filter(|info| !info.generated).map(|info| info.name.as_str()).collect();
        let mut statements = vec![KEYS_OFF.to_owned()];
        statements.extend(replace_table(&self.schema, &old.name, &create, &old.columns, &copied));
        let is_removed = |name: &str| gone.iter().any(|index| index.name == name);
        for part in stored.parts(PartKind::Index).filter(|part| !is_removed(&part.name)) {
            statements.push(self.in_schema(&part.sql));
        }
        statements.extend(stored.parts(PartKind::Trigger).map(|part| self.in_schema(&part.sql)));

        let named = |column: &DesignedColumn| DesignedColumn {
            origin: column.origin.clone().or_else(|| Some(column.info.name.clone())),
            info: column.info.clone(),
        };
        let rest = Self { columns: self.columns.iter().map(named).collect(), ..self.clone() };
        statements.extend(rest.alter_columns(ENGINE, &middle, &path(ENGINE, &self.schema, &old.name))?);
        let is_new = |index: &&Index| !is_constraint(ENGINE, index) && !before.indexes.contains(index);
        for index in self.indexes.iter().filter(is_new) {
            statements.push(self.create_index(ENGINE, &old.name, index));
        }
        if self.name != old.name {
            statements.extend(change::rename(ENGINE, &Item::Object(self.object(old)), &self.name));
        }
        statements.push(KEYS_ON.into());
        Ok(statements)
    }

    /// The condition as it reads before the columns get their new names.
    fn with_old_names(&self, condition: &str) -> String {
        let mut sql = condition.to_owned();
        for token in words(condition, DIALECT).into_iter().rev() {
            if !matches!(token.kind, TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::Keyword) {
                continue;
            }
            let name = unquote(&condition[token.range()]);
            let column = self.columns.iter().find(|column| column.info.name.eq_ignore_ascii_case(&name));
            let origin =
                column.and_then(|column| column.origin.as_ref()).filter(|origin| !origin.eq_ignore_ascii_case(&name));
            if let Some(origin) = origin {
                sql.replace_range(token.range(), &identifier(ENGINE, origin));
            }
        }
        sql
    }

    /// SQLite keeps the statements of indexes and triggers without the schema.
    fn in_schema(&self, create: &str) -> String {
        if self.schema == "main" {
            return create.to_owned();
        }
        let tokens = words(create, DIALECT);
        let is_kind = |token: &Token| matches!(create[token.range()].to_uppercase().as_str(), "INDEX" | "TRIGGER");
        let word = tokens.iter().position(is_kind).map_or(0, |word| word + 1);
        let name = tokens.get(word).map(|token| unquote(&create[token.range()])).unwrap_or_default();
        with_name(create, word, &path(ENGINE, &self.schema, &name))
    }
}

/// Lets SQLite read the new table. The text can hold a mistake of the user, and what is written here
/// must not be understood in another way than it is meant.
fn check(create: &str, wanted: &Table) -> Result<(), String> {
    let error = |error: rusqlite::Error| match error {
        rusqlite::Error::SqliteFailure(_, Some(message)) | rusqlite::Error::SqlInputError { msg: message, .. } => {
            message
        }
        error => error.to_string(),
    };
    let trial = rusqlite::Connection::open_in_memory().map_err(error)?;
    trial.execute_batch(&with_name(create, 2, "trial")).map_err(error)?;
    type Row = (String, String, bool, Option<String>);
    let columns = "SELECT name, type, pk > 0, dflt_value FROM pragma_table_xinfo('trial')";
    let mut statement = trial.prepare(columns).map_err(error)?;
    let read = |row: &rusqlite::Row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?));
    let columns: Vec<Row> = statement.query_map([], read).and_then(Iterator::collect).map_err(error)?;
    let keys = "SELECT count(DISTINCT id) FROM pragma_foreign_key_list('trial')";
    let keys: i64 = trial.query_row(keys, [], |row| row.get(0)).map_err(error)?;

    let same = |a: &str, b: &str| same_sql(&default_value(a), &default_value(b), DIALECT);
    let is_meant = |((name, type_name, is_key, default), info): (&Row, &ColumnInfo)| {
        let same_default = match (default, &info.default) {
            (Some(a), Some(b)) => same(a, b),
            (a, b) => a == b,
        };
        *name == info.name
            && same_sql(type_name, &info.type_name, DIALECT)
            && *is_key == info.primary_key
            && same_default
    };
    let all = columns.len() == wanted.columns.len() && columns.iter().zip(&wanted.columns).all(is_meant);
    if all && keys == wanted.foreign_keys.len() as i64 {
        return Ok(());
    }
    Err(format!("The definition of {} cannot be changed here", wanted.name))
}

// ----------------------------------------------------------------------------
// The text of CREATE TABLE
// ----------------------------------------------------------------------------

struct Create<'a> {
    /// Up to the parenthesis.
    head: &'a str,
    columns: Vec<Clause>,
    clauses: Vec<Clause>,
    tail: &'a str,
}

/// A column or a constraint, with the lines and comments around it.
struct Clause {
    before: String,
    sql: String,
    after: String,
}

impl Clause {
    fn new(sql: String) -> Self {
        Self { before: "\n    ".into(), sql, after: String::new() }
    }

    fn word(&self, index: usize) -> String {
        words(&self.sql, DIALECT).get(index).map_or(String::new(), |token| self.sql[token.range()].to_uppercase())
    }

    /// Where its own words start, behind `CONSTRAINT name`.
    fn start(&self) -> usize {
        if self.word(0) == "CONSTRAINT" { 2 } else { 0 }
    }

    /// The names in the parentheses that open at a word.
    fn names(&self, open: usize) -> Vec<String> {
        let tokens = words(&self.sql, DIALECT);
        let text = |index: usize| &self.sql[tokens[index].range()];
        let end = group_end(&self.sql, &tokens, open).min(tokens.len());
        let is_first = |index: &usize| matches!(text(index - 1), "(" | ",");
        (open + 1..end.saturating_sub(1)).filter(is_first).map(|index| unquote(text(index))).collect()
    }
}

/// The word behind the group that opens here.
fn group_end(sql: &str, tokens: &[Token], open: usize) -> usize {
    let mut depth = 0;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        match &sql[token.range()] {
            "(" => depth += 1,
            ")" => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return index + 1;
        }
    }
    tokens.len()
}

fn same_names(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.eq_ignore_ascii_case(b))
}

impl<'a> Create<'a> {
    fn read(sql: &'a str) -> Option<Self> {
        let tokens = words(sql, DIALECT);
        let text = |index: usize| &sql[tokens[index].range()];
        let open = (0..tokens.len()).find(|index| text(*index) == "(")?;
        if is_virtual(sql) {
            return None;
        }
        let close = group_end(sql, &tokens, open) - 1;
        let mut create = Self {
            head: &sql[..tokens[open].end],
            columns: Vec::new(),
            clauses: Vec::new(),
            tail: &sql[tokens[close].start..],
        };
        let (mut start, mut index) = (open + 1, open + 1);
        while index <= close {
            if index == close || text(index) == "," {
                let last = tokens.get(index.checked_sub(1)?).filter(|_| index > start)?;
                let clause = Clause {
                    before: sql[tokens[start - 1].end..tokens[start].start].to_owned(),
                    sql: sql[tokens[start].start..last.end].to_owned(),
                    after: sql[last.end..tokens[index].start].to_owned(),
                };
                match clause.word(0).as_str() {
                    "CONSTRAINT" | "PRIMARY" | "UNIQUE" | "CHECK" | "FOREIGN" => create.clauses.push(clause),
                    _ => create.columns.push(clause),
                }
                start = index + 1;
            }
            index = if text(index) == "(" { group_end(sql, &tokens, index) } else { index + 1 };
        }
        Some(create)
    }

    fn write(&self) -> String {
        let clauses = self.columns.iter().chain(&self.clauses);
        let clauses: Vec<String> = clauses.map(|c| format!("{}{}{}", c.before, c.sql, c.after)).collect();
        format!("{}{}{}", self.head, clauses.join(","), self.tail)
    }

    fn change_columns(&mut self, old: &[ColumnInfo], wanted: &[ColumnInfo]) {
        for ((before, info), clause) in old.iter().zip(wanted).zip(&mut self.columns) {
            let mut column = ColumnText::read(&clause.sql);
            if before.type_name != info.type_name {
                column.set_type(&info.type_name);
            }
            if before.not_null != info.not_null {
                column.set(Rule::NotNull, info.not_null.then(|| "NOT NULL".to_owned()));
            }
            if before.default != info.default {
                column.set(Rule::Default, info.default.as_ref().map(|sql| format!("DEFAULT {}", default_value(sql))));
            }
            clause.sql = column.sql;
        }
        let new = wanted.iter().skip(old.len());
        self.columns.extend(new.map(|info| Clause::new(definition(ENGINE, info))));
    }

    fn change_key(&mut self, old: &[ColumnInfo], wanted: &[ColumnInfo]) {
        let key = |columns: &[ColumnInfo]| -> Vec<String> {
            columns.iter().filter(|info| info.primary_key).map(|info| info.name.clone()).collect()
        };
        let (before, key) = (key(old), key(wanted));
        if before == key {
            return;
        }
        self.clauses.retain(|clause| clause.word(clause.start()) != "PRIMARY");
        for (info, clause) in wanted.iter().zip(&mut self.columns) {
            let is_key = info.primary_key && key.len() == 1;
            let mut column = ColumnText::read(&clause.sql);
            column.set(Rule::Key, is_key.then(|| "PRIMARY KEY".to_owned()));
            clause.sql = column.sql;
        }
        if key.len() > 1 {
            let names: Vec<String> = key.iter().map(|name| identifier(ENGINE, name)).collect();
            self.clauses.insert(0, Clause::new(format!("PRIMARY KEY ({})", names.join(", "))));
        }
    }

    fn column(&mut self, name: &str) -> Option<&mut Clause> {
        self.columns.iter_mut().find(|clause| ColumnText::read(&clause.sql).name.eq_ignore_ascii_case(name))
    }

    fn drop_foreign_key(&mut self, key: &ForeignKey) {
        let is_key = |clause: &Clause| {
            let start = clause.start();
            // FOREIGN KEY (…) REFERENCES table
            let target = start + 2 + 2 * key.columns.len() + 2;
            clause.word(start) == "FOREIGN"
                && same_names(&clause.names(start + 2), &key.columns)
                && unquote(&clause.word(target)).eq_ignore_ascii_case(&key.target_table)
        };
        if let Some(index) = self.clauses.iter().position(is_key) {
            self.clauses.remove(index);
        } else if let [name] = key.columns.as_slice()
            && let Some(clause) = self.column(name)
        {
            let mut column = ColumnText::read(&clause.sql);
            column.set(Rule::References, None);
            clause.sql = column.sql;
        }
    }

    fn drop_check(&mut self, check: &Check) {
        let is_it = |sql: &str| read_check(ENGINE, sql).as_ref() == Some(check);
        if let Some(index) = self.clauses.iter().position(|clause| is_it(&clause.sql)) {
            self.clauses.remove(index);
            return;
        }
        for clause in &mut self.columns {
            let column = ColumnText::read(&clause.sql);
            let is_rule =
                |(rule, place): &&(Rule, Range<usize>)| *rule == Rule::Check && is_it(&column.sql[place.clone()]);
            if let Some((_, place)) = column.rules.iter().find(is_rule) {
                let start = column.sql[..place.start].trim_end().len();
                clause.sql.replace_range(start..place.end, "");
                return;
            }
        }
    }

    fn drop_unique(&mut self, columns: &[String]) {
        let is_unique = |clause: &Clause| {
            let start = clause.start();
            clause.word(start) == "UNIQUE" && same_names(&clause.names(start + 1), columns)
        };
        if let Some(index) = self.clauses.iter().position(is_unique) {
            self.clauses.remove(index);
        } else if let [name] = columns
            && let Some(clause) = self.column(name)
        {
            let mut column = ColumnText::read(&clause.sql);
            column.set(Rule::Unique, None);
            clause.sql = column.sql;
        }
    }
}

/// The conditions that a column has in its own definition.
pub(crate) fn column_checks(sql: &str) -> Vec<String> {
    let column = ColumnText::read(sql);
    let checks = column.rules.iter().filter(|(rule, _)| *rule == Rule::Check);
    checks.map(|(_, place)| sql[place.clone()].to_owned()).collect()
}

/// `REFERENCES …` in the definition of a column.
pub(crate) fn column_reference(sql: &str) -> Option<String> {
    let column = ColumnText::read(sql);
    let (_, place) = column.rules.iter().find(|(rule, _)| *rule == Rule::References)?;
    Some(sql[place.clone()].to_owned())
}

/// What can follow the type of a column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rule {
    Key,
    NotNull,
    Unique,
    Default,
    References,
    Check,
    /// Those that never change here.
    Other,
}

struct ColumnText {
    sql: String,
    name: String,
    /// Behind the name if there is no type.
    type_name: Range<usize>,
    rules: Vec<(Rule, Range<usize>)>,
}

impl ColumnText {
    fn read(sql: &str) -> Self {
        let tokens = words(sql, DIALECT);
        let word = |index: usize| match tokens.get(index) {
            Some(token) if token.kind != TokenKind::QuotedIdent => sql[token.range()].to_uppercase(),
            _ => String::new(),
        };
        let starts_rule = |index: usize| {
            matches!(
                word(index).as_str(),
                "CONSTRAINT"
                    | "PRIMARY"
                    | "NOT"
                    | "NULL"
                    | "UNIQUE"
                    | "CHECK"
                    | "DEFAULT"
                    | "COLLATE"
                    | "REFERENCES"
                    | "GENERATED"
                    | "AS"
            )
        };
        let end = |index: usize| tokens.get(index.wrapping_sub(1)).map_or(sql.len(), |token| token.end);
        let mut index = 1;
        while index < tokens.len() && !starts_rule(index) {
            index = if word(index) == "(" { group_end(sql, &tokens, index) } else { index + 1 };
        }
        let type_name = if index > 1 { tokens[1].start..end(index) } else { end(1)..end(1) };

        let mut rules = Vec::new();
        while index < tokens.len() {
            let start = index;
            if word(index) == "CONSTRAINT" {
                index += 2;
            }
            let group = |index: usize| if word(index) == "(" { group_end(sql, &tokens, index) } else { index };
            let conflict = |index: usize| if word(index) == "ON" { index + 3 } else { index };
            let rule = match word(index).as_str() {
                "PRIMARY" => {
                    index += 2;
                    index += usize::from(matches!(word(index).as_str(), "ASC" | "DESC"));
                    index = conflict(index);
                    index += usize::from(word(index) == "AUTOINCREMENT");
                    Rule::Key
                }
                "NOT" => {
                    index = conflict(index + 2);
                    Rule::NotNull
                }
                "UNIQUE" => {
                    index = conflict(index + 1);
                    Rule::Unique
                }
                "DEFAULT" => {
                    index += 1;
                    index = match word(index).as_str() {
                        "(" => group(index),
                        "+" | "-" => index + 2,
                        _ => index + 1,
                    };
                    Rule::Default
                }
                "REFERENCES" => {
                    index = group(index + 2);
                    loop {
                        index = match (word(index).as_str(), word(index + 1).as_str(), word(index + 2).as_str()) {
                            ("ON", _, "SET" | "NO") => index + 4,
                            ("ON", ..) => index + 3,
                            ("MATCH", ..) => index + 2,
                            ("NOT", "DEFERRABLE", "INITIALLY") => index + 4,
                            ("NOT", "DEFERRABLE", _) => index + 2,
                            ("DEFERRABLE", "INITIALLY", _) => index + 3,
                            ("DEFERRABLE", ..) => index + 1,
                            _ => break,
                        };
                    }
                    Rule::References
                }
                "NULL" => {
                    index = conflict(index + 1);
                    Rule::Other
                }
                "CHECK" => {
                    index = group(index + 1);
                    Rule::Check
                }
                // `COLLATE name` and `GENERATED ALWAYS AS (…) STORED`.
                _ => {
                    index += 1;
                    while index < tokens.len() && !starts_rule(index) || word(index) == "AS" {
                        index = if word(index) == "(" { group_end(sql, &tokens, index) } else { index + 1 };
                    }
                    Rule::Other
                }
            };
            index = index.clamp(start + 1, tokens.len());
            rules.push((rule, tokens[start].start..end(index)));
        }
        let name = tokens.first().map(|token| unquote(&sql[token.range()])).unwrap_or_default();
        Self { sql: sql.to_owned(), name, type_name, rules }
    }

    fn set_type(&mut self, type_name: &str) {
        let place = self.type_name.clone();
        let space = if place.is_empty() && !type_name.is_empty() { " " } else { "" };
        self.sql.replace_range(place, &format!("{space}{type_name}"));
        *self = Self::read(&self.sql);
    }

    /// Puts another rule in the place of the old one, or takes it away.
    fn set(&mut self, rule: Rule, text: Option<String>) {
        let place = self.rules.iter().rev().find(|(found, _)| *found == rule).map(|(_, place)| place.clone());
        match (place, text) {
            (Some(place), Some(text)) => self.sql.replace_range(place, &text),
            (Some(place), None) => {
                let start = self.sql[..place.start].trim_end().len();
                self.sql.replace_range(start..place.end, "");
            }
            (None, Some(text)) => self.sql += &format!(" {text}"),
            (None, None) => {}
        }
        *self = Self::read(&self.sql);
    }
}
