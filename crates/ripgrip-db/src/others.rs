//! What a database has besides tables, views and routines, such as triggers and sequences.

use ripgrip_sql::tsql;
use serde::{Deserialize, Serialize};

use crate::{
    DbError, DbObject, Engine, ObjectKind, Result, Session, Value,
    catalog::{MSSQL_TYPE, Scope, optional, text},
    change::path,
    complete::identifier,
    edit::{literal, qualified, quote},
    oracle,
    structure::{Kind, PartKind, Structure},
};

/// The order is that of the explorer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum OtherKind {
    Check,
    Trigger,
    Rule,
    Policy,
    Sequence,
    Type,
    Synonym,
    Event,
    Extension,
    /// Several routines of MariaDB or Oracle under one name.
    Package,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Other {
    pub kind: OtherKind,
    pub name: String,
    /// The one that it belongs to. Empty for something that stands by itself.
    pub table: String,
    /// Such as `BEFORE INSERT`, as SQL.
    pub detail: String,
    pub is_disabled: bool,
}

impl OtherKind {
    /// What an engine has.
    pub fn of(engine: Engine, is_mariadb: bool) -> &'static [Self] {
        use OtherKind::*;
        match engine {
            Engine::Postgres => &[Check, Trigger, Rule, Policy, Sequence, Type, Extension],
            Engine::Cockroach => &[Check, Trigger, Policy, Sequence, Type],
            Engine::Mysql if is_mariadb => &[Check, Trigger, Sequence, Event, Package],
            Engine::Mysql => &[Check, Trigger, Event],
            Engine::SqlServer => &[Check, Trigger, Sequence, Type, Synonym],
            Engine::Oracle => &[Check, Trigger, Sequence, Type, Synonym, Package],
            Engine::Sqlite => &[Trigger],
            Engine::DuckDb => &[Check, Trigger, Sequence, Type],
            Engine::Redshift | Engine::ClickHouse | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => &[],
        }
    }

    pub fn belongs_to_table(self) -> bool {
        matches!(self, Self::Check | Self::Trigger | Self::Rule | Self::Policy)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Check => "Check",
            Self::Trigger => "Trigger",
            Self::Rule => "Rule",
            Self::Policy => "Policy",
            Self::Sequence => "Sequence",
            Self::Type => "Type",
            Self::Synonym => "Synonym",
            Self::Event => "Event",
            Self::Extension => "Extension",
            Self::Package => "Package",
        }
    }

    pub(crate) fn keyword(self) -> &'static str {
        match self {
            Self::Check => "CONSTRAINT",
            Self::Trigger => "TRIGGER",
            Self::Rule => "RULE",
            Self::Policy => "POLICY",
            Self::Sequence => "SEQUENCE",
            Self::Type => "TYPE",
            Self::Synonym => "SYNONYM",
            Self::Event => "EVENT",
            Self::Extension => "EXTENSION",
            Self::Package => "PACKAGE",
        }
    }

    fn from_keyword(word: &str) -> Option<Self> {
        let all = [
            Self::Check,
            Self::Trigger,
            Self::Rule,
            Self::Policy,
            Self::Sequence,
            Self::Type,
            Self::Synonym,
            Self::Event,
            Self::Extension,
            Self::Package,
        ];
        all.into_iter().find(|kind| kind.keyword() == word)
    }
}

impl Other {
    pub fn object(&self, schema: &str) -> DbObject {
        let kind = ObjectKind::Other { kind: self.kind, table: self.table.clone() };
        DbObject { schema: schema.to_owned(), name: self.name.clone(), kind }
    }
}

// ----------------------------------------------------------------------------
// The catalog
// ----------------------------------------------------------------------------

/// One of the rows of [`queries`], without the schema in front.
pub(crate) fn read(row: &Vec<Value>) -> Option<Other> {
    Some(Other {
        kind: OtherKind::from_keyword(&text(row, 1))?,
        name: text(row, 2),
        table: text(row, 3),
        detail: text(row, 4),
        is_disabled: matches!(text(row, 5).as_str(), "1" | "true"),
    })
}

