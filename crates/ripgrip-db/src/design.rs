//! A table as somebody wants it to be, and the SQL that gets it there.

use ripgrip_sql::{Token, TokenKind, tokenize, unquote};

use crate::{
    ColumnInfo, DbObject, Engine, ForeignKey, Index, ObjectKind, Table, TableKind, Value,
    change::{self, Item, PartKind, mssql_comment, path},
    complete::identifier,
    copy::Family,
    edit::{literal, quote},
    rebuild::default_value,
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Design {
    pub schema: String,
    pub name: String,
    pub comment: String,
    pub columns: Vec<DesignedColumn>,
    /// Those of the primary key are left out, as its columns say enough. The columns
    /// can also be expressions.
    pub indexes: Vec<Index>,
    pub foreign_keys: Vec<ForeignKey>,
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
        Engine::Sqlite | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => "INTEGER",
    }
}

fn primary_key(columns: &[ColumnInfo]) -> Vec<&str> {
    columns.iter().filter(|column| column.primary_key).map(|column| column.name.as_str()).collect()
}

/// The index behind the primary key, which has the name of the constraint.
fn primary_index(table: &Table) -> Option<&Index> {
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
            indexes: table.indexes.iter().filter(|index| Some(*index) != primary).cloned().collect(),
            foreign_keys: table.foreign_keys.clone(),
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
        Ok(())
    }

    fn infos(&self) -> Vec<ColumnInfo> {
        self.columns.iter().map(|column| column.info.clone()).collect()
    }

    /// The statements that create the table, or what is still missing.
    pub fn create(&self, engine: Engine) -> Result<Vec<String>, String> {
        self.check(engine)?;
        let infos = self.infos();
        let key = primary_key(&infos);
        let mut lines: Vec<String> = infos
            .iter()
            .map(|info| {
                let only_key = key == [info.name.as_str()];
                definition(engine, info) + if only_key { " PRIMARY KEY" } else { "" }
            })
            .collect();
        if key.len() > 1 {
            lines.push(format!("PRIMARY KEY ({})", names(engine, &key)));
        }
        lines.extend(self.foreign_keys.iter().map(|key| foreign_key(engine, &self.schema, key)));
        let table = path(engine, &self.schema, &self.name);
        let mut sql = format!("CREATE TABLE {table} (\n    {}\n)", lines.join(",\n    "));
        if engine == Engine::Mysql && !self.comment.is_empty() {
            sql += &format!(" COMMENT = {}", text(engine, &self.comment));
        }

        let mut statements = vec![sql];
        let indexes = self.indexes.iter().filter(|_| engine.has_indexes());
        statements.extend(indexes.map(|index| self.create_index(engine, &self.name, index)));
        if engine.is_postgres_like() {
            let comments = infos.iter().filter_map(|info| Some((info, info.comment.as_deref()?)));
            let table_comment = Some(self.comment.as_str()).filter(|comment| !comment.is_empty());
            statements.extend(table_comment.map(|comment| comment_on_table(&table, comment)));
            statements.extend(comments.map(|(info, comment)| comment_on_column(&table, &info.name, comment)));
        }
        if engine == Engine::SqlServer {
            let comment = |column, text: &str| mssql_comment(&self.schema, &self.name, column, "", text, false);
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

    /// The statements that turn `old` into this, or what is in the way. For some changes of SQLite, see
    /// [`Self::needs_rebuild`].
    pub fn alter(&self, engine: Engine, old: &Table) -> Result<Vec<String>, String> {
        self.check(engine)?;
        let before = Self::of(&self.schema, old);
        if *self == before {
            return Err("Nothing has changed yet".into());
        }
        if engine == Engine::Sqlite && self.needs_rebuild(old) {
            return Err("SQLite needs a new table for this".into());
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

        // What uses a column goes first, so that the column can go too.
        let mut statements = Vec::new();
        for key in before.foreign_keys.iter().filter(|key| !self.foreign_keys.contains(key)) {
            statements.push(drop(&key.name, PartKind::ForeignKey)?);
        }
        for index in before.indexes.iter().filter(|index| !self.indexes.contains(index)) {
            let kind = if index.constraint && engine != Engine::Mysql { PartKind::Constraint } else { PartKind::Index };
            statements.push(drop(&index.name, kind)?);
        }
        statements.extend(self.alter_columns(engine, old, &table)?);

        for index in self.indexes.iter().filter(|index| !before.indexes.contains(index)) {
            statements.push(self.create_index(engine, &old.name, index));
        }
        for key in self.foreign_keys.iter().filter(|key| !before.foreign_keys.contains(key)) {
            statements.push(format!("ALTER TABLE {table} ADD {}", foreign_key(engine, &self.schema, key)));
        }
        if self.comment != before.comment {
            statements.extend(match engine {
                Engine::Postgres | Engine::Cockroach | Engine::Redshift => {
                    Some(comment_on_table(&table, &self.comment))
                }
                Engine::Mysql => Some(format!("ALTER TABLE {table} COMMENT = {}", text(engine, &self.comment))),
                Engine::SqlServer => {
                    mssql_comment(&self.schema, &old.name, None, &before.comment, &self.comment, false)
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
        let origins = self.columns.iter().filter(|column| column.info.primary_key).map(|c| c.origin.as_deref());
        let key_changed = !origins.eq(old_key.iter().map(|name| Some(*name)));
        if key_changed && !old_key.is_empty() {
            match (engine, primary_index(old)) {
                (Engine::Cockroach, Some(_)) if key.is_empty() => {
                    return Err("CockroachDB only gives up a primary key for another one".into());
                }
                (Engine::Cockroach, Some(index)) => old_name = Some(identifier(engine, &index.name)),
                (Engine::Postgres | Engine::Redshift | Engine::SqlServer, Some(index)) => {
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
                let column = if engine == Engine::SqlServer { "" } else { "COLUMN " };
                clauses.push(format!("ADD {column}{}", definition(engine, info)));
                comments.extend(info.comment.as_ref().and_then(|comment| match engine {
                    Engine::SqlServer => mssql_comment(&self.schema, &old.name, Some(&info.name), "", comment, false),
                    _ => Some(comment_on_column(table, &info.name, comment)),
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
                        &old.name,
                        Some(&info.name),
                        old_text,
                        new_text,
                        false,
                    ));
                }
                _ if renamed => renames.push(format!("ALTER TABLE {table} RENAME COLUMN {old_name} TO {name}")),
                _ => {}
            }
            if engine.is_postgres_like() {
                if engine != Engine::Redshift {
                    clauses.extend(postgres_changes(before, &keep_attributes(before, info)));
                }
                if comment(before) != comment(info) {
                    comments.push(comment_on_column(table, &info.name, &comment(info)));
                }
            }
        }
        if key_changed && !key.is_empty() {
            let drop = old_name.map(|name| format!("DROP CONSTRAINT {name}, ")).unwrap_or_default();
            clauses.push(format!("{drop}ADD PRIMARY KEY ({})", names(engine, &key)));
        }
        clauses.append(&mut dropped);

        let mut statements = resizes;
        statements.append(&mut renames);
        statements.extend(alter_table(engine, table, &clauses));
        if engine.is_postgres_like() || engine == Engine::SqlServer {
            statements.extend(comments);
        }
        Ok(statements)
    }

    pub(crate) fn create_index(&self, engine: Engine, table: &str, index: &Index) -> String {
        let kind = if index.unique { "UNIQUE INDEX" } else { "INDEX" };
        // A name gets quotes if it needs them. Anything else is SQL, such as `lower(email)`.
        let find = |text: &str| self.columns.iter().find(|column| column.info.name.eq_ignore_ascii_case(text));
        let (mut columns, mut name) = (Vec::new(), table.to_owned());
        for text in &index.columns {
            let column = find(text).map(|column| column.info.name.as_str());
            columns.push(column.map_or_else(|| text.clone(), |column| identifier(engine, column)));
            for word in column.unwrap_or(text).split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()) {
                name = name + "_" + word;
            }
        }
        let name = if index.name.is_empty() { name + "_idx" } else { index.name.clone() };
        index_sql(engine, kind, &name, &self.schema, table, &columns)
    }
}

/// The columns are SQL.
pub(crate) fn index_sql(
    engine: Engine,
    kind: &str,
    name: &str,
    schema: &str,
    table: &str,
    columns: &[String],
) -> String {
    let (name, table) = match engine {
        // Here the schema belongs to the index.
        Engine::Sqlite => (path(engine, schema, name), identifier(engine, table)),
        _ => (identifier(engine, name), path(engine, schema, table)),
    };
    format!("CREATE {kind} {name} ON {table} ({})", columns.join(", "))
}

pub(crate) fn alter_table(engine: Engine, table: &str, clauses: &[String]) -> Vec<String> {
    match (engine, clauses) {
        (_, []) => Vec::new(),
        // These take one change per statement. CockroachDB takes several, but not every change can be among them.
        (Engine::Sqlite | Engine::SqlServer | Engine::Cockroach | Engine::Redshift, clauses) => {
            clauses.iter().map(|clause| format!("ALTER TABLE {table} {clause}")).collect()
        }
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

fn comment_on_table(table: &str, comment: &str) -> String {
    format!("COMMENT ON TABLE {table} IS {}", comment_text(comment))
}

fn comment_on_column(table: &str, column: &str, comment: &str) -> String {
    format!("COMMENT ON COLUMN {table}.{} IS {}", identifier(Engine::Postgres, column), comment_text(comment))
}

fn comment_text(comment: &str) -> String {
    if comment.is_empty() { "NULL".into() } else { text(Engine::Postgres, comment) }
}

/// A column as in `CREATE TABLE`, without the primary key.
pub(crate) fn definition(engine: Engine, info: &ColumnInfo) -> String {
    let mut sql = identifier(engine, &info.name);
    if !info.type_name.is_empty() {
        sql += &format!(" {}", info.type_name);
    }
    if let Some(attributes) = &info.attributes {
        sql += &format!(" {attributes}");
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
    let name = match key.name.as_str() {
        "" => String::new(),
        name => format!("CONSTRAINT {} ", identifier(engine, name)),
    };
    let target = match engine {
        // There, a key always stays in its schema.
        Engine::Sqlite => identifier(engine, &key.target_table),
        _ if key.target_schema.is_empty() => path(engine, schema, &key.target_table),
        _ => path(engine, &key.target_schema, &key.target_table),
    };
    let targets = if targets.is_empty() { String::new() } else { format!(" ({})", names(engine, &targets)) };
    format!("{name}FOREIGN KEY ({}) REFERENCES {target}{targets}", names(engine, &columns))
}
