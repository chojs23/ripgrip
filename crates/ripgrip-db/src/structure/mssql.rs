//! SQL Server keeps the text of views and routines, but none for tables.
//!
//! A session has no schema to go into there, so these names are written with it.

use std::collections::HashMap;

use ripgrip_sql::{Dialect, tsql, unquote};

use super::{Kind, Object, Part, PartKind, Place, Structure, words};
use crate::{
    DbError, Engine, Result, Session, Value,
    catalog::{MSSQL_TYPE, Row, mssql_plain, optional, text},
    change::{mssql_comment, path},
    complete::identifier,
    edit::literal,
};

const ENGINE: Engine = Engine::SqlServer;

fn quoted(text: &str) -> String {
    literal(ENGINE, &Value::Text(text.to_owned()))
}

/// What is switched off, and what the statements for tables and indexes here have no words for.
pub(super) fn states(schema: &str, table: Option<&str>) -> String {
    let of_table = table.map(|table| format!(" AND name = {}", quoted(table))).unwrap_or_default();
    // Before 2016, the server does not know `TableTemporalType` and answers with `NULL`.
    format!(
        "WITH own AS (SELECT object_id, name FROM sys.objects
                      WHERE schema_id = SCHEMA_ID({}) AND type IN ('U', 'V') AND is_ms_shipped = 0{of_table}),
              rules AS (SELECT parent_object_id, name, is_disabled, is_not_trusted FROM sys.check_constraints
                        UNION ALL SELECT parent_object_id, name, is_disabled, is_not_trusted FROM sys.foreign_keys),
              states AS (
                  SELECT 'disabled state of trigger ' + t.name AS what, t.parent_id AS id FROM sys.triggers t WHERE t.is_disabled = 1
                  UNION ALL SELECT CASE r.is_disabled WHEN 1 THEN 'disabled state' ELSE 'NOCHECK' END + ' of constraint ' + r.name,
                                   r.parent_object_id FROM rules r WHERE r.is_disabled = 1 OR r.is_not_trusted = 1
                  UNION ALL SELECT 'disabled state of index ' + i.name, i.object_id FROM sys.indexes i WHERE i.is_disabled = 1
                  UNION ALL SELECT 'IGNORE_DUP_KEY of index ' + i.name, i.object_id FROM sys.indexes i WHERE i.ignore_dup_key = 1
                  UNION ALL SELECT 'index ' + i.name, i.object_id FROM sys.indexes i WHERE i.type NOT IN (0, 1, 2, 5, 6)
                  UNION ALL SELECT 'system versioning', o.object_id FROM own o
                            WHERE OBJECTPROPERTY(o.object_id, 'TableTemporalType') = 2)
         SELECT s.what + ' on ' + o.name FROM states s JOIN own o ON o.object_id = s.id ORDER BY 1",
        quoted(schema)
    )
}

/// The condition for everything in a schema, or only for what has this name.
fn own(alias: &str, schema: &str, wanted: Option<&str>) -> String {
    let of_name = wanted.map(|name| format!(" AND {alias}.name = {}", quoted(name))).unwrap_or_default();
    format!("{alias}.schema_id = SCHEMA_ID({}){of_name}", quoted(schema))
}

/// What can have a name of its own, or one that the server made up.
fn constraint(kind: PartKind, row: &Row, is_made_up: bool, rule: String, place: Place) -> Part {
    let name = text(row, 0);
    if is_made_up {
        return Part { made_up_name: Some(name), ..Part::new(kind, rule.clone(), rule, place) };
    }
    let sql = format!("CONSTRAINT {} {rule}", identifier(ENGINE, &name));
    Part::new(kind, name, sql, place)
}

