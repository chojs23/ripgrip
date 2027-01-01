//! Oracle keeps the text of views and routines. The statements for tables are put together here from the system views.
//!
//! The server could write them too, but it takes seconds for each table, and only does it for one's own schema without
//! more rights. Only what would need a large part of its grammar, such as partitions, comes from there.

use std::collections::{HashMap, HashSet};

use ripgrip_sql::{Dialect, definition};

use super::{Kind, Object, Part, PartKind, Place, Structure};
use crate::{
    DbObject, Engine, ObjectKind, OtherKind, Result, RoutineKind, Session, TableKind,
    catalog::{Row, flag, optional, text},
    change::path,
    complete::identifier,
    oracle::{self, CHECKS, INDEXES, IS_COMPUTED, SEQUENCES, TABLES, TYPES, text_of},
};

const ENGINE: Engine = Engine::Oracle;

/// How a definition calls the objects: as from inside of their schema, or with it in front.
#[derive(Clone, Copy)]
struct Names<'a> {
    schema: &'a str,
    is_inside: bool,
}

impl Names<'_> {
    fn of(&self, name: &str) -> String {
        self.of_schema(self.schema, name)
    }

    fn of_schema(&self, schema: &str, name: &str) -> String {
        if self.is_inside && schema == self.schema { identifier(ENGINE, name) } else { path(ENGINE, schema, name) }
    }

    /// The condition for one object, or for all of the schema.
    fn only(&self, schema: &str, name: &str, wanted: Option<&str>) -> String {
        let own = format!("{schema} = {}", text_of(self.schema));
        wanted.map_or_else(|| own.clone(), |wanted| format!("{own} AND {name} = {}", text_of(wanted)))
    }
}

/// What is switched off, and what the statements for tables here have no words for.
pub(super) fn states(schema: &str, table: Option<&str>) -> String {
    let names = Names { schema, is_inside: true };
    format!(
        "SELECT 'disabled state of trigger ' || t.trigger_name || ' on ' || t.table_name
         FROM all_triggers t WHERE {} AND t.status = 'DISABLED' AND t.trigger_name NOT LIKE 'BIN$%'
         UNION ALL
         SELECT 'invisible column ' || c.column_name || ' of ' || c.table_name
         FROM all_tab_cols c
         WHERE {} AND c.hidden_column = 'YES' AND c.user_generated = 'YES' AND c.table_name NOT LIKE 'BIN$%'
         ORDER BY 1",
        names.only("t.owner", "t.table_name", table),
        names.only("c.owner", "c.table_name", table)
    )
}

/// A script ends these with a line of their own, as there are semicolons inside.
pub(crate) fn as_script(statements: &[String]) -> String {
    let ended = statements.iter().map(|sql| match ripgrip_sql::oracle::is_block(sql) {
        true => format!("{}\n/\n", sql.trim()),
        false => crate::ddl::ended(ENGINE, sql.trim().trim_end_matches(';')) + "\n",
    });
    ended.collect::<Vec<_>>().join("\n")
}

fn statements(names: Names<'_>, objects: &[Object]) -> Vec<String> {
    let all = objects.iter().flat_map(|object| {
        let parts = object.parts.iter().filter_map(|part| part.statement(&names.of(&object.name)));
        std::iter::once(object.sql.clone()).chain(parts)
    });
    all.filter(|sql| !sql.is_empty()).collect()
}

impl Session {
    pub(super) async fn oracle_structure(&mut self, structure: &mut Structure) -> Result<()> {
        let schema = structure.schema.name.clone();
        let names = Names { schema: &schema, is_inside: true };
        let mut parts = self.all_oracle_parts(names, None).await?;
        let mut take = |objects: Vec<Object>| {
            let with_parts = |mut object: Object| {
                object.parts.extend(parts.remove(&object.name).unwrap_or_default());
                object
            };
            objects.into_iter().map(with_parts).collect::<Vec<_>>()
        };
        let sequences = self.oracle_sequences(names, None).await?;
        let tables = take(self.oracle_tables(names, None).await?);
        let views = take(self.oracle_views(names, None).await?);
        structure.objects.extend(sequences.into_iter().chain(tables.into_iter().map(closed)).chain(views));

        let sources = self.oracle_sources(names, None, &["TYPE", "FUNCTION", "PROCEDURE"]).await?;
        for (kind, name, sql) in sources {
            let kind = match kind.as_str() {
                "TYPE" => Kind::Type,
                "FUNCTION" => Kind::Function,
                _ => Kind::Procedure,
            };
            structure.objects.push(Object::new(kind, name, sql));
        }
        let others = format!(
            "SELECT LOWER(o.object_type) || ' ' || o.object_name FROM all_objects o
             WHERE o.owner = {0} AND o.object_type IN ('PACKAGE', 'TYPE BODY', 'CLUSTER', 'DIMENSION', 'JAVA SOURCE')
             UNION ALL SELECT 'synonym ' || s.synonym_name FROM all_synonyms s WHERE s.owner = {0}
             UNION ALL SELECT 'partitions of ' || t.table_name FROM all_part_tables t
                       WHERE t.owner = {0} AND t.table_name NOT LIKE 'BIN$%'
             UNION ALL SELECT 'place of the external table ' || t.table_name FROM all_external_tables t WHERE t.owner = {0}
             ORDER BY 1",
            text_of(&schema)
        );
        structure.left_out.extend(self.rows(&others).await?.iter().map(|row| text(row, 0)));
        Ok(())
    }