pub(crate) fn sort(others: &mut [Other]) {
    others.sort_by(|a, b| (a.kind, &a.name, &a.table).cmp(&(b.kind, &b.name, &b.table)));
}

/// `schema, keyword, name, table, detail, is_disabled`
///
/// These are several, as an older server does not know all of the system tables.
pub(crate) fn queries(scope: &Scope<'_>, schemas: &[String], is_mariadb: bool) -> Vec<String> {
    match scope.engine {
        Engine::Postgres | Engine::Cockroach => postgres(scope),
        Engine::Mysql => mysql(scope, is_mariadb),
        Engine::SqlServer => mssql(scope),
        Engine::Oracle => oracle::others(scope),
        Engine::Sqlite => schemas.iter().map(|schema| sqlite(schema)).collect(),
        Engine::DuckDb => duckdb(scope),
        Engine::Redshift | Engine::ClickHouse | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => Vec::new(),
    }
}

fn postgres(scope: &Scope<'_>) -> Vec<String> {
    let is_loaded = scope.is_loaded("n.nspname");
    let of_table = scope.of_tables(&is_loaded, "c.relname");
    let no_extension = |class: &str, id: &str| {
        format!(
            "NOT EXISTS (SELECT 1 FROM pg_depend x
                         WHERE x.classid = '{class}'::regclass AND x.objid = {id} AND x.deptype = 'e')"
        )
    };
    let mut queries = vec![
        format!(
            "SELECT n.nspname, 'CONSTRAINT', k.conname, c.relname, pg_get_constraintdef(k.oid, true), 0
             FROM pg_constraint k JOIN pg_class c ON c.oid = k.conrelid JOIN pg_namespace n ON n.oid = c.relnamespace
             WHERE k.contype = 'c' AND k.conislocal AND {of_table}"
        ),
        format!(
            "SELECT n.nspname, 'TRIGGER', t.tgname, c.relname,
                    CASE WHEN t.tgtype::int & 2 > 0 THEN 'BEFORE ' WHEN t.tgtype::int & 64 > 0 THEN 'INSTEAD OF '
                         ELSE 'AFTER ' END
                    || array_to_string(ARRAY[CASE WHEN t.tgtype::int & 4 > 0 THEN 'INSERT' END,
                                             CASE WHEN t.tgtype::int & 16 > 0 THEN 'UPDATE' END,
                                             CASE WHEN t.tgtype::int & 8 > 0 THEN 'DELETE' END,
                                             CASE WHEN t.tgtype::int & 32 > 0 THEN 'TRUNCATE' END], ' OR '),
                    (t.tgenabled = 'D')::int
             FROM pg_trigger t JOIN pg_class c ON c.oid = t.tgrelid JOIN pg_namespace n ON n.oid = c.relnamespace
             WHERE NOT t.tgisinternal{own} AND {of_table}",
            // Those of partitions belong to their parent. CockroachDB has none.
            own = match scope.engine {
                Engine::Postgres => " AND COALESCE(to_jsonb(t) ->> 'tgparentid', '0') = '0'",
                _ => "",
            }
        ),
        format!(
            "SELECT n.nspname, 'POLICY', y.polname, c.relname,
                    CASE y.polcmd WHEN 'r' THEN 'SELECT' WHEN 'a' THEN 'INSERT' WHEN 'w' THEN 'UPDATE'
                                  WHEN 'd' THEN 'DELETE' ELSE 'ALL' END, 0
             FROM pg_policy y JOIN pg_class c ON c.oid = y.polrelid JOIN pg_namespace n ON n.oid = c.relnamespace
             WHERE {of_table}"
        ),
        // Those of identity columns belong to their table.
        format!(
            "SELECT n.nspname, 'SEQUENCE', c.relname, '', format_type(s.seqtypid, NULL), 0
             FROM pg_sequence s JOIN pg_class c ON c.oid = s.seqrelid JOIN pg_namespace n ON n.oid = c.relnamespace
             WHERE {is_loaded} AND NOT EXISTS (
                 SELECT 1 FROM pg_depend d
                 WHERE d.classid = 'pg_class'::regclass AND d.objid = c.oid AND d.deptype IN ('i', 'e'))"
        ),
        format!(
            "SELECT n.nspname, 'TYPE', t.typname, '',
                    CASE t.typtype WHEN 'e' THEN 'ENUM' WHEN 'd' THEN format_type(t.typbasetype, t.typtypmod)
                                   WHEN 'r' THEN 'RANGE' END, 0
             FROM pg_type t JOIN pg_namespace n ON n.oid = t.typnamespace LEFT JOIN pg_class r ON r.oid = t.typrelid
             WHERE (t.typtype IN ('e', 'd', 'r') OR t.typtype = 'c' AND r.relkind = 'c') AND {is_loaded} AND {}",
            no_extension("pg_type", "t.oid")
        ),
    ];
    if scope.engine == Engine::Postgres {
        queries.push(format!(
            "SELECT n.nspname, 'RULE', r.rulename, c.relname,
                    CASE r.ev_type WHEN '1' THEN 'SELECT' WHEN '2' THEN 'UPDATE' WHEN '3' THEN 'INSERT'
                                   ELSE 'DELETE' END, (r.ev_enabled = 'D')::int
             FROM pg_rewrite r JOIN pg_class c ON c.oid = r.ev_class JOIN pg_namespace n ON n.oid = c.relnamespace
             WHERE r.rulename <> '_RETURN' AND {of_table}"
        ));
        queries.push(format!(
            "SELECT n.nspname, 'EXTENSION', e.extname, '', e.extversion, 0
             FROM pg_extension e JOIN pg_namespace n ON n.oid = e.extnamespace WHERE {is_loaded}"
        ));
    }
    queries
}

