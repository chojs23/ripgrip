//! What Amazon Redshift has in place of what newer versions of PostgreSQL know.
//!
//! It comes from PostgreSQL 8.0, and its system tables still have that form. They live on the leader
//! node, which takes no query that joins them with the views of Redshift itself. So those are separate
//! queries here.

use crate::{
    DbError, DbObject, Engine, ErrorKind, ObjectKind, Result, RoutineKind, Session, TableKind, Value,
    catalog::{Assembler, CatalogQueries, POSTGRES_SCHEMAS, Row, Scope, optional, text},
    change::{path, signature},
    edit::literal,
};

const OWN: &str = "n.nspname !~ '^pg_' AND n.nspname NOT IN ('information_schema', 'catalog_history')";

/// The number of columns that a key can have. There is no `unnest`, so keys are read place by place.
const PLACES: &str = "generate_series(1, 32) s (place)";

/// Numbers a column by itself. The catalog has this as a default, with the numbers of the table inside.
const IDENTITY: &str = r#"'^("identity"|default_identity)'"#;

pub(crate) fn catalog(scope: &Scope<'_>) -> CatalogQueries {
    let in_schema = scope.visible(OWN, "n.nspname");
    let visible = scope.of_tables(&in_schema, "c.relname");
    CatalogQueries {
        schemas: scope.schemas(OWN, "n.nspname", POSTGRES_SCHEMAS),
        default_schema: "SELECT current_schema()".into(),
        // A materialized view is a view there, and the table with its rows is next to it.
        tables: format!(
            "SELECT n.nspname, c.relname,
                    CASE WHEN c.relkind <> 'v' THEN 'table'
                         WHEN pg_get_viewdef(c.oid) ILIKE '%create materialized view%' THEN 'matview'
                         ELSE 'view' END,
                    o.description
             FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
             LEFT JOIN pg_description o
                 ON o.objoid = c.oid AND o.objsubid = 0 AND o.classoid = 'pg_class'::regclass::oid
             WHERE c.relkind IN ('r', 'v') AND c.relname !~ '^mv_tbl__.*__[0-9]+$' AND {visible}
             ORDER BY 1, 2"
        ),
        columns: format!(
            "SELECT n.nspname, c.relname, a.attname, format_type(a.atttypid, a.atttypmod),
                    CASE WHEN a.attnotnull THEN 1 ELSE 0 END, CASE WHEN k.attnum IS NULL THEN 0 ELSE 1 END, 0,
                    CASE WHEN pg_get_expr(d.adbin, d.adrelid) !~ {IDENTITY} THEN pg_get_expr(d.adbin, d.adrelid) END,
                    o.description, CASE WHEN pg_get_expr(d.adbin, d.adrelid) ~ {IDENTITY} THEN 1 ELSE 0 END
             FROM pg_attribute a
             JOIN pg_class c ON c.oid = a.attrelid
             JOIN pg_namespace n ON n.oid = c.relnamespace
             LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum
             LEFT JOIN (SELECT p.conrelid, p.conkey[s.place] AS attnum
                        FROM pg_constraint p, {PLACES} WHERE p.contype = 'p') k
                 ON k.conrelid = a.attrelid AND k.attnum = a.attnum
             LEFT JOIN pg_description o
                 ON o.objoid = a.attrelid AND o.objsubid = a.attnum AND o.classoid = 'pg_class'::regclass::oid
             WHERE a.attnum > 0 AND NOT a.attisdropped AND c.relkind IN ('r', 'v') AND {visible}
             ORDER BY c.oid, a.attnum"
        ),
        // There are only the constraints. Nothing checks them, but the planner believes them.
        indexes: format!(
            "SELECT n.nspname, c.relname, k.conname, 1, a.attname, 1, 0
             FROM pg_constraint k
             JOIN pg_class c ON c.oid = k.conrelid
             JOIN pg_namespace n ON n.oid = c.relnamespace
             CROSS JOIN {PLACES}
             JOIN pg_attribute a ON a.attrelid = k.conrelid AND a.attnum = k.conkey[s.place]
             WHERE k.contype IN ('p', 'u') AND {visible}
             ORDER BY n.nspname, c.relname, k.conname, s.place"
        ),
        foreign_keys: format!(
            "SELECT n.nspname, c.relname, k.conname, a.attname, tn.nspname, tc.relname, ta.attname
             FROM pg_constraint k
             JOIN pg_class c ON c.oid = k.conrelid
             JOIN pg_namespace n ON n.oid = c.relnamespace
             JOIN pg_class tc ON tc.oid = k.confrelid
             JOIN pg_namespace tn ON tn.oid = tc.relnamespace
             CROSS JOIN {PLACES}
             JOIN pg_attribute a ON a.attrelid = k.conrelid AND a.attnum = k.conkey[s.place]
             JOIN pg_attribute ta ON ta.attrelid = k.confrelid AND ta.attnum = k.confkey[s.place]
             WHERE k.contype = 'f' AND {visible}
             ORDER BY n.nspname, c.relname, k.conname, s.place"
        ),
        routines: Some(format!(
            "SELECT n.nspname, p.proname, oidvectortypes(p.proargtypes), CASE WHEN p.prokind = 'p' THEN 1 ELSE 0 END
             FROM pg_proc_info p JOIN pg_namespace n ON n.oid = p.pronamespace
             WHERE {in_schema} ORDER BY 1, 2, 3"
        )),
        databases: Some(
            "SELECT datname FROM pg_database
             WHERE datname = current_database()
                OR datallowconn AND NOT datistemplate
                   AND datname NOT IN ('padb_harvest', 'awsdatacatalog', 'sys:internal')
             ORDER BY datname <> current_database(), datname"
                .into(),
        ),
    }
}