    /// The object as statements, for the editor.
    pub(crate) async fn oracle_object(&mut self, object: &DbObject, kind: &ObjectKind) -> Result<Vec<String>> {
        let names = Names { schema: &object.schema, is_inside: false };
        let only = Some(object.name.as_str());
        let mut found = match kind {
            ObjectKind::Routine { kind, .. } => {
                let kind = if *kind == RoutineKind::Function { "FUNCTION" } else { "PROCEDURE" };
                let sources = self.oracle_sources(names, only, &[kind]).await?;
                return Ok(sources.into_iter().map(|(.., sql)| sql).collect());
            }
            ObjectKind::Table(TableKind::View | TableKind::MaterializedView) => self.oracle_views(names, only).await?,
            _ => self.oracle_tables(names, only).await?,
        };
        let Some(table) = found.first_mut() else { return Ok(Vec::new()) };
        table.parts.extend(self.oracle_parts(&object.schema, &object.name, false).await?);
        if !matches!(kind, ObjectKind::Table(TableKind::View | TableKind::MaterializedView)) {
            *table = closed(table.clone());
            if let Some(sql) = self.oracle_text_of_server(object).await {
                // It has all rules in it, except for the foreign keys.
                table.sql = sql;
                table.parts.retain(|part| !matches!(part.kind, PartKind::Key | PartKind::Check));
            }
        }
        Ok(statements(names, &found))
    }

    /// The text of the server for a table with partitions or an external one. `None` for all others, and if this login
    /// may not ask for it.
    async fn oracle_text_of_server(&mut self, object: &DbObject) -> Option<String> {
        let (schema, name) = (text_of(&object.schema), text_of(&object.name));
        let is_special = format!(
            "SELECT 1 FROM all_part_tables WHERE owner = {schema} AND table_name = {name}
             UNION ALL SELECT 1 FROM all_external_tables WHERE owner = {schema} AND table_name = {name}"
        );
        if self.rows(&is_special).await.ok()?.is_empty() {
            return None;
        }
        let set = |settings: &[(&str, bool)]| {
            let calls = settings.iter().map(|(name, value)| {
                format!("dbms_metadata.set_transform_param(dbms_metadata.session_transform, '{name}', {value});")
            });
            format!("BEGIN {} END;", calls.collect::<Vec<_>>().join(" "))
        };
        self.exec(&set(&[("SEGMENT_ATTRIBUTES", false), ("SQLTERMINATOR", false), ("REF_CONSTRAINTS", false)]))
            .await
            .ok()?;
        let found = self.rows(&format!("SELECT dbms_metadata.get_ddl('TABLE', {name}, {schema}) FROM dual")).await;
        // A console of the user would see the same settings.
        let _ = self.exec(&set(&[("DEFAULT", true)])).await;
        found.ok()?.first().map(|row| text(row, 0).trim().to_owned()).filter(|sql| !sql.is_empty())
    }