fn mysql(scope: &Scope<'_>, is_mariadb: bool) -> Vec<String> {
    let mut queries = vec![
        format!(
            "SELECT TRIGGER_SCHEMA, 'TRIGGER', TRIGGER_NAME, EVENT_OBJECT_TABLE,
                    CONCAT(ACTION_TIMING, ' ', EVENT_MANIPULATION), 0
             FROM information_schema.TRIGGERS WHERE {}",
            scope.of_tables(&scope.is_loaded("TRIGGER_SCHEMA"), "EVENT_OBJECT_TABLE")
        ),
        format!(
            "SELECT EVENT_SCHEMA, 'EVENT', EVENT_NAME, '',
                    IF(EVENT_TYPE = 'RECURRING', CONCAT('EVERY ', INTERVAL_VALUE, ' ', INTERVAL_FIELD),
                       CONCAT('AT ', EXECUTE_AT)), IF(STATUS = 'ENABLED', 0, 1)
             FROM information_schema.EVENTS WHERE {}",
            scope.is_loaded("EVENT_SCHEMA")
        ),
    ];
    queries.push(match is_mariadb {
        // Servers before 10.5 do not have the level.
        true => format!(
            "SELECT CONSTRAINT_SCHEMA, 'CONSTRAINT', CONSTRAINT_NAME, TABLE_NAME, CONCAT('CHECK (', CHECK_CLAUSE, ')'), 0
             FROM information_schema.CHECK_CONSTRAINTS WHERE LEVEL = 'Table' AND {}",
            scope.of_tables(&scope.is_loaded("CONSTRAINT_SCHEMA"), "TABLE_NAME")
        ),
        // A join of the two views compares each constraint with each other one, which takes 11 seconds for 2,000.
        false => format!(
            "SELECT own, 'CONSTRAINT', name, MAX(of_table), CONCAT('CHECK ', MAX(rule)), MAX(is_off)
             FROM (SELECT CONSTRAINT_SCHEMA AS own, CONSTRAINT_NAME AS name, TABLE_NAME AS of_table, NULL AS rule,
                          IF(ENFORCED = 'NO', 1, 0) AS is_off
                   FROM information_schema.TABLE_CONSTRAINTS WHERE CONSTRAINT_TYPE = 'CHECK' AND {}
                   UNION ALL
                   SELECT CONSTRAINT_SCHEMA, CONSTRAINT_NAME, NULL, CHECK_CLAUSE, 0
                   FROM information_schema.CHECK_CONSTRAINTS WHERE {}) x
             GROUP BY own, name HAVING MAX(of_table) IS NOT NULL AND MAX(rule) IS NOT NULL",
            scope.of_tables(&scope.is_loaded("TABLE_SCHEMA"), "TABLE_NAME"),
            scope.is_loaded("CONSTRAINT_SCHEMA")
        ),
    });
    if is_mariadb {
        queries.push(format!(
            "SELECT TABLE_SCHEMA, 'SEQUENCE', TABLE_NAME, '', '', 0
             FROM information_schema.TABLES WHERE TABLE_TYPE = 'SEQUENCE' AND {}",
            scope.is_loaded("TABLE_SCHEMA")
        ));
        queries.push(format!(
            "SELECT ROUTINE_SCHEMA, 'PACKAGE', ROUTINE_NAME, '', '', 0
             FROM information_schema.ROUTINES WHERE ROUTINE_TYPE = 'PACKAGE' AND {}",
            scope.is_loaded("ROUTINE_SCHEMA")
        ));
    }
    queries
}

