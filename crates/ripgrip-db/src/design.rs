//! A table as somebody wants it to be, and the SQL that gets it there.

use std::mem;

use ripgrip_sql::{Token, TokenKind, tokenize, unquote};

use crate::{
    Check, ColumnInfo, DbObject, Deferral, Engine, ForeignKey, Index, IndexDetails, KeyRules, ObjectKind, OnChange,
    Table, TableKind, Value,
    change::{self, Item, PartKind, mssql_comment, path},
    clickhouse,
    complete::identifier,
    copy::Family,
    edit::{literal, quote},
    oracle,
    rebuild::default_value,
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Design {
    pub schema: String,
    pub name: String,
    pub comment: String,
    pub columns: Vec<DesignedColumn>,
    /// The name of the primary key, for engines where it has one.
    pub key_name: String,
    /// The columns of the key as they follow each other in the database, which can be another order than in the table.
    pub key_order: Vec<String>,
    /// Those of the primary key are left out, as its columns say enough. The columns
    /// can also be expressions.
    pub indexes: Vec<Index>,
    pub foreign_keys: Vec<ForeignKey>,
    pub checks: Vec<Check>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DesignedColumn {
    /// The name in the database until now. New columns have none.
    pub origin: Option<String>,
    pub info: ColumnInfo,
}

/// The type of a number that the database hands out.
pub fn key_type(engine: Engine) -> &'static str {
    match engine {
        Engine::Postgres | Engine::Cockroach | Engine::Redshift => "integer",
        Engine::Mysql | Engine::SqlServer => "int",
        Engine::ClickHouse => "UInt64",
        Engine::Oracle => "NUMBER",
        Engine::Sqlite | Engine::DuckDb | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => "INTEGER",
    }
}

pub(crate) fn primary_key(columns: &[ColumnInfo]) -> Vec<&str> {
    columns.iter().filter(|column| column.primary_key).map(|column| column.name.as_str()).collect()
}

/// The index behind the primary key, which has the name of the constraint.
pub(crate) fn primary_index(table: &Table) -> Option<&Index> {
    let mut key = primary_key(&table.columns);
    key.sort_unstable();
    table.indexes.iter().filter(|index| index.constraint).find(|index| {
        let mut columns: Vec<&str> = index.columns.iter().map(String::as_str).collect();
        columns.sort_unstable();
        columns == key
    })
}

impl Design {
    /// The table as it is now.
    pub fn of(schema: &str, table: &Table) -> Self {
        let primary = primary_index(table);
        let columns = table.columns.iter().map(|info| {
            let mut info = info.clone();
            info.comment = info.comment.filter(|comment| !comment.is_empty());
            DesignedColumn { origin: Some(info.name.clone()), info }
        });
        Self {
            schema: schema.to_owned(),
            name: table.name.clone(),
            comment: table.comment.clone().unwrap_or_default(),
            columns: columns.collect(),
            key_name: primary.map(|index| index.name.clone()).unwrap_or_default(),
            key_order: primary.map(|index| index.columns.clone()).unwrap_or_default(),
            indexes: table.indexes.iter().filter(|index| Some(*index) != primary).cloned().collect(),
            foreign_keys: table.foreign_keys.clone(),
            checks: table.checks.clone(),
        }
    }

    pub(crate) fn check(&self, engine: Engine) -> Result<(), String> {
        if self.name.is_empty() {
            return Err("Name the table".into());
        }
        if self.columns.is_empty() {
            return Err("Add a column".into());
        }
        for (index, DesignedColumn { info, .. }) in self.columns.iter().enumerate() {
            if info.name.is_empty() {
                return Err(format!("Name column {}", index + 1));
            }
            // SQLite has columns without a type, which take any value.
            if info.type_name.is_empty() && engine != Engine::Sqlite {
                return Err(format!("Choose a type for {}", info.name));
            }
        }
        if self.indexes.iter().any(|index| index.columns.is_empty()) {
            return Err("Name the columns of the index".into());
        }
        if self.foreign_keys.iter().any(|key| key.columns.is_empty() || key.target_table.is_empty()) {
            return Err("Name the columns of the foreign key, and the table that it refers to".into());
        }
        if self.checks.iter().any(|check| check.condition.is_empty()) {
            return Err("Write the condition of the check".into());
        }
        Ok(())
    }

    fn infos(&self) -> Vec<ColumnInfo> {
        self.columns.iter().map(|column| column.info.clone()).collect()
    }

    /// The statements that create the table, or what is still missing.
    pub fn create(&self, engine: Engine) -> Result<Vec<String>, String> {
        self.check(engine)?;
        let infos = self.infos();
        let mut key = primary_key(&infos);
        key.sort_by_key(|name| self.key_order.iter().position(|other| other == name).unwrap_or(usize::MAX));
        let table = path(engine, &self.schema, &self.name);
        if engine == Engine::ClickHouse {
            let columns: Vec<String> = infos.iter().map(clickhouse::definition).collect();
            let mut sql =
                format!("CREATE TABLE {table} (\n    {}\n){}", columns.join(",\n    "), clickhouse::storage(&key));
            if !self.comment.is_empty() {
                sql += &format!("\nCOMMENT {}", text(engine, &self.comment));
            }
            return Ok(vec![sql]);
        }
        let has_name = !self.constraint_of_key(engine).is_empty();
        let mut lines: Vec<String> = infos
            .iter()
            .map(|info| {
                let only_key = key == [info.name.as_str()] && !has_name;
                definition(engine, info) + if only_key { " PRIMARY KEY" } else { "" }
            })
            .collect();
        if key.len() > 1 || has_name && !key.is_empty() {
            lines.push(self.primary_key(engine, &key));
        }
        let (unique, indexes): (Vec<_>, Vec<_>) = self.indexes.iter().partition(|index| is_constraint(engine, index));
        lines.extend(unique.iter().map(|index| self.unique(engine, index)));
        lines.extend(self.checks.iter().map(|check| check_sql(engine, check)));
        lines.extend(self.foreign_keys.iter().map(|key| foreign_key(engine, &self.schema, key)));
        let mut sql = format!("CREATE TABLE {table} (\n    {}\n)", lines.join(",\n    "));
        if engine == Engine::Mysql && !self.comment.is_empty() {
            sql += &format!(" COMMENT = {}", text(engine, &self.comment));
        }

        let mut statements = vec![sql];
        for index in indexes.iter().filter(|_| engine.has_indexes()) {
            statements.push(self.create_index(engine, &self.name, index));
            statements.extend(self.comment_on_index(engine, &self.name, index).filter(|_| has_comment(index)));
        }
        if has_comment_statements(engine) {
            let comments = infos.iter().filter_map(|info| Some((info, info.comment.as_deref()?)));
            let table_comment = Some(self.comment.as_str()).filter(|comment| !comment.is_empty());
            statements.extend(table_comment.map(|comment| comment_on_table(engine, &table, comment)));
            statements.extend(comments.map(|(info, comment)| comment_on_column(engine, &table, &info.name, comment)));
        }
        if engine == Engine::SqlServer {
            let comment = |column, text: &str| mssql_comment(&self.schema, ("TABLE", &self.name), column, "", text);
            statements.extend(comment(None, &self.comment));
            for info in &infos {
                statements.extend(comment(Some(&info.name), info.comment.as_deref().unwrap_or_default()));
            }
        }
        Ok(statements)
    }

    pub(crate) fn object(&self, old: &Table) -> DbObject {
        DbObject { schema: self.schema.clone(), name: old.name.clone(), kind: ObjectKind::Table(TableKind::Table) }
    }

    /// The statements that turn `old` into this, or what is in the way. For some changes of SQLite and DuckDB, see
    /// [`Self::needs_rebuild`].
    pub fn alter(&self, engine: Engine, old: &Table) -> Result<Vec<String>, String> {
        self.check(engine)?;
        let before = Self::of(&self.schema, old);
        if *self == before {
            return Err("Nothing has changed yet".into());
        }
        if self.needs_rebuild(engine, old) {
            return Err(format!("{} needs a new table for this", engine.label()));
        }
        let object = self.object(old);
        let table = path(engine, &self.schema, &old.name);
        let part = |name: &str, kind| Item::Part { table: object.clone(), name: name.to_owned(), kind };
        let drop = |name: &str, kind| {
            // The statement is shown before it runs, and there is no other one.
            let cascade = engine == Engine::Cockroach && kind == PartKind::Constraint;
            change::drop(engine, &part(name, kind), cascade)
                .ok_or_else(|| format!("{} cannot drop {name} from an existing table", engine.label()))
        };

        // What uses a column goes first, so that the column can go too. `last` comes after the columns.
        let (mut statements, mut last) = (Vec::new(), Vec::new());
        let rename = |old: &str, new: &str, kind| {
            let is_possible = !old.is_empty() && !new.is_empty();
            change::rename(engine, &part(old, kind), new).filter(|_| is_possible)
        };

        let (gone, mut new) = differences(&before.foreign_keys, &self.foreign_keys);
        for key in gone {
            let is_same = |new: &&ForeignKey| ForeignKey { name: key.name.clone(), ..(*new).clone() } == *key;
            let place = new.iter().position(is_same);
            match place.and_then(|place| Some((place, rename(&key.name, &new[place].name, PartKind::ForeignKey)?))) {
                Some((place, sql)) => {
                    last.push(sql);
                    new.remove(place);
                }
                None => statements.push(drop(&key.name, PartKind::ForeignKey)?),
            }
        }
        let new_keys = new;

        let (gone, mut new) = differences(&before.checks, &self.checks);
        for check in gone {
            let is_same = |new: &&Check| Check { name: check.name.clone(), ..(*new).clone() } == *check;
            let place = new.iter().position(is_same);
            match place.and_then(|place| Some((place, rename(&check.name, &new[place].name, PartKind::Constraint)?))) {
                Some((place, sql)) => {
                    last.push(sql);
                    new.remove(place);
                }
                None => {
                    statements.push(format!("ALTER TABLE {table} DROP CONSTRAINT {}", identifier(engine, &check.name)))
                }
            }
        }
        let new_checks = new;

        let is_kept = |name: &String| self.columns.iter().any(|column| column.origin.as_ref() == Some(name));
        let (gone, mut new) = differences(&before.indexes, &self.indexes);
        for index in gone {
            let kind = if index.constraint && engine != Engine::Mysql { PartKind::Constraint } else { PartKind::Index };
            // A large index takes a while to make, and a new name or comment does not need that.
            let apart = |new: &Index| Index {
                name: index.name.clone(),
                details: IndexDetails {
                    comment: match engine {
                        Engine::Mysql => new.details.comment.clone(),
                        _ => index.details.comment.clone(),
                    },
                    ..new.details.clone()
                },
                ..new.clone()
            };
            if let Some(place) = new.iter().position(|new| apart(new) == *index) {
                let name = self.index_name(&old.name, new[place]);
                let renamed = if name == index.name { Some(None) } else { rename(&index.name, &name, kind).map(Some) };
                if let Some(renamed) = renamed {
                    let new = new.remove(place);
                    last.extend(renamed);
                    let has_new_comment = new.details.comment != index.details.comment;
                    last.extend(self.comment_on_index(engine, &old.name, new).filter(|_| has_new_comment));
                    continue;
                }
            }
            // A foreign key in MySQL always needs an index, so both changes have to be one there.
            let same_name = new.iter().position(|new| engine == Engine::Mysql && new.name == index.name);
            if let Some(place) = same_name.filter(|_| old_columns(index, old).all(is_kept)) {
                let added = self.index_clause(engine, &old.name, new.remove(place));
                last.push(format!("ALTER TABLE {table} DROP INDEX {}, ADD {added}", identifier(engine, &index.name)));
                continue;
            }
            statements.push(drop(&index.name, kind)?);
        }
        statements.extend(self.alter_columns(engine, old, &table)?);
        if self.key_name != before.key_name
            && !primary_key(&self.infos()).is_empty()
            && !self.has_new_key(old)
            && !self.constraint_of_key(engine).is_empty()
        {
            statements.extend(rename(&before.key_name, &self.key_name, PartKind::Constraint));
        }
        statements.append(&mut last);

        for index in new {
            statements.push(match is_constraint(engine, index) {
                true => format!("ALTER TABLE {table} ADD {}", self.unique(engine, index)),
                false => self.create_index(engine, &old.name, index),
            });
            statements.extend(self.comment_on_index(engine, &old.name, index).filter(|_| has_comment(index)));
        }
        for check in new_checks {
            statements.push(format!("ALTER TABLE {table} ADD {}", check_sql(engine, check)));
        }
        for key in new_keys {
            statements.push(format!("ALTER TABLE {table} ADD {}", foreign_key(engine, &self.schema, key)));
        }
        if self.comment != before.comment {
            statements.extend(match engine {
                Engine::Postgres | Engine::Cockroach | Engine::Redshift | Engine::Oracle | Engine::DuckDb => {
                    Some(comment_on_table(engine, &table, &self.comment))
                }
                Engine::Mysql => Some(format!("ALTER TABLE {table} COMMENT = {}", text(engine, &self.comment))),
                Engine::ClickHouse => {
                    Some(format!("ALTER TABLE {table} MODIFY COMMENT {}", text(engine, &self.comment)))
                }
                Engine::SqlServer => {
                    mssql_comment(&self.schema, ("TABLE", &old.name), None, &before.comment, &self.comment)
                }
                Engine::Sqlite | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => None,
            });
        }
        // The last one, so that the others can use the old name.
        if self.name != old.name {
            statements.extend(change::rename(engine, &Item::Object(object), &self.name));
        }
        Ok(statements)
    }

    pub(crate) fn alter_columns(&self, engine: Engine, old: &Table, table: &str) -> Result<Vec<String>, String> {
        let find = |origin: &str| old.columns.iter().find(|column| column.name == origin);
        let infos = self.infos();
        let (mut renames, mut clauses, mut comments) = (Vec::new(), Vec::new(), Vec::new());
        // What waits for the new key in CockroachDB, where the change of a key is one step.
        let (mut old_name, mut dropped) = (None, Vec::new());
        // What comes before all others in Redshift.
        let mut resizes = Vec::new();

        let (old_key, key) = (primary_key(&old.columns), primary_key(&infos));
        let key_changed = self.has_new_key(old);
        if key_changed && engine == Engine::ClickHouse {
            return Err(
                "ClickHouse keeps the rows in the order of the key, so only a new table can have another one".into()
            );
        }
        if key_changed && !old_key.is_empty() {
            match (engine, primary_index(old)) {
                (Engine::Cockroach, Some(_)) if key.is_empty() => {
                    return Err("CockroachDB only gives up a primary key for another one".into());
                }
                (Engine::Cockroach, Some(index)) => old_name = Some(identifier(engine, &index.name)),
                (Engine::Postgres | Engine::Redshift | Engine::SqlServer | Engine::Oracle, Some(index)) => {
                    clauses.push(format!("DROP CONSTRAINT {}", identifier(engine, &index.name)));
                }
                _ => clauses.push("DROP PRIMARY KEY".into()),
            }
        }
        for column in &old.columns {
            if !self.columns.iter().any(|kept| kept.origin.as_ref() == Some(&column.name)) {
                let default = column.default_name.as_ref().filter(|_| engine == Engine::SqlServer);
                let default = default.map(|name| format!("CONSTRAINT {}, ", identifier(engine, name)));
                let default = default.unwrap_or_default();
                let clause = format!("DROP {default}COLUMN {}", identifier(engine, &column.name));
                if engine == Engine::Cockroach { &mut dropped } else { &mut clauses }.push(clause);
            }
        }
        for DesignedColumn { origin, info } in &self.columns {
            // There, a key does not make its columns `NOT NULL` by itself.
            let needs_value = engine == Engine::Cockroach && info.primary_key;
            let info = &ColumnInfo { not_null: info.not_null || needs_value, ..info.clone() };
            let name = identifier(engine, &info.name);
            let Some(before) = origin.as_deref().and_then(find) else {
                let column = if matches!(engine, Engine::SqlServer | Engine::Oracle) { "" } else { "COLUMN " };
                clauses.push(format!("ADD {column}{}", definition(engine, info)));
                comments.extend(info.comment.as_ref().and_then(|comment| match engine {
                    Engine::SqlServer => {
                        mssql_comment(&self.schema, ("TABLE", &old.name), Some(&info.name), "", comment)
                    }
                    _ => Some(comment_on_column(engine, table, &info.name, comment)),
                }));
                continue;
            };
            let old_name = identifier(engine, &before.name);
            let renamed = before.name != info.name;
            let comment = |info: &ColumnInfo| info.comment.clone().unwrap_or_default();
            let same = |a: &ColumnInfo, b: &ColumnInfo| {
                (&a.type_name, a.not_null, &a.default, a.identity) == (&b.type_name, b.not_null, &b.default, b.identity)
            };
            let changed = !same(before, info);
            // The catalog does not know the expression, and a new definition would lose it.
            if before.generated && (changed || comment(before) != comment(info)) {
                return Err(format!("{} is computed, so only its name can change here", before.name));
            }
            if engine == Engine::Redshift && changed {
                resizes.push(format!("ALTER TABLE {table} {}", redshift_resize(before, info)?));
            }
            match engine {
                Engine::Mysql if changed || comment(before) != comment(info) => {
                    let definition = definition(engine, &keep_attributes(before, info));
                    clauses.push(match renamed {
                        true => format!("CHANGE COLUMN {old_name} {definition}"),
                        false => format!("MODIFY COLUMN {definition}"),
                    });
                }
                Engine::Mysql if renamed => clauses.push(format!("RENAME COLUMN {old_name} TO {name}")),
                Engine::Oracle if info.identity && !before.identity => {
                    return Err(format!("Oracle only numbers new columns, so {} stays as it is", before.name));
                }
                Engine::SqlServer if before.identity != info.identity => {
                    return Err(format!("SQL Server only numbers new columns, so {} stays as it is", before.name));
                }
                Engine::SqlServer => {
                    if renamed {
                        let (table, name) = (self.object(old), before.name.clone());
                        let part = Item::Part { table, name, kind: PartKind::Column };
                        renames.extend(change::rename(engine, &part, &info.name));
                    }
                    clauses.extend(mssql_changes(before, &keep_attributes(before, info)));
                    let texts = [before, info].map(comment);
                    let [old_text, new_text] = &texts;
                    comments.extend(mssql_comment(
                        &self.schema,
                        ("TABLE", &old.name),
                        Some(&info.name),
                        old_text,
                        new_text,
                    ));
                }
                _ if renamed => renames.push(format!("ALTER TABLE {table} RENAME COLUMN {old_name} TO {name}")),
                _ => {}
            }
            if engine == Engine::ClickHouse {
                clauses.extend(clickhouse::changes(before, info));
            }
            if has_comment_statements(engine) {
                clauses.extend(match engine {
                    Engine::Redshift => Vec::new(),
                    Engine::Oracle => oracle::changes(before, info),
                    _ => postgres_changes(before, &keep_attributes(before, info)),
                });
                if comment(before) != comment(info) {
                    comments.push(comment_on_column(engine, table, &info.name, &comment(info)));
                }
            }
        }
        if key_changed && !key.is_empty() {
            let drop = old_name.map(|name| format!("DROP CONSTRAINT {name}, ")).unwrap_or_default();
            clauses.push(format!("{drop}ADD {}", self.primary_key(engine, &key)));
        }
        clauses.append(&mut dropped);

        let mut statements = resizes;
        statements.append(&mut renames);
        statements.extend(alter_table(engine, table, &clauses));
        if has_comment_statements(engine) || engine == Engine::SqlServer {
            statements.extend(comments);
        }
        Ok(statements)
    }

    pub(crate) fn has_new_key(&self, old: &Table) -> bool {
        let origins = self.columns.iter().filter(|column| column.info.primary_key).map(|c| c.origin.as_deref());
        !origins.eq(primary_key(&old.columns).into_iter().map(Some))
    }

    /// `CONSTRAINT name `, or nothing where a primary key has no name of its own.
    fn constraint_of_key(&self, engine: Engine) -> String {
        let name = if engine.names_primary_keys() { self.key_name.as_str() } else { "" };
        constraint(engine, name)
    }

    fn primary_key(&self, engine: Engine, columns: &[&str]) -> String {
        format!("{}PRIMARY KEY ({})", self.constraint_of_key(engine), names(engine, columns))
    }

    fn column(&self, name: &str) -> Option<&str> {
        let mut columns = self.columns.iter().map(|column| column.info.name.as_str());
        columns.find(|column| column.eq_ignore_ascii_case(name))
    }

    /// A name gets quotes if it needs them. Anything else is SQL, such as `lower(email)`.
    fn columns_sql(&self, engine: Engine, columns: &[String]) -> String {
        let column = |text: &String| self.column(text).map_or_else(|| text.clone(), |name| identifier(engine, name));
        columns.iter().map(column).collect::<Vec<_>>().join(", ")
    }

    fn index_name(&self, table: &str, index: &Index) -> String {
        if !index.name.is_empty() {
            return index.name.clone();
        }
        let mut name = table.to_owned();
        for text in &index.columns {
            let words = self.column(text).unwrap_or(text).split(|c: char| !c.is_alphanumeric());
            for word in words.filter(|word| !word.is_empty()) {
                name = name + "_" + word;
            }
        }
        name + "_idx"
    }

    /// `UNIQUE (…)`, which makes an index by itself.
    pub(crate) fn unique(&self, engine: Engine, index: &Index) -> String {
        // SQLite does not take the names back that it makes up.
        let name = Some(index.name.as_str()).filter(|name| !name.starts_with("sqlite_autoindex_")).unwrap_or_default();
        let method = spaced(&index.details.method);
        let columns = self.columns_sql(engine, &index.columns);
        let name = constraint(engine, name);
        format!("{name}UNIQUE{method} ({columns}){}{}", self.include(engine, index), spaced(&index.details.options))
    }

    fn include(&self, engine: Engine, index: &Index) -> String {
        match index.details.include.as_slice() {
            [] => String::new(),
            columns => format!(" INCLUDE ({})", self.columns_sql(engine, columns)),
        }
    }

    pub(crate) fn create_index(&self, engine: Engine, table: &str, index: &Index) -> String {
        let IndexText { kind, name, using, columns, rest } = self.index_text(engine, table, index);
        index_sql(engine, &kind, &name, &self.schema, table, &using, &[columns]) + &rest
    }

    /// As in the `CREATE TABLE` of MySQL.
    fn index_clause(&self, engine: Engine, table: &str, index: &Index) -> String {
        let IndexText { kind, name, using, columns, rest } = self.index_text(engine, table, index);
        format!("{kind} {} {using}({columns}){rest}", identifier(engine, &name))
    }

    fn index_text(&self, engine: Engine, table: &str, index: &Index) -> IndexText {
        let details = &index.details;
        let (mut kind, mut using) = (String::new(), String::new());
        if index.unique {
            kind += "UNIQUE ";
        }
        match details.method.as_str() {
            "" => {}
            method if is_access_method(engine, method) => using = format!("USING {method} "),
            method => kind += &format!("{method} "),
        }
        let include = self.include(engine, index);
        let options = spaced(&details.options);
        let filter = if details.filter.is_empty() { String::new() } else { format!(" WHERE {}", details.filter) };
        let rest = match engine {
            // `CREATE INDEX` only takes the method behind the columns.
            Engine::Mysql => {
                let comment = format!(" COMMENT {}", text(engine, &details.comment));
                let comment = if has_comment(index) { comment } else { String::new() };
                format!("{}{options}{comment}", spaced(mem::take(&mut using).trim_end()))
            }
            Engine::SqlServer => include + &filter + &options,
            _ => include + &options + &filter,
        };
        IndexText {
            kind: kind + "INDEX",
            name: self.index_name(table, index),
            using,
            columns: self.columns_sql(engine, &index.columns),
            rest,
        }
    }

    /// `None` where the index holds its comment, or can have none.
    fn comment_on_index(&self, engine: Engine, table: &str, index: &Index) -> Option<String> {
        let name = self.index_name(table, index);
        let index_path = match engine {
            Engine::Postgres | Engine::DuckDb => path(engine, &self.schema, &name),
            Engine::Cockroach => format!("{}@{}", path(engine, &self.schema, table), identifier(engine, &name)),
            _ => return None,
        };
        Some(format!("COMMENT ON INDEX {index_path} IS {}", comment_text(engine, &index.details.comment)))
    }
}

/// The pieces of `CREATE UNIQUE INDEX name ON table USING gin (columns) WHERE …`.
struct IndexText {
    kind: String,
    name: String,
    using: String,
    columns: String,
    rest: String,
}

/// What only one of the lists has.
fn differences<'a, T: PartialEq>(old: &'a [T], new: &'a [T]) -> (Vec<&'a T>, Vec<&'a T>) {
    let gone = old.iter().filter(|part| !new.contains(part)).collect();
    (gone, new.iter().filter(|part| !old.contains(part)).collect())
}