    pub(crate) async fn oracle_other(
        &mut self,
        object: &DbObject,
        kind: OtherKind,
        table: &str,
    ) -> Result<Vec<String>> {
        let names = Names { schema: &object.schema, is_inside: false };
        let only = Some(object.name.as_str());
        let kinds: &[&str] = match kind {
            OtherKind::Type => &["TYPE", "TYPE BODY"],
            OtherKind::Package => &["PACKAGE", "PACKAGE BODY"],
            OtherKind::Trigger => &["TRIGGER"],
            OtherKind::Sequence => {
                let found = self.oracle_sequences(names, only).await?;
                // The next number is a part of it here, as with the tools of Oracle.
                let sequence = |found: Object| {
                    let start =
                        found.parts.first().and_then(|part| part.sql.split_once(" RESTART")).map(|(_, sql)| sql);
                    found.sql + start.unwrap_or_default()
                };
                return Ok(found.into_iter().map(sequence).collect());
            }
            OtherKind::Check => {
                let parts = self.oracle_parts(&object.schema, table, false).await?;
                let check = parts.iter().find(|part| part.kind == PartKind::Check && part.known_as() == object.name);
                let add = |part: &Part| format!("ALTER TABLE {} ADD {}", names.of(table), part.sql);
                return Ok(check.map(add).into_iter().collect());
            }
            OtherKind::Synonym => {
                let sql = format!(
                    "SELECT s.table_owner, s.table_name, s.db_link FROM all_synonyms s WHERE {}",
                    names.only("s.owner", "s.synonym_name", only)
                );
                let synonym = |row: &Row| {
                    let name = text(row, 1);
                    let target = optional(row, 0)
                        .map_or_else(|| identifier(ENGINE, &name), |schema| path(ENGINE, &schema, &name));
                    let link = optional(row, 2).map(|link| format!("@{link}")).unwrap_or_default();
                    format!("CREATE SYNONYM {} FOR {target}{link}", names.of(&object.name))
                };
                return Ok(self.rows(&sql).await?.iter().map(synonym).collect());
            }
            OtherKind::Rule | OtherKind::Policy | OtherKind::Event | OtherKind::Extension => return Ok(Vec::new()),
        };
        let mut sources = self.oracle_sources(names, only, kinds).await?;
        sources.sort_by_key(|(kind, ..)| kinds.iter().position(|known| known == kind));
        let mut statements: Vec<String> = sources.into_iter().map(|(.., sql)| sql).collect();
        if kind == OtherKind::Trigger && !statements.is_empty() {
            let disabled = format!(
                "SELECT 1 FROM all_triggers t WHERE {} AND t.status = 'DISABLED'",
                names.only("t.owner", "t.trigger_name", only)
            );
            if !self.rows(&disabled).await?.is_empty() {
                statements.push(format!("ALTER TRIGGER {} DISABLE", names.of(&object.name)));
            }
        }
        Ok(statements)
    }

    // ------------------------------------------------------------------------
    // Tables and views
    // ------------------------------------------------------------------------

    /// Without the brackets and what stands inside of them, which [`closed`] adds from the parts.
    async fn oracle_tables(&mut self, names: Names<'_>, only: Option<&str>) -> Result<Vec<Object>> {
        let of_table = |alias: &str| names.only(&format!("{alias}.owner"), &format!("{alias}.table_name"), only);
        let nested = format!(
            "SELECT n.parent_table_name, n.parent_table_column, n.table_name FROM all_nested_tables n WHERE {}
             ORDER BY 1, 2",
            names.only("n.owner", "n.parent_table_name", only)
        );
        let nested = self.rows(&nested).await?;
        let sql = format!(
            "SELECT t.table_name, t.temporary, t.duration, t.iot_type, t.table_type_owner, t.table_type
             FROM {TABLES} AND m.mview_name IS NULL AND {} ORDER BY t.table_name",
            of_table("t")
        );
        let mut tables = Vec::new();
        for row in self.rows(&sql).await? {
            let name = text(&row, 0);
            let mut options = match (optional(&row, 4), optional(&row, 5)) {
                (Some(schema), Some(own)) => format!("OF {}", names.of_schema(&schema, &own)),
                _ => String::new(),
            };
            options += match text(&row, 2).as_str() {
                "SYS$SESSION" => " ON COMMIT PRESERVE ROWS",
                "SYS$TRANSACTION" => " ON COMMIT DELETE ROWS",
                _ if optional(&row, 3).is_some() => " ORGANIZATION INDEX",
                _ => "",
            };
            for nested in nested.iter().filter(|nested| text(nested, 0) == name) {
                let [column, table] = [1, 2].map(|index| identifier(ENGINE, &text(nested, index)));
                options += &format!(" NESTED TABLE {column} STORE AS {table}");
            }
            let mut table = Object::new(Kind::Table, name.clone(), names.of(&name));
            if !options.is_empty() {
                table.parts.push(Part::new(PartKind::Options, "", options.trim(), Place::Inside));
            }
            tables.push(table);
        }
        let places: HashMap<String, usize> =
            tables.iter().enumerate().map(|(place, table)| (table.name.clone(), place)).collect();

        let sql = format!(
            "SELECT c.table_name, c.column_name, {}, CASE c.nullable WHEN 'N' THEN 1 ELSE 0 END,
                    CASE WHEN p.column_name IS NULL THEN 0 ELSE 1 END,
                    {IS_COMPUTED},
                    CASE c.default_on_null WHEN 'YES' THEN 1 ELSE 0 END, i.generation_type, i.identity_options,
                    c.data_default, c.owner
             FROM all_tab_cols c
             LEFT JOIN (SELECT k.owner, k.table_name, x.column_name FROM {} AND k.status = 'ENABLED') p
                 ON p.owner = c.owner AND p.table_name = c.table_name AND p.column_name = c.column_name
             LEFT JOIN all_tab_identity_cols i
                 ON i.owner = c.owner AND i.table_name = c.table_name AND i.column_name = c.column_name
             WHERE c.hidden_column = 'NO' AND {} ORDER BY c.table_name, c.column_id",
            oracle::type_sql(),
            oracle::keys("'P'"),
            of_table("c")
        );
        let mut rows = self.rows(&sql).await?;
        self.complete_vectors(&mut rows, [10, 0, 1, 2]).await?;
        for row in rows {
            let Some(table) = places.get(&text(&row, 0)).map(|place| &mut tables[*place]) else { continue };
            // Otherwise its type says the columns, as in `CREATE TABLE places OF address`.
            if !table.parts(PartKind::Options).any(|part| part.sql.starts_with("OF ")) {
                table.parts.push(Part::new(PartKind::Column, text(&row, 1), column(&row), Place::Inside));
            }
        }
        Ok(tables)
    }