fn mssql(scope: &Scope<'_>) -> Vec<String> {
    let is_loaded = scope.is_loaded("s.name");
    let of_schema = |table: &str| format!("sys.{table} t JOIN sys.schemas s ON s.schema_id = t.schema_id");
    // Its own length stands in the new type, and its name in the one below.
    let base = MSSQL_TYPE.replace("c.", "t.").replace("t.name", "b.name").replace("t.is_user", "b.is_user");
    vec![
        format!(
            "SELECT s.name, 'CONSTRAINT', t.name, OBJECT_NAME(t.parent_object_id), 'CHECK ' + t.definition,
                    CASE WHEN t.is_disabled = 1 THEN 1 ELSE 0 END
             FROM {} WHERE t.is_ms_shipped = 0 AND {}",
            of_schema("check_constraints"),
            scope.of_tables(&is_loaded, "OBJECT_NAME(t.parent_object_id)")
        ),
        format!(
            "SELECT s.name, 'TRIGGER', t.name, o.name,
                    CASE WHEN t.is_instead_of_trigger = 1 THEN 'INSTEAD OF ' ELSE 'AFTER ' END
                    + STUFF((SELECT ', ' + e.type_desc FROM sys.trigger_events e WHERE e.object_id = t.object_id
                             ORDER BY e.type FOR XML PATH('')), 1, 2, ''),
                    CASE WHEN t.is_disabled = 1 THEN 1 ELSE 0 END
             FROM sys.triggers t JOIN sys.objects o ON o.object_id = t.parent_id
             JOIN sys.schemas s ON s.schema_id = o.schema_id WHERE t.is_ms_shipped = 0 AND {}",
            scope.of_tables(&is_loaded, "o.name")
        ),
        format!(
            "SELECT s.name, 'SEQUENCE', t.name, '', TYPE_NAME(t.system_type_id), 0 FROM {} WHERE {is_loaded}",
            of_schema("sequences")
        ),
        format!(
            "SELECT s.name, 'TYPE', t.name, '', CASE WHEN t.is_table_type = 1 THEN 'TABLE' ELSE {base} END, 0
             FROM {} LEFT JOIN sys.types b ON b.user_type_id = t.system_type_id
             WHERE t.is_user_defined = 1 AND {is_loaded}",
            of_schema("types")
        ),
        format!(
            "SELECT s.name, 'SYNONYM', t.name, '', 'FOR ' + t.base_object_name, 0 FROM {} WHERE {is_loaded}",
            of_schema("synonyms")
        ),
    ]
}

