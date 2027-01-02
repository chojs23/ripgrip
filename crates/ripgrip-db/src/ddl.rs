//! The SQL that would create an object again.

use std::collections::HashMap;

use ripgrip_sql::{TokenKind, tokenize};
use serde::{Deserialize, Serialize};

use crate::{
    DbError, Engine, OtherKind, Result, RoutineKind, Session, TableKind, Value,
    catalog::{optional, text},
    change::{ModuleText, keyword, signature},
    complete::identifier,
    edit::{literal, qualified},
    session::not_relational,
    structure::oracle_script,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DbObject {
    pub schema: String,
    pub name: String,
    pub kind: ObjectKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ObjectKind {
    Table(TableKind),
    Routine {
        kind: RoutineKind,
        /// As in the catalog. Routines can share a name and differ only in these.
        arguments: String,
    },
    Other {
        kind: OtherKind,
        /// The table that it belongs to. Triggers of two tables can share a name.
        table: String,
    },
}

impl Session {
    /// The object, with the indexes, triggers and comments that belong to it.
    ///
    /// Owners, rights and storage settings are left out: they belong to one server, and
    /// would be in the way on another. What else is missing stands in front of it.
    pub async fn ddl(&mut self, object: &DbObject) -> Result<String> {
        if let Some(definition) = self.definition_in_files(object).await {
            return definition;
        }
        if matches!(self.engine(), Engine::DynamoDb | Engine::MongoDb) {
            return self.definition(object).await;
        }
        let statements = match (self.engine(), &object.kind) {
            (_, ObjectKind::Other { kind, table }) => self.other_object(object, *kind, table).await?,
            (Engine::Postgres, ObjectKind::Table(kind)) => self.postgres_table(object, *kind).await?,
            (Engine::Cockroach, ObjectKind::Table(kind)) => self.cockroach_relation(object, *kind).await?,
            (Engine::Postgres | Engine::Cockroach, ObjectKind::Routine { arguments, .. }) => {
                self.postgres_routine(object, arguments).await?
            }
            (Engine::Redshift, _) => self.redshift_object(object).await?,
            (Engine::Mysql, kind) => self.mysql_object(object, kind).await?,
            (Engine::Sqlite, _) => self.sqlite_table(object).await?,
            (Engine::DuckDb, kind) => self.duckdb_object(object, kind).await?,
            (Engine::ClickHouse, _) => self.clickhouse_object(object).await?,
            (Engine::SqlServer, kind) => self.mssql_object(object, kind).await?,
            (Engine::Oracle, kind) => self.oracle_object(object, kind).await?,
            (Engine::Redis | Engine::DynamoDb | Engine::MongoDb, _) => return Err(not_relational(self.engine())),
        };
        if statements.is_empty() {
            return Err(DbError::query(format!("{} does not exist any more", object.name)));
        }
        let left_out = match &object.kind {
            ObjectKind::Table(_) => self.states(&object.schema, Some(&object.name)).await?,
            ObjectKind::Routine { .. } | ObjectKind::Other { .. } => Vec::new(),
        };
        // A name can hold a line break. What follows it must not turn into SQL.
        let notes = left_out.iter().map(|left| format!("-- Left out: {}\n", left.replace(['\n', '\r'], " ")));
        Ok(notes.collect::<String>() + &as_script(self.engine(), &statements))
    }

    // ------------------------------------------------------------------------
    // PostgreSQL has functions for the parts of a table, but not for the whole
    // ------------------------------------------------------------------------

    async fn postgres_table(&mut self, object: &DbObject, kind: TableKind) -> Result<Vec<String>> {
        let engine = Engine::Postgres;
        let quote = |text: &str| literal(engine, &Value::Text(text.to_owned()));
        let table = format!("{}::pg_catalog.regclass", quote(&qualified(engine, &object.schema, &object.name)));
        let name = format!("{}.{}", identifier(engine, &object.schema), identifier(engine, &object.name));

        let properties = self
            .rows(&format!(
                "SELECT c.relpersistence, pg_get_partkeydef(c.oid), pg_get_expr(c.relpartbound, c.oid),
                        (SELECT string_agg(inhparent::regclass::text, ', ' ORDER BY inhseqno)
                         FROM pg_inherits WHERE inhrelid = c.oid),
                        pg_get_viewdef(c.oid, true), obj_description(c.oid, 'pg_class'),
                        (SELECT format('SERVER %I', s.srvname) || COALESCE(' OPTIONS (' ||
                                (SELECT string_agg(format('%I %L', option_name, option_value), ', ')
                                 FROM pg_options_to_table(f.ftoptions)) || ')', '')
                         FROM pg_foreign_table f JOIN pg_foreign_server s ON s.oid = f.ftserver
                         WHERE f.ftrelid = c.oid),
                        CASE WHEN c.relkind = 'v' THEN array_to_string(c.reloptions, ', ') END
                 FROM pg_class c WHERE c.oid = {table}"
            ))
            .await?;
        let Some(properties) = properties.first() else { return Ok(Vec::new()) };

        let columns = self.postgres_columns(&format!("a.attrelid = {table}")).await?;
        let (partition_key, bound, parents) = (text(properties, 1), text(properties, 2), text(properties, 3));
        let mut own_constraints = Vec::new();
        let definition = match kind {
            TableKind::View => {
                let options = optional(properties, 7).map(|options| format!(" WITH ({options})")).unwrap_or_default();
                format!("CREATE VIEW {name}{options} AS\n{}", text(properties, 4).trim_end_matches(';'))
            }
            TableKind::MaterializedView => {
                format!("CREATE MATERIALIZED VIEW {name} AS\n{}", text(properties, 4).trim_end_matches(';'))
            }
            TableKind::Table | TableKind::ForeignTable => {
                let what = match (kind, text(properties, 0).as_str()) {
                    (TableKind::ForeignTable, _) => "FOREIGN TABLE",
                    (_, "u") => "UNLOGGED TABLE",
                    _ => "TABLE",
                };
                // The sequence of such a column belongs to it, and only comes back with this word.
                let serials = self
                    .rows(&format!(
                        "SELECT quote_ident(a.attname), CASE q.seqtypid WHEN 'int2'::regtype THEN 'smallserial'
                                WHEN 'int4'::regtype THEN 'serial' ELSE 'bigserial' END
                         FROM pg_depend o JOIN pg_sequence q ON q.seqrelid = o.objid
                         JOIN pg_attribute a ON a.attrelid = o.refobjid AND a.attnum = o.refobjsubid
                         JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum
                         WHERE o.classid = 'pg_class'::regclass AND o.refclassid = 'pg_class'::regclass
                             AND o.refobjid = {table} AND o.deptype = 'a' AND q.seqtypid = a.atttypid AND a.attnotnull
                             AND (q.seqstart, q.seqincrement, q.seqmin, q.seqcache, q.seqcycle) = (1, 1, 1, 1, false)
                             AND pg_get_expr(d.adbin, d.adrelid)
                                 = format('nextval(%L::regclass)', o.objid::regclass)"
                    ))
                    .await?;
                let serial = |row: &Vec<Value>| serials.iter().find(|serial| text(serial, 0) == text(row, 0));
                let column = |row: &Vec<Value>| match serial(row) {
                    Some(serial) => format!("{} {}", text(serial, 0), text(serial, 1)),
                    None => postgres_column(row),
                };
                let mut lines: Vec<String> = columns.iter().map(column).collect();
                // Since version 18 `NOT NULL` is a constraint too. It is already next to
                // its column.
                let constraints = self
                    .rows(&format!(
                        "SELECT quote_ident(conname), pg_get_constraintdef(oid, true),
                                (conislocal AND COALESCE(to_jsonb(k) ->> 'conparentid', '0') = '0')::int
                         FROM pg_constraint k WHERE conrelid = {table} AND contype NOT IN ('t', 'n')
                         ORDER BY position(contype::text IN 'pufcx'), conname"
                    ))
                    .await?;
                let constraint = |row: &Vec<Value>| format!("CONSTRAINT {} {}", text(row, 0), text(row, 1));
                lines.extend(constraints.iter().map(constraint));
                let lines: Vec<String> = lines.into_iter().map(|line| format!("    {line}")).collect();

                let mut sql = format!("CREATE {what} {name} (\n{}\n)", lines.join(",\n"));
                if !bound.is_empty() {
                    sql = format!("CREATE {what} {name} PARTITION OF {parents} {bound}");
                    let own = constraints.iter().filter(|row| text(row, 2) == "1");
                    own_constraints.extend(own.map(|row| format!("ALTER TABLE {name} ADD {}", constraint(row))));
                } else if !parents.is_empty() {
                    sql.push_str(&format!("\nINHERITS ({parents})"));
                }
                if !partition_key.is_empty() {
                    sql.push_str(&format!("\nPARTITION BY {partition_key}"));
                }
                if let Some(server) = optional(properties, 6) {
                    sql.push_str(&format!("\n{server}"));
                }
                sql
            }
        };

        let mut statements = vec![definition];
        statements.append(&mut own_constraints);
        // Constraints bring their own index, and partitions get those of their parent.
        // Triggers of foreign keys are internal.
        let index = postgres_index("pg_get_indexdef(i.indexrelid)");
        let more = format!(
            "SELECT {index} FROM pg_index i
             WHERE i.indrelid = {table} AND NOT EXISTS (
                 SELECT 1 FROM pg_constraint k WHERE k.conindid = i.indexrelid AND k.contype IN ('p', 'u', 'x'))
                 AND NOT EXISTS (SELECT 1 FROM pg_inherits h WHERE h.inhrelid = i.indexrelid)
             UNION ALL
             SELECT pg_get_triggerdef(t.oid, true) FROM pg_trigger t
             WHERE t.tgrelid = {table} AND NOT t.tgisinternal
                 AND COALESCE(to_jsonb(t) ->> 'tgparentid', '0') = '0'"
        );
        statements.extend(self.rows(&more).await?.iter().map(|row| text(row, 0)));

        let kind = match kind {
            TableKind::View => "VIEW",
            TableKind::MaterializedView => "MATERIALIZED VIEW",
            TableKind::Table => "TABLE",
            TableKind::ForeignTable => "FOREIGN TABLE",
        };
        let comment = |on: String, comment: String| format!("COMMENT ON {on} IS {}", quote(&comment));
        statements.extend(optional(properties, 5).map(|about| comment(format!("{kind} {name}"), about)));
        let of_columns = columns
            .iter()
            .filter_map(|row| Some(comment(format!("COLUMN {name}.{}", text(row, 0)), optional(row, 7)?)));
        statements.extend(of_columns);
        Ok(statements)
    }

    async fn postgres_routine(&mut self, object: &DbObject, arguments: &str) -> Result<Vec<String>> {
        let quote = |text: &str| literal(Engine::Postgres, &Value::Text(text.to_owned()));
        let sql = format!(
            "SELECT pg_get_functiondef(p.oid), obj_description(p.oid, 'pg_proc')
             FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
             WHERE n.nspname = {} AND p.proname = {} AND pg_get_function_identity_arguments(p.oid) = {}",
            quote(&object.schema),
            quote(&object.name),
            quote(arguments)
        );
        let Some(row) = self.rows(&sql).await?.pop() else { return Ok(Vec::new()) };
        let (kind, name) = (keyword(self.engine(), &object.kind), signature(self.engine(), object));
        let comment = optional(&row, 1).map(|about| format!("COMMENT ON {kind} {name} IS {}", quote(&about)));
        Ok(std::iter::once(text(&row, 0)).chain(comment).collect())
    }

    // ------------------------------------------------------------------------
    // MySQL and SQLite keep the SQL
    // ------------------------------------------------------------------------

    async fn mysql_object(&mut self, object: &DbObject, kind: &ObjectKind) -> Result<Vec<String>> {
        let engine = Engine::Mysql;
        let name = qualified(engine, &object.schema, &object.name);
        // The SQL is in another column for each kind of object.
        let (what, column) = match kind {
            ObjectKind::Table(kind) if kind.is_view() => ("VIEW", 1),
            ObjectKind::Table(_) => ("TABLE", 1),
            ObjectKind::Routine { kind: RoutineKind::Function, .. } => ("FUNCTION", 2),
            ObjectKind::Routine { kind: RoutineKind::Procedure, .. } => ("PROCEDURE", 2),
            ObjectKind::Other { .. } => return Ok(Vec::new()),
        };
        let created = self.rows(&format!("SHOW CREATE {what} {name}")).await?;
        let mut statements = Vec::new();
        for row in &created {
            // The server only shows the body of a routine to those who may see it.
            let sql = optional(row, column);
            statements.push(sql.ok_or_else(|| DbError::query("This user may not see the definition"))?);
        }
        if what == "TABLE" {
            let quote = |text: &str| literal(engine, &Value::Text(text.to_owned()));
            let triggers = format!(
                "SELECT TRIGGER_NAME FROM information_schema.TRIGGERS
                 WHERE EVENT_OBJECT_SCHEMA = {} AND EVENT_OBJECT_TABLE = {}
                 ORDER BY ACTION_TIMING, EVENT_MANIPULATION, ACTION_ORDER",
                quote(&object.schema),
                quote(&object.name)
            );
            for trigger in self.rows(&triggers).await? {
                let name = qualified(engine, &object.schema, &text(&trigger, 0));
                let created = self.rows(&format!("SHOW CREATE TRIGGER {name}")).await?;
                statements.extend(created.iter().map(|row| text(row, 2)));
            }
        }
        Ok(statements)
    }

    /// What [`change::rename_with_text`](crate::change::rename_with_text) needs.
    pub async fn module_text(&mut self, object: &DbObject) -> Result<ModuleText> {
        let DbObject { schema, name, .. } = object;
        let sql = self.mssql_module(schema, name).await?;
        let sql = sql.ok_or_else(|| DbError::query(format!("{name} does not exist any more")))?;
        let parts = self.mssql_parts(schema, name).await?.into_iter();
        let indexes = parts.filter(|part| part.kind == crate::structure::PartKind::Index).map(|part| part.sql);
        Ok(ModuleText { sql, indexes: indexes.collect() })
    }

    async fn mssql_object(&mut self, object: &DbObject, kind: &ObjectKind) -> Result<Vec<String>> {
        let DbObject { schema, name, .. } = object;
        let (sql, parts) = match kind {
            ObjectKind::Table(kind) if !kind.is_view() => {
                let Some(table) = self.mssql_tables(schema, Some(name)).await?.pop() else { return Ok(Vec::new()) };
                (table.sql, table.parts)
            }
            kind => {
                let Some(sql) = self.mssql_module(schema, name).await? else { return Ok(Vec::new()) };
                let is_view = matches!(kind, ObjectKind::Table(_));
                (sql, if is_view { self.mssql_parts(schema, name).await? } else { Vec::new() })
            }
        };
        let path = crate::change::path(Engine::SqlServer, schema, name);
        let parts = parts.iter().filter(|part| part.kind != crate::structure::PartKind::Counter);
        Ok(std::iter::once(sql).chain(parts.filter_map(|part| part.statement(&path))).collect())
    }

    async fn sqlite_table(&mut self, object: &DbObject) -> Result<Vec<String>> {
        let engine = Engine::Sqlite;
        // Indexes that SQLite made by itself, for a UNIQUE column, have no SQL.
        let sql = format!(
            "SELECT sql FROM {} WHERE tbl_name = {} COLLATE NOCASE AND sql IS NOT NULL
             ORDER BY type NOT IN ('table', 'view'), type, name",
            qualified(engine, &object.schema, "sqlite_master"),
            literal(engine, &Value::Text(object.name.clone()))
        );
        Ok(self.rows(&sql).await?.iter().map(|row| text(row, 0)).collect())
    }
}

/// The statements as one text.
pub fn as_script(engine: Engine, statements: &[String]) -> String {
    // Each of these has to be alone in its batch.
    let is_module = |sql: &String| ripgrip_sql::tsql::is_module(sql);
    if engine == Engine::SqlServer && statements.len() > 1 && statements.iter().any(is_module) {
        return statements.iter().map(|sql| format!("{}\nGO\n", sql.trim())).collect::<Vec<_>>().join("\n");
    }
    if engine == Engine::Oracle {
        return oracle_script(statements);
    }
    let ended = statements.iter().map(|sql| ended(engine, sql.trim().trim_end_matches(';')) + "\n");
    ended.collect::<Vec<_>>().join("\n")
}

/// With a semicolon, that a comment at the end must not swallow.
pub(crate) fn ended(engine: Engine, sql: &str) -> String {
    let last = tokenize(sql, engine.dialect()).last().map(|last| (last.kind, &sql[last.range()]));
    let is_open = matches!(last, Some((TokenKind::Comment, text)) if !text.ends_with("*/"));
    format!("{sql}{};", if is_open { "\n" } else { "" })
}

/// The definition of an index `i`. That of a partitioned table has to be made on its partitions too, or it stays
/// unusable.
pub(crate) fn postgres_index(definition: &str) -> String {
    format!(
        "(SELECT CASE own.relkind WHEN 'I' THEN overlay({definition} PLACING ''
                      FROM strpos({definition}, own.head) + length(own.head) - length('ONLY ') FOR length('ONLY '))
                  ELSE {definition} END
          FROM (SELECT oid, relkind, format('INDEX %I ON ONLY ', relname) AS head FROM pg_class) own
          WHERE own.oid = i.indexrelid)"
    )
}

