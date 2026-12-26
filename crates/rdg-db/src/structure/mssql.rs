//! SQL Server keeps the text of views and routines, but none for tables.
//!
//! A session has no schema to go into there, so these names are written with it.

use super::{Kind, Object, Part, PartKind, Place, Structure};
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

impl Session {
    pub(super) async fn mssql_structure(&mut self, structure: &mut Structure) -> Result<()> {
        let schema = structure.schema.name.clone();
        let of_schema = format!("schema_id = SCHEMA_ID({})", quoted(&schema));

        let types = format!(
            "SELECT t.name, t.is_table_type, t.is_nullable, {type_name}
             FROM sys.types t JOIN sys.types b ON b.user_type_id = t.system_type_id
             WHERE t.is_user_defined = 1 AND t.{of_schema} ORDER BY t.name",
            // Its own length stands in the new type, and its name in the one below.
            type_name = MSSQL_TYPE.replace("c.", "t.").replace("t.name", "b.name").replace("t.is_user", "b.is_user")
        );
        for row in self.rows(&types).await? {
            let name = text(&row, 0);
            if is(&row, 1) {
                structure.left_out.push(format!("table type {name}"));
                continue;
            }
            let rule = if is(&row, 2) { "" } else { " NOT NULL" };
            let sql = format!("CREATE TYPE {} FROM {}{rule}", path(ENGINE, &schema, &name), text(&row, 3));
            structure.objects.push(Object::new(Kind::Type, name, sql));
        }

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
             WHERE s.{of_schema} ORDER BY s.name"
        );
        for row in self.rows(&sequences).await? {
            let name = text(&row, 0);
            let cycle = if is(&row, 6) { " CYCLE" } else { "" };
            let path = path(ENGINE, &schema, &name);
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

        structure.objects.extend(self.mssql_tables(&schema, None).await?);
        let modules = format!(
            "SELECT o.name, RTRIM(o.type), m.definition FROM sys.objects o
             LEFT JOIN sys.sql_modules m ON m.object_id = o.object_id
             WHERE o.{of_schema} AND o.is_ms_shipped = 0 AND o.type IN ('V', 'P', 'FN', 'IF', 'TF') ORDER BY o.name"
        );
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
            let mut object = Object::new(kind, name, sql.trim().to_owned());
            if kind == Kind::View {
                object.parts = self.mssql_parts(&schema, &object.name).await?;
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
        let mut objects: Vec<Object> = Vec::new();
        for row in self.rows(&columns).await? {
            let table = text(&row, 0);
            if objects.last().is_none_or(|object| object.name != table) {
                objects.push(Object::new(Kind::Table, table, String::new()));
            }
            let object = objects.last_mut().expect("just pushed");
            object.parts.push(Part::new(PartKind::Column, text(&row, 1), column(&row), Place::Inside));
        }
        for object in &mut objects {
            object.parts.extend(self.mssql_parts(schema, &object.name).await?);
            let inside = object.parts.iter().filter(|part| part.place == Place::Inside);
            let lines: Vec<String> = inside.map(|part| format!("    {}", part.sql)).collect();
            object.sql = format!("CREATE TABLE {} (\n{}\n)", path(ENGINE, schema, &object.name), lines.join(",\n"));
        }
        Ok(objects)
    }

    /// What belongs to a table or a view besides its columns.
    pub(crate) async fn mssql_parts(&mut self, schema: &str, table: &str) -> Result<Vec<Part>> {
        let path = path(ENGINE, schema, table);
        let object = format!("OBJECT_ID({})", quoted(&path));
        let mut parts: Vec<Part> = Vec::new();

        let indexes = format!(
            "SELECT i.name, i.is_primary_key, i.is_unique_constraint, i.is_unique, i.type_desc, i.filter_definition,
                    {keys}, {included}
             FROM sys.indexes i WHERE i.object_id = {object} AND i.name IS NOT NULL AND i.is_hypothetical = 0
             ORDER BY i.is_primary_key DESC, i.name",
            keys = names_of("x.is_included_column = 0", "x.key_ordinal", true),
            included = names_of("x.is_included_column = 1", "x.index_column_id", false),
        );
        for row in self.rows(&indexes).await? {
            let (name, kind) = (text(&row, 0), text(&row, 4));
            let quoted_name = identifier(ENGINE, &name);
            let (keys, included) = (text(&row, 6), text(&row, 7));
            if is(&row, 1) || is(&row, 2) {
                let (what, place) = match is(&row, 1) {
                    true => ("PRIMARY KEY", Place::Inside),
                    false => ("UNIQUE", Place::Added),
                };
                let sql = format!("CONSTRAINT {quoted_name} {what} {kind} ({keys})");
                parts.push(Part::new(PartKind::Key, name, sql, place));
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
            parts.push(Part::new(PartKind::Index, name, sql, Place::Apart));
        }

        // An empty table takes the number itself for its first row, and others the one after it.
        let counter = format!(
            "SELECT CAST(i.last_value AS decimal(38, 0)) + CASE WHEN p.rows > 0 THEN 0 ELSE CAST(i.increment_value AS int) END
             FROM sys.identity_columns i
             CROSS APPLY (SELECT SUM(rows) FROM sys.partitions WHERE object_id = i.object_id AND index_id < 2) p (rows)
             WHERE i.object_id = {object} AND i.last_value IS NOT NULL"
        );
        for row in self.rows(&counter).await? {
            let sql = format!("DBCC CHECKIDENT ({}, RESEED, {})", quoted(&path), text(&row, 0));
            parts.push(Part::new(PartKind::Counter, "", sql, Place::Apart));
        }

        let checks = format!(
            "SELECT name, definition FROM sys.check_constraints WHERE parent_object_id = {object} ORDER BY name"
        );
        for row in self.rows(&checks).await? {
            let name = text(&row, 0);
            let sql = format!("CONSTRAINT {} CHECK {}", identifier(ENGINE, &name), text(&row, 1));
            parts.push(Part::new(PartKind::Check, name, sql, Place::Added));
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
                    f.delete_referential_action_desc, f.update_referential_action_desc
             FROM sys.foreign_keys f WHERE f.parent_object_id = {object} ORDER BY f.name",
            columns("f.object_id", "parent"),
            columns("f.object_id", "referenced")
        );
        for row in self.rows(&keys).await? {
            let name = text(&row, 0);
            let action = |index: usize, on: &str| match text(&row, index).as_str() {
                "NO_ACTION" => String::new(),
                action => format!(" ON {on} {}", action.replace('_', " ")),
            };
            let sql = format!(
                "CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({}){}{}",
                identifier(ENGINE, &name),
                text(&row, 1),
                crate::change::path(ENGINE, &text(&row, 2), &text(&row, 3)),
                text(&row, 4),
                action(5, "DELETE"),
                action(6, "UPDATE")
            );
            parts.push(Part::new(PartKind::ForeignKey, name, sql, Place::Added));
        }

        let triggers = format!(
            "SELECT t.name, m.definition FROM sys.triggers t JOIN sys.sql_modules m ON m.object_id = t.object_id
             WHERE t.parent_id = {object} AND m.definition IS NOT NULL ORDER BY t.name"
        );
        for row in self.rows(&triggers).await? {
            parts.push(Part::new(PartKind::Trigger, text(&row, 0), text(&row, 1).trim(), Place::Apart));
        }

        let comments = format!(
            "SELECT c.name, CAST(e.value AS nvarchar(3750)), o.type FROM sys.extended_properties e
             JOIN sys.objects o ON o.object_id = e.major_id
             LEFT JOIN sys.columns c ON c.object_id = e.major_id AND c.column_id = e.minor_id
             WHERE e.class = 1 AND e.name = 'MS_Description' AND e.major_id = {object}
                   AND (e.minor_id = 0 OR c.name IS NOT NULL)
             ORDER BY e.minor_id"
        );
        for row in self.rows(&comments).await? {
            let (column, is_view) = (optional(&row, 0), text(&row, 2).trim() == "V");
            let sql = mssql_comment(schema, table, column.as_deref(), "", &text(&row, 1), is_view);
            parts.extend(sql.map(|sql| Part::new(PartKind::Comment, column.unwrap_or_default(), sql, Place::Apart)));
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
fn column(row: &Row) -> String {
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