fn duckdb(scope: &Scope<'_>) -> Vec<String> {
    let is_loaded = format!("database_name = current_database() AND {}", scope.is_loaded("schema_name"));
    let of_table = scope.of_tables(&is_loaded, "table_name");
    vec![
        format!(
            "SELECT schema_name, 'CONSTRAINT', constraint_name, table_name, constraint_text, 0
             FROM duckdb_constraints() WHERE constraint_type = 'CHECK' AND {of_table}"
        ),
        format!(
            "SELECT schema_name, 'TRIGGER', trigger_name, table_name, action_timing || ' ' || event_manipulation, 0
             FROM duckdb_triggers() WHERE {of_table}"
        ),
        format!(
            "SELECT schema_name, 'SEQUENCE', sequence_name, '', '', 0
             FROM duckdb_sequences() WHERE NOT temporary AND {is_loaded}"
        ),
        format!(
            "SELECT schema_name, 'TYPE', type_name, '', logical_type, 0
             FROM duckdb_types() WHERE NOT internal AND {is_loaded}"
        ),
    ]
}

fn sqlite(schema: &str) -> String {
    format!(
        "SELECT {}, 'TRIGGER', name, tbl_name, NULL, 0 FROM {} WHERE type = 'trigger'",
        literal(Engine::Sqlite, &Value::Text(schema.to_owned())),
        qualified(Engine::Sqlite, schema, "sqlite_master")
    )
}

// ----------------------------------------------------------------------------
// The SQL that creates one
// ----------------------------------------------------------------------------

impl Session {
    /// No statements if it does not exist.
    pub(crate) async fn other_object(
        &mut self,
        object: &DbObject,
        kind: OtherKind,
        table: &str,
    ) -> Result<Vec<String>> {
        match self.engine() {
            Engine::Postgres | Engine::Cockroach => self.postgres_other(object, kind, table).await,
            Engine::Mysql => self.mysql_other(object, kind, table).await,
            Engine::SqlServer => self.mssql_other(object, kind, table).await,
            Engine::Oracle => self.oracle_other(object, kind, table).await,
            Engine::Sqlite => {
                let sql = format!(
                    "SELECT sql FROM {} WHERE type = 'trigger' AND name = {}",
                    qualified(Engine::Sqlite, &object.schema, "sqlite_master"),
                    literal(Engine::Sqlite, &Value::Text(object.name.clone()))
                );
                Ok(self.rows(&sql).await?.iter().map(|row| text(row, 0)).collect())
            }
            Engine::DuckDb => self.duckdb_other(object, kind, table).await,
            Engine::Redshift | Engine::ClickHouse | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => {
                Ok(Vec::new())
            }
        }
    }