impl Session {
    /// The columns of tables. Names come last once more, those of the table and of the column
    /// without quotes, and then how an identity column counts.
    pub(crate) async fn postgres_columns(&mut self, condition: &str) -> Result<Vec<Vec<Value>>> {
        let mut columns = self.rows(&postgres_columns(condition)).await?;
        // Servers that are too old for these columns do not have the catalog for the second question.
        if columns.iter().any(|row| !text(row, 5).is_empty()) {
            let counting: HashMap<(String, String), Value> = self
                .rows(&postgres_counting(condition))
                .await?
                .into_iter()
                .map(|mut row| ((text(&row, 0), text(&row, 1)), row.swap_remove(2)))
                .collect();
            for row in &mut columns {
                row.push(counting.get(&(text(row, 8), text(row, 9))).cloned().unwrap_or(Value::Null));
            }
        }
        Ok(columns)
    }
}

/// Only what is not as usual, as in `INCREMENT BY 10 START WITH 1000`.
fn postgres_counting(condition: &str) -> String {
    format!(
        "SELECT c.relname, a.attname, concat_ws(' ',
                CASE WHEN s.seqincrement <> 1 THEN 'INCREMENT BY ' || s.seqincrement END,
                CASE WHEN s.seqmin <> CASE WHEN s.seqincrement > 0 THEN 1 ELSE -l.most - 1 END
                     THEN 'MINVALUE ' || s.seqmin END,
                CASE WHEN s.seqmax <> CASE WHEN s.seqincrement > 0 THEN l.most ELSE -1 END
                     THEN 'MAXVALUE ' || s.seqmax END,
                CASE WHEN s.seqstart <> CASE WHEN s.seqincrement > 0 THEN s.seqmin ELSE s.seqmax END
                     THEN 'START WITH ' || s.seqstart END,
                CASE WHEN s.seqcache <> 1 THEN 'CACHE ' || s.seqcache END,
                CASE WHEN s.seqcycle THEN 'CYCLE' END)
         FROM pg_sequence s
         CROSS JOIN LATERAL (SELECT CASE s.seqtypid WHEN 'int2'::regtype THEN 32767 WHEN 'int4'::regtype THEN 2147483647
                                         ELSE 9223372036854775807 END AS most) l
         JOIN pg_depend d ON d.classid = 'pg_class'::regclass AND d.objid = s.seqrelid
             AND d.refclassid = 'pg_class'::regclass AND d.deptype = 'i'
         JOIN pg_class c ON c.oid = d.refobjid
         JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum = d.refobjsubid
         WHERE {condition}"
    )
}