impl Structure {
    /// The same objects in a schema with another name.
    pub(crate) fn moved_to(mut self, schema: &str) -> Self {
        let old = std::mem::replace(&mut self.schema.name, schema.to_owned());
        let in_comment = |schema: &str| format!(", N'SCHEMA', {}, ", quoted(schema));
        let (old_place, new_place) = (in_comment(&old), in_comment(schema));
        let moved = |sql: &str| moved(sql, &old, schema);
        for object in &mut self.objects {
            object.sql = moved(&object.sql);
            for part in &mut object.parts {
                let is_text = part.name == part.sql;
                part.sql = match part.kind {
                    PartKind::Comment => part.sql.replacen(&old_place, &new_place, 1),
                    _ => moved(&part.sql),
                };
                if is_text {
                    part.name.clone_from(&part.sql);
                }
            }
        }
        for column in self.schema.tables.iter_mut().flat_map(|table| &mut table.columns) {
            column.default = column.default.as_deref().map(moved);
        }
        self
    }
}

/// Names the new schema wherever the SQL names the old one, which is in front of a dot. If there is a dot
/// before it too, it belongs to another database.
fn moved(sql: &str, old: &str, new: &str) -> String {
    let tokens = words(sql, Dialect::TSql);
    let is_dot = |index: Option<usize>| {
        index.and_then(|index| tokens.get(index)).is_some_and(|token| &sql[token.range()] == ".")
    };
    let mut moved = sql.to_owned();
    for (index, token) in tokens.iter().enumerate().rev() {
        let names_schema = unquote(&sql[token.range()]).eq_ignore_ascii_case(old);
        if names_schema && is_dot(Some(index + 1)) && !is_dot(index.checked_sub(1)) {
            moved.replace_range(token.range(), &identifier(ENGINE, new));
        }
    }
    moved
}

impl Session {
    pub(super) async fn mssql_structure(&mut self, structure: &mut Structure) -> Result<()> {
        let schema = structure.schema.name.clone();
        let of_schema = format!("schema_id = SCHEMA_ID({})", quoted(&schema));
        self.mssql_types(&schema, None, structure).await?;
        self.mssql_sequences(&schema, None, structure).await?;
        structure.objects.extend(self.mssql_tables(&schema, None).await?);
        let modules = format!(
            "SELECT o.name, RTRIM(o.type), m.definition FROM sys.objects o
             LEFT JOIN sys.sql_modules m ON m.object_id = o.object_id
             WHERE o.{of_schema} AND o.is_ms_shipped = 0 AND o.type IN ('V', 'P', 'FN', 'IF', 'TF') ORDER BY o.name"
        );
        let mut parts = self.mssql_parts_of(&schema, None).await?;
        for row in self.rows(&modules).await? {
            let (name, kind) = (text(&row, 0), text(&row, 1));
            let kind = match kind.as_str() {
                "V" => Kind::View,
                "P" => Kind::Procedure,
                _ => Kind::Function,
            };
            let Some(sql) = optional(&row, 2) else {
                let what = kind.label().to_lowercase();
                structure.left_out.push(format!("{what} {name}, as this user may not see it"));
                continue;
            };
            // A new name does not change the text, and without a schema it would land in that of the user.
            let sql = tsql::with_name(sql.trim(), &path(ENGINE, &schema, &name), None);
            let mut object = Object::new(kind, name, sql);
            if kind == Kind::View {
                object.parts = parts.remove(&object.name).unwrap_or_default();
            }
            structure.objects.push(object);
        }
        let others = format!(
            "SELECT LOWER(REPLACE(REPLACE(type_desc COLLATE DATABASE_DEFAULT, 'SQL_', ''), '_', ' ')) + ' ' + name FROM sys.objects
             WHERE {of_schema} AND is_ms_shipped = 0 AND type IN ('SN', 'PC', 'FS', 'FT', 'AF') ORDER BY 1"
        );
        structure.left_out.extend(self.rows(&others).await?.iter().map(|row| text(row, 0)));
        Ok(())
    }