    async fn oracle_views(&mut self, names: Names<'_>, only: Option<&str>) -> Result<Vec<Object>> {
        let sql = format!(
            "SELECT c.table_name, c.column_name FROM all_tab_cols c
             WHERE c.hidden_column = 'NO' AND {} AND c.table_name IN (
                 SELECT v.view_name FROM all_views v WHERE v.owner = c.owner) ORDER BY c.table_name, c.column_id",
            names.only("c.owner", "c.table_name", only)
        );
        let mut columns: HashMap<String, Vec<String>> = HashMap::new();
        for row in self.rows(&sql).await? {
            columns.entry(text(&row, 0)).or_default().push(identifier(ENGINE, &text(&row, 1)));
        }
        let sql = format!(
            "SELECT v.view_name, v.text FROM all_views v WHERE {} ORDER BY v.view_name",
            names.only("v.owner", "v.view_name", only)
        );
        let view = |row: &Row| {
            let name = text(row, 0);
            // The names can be there and not in the query.
            let columns = columns.get(&name).map(|names| format!(" ({})", names.join(", "))).unwrap_or_default();
            let sql = format!("CREATE VIEW {}{columns} AS\n{}", names.of(&name), text(row, 1).trim());
            Object::new(Kind::View, name, sql)
        };
        let mut views: Vec<Object> = self.rows(&sql).await?.iter().map(view).collect();

        let sql = format!(
            "SELECT m.mview_name, m.build_mode, m.refresh_method, m.refresh_mode, m.rewrite_enabled, m.query
             FROM all_mviews m WHERE {} ORDER BY m.mview_name",
            names.only("m.owner", "m.mview_name", only)
        );
        let view = |row: &Row| {
            let name = text(row, 0);
            // Whether it was filled at once says nothing about what it is now.
            let build = if text(row, 1) == "PREBUILT" { "ON PREBUILT TABLE\n" } else { "" };
            let refresh = match (text(row, 2).as_str(), text(row, 3).as_str()) {
                ("NEVER", _) | (_, "NEVER") => "NEVER REFRESH".to_owned(),
                (method, mode @ ("COMMIT" | "STATEMENT")) => format!("REFRESH {method} ON {mode}"),
                (method, _) => format!("REFRESH {method} ON DEMAND"),
            };
            let rewrite = if text(row, 4) == "Y" { "\nENABLE QUERY REWRITE" } else { "" };
            let sql = format!(
                "CREATE MATERIALIZED VIEW {}\n{build}{refresh}{rewrite}\nAS {}",
                names.of(&name),
                text(row, 5).trim()
            );
            Object::new(Kind::MaterializedView, name, sql)
        };
        views.extend(self.rows(&sql).await?.iter().map(view));
        Ok(views)
    }

    /// What belongs to a table or a view besides its columns.
    pub(crate) async fn oracle_parts(&mut self, schema: &str, table: &str, is_inside: bool) -> Result<Vec<Part>> {
        let mut parts = self.all_oracle_parts(Names { schema, is_inside }, Some(table)).await?;
        Ok(parts.remove(table).unwrap_or_default())
    }