/// Whether it is written as a constraint. In the others, a constraint and an index are the same.
pub(crate) fn is_constraint(engine: Engine, index: &Index) -> bool {
    index.constraint && engine.has_unique_constraints()
}

fn has_comment(index: &Index) -> bool {
    !index.details.comment.is_empty()
}

fn old_columns<'a>(index: &'a Index, old: &'a Table) -> impl Iterator<Item = &'a String> {
    let is_in = |name: &str| index.columns.iter().any(|text| text.split(['(', ' ']).next() == Some(name));
    old.columns.iter().map(|column| &column.name).filter(move |name| is_in(name))
}

fn spaced(sql: &str) -> String {
    if sql.is_empty() { String::new() } else { format!(" {sql}") }
}

/// Those with `COMMENT ON`.
fn has_comment_statements(engine: Engine) -> bool {
    engine.is_postgres_like() || matches!(engine, Engine::Oracle | Engine::DuckDb)
}

/// `CONSTRAINT name `, or nothing without a name. DuckDB forgets the name and makes one up.
fn constraint(engine: Engine, name: &str) -> String {
    if name.is_empty() || engine == Engine::DuckDb {
        String::new()
    } else {
        format!("CONSTRAINT {} ", identifier(engine, name))
    }
}

/// Whether the method comes after `USING`. Others are part of what is created, as in `CREATE FULLTEXT INDEX`.
fn is_access_method(engine: Engine, method: &str) -> bool {
    match engine {
        Engine::Postgres => true,
        Engine::SqlServer => false,
        _ => !["BITMAP", "FULLTEXT", "SPATIAL", "VECTOR", "INVERTED"].contains(&method.to_uppercase().as_str()),
    }
}