    /// All user-defined types of a schema, or only the wanted one.
    pub(crate) async fn mssql_types(
        &mut self,
        schema: &str,
        wanted: Option<&str>,
        structure: &mut Structure,
    ) -> Result<()> {
        let own = own("t", schema, wanted);
        let types = format!(
            "SELECT t.name, t.is_table_type, t.is_nullable, {type_name}
             FROM sys.types t LEFT JOIN sys.types b ON b.user_type_id = t.system_type_id
             WHERE t.is_user_defined = 1 AND {own} ORDER BY t.name",
            // Its own length stands in the new type, and its name in the one below.
            type_name = MSSQL_TYPE.replace("c.", "t.").replace("t.name", "b.name").replace("t.is_user", "b.is_user")
        );
        for row in self.rows(&types).await? {
            let name = text(&row, 0);
            if is(&row, 1) {
                match wanted {
                    Some(_) => structure.objects.push(self.mssql_table_type(schema, name).await?),
                    None => structure.left_out.push(format!("table type {name}")),
                }
                continue;
            }
            let rule = if is(&row, 2) { "" } else { " NOT NULL" };
            let sql = format!("CREATE TYPE {} FROM {}{rule}", path(ENGINE, schema, &name), text(&row, 3));
            structure.objects.push(Object::new(Kind::Type, name, sql));
        }
        Ok(())
    }

    pub(crate) async fn mssql_sequences(
        &mut self,
        schema: &str,
        wanted: Option<&str>,
        structure: &mut Structure,
    ) -> Result<()> {
        let own = own("s", schema, wanted);
        let sequences = format!(
            "SELECT s.name, TYPE_NAME(s.system_type_id), CAST(s.start_value AS nvarchar(50)),
                    CAST(s.increment AS nvarchar(50)), CAST(s.minimum_value AS nvarchar(50)),
                    CAST(s.maximum_value AS nvarchar(50)), s.is_cycling,
                    COALESCE(CAST(l.last AS decimal(38, 0)) + CAST(s.increment AS decimal(38, 0)),
                             CAST(s.current_value AS decimal(38, 0)))
             FROM sys.sequences s
             -- Before 2017, the server did not tell whether the current number is taken. This finds the column
             -- of `q` if there is one, and that of `o` otherwise.
             CROSS APPLY (SELECT s.current_value AS last_used_value) o
             CROSS APPLY (SELECT (SELECT last_used_value FROM sys.sequences q WHERE q.object_id = s.object_id)) l (last)
             WHERE {own} ORDER BY s.name"
        );
        for row in self.rows(&sequences).await? {
            let name = text(&row, 0);
            let cycle = if is(&row, 6) { " CYCLE" } else { "" };
            let path = path(ENGINE, schema, &name);
            let sql = format!(
                "CREATE SEQUENCE {path} AS {} START WITH {} INCREMENT BY {} MINVALUE {} MAXVALUE {}{cycle}",
                text(&row, 1),
                text(&row, 2),
                text(&row, 3),
                text(&row, 4),
                text(&row, 5)
            );
            let counter = format!("ALTER SEQUENCE {path} RESTART WITH {}", text(&row, 7));
            let parts = vec![Part::new(PartKind::Counter, "", counter, Place::Apart)];
            structure.objects.push(Object { parts, ..Object::new(Kind::Sequence, name, sql) });
        }
        Ok(())
    }