    /// Of all tables at once, as some of these system views take long for each question.
    async fn all_oracle_parts(&mut self, names: Names<'_>, only: Option<&str>) -> Result<HashMap<String, Vec<Part>>> {
        let mut parts: HashMap<String, Vec<Part>> = HashMap::new();
        let (own_indexes, of_rules) = self.oracle_indexes(names, only).await?;

        let sql = format!(
            "SELECT k.table_name, k.constraint_name, k.constraint_type, CASE k.generated WHEN 'USER NAME' THEN 0 ELSE 1 END,
                    k.status, k.validated, k.deferrable, k.deferred, k.delete_rule, k.r_owner, r.table_name, k.index_name,
                    x.column_name, y.column_name
             FROM all_constraints k
             JOIN all_cons_columns x ON x.owner = k.owner AND x.constraint_name = k.constraint_name
                 AND x.table_name = k.table_name
             LEFT JOIN all_constraints r ON r.owner = k.r_owner AND r.constraint_name = k.r_constraint_name
             LEFT JOIN all_cons_columns y ON y.owner = r.owner AND y.constraint_name = r.constraint_name
                 AND y.position = x.position
             WHERE {} AND k.constraint_type IN ('P', 'U', 'R') AND k.table_name NOT LIKE 'BIN$%'
             ORDER BY k.table_name, CASE k.constraint_type WHEN 'P' THEN 1 WHEN 'U' THEN 2 ELSE 3 END,
                      k.constraint_name, x.position",
            names.only("k.owner", "k.table_name", only)
        );
        let keys = self.rows(&sql).await?;
        // Views can have keys, and a nested table has one that nobody has made. Asked for together, these three take
        // the server five times as long.
        let sql = format!(
            "SELECT v.view_name, NULL FROM all_views v WHERE {}
             UNION ALL SELECT n.parent_table_name, n.parent_table_column FROM all_nested_tables n WHERE {}",
            names.only("v.owner", "v.view_name", only),
            names.only("n.owner", "n.parent_table_name", only)
        );
        let others: HashSet<(String, Option<String>)> =
            self.rows(&sql).await?.iter().map(|row| (text(row, 0), optional(row, 1))).collect();
        for columns in keys.chunk_by(|a, b| (&a[0], &a[1]) == (&b[0], &b[1])) {
            let row = &columns[0];
            let is_hidden = |row: &Row| {
                let (table, column) = (text(row, 0), text(row, 12));
                oracle::is_hidden(&column) || others.contains(&(table, Some(column)))
            };
            if others.contains(&(text(row, 0), None)) || columns.iter().any(is_hidden) {
                continue;
            }
            let name = text(row, 1);
            let list = |index: usize| {
                let names = columns.iter().map(|row| identifier(ENGINE, &text(row, index)));
                names.collect::<Vec<_>>().join(", ")
            };
            let (kind, mut rule, place) = match text(row, 2).as_str() {
                "P" => (PartKind::Key, format!("PRIMARY KEY ({})", list(12)), Place::Inside),
                "U" => (PartKind::Key, format!("UNIQUE ({})", list(12)), Place::Added),
                _ => {
                    let target = names.of_schema(&text(row, 9), &text(row, 10));
                    let deleted = match text(row, 8).as_str() {
                        "CASCADE" => " ON DELETE CASCADE",
                        "SET NULL" => " ON DELETE SET NULL",
                        _ => "",
                    };
                    let rule = format!("FOREIGN KEY ({}) REFERENCES {target} ({}){deleted}", list(12), list(13));
                    (PartKind::ForeignKey, rule, Place::Added)
                }
            };
            if text(row, 6) == "DEFERRABLE" {
                rule += if text(row, 7) == "DEFERRED" { " DEFERRABLE INITIALLY DEFERRED" } else { " DEFERRABLE" };
            }
            // An index that the rule has made itself has its name.
            if let Some(index) = of_rules.get(&text(row, 11)).filter(|_| text(row, 11) != name) {
                rule += &format!(" USING INDEX ({index})");
            }
            rule += state(&text(row, 4), &text(row, 5));
            parts.entry(text(row, 0)).or_default().push(named(kind, name, flag(row, 3), rule, place));
        }

        let sql = format!(
            "SELECT k.table_name, k.constraint_name, CASE k.generated WHEN 'USER NAME' THEN 0 ELSE 1 END, k.status,
                    k.validated, k.deferrable, k.deferred, k.search_condition
             FROM all_constraints k WHERE {CHECKS} AND {} ORDER BY k.table_name, k.constraint_name",
            names.only("k.owner", "k.table_name", only)
        );
        for row in self.rows(&sql).await? {
            let mut rule = format!("CHECK ({})", text(&row, 7).trim());
            if text(&row, 5) == "DEFERRABLE" {
                rule += if text(&row, 6) == "DEFERRED" { " DEFERRABLE INITIALLY DEFERRED" } else { " DEFERRABLE" };
            }
            rule += state(&text(&row, 3), &text(&row, 4));
            let part = named(PartKind::Check, text(&row, 1), flag(&row, 2), rule, Place::Added);
            parts.entry(text(&row, 0)).or_default().push(part);
        }

        for (table, name, sql) in own_indexes {
            parts.entry(table).or_default().push(Part::new(PartKind::Index, name, sql, Place::Apart));
        }

        let sql = format!(
            "SELECT t.trigger_name, t.table_name FROM all_triggers t
             WHERE {} AND t.table_owner = t.owner AND t.trigger_name NOT LIKE 'BIN$%'",
            names.only("t.owner", "t.table_name", only)
        );
        let tables: HashMap<String, String> =
            self.rows(&sql).await?.iter().map(|row| (text(row, 0), text(row, 1))).collect();
        if !tables.is_empty() {
            for (_, name, sql) in self.oracle_sources(names, None, &["TRIGGER"]).await? {
                let Some(table) = tables.get(&name) else { continue };
                let part = Part::new(PartKind::Trigger, name, sql, Place::Apart);
                parts.entry(table.clone()).or_default().push(part);
            }
        }

        // The table below a materialized view has a comment that nobody has written.
        let sql = format!(
            "SELECT c.table_name, NULL, c.comments, CASE c.table_type WHEN 'VIEW' THEN 2 ELSE 1 END, 0 FROM all_tab_comments c
             WHERE {} AND c.comments IS NOT NULL AND c.table_name NOT LIKE 'BIN$%'
                 AND c.table_name NOT IN (SELECT m.container_name FROM all_mviews m WHERE m.owner = c.owner)
             UNION ALL
             SELECT c.mview_name, NULL, c.comments, 3, 0 FROM all_mview_comments c
             WHERE {} AND c.comments IS NOT NULL AND c.comments NOT LIKE 'snapshot table for snapshot %'
             UNION ALL
             SELECT c.table_name, c.column_name, c.comments, 4, t.column_id FROM all_col_comments c
             JOIN all_tab_cols t ON t.owner = c.owner AND t.table_name = c.table_name AND t.column_name = c.column_name
             WHERE {} AND c.comments IS NOT NULL AND c.table_name NOT LIKE 'BIN$%'
             ORDER BY 1, 4, 5",
            names.only("c.owner", "c.table_name", only),
            names.only("c.owner", "c.mview_name", only),
            names.only("c.owner", "c.table_name", only)
        );
        for row in self.rows(&sql).await? {
            let (table, column) = (text(&row, 0), text(&row, 1));
            let on = match text(&row, 3).as_str() {
                "3" => format!("MATERIALIZED VIEW {}", names.of(&table)),
                "4" => format!("COLUMN {}.{}", names.of(&table), identifier(ENGINE, &column)),
                _ => format!("TABLE {}", names.of(&table)),
            };
            let sql = format!("COMMENT ON {on} IS {}", text_of(&text(&row, 2)));
            parts.entry(table).or_default().push(Part::new(PartKind::Comment, column, sql, Place::Apart));
        }
        Ok(parts)
    }