pub(crate) fn check_sql(engine: Engine, check: &Check) -> String {
    let (name, options) = (constraint(engine, &check.name), spaced(&check.options));
    match engine {
        // `NOT FOR REPLICATION`
        Engine::SqlServer => format!("{name}CHECK{options} ({})", check.condition),
        _ => format!("{name}CHECK ({}){options}", check.condition),
    }
}

/// The columns are SQL.
pub(crate) fn index_sql(
    engine: Engine,
    kind: &str,
    name: &str,
    schema: &str,
    table: &str,
    using: &str,
    columns: &[String],
) -> String {
    let (name, table) = match engine {
        // Here the schema belongs to the index.
        Engine::Sqlite => (path(engine, schema, name), identifier(engine, table)),
        // Otherwise it would belong to the user who makes it.
        Engine::Oracle => (path(engine, schema, name), path(engine, schema, table)),
        _ => (identifier(engine, name), path(engine, schema, table)),
    };
    format!("CREATE {kind} {name} ON {table} {using}({})", columns.join(", "))
}

pub(crate) fn alter_table(engine: Engine, table: &str, clauses: &[String]) -> Vec<String> {
    match (engine, clauses) {
        (_, []) => Vec::new(),
        // These take one change per statement. CockroachDB takes several, but not every change can be among them.
        (
            Engine::Sqlite | Engine::DuckDb | Engine::SqlServer | Engine::Oracle | Engine::Cockroach | Engine::Redshift,
            clauses,
        ) => clauses.iter().map(|clause| format!("ALTER TABLE {table} {clause}")).collect(),
        (_, [clause]) => vec![format!("ALTER TABLE {table} {clause}")],
        (_, clauses) => vec![format!("ALTER TABLE {table}\n    {}", clauses.join(",\n    "))],
    }
}