    async fn postgres_other(&mut self, object: &DbObject, kind: OtherKind, table: &str) -> Result<Vec<String>> {
        let engine = self.engine();
        let quoted = |text: &str| literal(engine, &Value::Text(text.to_owned()));
        let (schema, name) = (quoted(&object.schema), quoted(&object.name));
        let short = identifier(engine, &object.name);
        let table_path = path(engine, &object.schema, table);
        let of_table = format!(
            "JOIN pg_class c ON c.oid = o.{{}} JOIN pg_namespace n ON n.oid = c.relnamespace
             WHERE n.nspname = {schema} AND c.relname = {}",
            quoted(table)
        );
        let comment = |class: &str| {
            format!(
                "(SELECT format('COMMENT ON {} %I ON {} IS %L', {name}, d.description) FROM pg_description d
                  WHERE d.objoid = o.oid AND d.classoid = '{class}'::regclass)",
                kind.keyword(),
                table_path.replace('%', "%%").replace('\'', "''")
            )
        };
        let sql = match kind {
            OtherKind::Check => format!(
                "SELECT 'ALTER TABLE ' || {} || ' ADD CONSTRAINT ' || {} || ' ' || pg_get_constraintdef(o.oid, true), {}
                 FROM pg_constraint o {} AND o.conname = {name}",
                quoted(&table_path),
                quoted(&short),
                comment("pg_constraint"),
                of_table.replace("{}", "conrelid")
            ),
            OtherKind::Trigger if engine == Engine::Cockroach => {
                let on = format!("TRIGGER {short} ON {table_path}");
                return Ok(self.created(&on).await?.map(|sql| sql.trim_end_matches(';').to_owned()).into_iter().collect());
            }
            OtherKind::Trigger => format!(
                "SELECT pg_get_triggerdef(o.oid, true),
                        CASE o.tgenabled WHEN 'D' THEN {} WHEN 'R' THEN {} WHEN 'A' THEN {} END, {}
                 FROM pg_trigger o {} AND o.tgname = {name}",
                quoted(&format!("ALTER TABLE {table_path} DISABLE TRIGGER {short}")),
                quoted(&format!("ALTER TABLE {table_path} ENABLE REPLICA TRIGGER {short}")),
                quoted(&format!("ALTER TABLE {table_path} ENABLE ALWAYS TRIGGER {short}")),
                comment("pg_trigger"),
                of_table.replace("{}", "tgrelid")
            ),
            OtherKind::Rule => format!(
                "SELECT pg_get_ruledef(o.oid, true), CASE o.ev_enabled WHEN 'D' THEN {} END, {}
                 FROM pg_rewrite o {} AND o.rulename = {name}",
                quoted(&format!("ALTER TABLE {table_path} DISABLE RULE {short}")),
                comment("pg_rewrite"),
                of_table.replace("{}", "ev_class")
            ),
            OtherKind::Policy => format!(
                "SELECT {} || CASE WHEN o.polpermissive THEN '' ELSE E'\\n    AS RESTRICTIVE' END
                        || E'\\n    FOR ' || CASE o.polcmd WHEN 'r' THEN 'SELECT' WHEN 'a' THEN 'INSERT'
                                                        WHEN 'w' THEN 'UPDATE' WHEN 'd' THEN 'DELETE' ELSE 'ALL' END
                        || E'\\n    TO ' || COALESCE((SELECT string_agg(quote_ident(r.rolname), ', ' ORDER BY r.rolname)
                                                    FROM pg_roles r WHERE r.oid = ANY (o.polroles)), 'public')
                        || COALESCE(E'\\n    USING (' || pg_get_expr(o.polqual, o.polrelid, true) || ')', '')
                        || COALESCE(E'\\n    WITH CHECK (' || pg_get_expr(o.polwithcheck, o.polrelid, true) || ')', ''), {}
                 FROM pg_policy o {} AND o.polname = {name}",
                quoted(&format!("CREATE POLICY {short} ON {table_path}")),
                comment("pg_policy"),
                of_table.replace("{}", "polrelid")
            ),
            OtherKind::Extension => format!(
                "SELECT format('CREATE EXTENSION IF NOT EXISTS %I WITH SCHEMA %I VERSION %L', o.extname, n.nspname, o.extversion)
                 FROM pg_extension o JOIN pg_namespace n ON n.oid = o.extnamespace WHERE o.extname = {name}"
            ),
            OtherKind::Sequence | OtherKind::Type => return self.postgres_described(object, kind).await,
            OtherKind::Synonym | OtherKind::Event | OtherKind::Package => return Ok(Vec::new()),
        };
        let rows = self.rows(&sql).await?;
        let parts = rows.first().map(|row| (0..row.len()).filter_map(|index| optional(row, index)).collect());
        Ok(parts.unwrap_or_default())
    }

    /// The comparison of schemas already describes these, only as from inside of their schema.
    async fn postgres_described(&mut self, object: &DbObject, kind: OtherKind) -> Result<Vec<String>> {
        let engine = self.engine();
        let quoted = |text: &str| literal(engine, &Value::Text(text.to_owned()));
        let (alias, relation) = if kind == OtherKind::Type { ("t", "typ") } else { ("c", "rel") };
        let own = format!(
            "{alias}.{relation}namespace = (SELECT oid FROM pg_namespace WHERE nspname = {}) AND {alias}.{relation}name = {}",
            quoted(&object.schema),
            quoted(&object.name)
        );
        let mut found = Structure::empty(engine);
        match kind {
            OtherKind::Type => self.postgres_types(&own, &mut found).await?,
            _ => self.postgres_sequences(&own, &mut found).await?,
        }
        let (inside, outside) = (identifier(engine, &object.name), path(engine, &object.schema, &object.name));
        let moved = |sql: &str| {
            let word = kind.keyword();
            sql.replacen(&format!("{word} {inside} "), &format!("{word} {outside} "), 1)
        };
        let statements = found.objects.iter().flat_map(|found| {
            let parts = found.parts.iter().filter(|part| part.kind != PartKind::Counter);
            std::iter::once(moved(&found.sql)).chain(parts.map(|part| moved(&part.sql)))
        });
        Ok(statements.collect())
    }

    async fn mysql_other(&mut self, object: &DbObject, kind: OtherKind, table: &str) -> Result<Vec<String>> {
        let engine = Engine::Mysql;
        let name = qualified(engine, &object.schema, &object.name);
        let column = match kind {
            OtherKind::Check => {
                let table_path = path(engine, &object.schema, table);
                let created = self.rows(&format!("SHOW CREATE TABLE {table_path}")).await?;
                let sql = created.first().map(|row| text(row, 1)).unwrap_or_default();
                let checks = crate::structure::mysql_checks(table, &sql);
                let check = checks.into_iter().find(|(name, _)| *name == object.name);
                return Ok(check.map(|(_, sql)| format!("ALTER TABLE {table_path} ADD {sql}")).into_iter().collect());
            }
            OtherKind::Trigger => 2,
            OtherKind::Event => 3,
            OtherKind::Sequence => 1,
            OtherKind::Package => 2,
            _ => return Ok(Vec::new()),
        };
        let created = self.rows(&format!("SHOW CREATE {} {name}", kind.keyword())).await?;
        let sql = created.first().map(|row| optional(row, column));
        let missing = || DbError::query("This user may not see the definition");
        let mut statements: Vec<String> = sql.map(|sql| sql.ok_or_else(missing)).into_iter().collect::<Result<_>>()?;
        if kind == OtherKind::Package {
            let has_body = format!(
                "SELECT 1 FROM information_schema.ROUTINES
                 WHERE ROUTINE_TYPE = 'PACKAGE BODY' AND ROUTINE_SCHEMA = {} AND ROUTINE_NAME = {}",
                literal(engine, &Value::Text(object.schema.clone())),
                literal(engine, &Value::Text(object.name.clone()))
            );
            if !self.rows(&has_body).await?.is_empty() {
                let body = self.rows(&format!("SHOW CREATE PACKAGE BODY {name}")).await?;
                statements.push(body.first().and_then(|row| optional(row, column)).ok_or_else(missing)?);
            }
        }
        Ok(statements)
    }

    async fn mssql_other(&mut self, object: &DbObject, kind: OtherKind, table: &str) -> Result<Vec<String>> {
        let engine = Engine::SqlServer;
        let quoted = |text: &str| literal(engine, &Value::Text(text.to_owned()));
        let DbObject { schema, name, .. } = object;
        let (own, table_path) = (path(engine, schema, name), path(engine, schema, table));
        let short = identifier(engine, name);
        let id = format!("OBJECT_ID({})", quoted(&format!("{}.{}", quote(engine, schema), quote(engine, name))));
        let sql = match kind {
            OtherKind::Trigger => {
                let Some(sql) = self.mssql_module(schema, name).await? else { return Ok(Vec::new()) };
                let sql = tsql::with_name(sql.trim(), &own, Some(&table_path));
                let disabled = format!("SELECT 1 FROM sys.triggers WHERE object_id = {id} AND is_disabled = 1");
                let is_disabled = !self.rows(&disabled).await?.is_empty();
                let disable = is_disabled.then(|| format!("DISABLE TRIGGER {own} ON {table_path}"));
                return Ok(std::iter::once(sql).chain(disable).collect());
            }
            OtherKind::Check => format!(
                "SELECT {} + definition, CASE WHEN is_disabled = 1 THEN {} END
                 FROM sys.check_constraints WHERE object_id = {id}",
                quoted(&format!("ALTER TABLE {table_path} ADD CONSTRAINT {short} CHECK ")),
                quoted(&format!("ALTER TABLE {table_path} NOCHECK CONSTRAINT {short}"))
            ),
            OtherKind::Synonym => format!(
                "SELECT {} + base_object_name FROM sys.synonyms WHERE object_id = {id}",
                quoted(&format!("CREATE SYNONYM {own} FOR "))
            ),
            OtherKind::Type => {
                let mut found = Structure::empty(engine);
                self.mssql_types(schema, Some(name), &mut found).await?;
                return Ok(found.objects.into_iter().map(|found| found.sql).collect());
            }
            OtherKind::Sequence => {
                let mut found = Structure::empty(engine);
                self.mssql_sequences(schema, Some(name), &mut found).await?;
                let sequences = found.objects.into_iter().filter(|found| found.kind == Kind::Sequence);
                return Ok(sequences.map(|found| found.sql).collect());
            }
            OtherKind::Rule | OtherKind::Policy | OtherKind::Event | OtherKind::Extension | OtherKind::Package => {
                return Ok(Vec::new());
            }
        };
        let rows = self.rows(&sql).await?;
        let parts = rows.first().map(|row| (0..row.len()).filter_map(|index| optional(row, index)).collect());
        Ok(parts.unwrap_or_default())
    }
}