    /// Those that stand for themselves as table, name and SQL, and the SQL of those that are there for a rule by name.
    async fn oracle_indexes(
        &mut self,
        names: Names<'_>,
        only: Option<&str>,
    ) -> Result<(Vec<(String, String, String)>, HashMap<String, String>)> {
        let own = format!(
            "SELECT i.owner, i.index_name FROM all_indexes i WHERE {INDEXES} AND {}",
            names.only("i.table_owner", "i.table_name", only)
        );
        let sql = format!(
            "SELECT i.table_name, i.owner, i.index_name, i.uniqueness, i.index_type, i.visibility, i.ityp_owner,
                    i.ityp_name, i.parameters, p.locality, x.column_name, x.descend,
                    CASE WHEN w.index_name IS NULL THEN 0 ELSE 1 END, e.column_expression
             FROM all_indexes i
             JOIN all_ind_columns x ON x.index_owner = i.owner AND x.index_name = i.index_name
             LEFT JOIN all_ind_expressions e ON e.index_owner = i.owner AND e.index_name = i.index_name
                 AND e.column_position = x.column_position
             LEFT JOIN all_part_indexes p ON p.owner = i.owner AND p.index_name = i.index_name
             LEFT JOIN ({own}) w ON w.owner = i.owner AND w.index_name = i.index_name
             WHERE {} AND i.index_type NOT IN ('LOB', 'IOT - TOP', 'CLUSTER') AND i.table_name NOT LIKE 'BIN$%'
             ORDER BY i.table_name, i.index_name, x.column_position",
            names.only("i.table_owner", "i.table_name", only)
        );
        let (mut found, mut of_rules) = (Vec::new(), HashMap::new());
        for columns in self.rows(&sql).await?.chunk_by(|a, b| (&a[1], &a[2]) == (&b[1], &b[2])) {
            let row = &columns[0];
            let (table, name, kind) = (text(row, 0), text(row, 2), text(row, 4));
            let column = |row: &Row| {
                let sql = match optional(row, 13) {
                    // For a column that is sorted downwards, this is its name.
                    Some(expression) => plain(expression.trim()),
                    None => identifier(ENGINE, &text(row, 10)),
                };
                sql + if text(row, 11) == "DESC" { " DESC" } else { "" }
            };
            let what = match (text(row, 3).as_str(), kind.contains("BITMAP")) {
                ("UNIQUE", _) => "UNIQUE INDEX",
                (_, true) => "BITMAP INDEX",
                _ => "INDEX",
            };
            let mut sql = format!(
                "CREATE {what} {} ON {} ({})",
                names.of_schema(&text(row, 1), &name),
                names.of(&table),
                columns.iter().map(column).collect::<Vec<_>>().join(", ")
            );
            if let Some((owner, own)) = optional(row, 6).zip(optional(row, 7)) {
                sql += &format!(" INDEXTYPE IS {}", path(ENGINE, &owner, &own));
                if let Some(parameters) = optional(row, 8) {
                    sql += &format!(" PARAMETERS ({})", text_of(&parameters));
                }
            }
            if kind.ends_with("/REV") {
                sql += " REVERSE";
            }
            // The table of a schema is without its partitions, so its indexes are too.
            if text(row, 9) == "LOCAL" && !names.is_inside {
                sql += " LOCAL";
            }
            if text(row, 5) == "INVISIBLE" {
                sql += " INVISIBLE";
            }
            match flag(row, 12) {
                true => found.push((table, name, sql)),
                false => _ = of_rules.insert(name, sql),
            }
        }
        Ok((found, of_rules))
    }