fn names(engine: Engine, names: &[&str]) -> String {
    names.iter().map(|name| identifier(engine, name)).collect::<Vec<_>>().join(", ")
}

fn text(engine: Engine, text: &str) -> String {
    literal(engine, &Value::Text(text.to_owned()))
}

fn comment_on_table(engine: Engine, table: &str, comment: &str) -> String {
    format!("COMMENT ON TABLE {table} IS {}", comment_text(engine, comment))
}

fn comment_on_column(engine: Engine, table: &str, column: &str, comment: &str) -> String {
    let engine = if engine == Engine::Oracle { engine } else { Engine::Postgres };
    format!("COMMENT ON COLUMN {table}.{} IS {}", identifier(engine, column), comment_text(engine, comment))
}

fn comment_text(engine: Engine, comment: &str) -> String {
    match engine {
        Engine::Oracle => text(engine, comment),
        _ if comment.is_empty() => "NULL".into(),
        _ => text(Engine::Postgres, comment),
    }
}

/// A column as in `CREATE TABLE`, without the primary key.
pub(crate) fn definition(engine: Engine, info: &ColumnInfo) -> String {
    if engine == Engine::ClickHouse {
        return clickhouse::definition(info);
    }
    let mut sql = identifier(engine, &info.name);
    if !info.type_name.is_empty() {
        sql += &format!(" {}", info.type_name);
    }
    if let Some(attributes) = &info.attributes {
        sql += &format!(" {attributes}");
    }
    if engine == Engine::Oracle {
        return sql + &oracle::rules(info);
    }
    match engine {
        Engine::Postgres | Engine::Cockroach if info.identity => sql += " GENERATED BY DEFAULT AS IDENTITY",
        Engine::Redshift if info.identity => sql += " GENERATED BY DEFAULT AS IDENTITY(1, 1)",
        Engine::SqlServer if info.identity => sql += " IDENTITY(1,1)",
        _ => {}
    }
    // In the standard, a primary key says this already.
    let implied = info.primary_key && !matches!(engine, Engine::Sqlite | Engine::Cockroach);
    if info.not_null && !implied {
        sql += " NOT NULL";
    } else if engine == Engine::Mysql && info.type_name.to_ascii_lowercase().starts_with("timestamp") {
        // Older servers take it for NOT NULL otherwise.
        sql += " NULL";
    } else if engine == Engine::SqlServer && info.type_name.eq_ignore_ascii_case("sysname") && !implied {
        // This one is NOT NULL by itself.
        sql += " NULL";
    }
    if let Some(default) = &info.default {
        let default = if engine == Engine::Sqlite { default_value(default) } else { default.clone() };
        sql += &format!(" DEFAULT {default}");
    }
    if engine == Engine::Mysql {
        if info.identity {
            sql += " AUTO_INCREMENT";
        }
        if let Some(comment) = info.comment.as_ref().filter(|comment| !comment.is_empty()) {
            sql += &format!(" COMMENT {}", text(engine, comment));
        }
        if let Some(check) = &info.check {
            sql += &format!(" CHECK ({check})");
        }
    }
    sql
}