    /// Parameters of this type take whole tables.
    async fn mssql_table_type(&mut self, schema: &str, name: String) -> Result<Object> {
        let id = format!(
            "(SELECT type_table_object_id FROM sys.table_types WHERE name = {} AND schema_id = SCHEMA_ID({}))",
            quoted(&name),
            quoted(schema)
        );
        let columns = format!(
            "SELECT QUOTENAME(c.name) + CASE WHEN c.is_computed = 1 THEN ' AS ' + k.definition ELSE ' ' + {MSSQL_TYPE}
                    + CASE WHEN c.is_identity = 1 THEN ' IDENTITY' ELSE '' END
                    + CASE WHEN c.is_nullable = 1 THEN ' NULL' ELSE ' NOT NULL' END
                    + COALESCE(' DEFAULT ' + d.definition, '') END
             FROM sys.columns c JOIN sys.types t ON t.user_type_id = c.user_type_id
             LEFT JOIN sys.default_constraints d ON d.object_id = c.default_object_id
             LEFT JOIN sys.computed_columns k ON k.object_id = c.object_id AND k.column_id = c.column_id
             WHERE c.object_id = {id} ORDER BY c.column_id"
        );
        let keys = format!(
            "SELECT CASE WHEN i.is_primary_key = 1 THEN 'PRIMARY KEY ' ELSE 'UNIQUE ' END + i.type_desc COLLATE DATABASE_DEFAULT
                    + ' (' + {} + ')'
             FROM sys.indexes i WHERE i.object_id = {id} AND (i.is_primary_key = 1 OR i.is_unique_constraint = 1)
             UNION ALL SELECT 'CHECK ' + definition FROM sys.check_constraints WHERE parent_object_id = {id}",
            names_of("x.is_included_column = 0", "x.key_ordinal", true)
        );
        let mut lines = self.rows(&columns).await?;
        lines.extend(self.rows(&keys).await?);
        let lines: Vec<String> = lines.iter().map(|row| format!("    {}", text(row, 0))).collect();
        let sql = format!("CREATE TYPE {} AS TABLE (\n{}\n)", path(ENGINE, schema, &name), lines.join(",\n"));
        Ok(Object::new(Kind::Type, name, sql))
    }