    // ------------------------------------------------------------------------
    // What stands for itself
    // ------------------------------------------------------------------------

    async fn oracle_sequences(&mut self, names: Names<'_>, only: Option<&str>) -> Result<Vec<Object>> {
        let sql = format!(
            "SELECT s.sequence_name, s.increment_by, s.min_value, s.max_value, s.cycle_flag, s.cache_size, s.order_flag,
                    s.last_number
             FROM all_sequences s WHERE {SEQUENCES} AND {} ORDER BY s.sequence_name",
            names.only("s.sequence_owner", "s.sequence_name", only)
        );
        let sequence = |row: &Row| {
            let name = text(row, 0);
            let mut sql = format!(
                "CREATE SEQUENCE {} INCREMENT BY {} MINVALUE {} MAXVALUE {}",
                names.of(&name),
                text(row, 1),
                text(row, 2),
                text(row, 3)
            );
            sql += if text(row, 4) == "Y" { " CYCLE" } else { "" };
            sql += &match text(row, 5).as_str() {
                "0" => " NOCACHE".to_owned(),
                size => format!(" CACHE {size}"),
            };
            sql += if text(row, 6) == "Y" { " ORDER" } else { "" };
            let counter = format!("ALTER SEQUENCE {} RESTART START WITH {}", names.of(&name), text(row, 7));
            let parts = vec![Part::new(PartKind::Counter, "", counter, Place::Apart)];
            Object { parts, ..Object::new(Kind::Sequence, name, sql) }
        };
        Ok(self.rows(&sql).await?.iter().map(sequence).collect())
    }