/// What differs, as parts of an `ALTER TABLE`. A default is an object of its own there, and in the way of
/// a new type.
pub(crate) fn mssql_changes(before: &ColumnInfo, info: &ColumnInfo) -> Vec<String> {
    let engine = Engine::SqlServer;
    let name = identifier(engine, &info.name);
    let mut clauses = Vec::new();
    let kind = |info: &ColumnInfo| (info.type_name.clone(), info.not_null, info.attributes.clone());
    let new_type = kind(before) != kind(info);
    let chosen_name = |info: &ColumnInfo| info.default_name.clone().filter(|_| info.default_is_named);
    let default = |info: &ColumnInfo| (info.default.clone(), chosen_name(info));
    let new_default = default(before) != default(info) || new_type;
    if let Some(old) = before.default_name.as_ref().filter(|_| new_default) {
        clauses.push(format!("DROP CONSTRAINT {}", identifier(engine, old)));
    }
    if new_type {
        let collation = info.attributes.as_ref().map(|sql| format!(" {sql}")).unwrap_or_default();
        let rule = if info.not_null { "NOT NULL" } else { "NULL" };
        clauses.push(format!("ALTER COLUMN {name} {}{collation} {rule}", info.type_name));
    }
    if let Some(default) = info.default.as_ref().filter(|_| new_default) {
        let constraint = chosen_name(info).map(|name| format!("CONSTRAINT {} ", identifier(engine, &name)));
        let constraint = constraint.unwrap_or_default();
        clauses.push(format!("ADD {constraint}DEFAULT {default} FOR {name}"));
    }
    clauses
}