    /// The rules that hide values from most users, as SQL after the schema, the table and the column. A change
    /// of the column that does not repeat its rule would show them to everybody. The server keeps quotes in the
    /// rule doubled. Servers before 2016 have no rules.
    pub(crate) async fn mssql_masks(&mut self) -> Vec<Row> {
        let masks = "SELECT OBJECT_SCHEMA_NAME(object_id), OBJECT_NAME(object_id), name,
                            'MASKED WITH (FUNCTION = ''' + masking_function + ''')'
                     FROM sys.masked_columns WHERE is_masked = 1";
        self.rows(masks).await.unwrap_or_default()
    }

    /// The tables of a schema, or only one of them.
    pub(crate) async fn mssql_tables(&mut self, schema: &str, table: Option<&str>) -> Result<Vec<Object>> {
        let of_table = table.map(|name| format!(" AND o.name = {}", quoted(name))).unwrap_or_default();
        let columns = format!(
            "SELECT o.name, c.name, {MSSQL_TYPE},
                    CASE WHEN c.collation_name <> CAST(DATABASEPROPERTYEX(DB_NAME(), 'Collation') AS sysname)
                         THEN c.collation_name END,
                    c.is_nullable, {default}, CASE WHEN d.is_system_named = 0 THEN d.name END,
                    k.definition, k.is_persisted, CAST(i.seed_value AS nvarchar(50)),
                    CAST(i.increment_value AS nvarchar(50)), c.is_rowguidcol, c.is_sparse
             FROM sys.columns c
             JOIN sys.objects o ON o.object_id = c.object_id
             JOIN sys.types t ON t.user_type_id = c.user_type_id
             LEFT JOIN sys.default_constraints d ON d.object_id = c.default_object_id
             LEFT JOIN sys.computed_columns k ON k.object_id = c.object_id AND k.column_id = c.column_id
             LEFT JOIN sys.identity_columns i ON i.object_id = c.object_id AND i.column_id = c.column_id
             WHERE o.type = 'U' AND o.is_ms_shipped = 0 AND o.schema_id = SCHEMA_ID({schema}){of_table}
             ORDER BY o.name, c.column_id",
            default = mssql_plain("d.definition"),
            schema = quoted(schema)
        );
        let masks = self.mssql_masks().await;
        let mut objects: Vec<Object> = Vec::new();
        for row in self.rows(&columns).await? {
            let table = text(&row, 0);
            let is_here = |mask: &&Row| (&*text(mask, 0), &mask[1], &mask[2]) == (schema, &row[0], &row[1]);
            let mask = masks.iter().find(is_here).map(|mask| text(mask, 3));
            if objects.last().is_none_or(|object| object.name != table) {
                objects.push(Object::new(Kind::Table, table, String::new()));
            }
            let object = objects.last_mut().expect("just pushed");
            object.parts.push(Part::new(PartKind::Column, text(&row, 1), column(&row, mask), Place::Inside));
        }
        let mut parts = self.mssql_parts_of(schema, table).await?;
        for object in &mut objects {
            object.parts.extend(parts.remove(&object.name).unwrap_or_default());
            let inside = object.parts.iter().filter(|part| part.place == Place::Inside);
            let lines: Vec<String> = inside.map(|part| format!("    {}", part.sql)).collect();
            object.sql = format!("CREATE TABLE {} (\n{}\n)", path(ENGINE, schema, &object.name), lines.join(",\n"));
        }
        Ok(objects)
    }

    /// What belongs to a table or a view besides its columns.
    pub(crate) async fn mssql_parts(&mut self, schema: &str, table: &str) -> Result<Vec<Part>> {
        Ok(self.mssql_parts_of(schema, Some(table)).await?.into_values().flatten().collect())
    }

    /// The same for all tables and views of a schema, by their names. One question for each of them would
    /// take a minute for 1,500 tables.
    async fn mssql_parts_of(&mut self, schema: &str, table: Option<&str>) -> Result<HashMap<String, Vec<Part>>> {
        let wanted = match table {
            Some(table) => format!("= OBJECT_ID({})", quoted(&path(ENGINE, schema, table))),
            None => format!("IN (SELECT object_id FROM sys.objects WHERE {})", own("objects", schema, None)),
        };
        let mut parts: HashMap<String, Vec<Part>> = HashMap::new();
        let mut add = |table: String, part: Part| parts.entry(table).or_default().push(part);

        let indexes = format!(
            "SELECT i.name, i.is_primary_key, i.is_unique_constraint, i.is_unique, i.type_desc, i.filter_definition,
                    {keys}, {included}, k.is_system_named, OBJECT_NAME(i.object_id)
             FROM sys.indexes i
             LEFT JOIN sys.key_constraints k ON k.parent_object_id = i.object_id AND k.unique_index_id = i.index_id
             WHERE i.object_id {wanted} AND i.name IS NOT NULL AND i.is_hypothetical = 0
             ORDER BY i.is_primary_key DESC, i.name",
            keys = names_of("x.is_included_column = 0", "x.key_ordinal", true),
            included = names_of("x.is_included_column = 1", "x.index_column_id", false),
        );
        for row in self.rows(&indexes).await? {
            let (name, kind, table) = (text(&row, 0), text(&row, 4), text(&row, 9));
            let (quoted_name, path) = (identifier(ENGINE, &name), path(ENGINE, schema, &table));
            let (keys, included) = (text(&row, 6), text(&row, 7));
            if is(&row, 1) || is(&row, 2) {
                let (what, place) = match is(&row, 1) {
                    true => ("PRIMARY KEY", Place::Inside),
                    false => ("UNIQUE", Place::Added),
                };
                add(table, constraint(PartKind::Key, &row, is(&row, 8), format!("{what} {kind} ({keys})"), place));
                continue;
            }
            let is_columnstore = kind.contains("COLUMNSTORE");
            let mut sql = match () {
                () if kind == "CLUSTERED COLUMNSTORE" => format!("CREATE {kind} INDEX {quoted_name} ON {path}"),
                () if is_columnstore => format!("CREATE {kind} INDEX {quoted_name} ON {path} ({included})"),
                () if matches!(kind.as_str(), "CLUSTERED" | "NONCLUSTERED") => {
                    let unique = if is(&row, 3) { "UNIQUE " } else { "" };
                    format!("CREATE {unique}{kind} INDEX {quoted_name} ON {path} ({keys})")
                }
                // Those over XML and shapes have options of their own.
                () => continue,
            };
            if !included.is_empty() && !is_columnstore {
                sql += &format!(" INCLUDE ({included})");
            }
            if let Some(filter) = optional(&row, 5) {
                sql += &format!(" WHERE {filter}");
            }
            add(table, Part::new(PartKind::Index, name, sql, Place::Apart));
        }

        // An empty table takes the number itself for its first row, and others the one after it.
        let counter = format!(
            "SELECT CAST(i.last_value AS decimal(38, 0)) + CASE WHEN p.rows > 0 THEN 0 ELSE CAST(i.increment_value AS int) END,
                    OBJECT_NAME(i.object_id)
             FROM sys.identity_columns i
             CROSS APPLY (SELECT SUM(rows) FROM sys.partitions WHERE object_id = i.object_id AND index_id < 2) p (rows)
             WHERE i.object_id {wanted} AND i.last_value IS NOT NULL"
        );
        for row in self.rows(&counter).await? {
            let table = text(&row, 1);
            let sql = format!("DBCC CHECKIDENT ({}, RESEED, {})", quoted(&path(ENGINE, schema, &table)), text(&row, 0));
            add(table, Part::new(PartKind::Counter, "", sql, Place::Apart));
        }

        let checks = format!(
            "SELECT name, definition, is_system_named, OBJECT_NAME(parent_object_id) FROM sys.check_constraints
             WHERE parent_object_id {wanted} ORDER BY name"
        );
        for row in self.rows(&checks).await? {
            let rule = format!("CHECK {}", text(&row, 1));
            add(text(&row, 3), constraint(PartKind::Check, &row, is(&row, 2), rule, Place::Added));
        }

        let columns = |id: &str, on: &str| {
            format!(
                "STUFF((SELECT ', ' + QUOTENAME(c.name) FROM sys.foreign_key_columns x
                        JOIN sys.columns c ON c.object_id = x.{on}_object_id AND c.column_id = x.{on}_column_id
                        WHERE x.constraint_object_id = {id} ORDER BY x.constraint_column_id
                        FOR XML PATH(''), TYPE).value('.', 'nvarchar(max)'), 1, 2, '')"
            )
        };
        let keys = format!(
            "SELECT f.name, {}, OBJECT_SCHEMA_NAME(f.referenced_object_id), OBJECT_NAME(f.referenced_object_id), {},
                    f.delete_referential_action_desc, f.update_referential_action_desc, f.is_system_named,
                    OBJECT_NAME(f.parent_object_id)
             FROM sys.foreign_keys f WHERE f.parent_object_id {wanted} ORDER BY f.name",
            columns("f.object_id", "parent"),
            columns("f.object_id", "referenced")
        );
        for row in self.rows(&keys).await? {
            let action = |index: usize, on: &str| match text(&row, index).as_str() {
                "NO_ACTION" => String::new(),
                action => format!(" ON {on} {}", action.replace('_', " ")),
            };
            let rule = format!(
                "FOREIGN KEY ({}) REFERENCES {} ({}){}{}",
                text(&row, 1),
                path(ENGINE, &text(&row, 2), &text(&row, 3)),
                text(&row, 4),
                action(5, "DELETE"),
                action(6, "UPDATE")
            );
            add(text(&row, 8), constraint(PartKind::ForeignKey, &row, is(&row, 7), rule, Place::Added));
        }

        let triggers = format!(
            "SELECT t.name, m.definition, OBJECT_NAME(t.parent_id)
             FROM sys.triggers t JOIN sys.sql_modules m ON m.object_id = t.object_id
             WHERE t.parent_id {wanted} AND m.definition IS NOT NULL ORDER BY t.name"
        );
        for row in self.rows(&triggers).await? {
            let (name, table) = (text(&row, 0), text(&row, 2));
            let on = path(ENGINE, schema, &table);
            let sql = tsql::with_name(text(&row, 1).trim(), &path(ENGINE, schema, &name), Some(&on));
            add(table, Part::new(PartKind::Trigger, name, sql, Place::Apart));
        }

        let comments = format!(
            "SELECT c.name, CAST(e.value AS nvarchar(3750)), o.type, o.name FROM sys.extended_properties e
             JOIN sys.objects o ON o.object_id = e.major_id
             LEFT JOIN sys.columns c ON c.object_id = e.major_id AND c.column_id = e.minor_id
             WHERE e.class = 1 AND e.name = 'MS_Description' AND e.major_id {wanted}
                   AND (e.minor_id = 0 OR c.name IS NOT NULL)
             ORDER BY e.minor_id"
        );
        for row in self.rows(&comments).await? {
            let (column, table) = (optional(&row, 0), text(&row, 3));
            let kind = if text(&row, 2).trim() == "V" { "VIEW" } else { "TABLE" };
            if let Some(sql) = mssql_comment(schema, (kind, &table), column.as_deref(), "", &text(&row, 1)) {
                add(table, Part::new(PartKind::Comment, column.unwrap_or_default(), sql, Place::Apart));
            }
        }
        Ok(parts)
    }

    pub(crate) async fn mssql_module(&mut self, schema: &str, name: &str) -> Result<Option<String>> {
        let path = path(ENGINE, schema, name);
        let found =
            self.rows(&format!("SELECT OBJECT_ID({0}), OBJECT_DEFINITION(OBJECT_ID({0}))", quoted(&path))).await?;
        let Some(row) = found.first().filter(|row| row[0] != Value::Null) else { return Ok(None) };
        // Its author can encrypt it, and not everybody may read it.
        let sql = optional(row, 1).ok_or_else(|| DbError::query("This user may not see the definition"))?;
        Ok(Some(sql.trim().to_owned()))
    }
}

/// Bits come as words.
fn is(row: &Row, index: usize) -> bool {
    text(row, index) == "true"
}

/// The columns of the index `i`.
fn names_of(condition: &str, order: &str, with_direction: bool) -> String {
    let direction = if with_direction { " + CASE WHEN x.is_descending_key = 1 THEN ' DESC' ELSE '' END" } else { "" };
    format!(
        "STUFF((SELECT ', ' + QUOTENAME(c.name){direction} FROM sys.index_columns x
                JOIN sys.columns c ON c.object_id = x.object_id AND c.column_id = x.column_id
                WHERE x.object_id = i.object_id AND x.index_id = i.index_id AND {condition} ORDER BY {order}
                FOR XML PATH(''), TYPE).value('.', 'nvarchar(max)'), 1, 2, '')"
    )
}

/// The row is one of [`Session::mssql_tables`].
fn column(row: &Row, mask: Option<String>) -> String {
    let mut sql = identifier(ENGINE, &text(row, 1));
    if let Some(expression) = optional(row, 7) {
        sql += &format!(" AS {expression}{}", if is(row, 8) { " PERSISTED" } else { "" });
        if is(row, 8) && !is(row, 4) {
            sql += " NOT NULL";
        }
        return sql;
    }
    sql += &format!(" {}", text(row, 2));
    if let Some(collation) = optional(row, 3) {
        sql += &format!(" COLLATE {collation}");
    }
    if is(row, 12) {
        sql += " SPARSE";
    }
    if let Some(mask) = mask {
        sql += &format!(" {mask}");
    }
    if let Some((seed, step)) = optional(row, 9).zip(optional(row, 10)) {
        sql += &format!(" IDENTITY({seed},{step})");
    }
    sql += if is(row, 4) { " NULL" } else { " NOT NULL" };
    if let Some(default) = optional(row, 5) {
        let name = optional(row, 6).map(|name| format!(" CONSTRAINT {}", identifier(ENGINE, &name)));
        sql += &format!("{} DEFAULT {default}", name.unwrap_or_default());
    }
    if is(row, 11) {
        sql += " ROWGUIDCOL";
    }
    sql
}