    /// Kind, name and SQL of what the server keeps as text.
    async fn oracle_sources(
        &mut self,
        names: Names<'_>,
        only: Option<&str>,
        kinds: &[&str],
    ) -> Result<Vec<(String, String, String)>> {
        let list = kinds.iter().map(|kind| text_of(kind)).collect::<Vec<_>>().join(", ");
        let sql = format!(
            "SELECT s.type, s.name, s.text FROM all_source s WHERE s.type IN ({list}) AND {} AND s.name NOT LIKE 'BIN$%'
                 AND (s.type NOT LIKE 'TYPE%' OR s.name IN (SELECT t.type_name FROM all_types t
                                                            WHERE t.owner = s.owner AND {TYPES}))
             ORDER BY s.type, s.name, s.line",
            names.only("s.owner", "s.name", only)
        );
        let rows = self.rows(&sql).await?;
        let source = |lines: &[Row]| {
            let (kind, name) = (text(&lines[0], 0), text(&lines[0], 1));
            let lines: String = lines.iter().map(|row| text(row, 2)).collect();
            let sql = format!("CREATE OR REPLACE {}", lines.trim_matches(['\0', '\n', '\r', ' ', '\t']));
            // It names its schema only if its author did.
            let head = definition(&sql, Dialect::Oracle);
            let sql = head.map_or_else(
                || sql.clone(),
                |head| {
                    // Where the schema was, the server keeps spaces.
                    let (start, end) = (sql[..head.name.start].trim_end_matches(' '), &sql[head.name.end..]);
                    format!("{start} {}{end}", names.of(&name))
                },
            );
            (kind, name, sql)
        };
        Ok(rows.chunk_by(|a, b| (&a[0], &a[1]) == (&b[0], &b[1])).map(source).collect())
    }
}

/// Puts the lines of a table into its definition, which is only its name so far.
fn closed(mut table: Object) -> Object {
    let inside = table.parts.iter().filter(|part| part.place == Place::Inside && part.kind != PartKind::Options);
    let lines: Vec<String> = inside.map(|part| format!("    {}", part.sql)).collect();
    let body = if lines.is_empty() { String::new() } else { format!(" (\n{}\n)", lines.join(",\n")) };
    let options = table.parts(PartKind::Options).map(|part| part.sql.as_str()).collect::<Vec<_>>().join(" ");
    table.sql = oracle::table_sql(&table.sql, &body, &options);
    table
}

/// What can have a name of its own, or one that the server made up.
fn named(kind: PartKind, name: String, is_made_up: bool, rule: String, place: Place) -> Part {
    if is_made_up {
        return Part { made_up_name: Some(name), ..Part::new(kind, rule.clone(), rule, place) };
    }
    let sql = format!("CONSTRAINT {} {rule}", identifier(ENGINE, &name));
    Part::new(kind, name, sql, place)
}

fn state(status: &str, validated: &str) -> &'static str {
    match (status, validated) {
        ("DISABLED", "VALIDATED") => " DISABLE VALIDATE",
        ("DISABLED", _) => " DISABLE",
        (_, "NOT VALIDATED") => " NOVALIDATE",
        _ => "",
    }
}

/// The server writes `"TOTAL"` and `TRUNC("PLACED")`.
fn plain(expression: &str) -> String {
    let tokens = ripgrip_sql::tokenize(expression, Dialect::Oracle);
    let plain = |token: ripgrip_sql::Token| match &expression[token.range()] {
        name if token.kind == ripgrip_sql::TokenKind::QuotedIdent => identifier(ENGINE, &ripgrip_sql::unquote(name)),
        text => text.to_owned(),
    };
    tokens.into_iter().map(plain).collect()
}

/// The row is one of [`Session::oracle_tables`].
fn column(row: &Row) -> String {
    let mut sql = format!("{} {}", identifier(ENGINE, &text(row, 1)), text(row, 2));
    let default = text(row, 9);
    let (default, on_null) = (default.trim(), if flag(row, 6) { " ON NULL" } else { "" });
    let identity = optional(row, 7);
    if flag(row, 5) {
        sql += &format!(" GENERATED ALWAYS AS ({default}) VIRTUAL");
    } else if let Some(generation) = &identity {
        sql += &format!(" GENERATED {generation}{on_null} AS IDENTITY{}", identity_options(&text(row, 8)));
    } else if !default.is_empty() {
        sql += &format!(" DEFAULT{on_null} {default}");
    }
    // A primary key and a numbered column say this already.
    if flag(row, 3) && !flag(row, 4) && identity.is_none() {
        sql += " NOT NULL";
    }
    sql
}

/// From `START WITH: 1, INCREMENT BY: 2, …`, without what is the usual. Where it starts changes with the rows.
fn identity_options(options: &str) -> String {
    let step = options.split(", ").find_map(|option| option.strip_prefix("INCREMENT BY: "));
    step.filter(|step| *step != "1").map(|step| format!(" (INCREMENT BY {step})")).unwrap_or_default()
}