/// A collation only fits to text, `ON UPDATE` only to times, and `SRID` only to shapes. A column that
/// becomes something else does without them, but still hides itself or its values.
fn keep_attributes(before: &ColumnInfo, info: &ColumnInfo) -> ColumnInfo {
    let family = |info: &ColumnInfo| {
        let name = info.type_name.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
        let is_shape = has(&["point", "linestring", "polygon", "geometry", "geomcollection"]);
        (has(&["char", "text", "enum", "set"]), has(&["datetime", "timestamp"]), is_shape)
    };
    let always = |sql: &str| ["INVISIBLE", "MASKED WITH ("].iter().find_map(|word| Some(sql[sql.find(word)?..].into()));
    let attributes = match family(before) == family(info) {
        true => before.attributes.clone(),
        false => before.attributes.as_deref().and_then(always),
    };
    let check = before.check.as_ref().map(|sql| with_new_name(sql, &before.name, &info.name));
    ColumnInfo { attributes, check, ..info.clone() }
}

/// MariaDB quotes every name in a condition.
fn with_new_name(sql: &str, old: &str, new: &str) -> String {
    let word = |token: Token| match &sql[token.range()] {
        text if token.kind == TokenKind::QuotedIdent && unquote(text).eq_ignore_ascii_case(old) => {
            quote(Engine::Mysql, new)
        }
        text => text.to_owned(),
    };
    tokenize(sql, Engine::Mysql.dialect()).into_iter().map(word).collect()
}