/// The tables and columns that lie outside, such as files in S3.
const EXTERNAL: [&str; 2] = [
    "SELECT schemaname, tablename, 'foreign' FROM svv_external_tables ORDER BY 1, 2",
    "SELECT schemaname, tablename, columnname, external_type,
            CASE WHEN is_nullable = 'false' THEN 1 ELSE 0 END, 0, 0
     FROM svv_external_columns ORDER BY schemaname, tablename, columnnum",
];

/// A view `WITH NO SCHEMA BINDING` finds its tables when it runs, so the catalog does not have its columns.
const LATE_BINDING: &str = "SELECT schemaname, tablename, columnname, columntype, 0, 0, 0
     FROM pg_get_late_binding_view_cols()
         v (schemaname name, tablename name, columnname name, columntype text, columnnum int)
     ORDER BY schemaname, tablename, columnnum";

impl Session {
    /// Adds what the system tables do not have. Any of this can fail for reasons that lie elsewhere: a view
    /// whose table is gone, or a catalog in AWS that this user may not read. The rest is still fine then.
    pub(crate) async fn add_redshift_extras(&mut self, assembler: &mut Assembler) -> Result<()> {
        let columns = self.rows_if_possible(LATE_BINDING).await?;
        assembler.more_columns(&columns);
        let has_external = self.rows_if_possible("SELECT 1 FROM svv_external_schemas LIMIT 1").await?;
        if !has_external.is_empty() {
            let [tables, columns] = EXTERNAL;
            assembler.tables(&self.rows_if_possible(tables).await?);
            assembler.more_columns(&self.rows_if_possible(columns).await?);
        }
        Ok(())
    }

    async fn rows_if_possible(&mut self, sql: &str) -> Result<Vec<Row>> {
        match self.rows(sql).await {
            Err(error) if error.kind == ErrorKind::Query => Ok(Vec::new()),
            rows => rows,
        }
    }

    /// Here the server has a statement for each kind of object, only not for functions.
    pub(crate) async fn redshift_object(&mut self, object: &DbObject) -> Result<Vec<String>> {
        let name = path(Engine::Redshift, &object.schema, &object.name);
        let signature = signature(Engine::Redshift, object);
        let (command, head) = match &object.kind {
            ObjectKind::Table(TableKind::ForeignTable) => (format!("SHOW EXTERNAL TABLE {name}"), None),
            ObjectKind::Table(TableKind::Table) => (format!("SHOW TABLE {name}"), None),
            ObjectKind::Table(TableKind::View) => (format!("SHOW VIEW {name}"), Some("VIEW")),
            ObjectKind::Table(TableKind::MaterializedView) => (format!("SHOW VIEW {name}"), Some("MATERIALIZED VIEW")),
            ObjectKind::Routine { kind: RoutineKind::Procedure, .. } => (format!("SHOW PROCEDURE {signature}"), None),
            ObjectKind::Routine { kind: RoutineKind::Function, arguments } => {
                return self.redshift_function(object, arguments).await;
            }
            ObjectKind::Other { .. } => return Ok(Vec::new()),
        };
        let lines: Vec<String> = self.rows(&command).await?.iter().map(|row| text(row, 0)).collect();
        let mut statements: Vec<String> = Some(lines.join("\n"))
            .filter(|sql| !sql.is_empty())
            .map(|sql| created(sql, head, &name))
            .into_iter()
            .collect();
        if let ObjectKind::Table(kind) = object.kind
            && kind != TableKind::ForeignTable
            && !statements.is_empty()
        {
            statements.extend(self.redshift_comments(object, kind, &name).await?);
        }
        Ok(statements)
    }