fn postgres_columns(condition: &str) -> String {
    format!(
        "SELECT quote_ident(a.attname), format_type(a.atttypid, a.atttypmod),
                (SELECT format('%s.%I', l.collnamespace::regnamespace, l.collname)
                 FROM pg_collation l WHERE l.oid = a.attcollation AND a.attcollation <> t.typcollation),
                a.attnotnull::int, pg_get_expr(d.adbin, d.adrelid),
                to_jsonb(a) ->> 'attidentity', to_jsonb(a) ->> 'attgenerated',
                col_description(a.attrelid, a.attnum), c.relname, a.attname
         FROM pg_attribute a
         JOIN pg_class c ON c.oid = a.attrelid
         JOIN pg_type t ON t.oid = a.atttypid
         LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum
         WHERE a.attnum > 0 AND NOT a.attisdropped AND {condition}
         ORDER BY c.relname, a.attnum"
    )
}

/// A row of [`Session::postgres_columns`]: name, type, collation, not null, default, identity, generated.
pub(crate) fn postgres_column(row: &Vec<Value>) -> String {
    let mut sql = format!("{} {}", text(row, 0), text(row, 1));
    if let Some(collation) = optional(row, 2) {
        sql.push_str(&format!(" COLLATE {collation}"));
    }
    let expression = text(row, 4);
    match (text(row, 5).as_str(), text(row, 6).as_str()) {
        ("a", _) => sql.push_str(" GENERATED ALWAYS AS IDENTITY"),
        ("d", _) => sql.push_str(" GENERATED BY DEFAULT AS IDENTITY"),
        (_, "s") => sql.push_str(&format!(" GENERATED ALWAYS AS ({expression}) STORED")),
        (_, "v") => sql.push_str(&format!(" GENERATED ALWAYS AS ({expression}) VIRTUAL")),
        _ if !expression.is_empty() => sql.push_str(&format!(" DEFAULT {expression}")),
        _ => {}
    }
    if let Some(counting) = optional(row, 10).filter(|counting| !counting.is_empty()) {
        sql.push_str(&format!(" ({counting})"));
    }
    if text(row, 3) == "1" {
        sql.push_str(" NOT NULL");
    }
    sql
}