/// The only thing that Redshift can change about a column besides its name.
fn redshift_resize(before: &ColumnInfo, info: &ColumnInfo) -> Result<String, String> {
    let engine = Engine::Redshift;
    let is_text = |info: &ColumnInfo| matches!(Family::of(engine, &info.type_name), Family::Varchar(_));
    let resized = ColumnInfo { type_name: info.type_name.clone(), name: info.name.clone(), ..before.clone() };
    let is_only_size = ColumnInfo { comment: info.comment.clone(), ..resized } == *info;
    if is_only_size && is_text(before) && is_text(info) {
        return Ok(format!("ALTER COLUMN {} TYPE {}", identifier(engine, &before.name), info.type_name));
    }
    Err(format!(
        "Amazon Redshift cannot change the column {} like this, only its name, or the length of a varchar",
        identifier(engine, &before.name)
    ))
}

/// Whether [`redshift_resize`] has made this statement.
pub(crate) fn is_resize(sql: &str) -> bool {
    sql.starts_with("ALTER TABLE ") && sql.contains(" ALTER COLUMN ") && sql.contains(" TYPE ")
}

/// What differs, as parts of an `ALTER TABLE`.
pub(crate) fn postgres_changes(before: &ColumnInfo, info: &ColumnInfo) -> Vec<String> {
    let name = identifier(Engine::Postgres, &info.name);
    let mut clauses = Vec::new();
    let mut alter = |change: String| clauses.push(format!("ALTER COLUMN {name} {change}"));
    if before.identity && !info.identity {
        alter("DROP IDENTITY".into());
    }
    let (new_type, new_default) = (before.type_name != info.type_name, before.default != info.default);
    // The old default would have to fit to the new type.
    if new_default && before.default.is_some() && (new_type || info.default.is_none()) {
        alter("DROP DEFAULT".into());
    }
    if new_type {
        let collation = info.attributes.as_ref().map(|sql| format!(" {sql}")).unwrap_or_default();
        // There is no automatic way from text to a number, for example.
        alter(format!("TYPE {}{collation} USING {name}::{}", info.type_name, info.type_name));
    }
    if let Some(default) = info.default.as_ref().filter(|_| new_default) {
        alter(format!("SET DEFAULT {default}"));
    }
    if before.not_null != info.not_null {
        alter(if info.not_null { "SET NOT NULL" } else { "DROP NOT NULL" }.into());
    }
    if !before.identity && info.identity {
        alter("ADD GENERATED BY DEFAULT AS IDENTITY".into());
    }
    clauses
}