    async fn redshift_comments(&mut self, object: &DbObject, kind: TableKind, name: &str) -> Result<Vec<String>> {
        let engine = Engine::Redshift;
        let quote = |text: &str| literal(engine, &Value::Text(text.to_owned()));
        let comments = format!(
            "SELECT quote_ident(a.attname), o.description
             FROM pg_description o
             JOIN pg_class c ON c.oid = o.objoid AND o.classoid = 'pg_class'::regclass::oid
             JOIN pg_namespace n ON n.oid = c.relnamespace
             LEFT JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum = o.objsubid AND a.attnum > 0
             WHERE n.nspname = {} AND c.relname = {}
             ORDER BY o.objsubid",
            quote(&object.schema),
            quote(&object.name)
        );
        let what = if kind.is_view() { "VIEW" } else { "TABLE" };
        let comment = |row: &Row| {
            let on =
                optional(row, 0).map_or_else(|| format!("{what} {name}"), |column| format!("COLUMN {name}.{column}"));
            format!("COMMENT ON {on} IS {}", quote(&text(row, 1)))
        };
        Ok(self.rows(&comments).await?.iter().map(comment).collect())
    }

    async fn redshift_function(&mut self, object: &DbObject, arguments: &str) -> Result<Vec<String>> {
        let quote = |text: &str| literal(Engine::Redshift, &Value::Text(text.to_owned()));
        let function = format!(
            "SELECT array_to_string(p.proargnames, ','), format_type(p.prorettype, NULL),
                    CASE p.provolatile WHEN 'i' THEN 'IMMUTABLE' WHEN 's' THEN 'STABLE' ELSE 'VOLATILE' END,
                    l.lanname, p.prosrc
             FROM pg_proc_info p
             JOIN pg_namespace n ON n.oid = p.pronamespace
             JOIN pg_language l ON l.oid = p.prolang
             WHERE n.nspname = {} AND p.proname = {} AND oidvectortypes(p.proargtypes) = {}",
            quote(&object.schema),
            quote(&object.name),
            quote(arguments)
        );
        let name = path(Engine::Redshift, &object.schema, &object.name);
        let create = |row: &Row| {
            let names = text(row, 0);
            // Only those in Python have names for their arguments. In SQL, they are `$1` and so on.
            let mut names = names.split(',').map(str::trim);
            let arguments = arguments.split(", ").map(|kind| format!("{} {kind}", names.next().unwrap_or_default()));
            let arguments: Vec<String> = arguments.map(|argument| argument.trim().to_owned()).collect();
            let (returns, stability, language) = (text(row, 1), text(row, 2), text(row, 3));
            format!(
                "CREATE OR REPLACE FUNCTION {name}({})\nRETURNS {returns}\n{stability}\nAS $$\n{}\n$$ LANGUAGE {language}",
                arguments.join(", "),
                text(row, 4).trim_matches('\n')
            )
        };
        Ok(self.rows(&function).await?.iter().map(create).collect())
    }
}

/// For some views, the server only shows the query.
fn created(sql: String, head: Option<&str>, name: &str) -> String {
    let sql = sql.trim().trim_end_matches(';').to_owned();
    let is_whole = sql.get(..6).is_some_and(|word| word.eq_ignore_ascii_case("create"));
    match head {
        Some(what) if !is_whole => format!("CREATE {what} {name} AS\n{sql}"),
        _ => sql,
    }
}

/// Why nobody can log in like this, in the words of the driver.
pub(crate) fn explain_login(error: DbError) -> DbError {
    if !error.message.contains("authentication tag `13`") {
        return error;
    }
    DbError::new(
        ErrorKind::Auth,
        "Amazon Redshift keeps the password of this user as SHA-256, and ripgrip cannot log in with that. It can if \
         the password is kept as MD5, which a superuser can change with ALTER USER.",
    )
}