// ----------------------------------------------------------------------------
// Changes
// ----------------------------------------------------------------------------

pub(crate) fn drop(engine: Engine, object: &DbObject, kind: OtherKind, table: &str) -> String {
    let (word, name) = (kind.keyword(), identifier(engine, &object.name));
    let (own, table) = (path(engine, &object.schema, &object.name), path(engine, &object.schema, table));
    match kind {
        OtherKind::Check => format!("ALTER TABLE {table} DROP CONSTRAINT {name}"),
        OtherKind::Extension => format!("DROP EXTENSION {name}"),
        kind if kind.belongs_to_table() && (engine.is_postgres_like() || engine == Engine::DuckDb) => {
            format!("DROP {word} {name} ON {table}")
        }
        _ => format!("DROP {word} {own}"),
    }
}

/// `None` if the engine has no statement for this.
pub(crate) fn rename(engine: Engine, object: &DbObject, kind: OtherKind, table: &str, name: &str) -> Option<String> {
    let (word, old, to) = (kind.keyword(), identifier(engine, &object.name), identifier(engine, name));
    let (own, table) = (path(engine, &object.schema, &object.name), path(engine, &object.schema, table));
    Some(match (engine, kind) {
        (_, OtherKind::Extension) => return None,
        (Engine::Postgres | Engine::Cockroach, OtherKind::Check) => {
            format!("ALTER TABLE {table} RENAME CONSTRAINT {old} TO {to}")
        }
        (Engine::Cockroach, OtherKind::Trigger) => return None,
        (Engine::Postgres | Engine::Cockroach, kind) if kind.belongs_to_table() => {
            format!("ALTER {word} {old} ON {table} RENAME TO {to}")
        }
        (Engine::Postgres | Engine::Cockroach, _) => format!("ALTER {word} {own} RENAME TO {to}"),
        (Engine::Mysql, OtherKind::Event) => {
            format!("ALTER EVENT {own} RENAME TO {}", path(engine, &object.schema, name))
        }
        (Engine::Mysql, OtherKind::Sequence) => {
            format!("RENAME TABLE {own} TO {}", path(engine, &object.schema, name))
        }
        // Its text would keep the old name.
        (Engine::SqlServer, OtherKind::Trigger) => return None,
        (Engine::Oracle, OtherKind::Check) => format!("ALTER TABLE {table} RENAME CONSTRAINT {old} TO {to}"),
        (Engine::Oracle, OtherKind::Trigger) => format!("ALTER TRIGGER {own} RENAME TO {to}"),
        (Engine::SqlServer, kind) => {
            let what = if kind == OtherKind::Type { "USERDATATYPE" } else { "OBJECT" };
            let old = format!("{}.{}", quote(engine, &object.schema), quote(engine, &object.name));
            crate::change::sp_rename(&old, name, what)
        }
        _ => return None,
    })
}