pub(crate) fn foreign_key(engine: Engine, schema: &str, key: &ForeignKey) -> String {
    let columns: Vec<&str> = key.columns.iter().map(String::as_str).collect();
    let targets: Vec<&str> = key.target_columns.iter().map(String::as_str).collect();
    let name = constraint(engine, &key.name);
    let target = match engine {
        // There, a key always stays in its schema.
        Engine::Sqlite => identifier(engine, &key.target_table),
        _ if key.target_schema.is_empty() => path(engine, schema, &key.target_table),
        _ => path(engine, &key.target_schema, &key.target_table),
    };
    let targets = if targets.is_empty() { String::new() } else { format!(" ({})", names(engine, &targets)) };
    format!("{name}FOREIGN KEY ({}) REFERENCES {target}{targets}{}", names(engine, &columns), rules(&key.rules))
}

fn rules(rules: &KeyRules) -> String {
    // `MATCH FULL` comes before the others.
    let is_match = rules.options.starts_with("MATCH ");
    let end = rules.options.match_indices(' ').nth(1).map_or(rules.options.len(), |(place, _)| place);
    let (first, rest) = rules.options.split_at(if is_match { end } else { 0 });
    let on = |what: &str, change: OnChange| match change {
        OnChange::NoAction => String::new(),
        change => format!(" ON {what} {}", change.sql()),
    };
    let deferral = match rules.deferral {
        Deferral::Never => "",
        deferral => deferral.sql(),
    };
    let changes = on("DELETE", rules.on_delete) + &on("UPDATE", rules.on_update);
    format!("{}{changes}{}{}", spaced(first), spaced(deferral), spaced(rest.trim()))
}
