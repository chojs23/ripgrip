//! The comments of a view or a routine. Those of a table are a part of its [`design`](crate::design).

use crate::{
    DbError, DbObject, Engine, ObjectKind, Result, Session, TableKind, Value,
    catalog::text,
    change::{keyword, mssql_comment, mssql_text, path, signature},
    complete::identifier,
    edit::literal,
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Comments {
    /// Empty without one.
    pub own: String,
    /// The columns of a view that can have one, by name.
    pub columns: Vec<(String, String)>,
    /// Whether an empty text does not take the old one away.
    pub stays: bool,
}

/// Views have none in MySQL, and CockroachDB only knows those of tables.
pub fn can_comment(engine: Engine, kind: &ObjectKind) -> bool {
    match (engine, kind) {
        (Engine::Postgres, ObjectKind::Table(kind)) => *kind != TableKind::Table,
        (Engine::SqlServer, ObjectKind::Table(kind)) => kind.is_view(),
        (Engine::Postgres | Engine::Mysql | Engine::SqlServer, ObjectKind::Routine { .. }) => true,
        _ => false,
    }
}

/// The statements that turn the comments `before` into those `after`.
pub fn change(engine: Engine, object: &DbObject, before: &Comments, after: &Comments) -> Result<Vec<String>> {
    if before.stays && after.own.is_empty() && !before.own.is_empty() {
        return Err(DbError::query("MySQL cannot remove the comment of a routine"));
    }
    let quoted = |comment: &str| literal(engine, &Value::Text(comment.to_owned()));
    let name = signature(engine, object);
    let kind = keyword(engine, &object.kind);
    let statement = |column: Option<&str>, before: &str, after: &str| {
        if before == after {
            return None;
        }
        let new = if after.is_empty() { "NULL".to_owned() } else { quoted(after) };
        match (engine, column) {
            (Engine::SqlServer, _) => mssql_comment(&object.schema, (kind, &object.name), column, before, after),
            (Engine::Mysql, _) => Some(format!("ALTER {kind} {name} COMMENT {}", quoted(after))),
            (_, Some(column)) => Some(format!("COMMENT ON COLUMN {name}.{} IS {new}", identifier(engine, column))),
            (_, None) => Some(format!("COMMENT ON {kind} {name} IS {new}")),
        }
    };
    let of_columns = before.columns.iter().zip(&after.columns);
    let of_columns = of_columns.filter_map(|((name, before), (_, after))| statement(Some(name), before, after));
    Ok(statement(None, &before.own, &after.own).into_iter().chain(of_columns).collect())
}

impl Session {
    pub async fn comments(&mut self, object: &DbObject) -> Result<Comments> {
        let engine = self.engine();
        let quoted = |text: &str| literal(engine, &Value::Text(text.to_owned()));
        let DbObject { schema, name, kind } = object;
        let sql = match (engine, kind) {
            (Engine::Mysql, _) => format!(
                "SELECT '', ROUTINE_COMMENT FROM information_schema.ROUTINES
                 WHERE ROUTINE_SCHEMA = {} AND ROUTINE_NAME = {} AND ROUTINE_TYPE = {}",
                quoted(schema),
                quoted(name),
                quoted(keyword(engine, kind))
            ),
            (Engine::SqlServer, _) => {
                let comment = |minor: &str| {
                    format!(
                        "(SELECT CAST(e.value AS nvarchar(4000)) FROM sys.extended_properties e
                          WHERE e.class = 1 AND e.major_id = o.object_id AND e.minor_id = {minor}
                              AND e.name = 'MS_Description')"
                    )
                };
                format!(
                    "SELECT '', {}, 0 AS place FROM sys.objects o WHERE o.object_id = OBJECT_ID({object})
                     UNION ALL
                     SELECT c.name, {}, c.column_id FROM sys.columns c JOIN sys.objects o ON o.object_id = c.object_id
                     WHERE o.object_id = OBJECT_ID({object}) AND o.type = 'V' ORDER BY place",
                    comment("0"),
                    comment("c.column_id"),
                    object = mssql_text(&path(engine, schema, name))
                )
            }
            (_, ObjectKind::Routine { arguments, .. }) => format!(
                "SELECT '', obj_description(p.oid, 'pg_proc') FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
                 WHERE n.nspname = {} AND p.proname = {} AND pg_get_function_identity_arguments(p.oid) = {}",
                quoted(schema),
                quoted(name),
                quoted(arguments)
            ),
            _ => format!(
                "SELECT '', obj_description(c.oid, 'pg_class'), 0 AS place FROM pg_class c WHERE c.oid = {table}
                 UNION ALL
                 SELECT a.attname::text, col_description(a.attrelid, a.attnum), a.attnum FROM pg_attribute a
                 WHERE a.attrelid = {table} AND a.attnum > 0 AND NOT a.attisdropped ORDER BY place",
                table = format!("{}::pg_catalog.regclass", quoted(&path(engine, schema, name)))
            ),
        };
        let mut found = self.rows(&sql).await?.into_iter().map(|row| (text(&row, 0), text(&row, 1)));
        let (_, own) = found.next().ok_or_else(|| DbError::query(format!("{name} does not exist any more")))?;
        // This server accepts the statement for that, and does nothing.
        let stays = engine == Engine::Mysql && !self.is_mariadb().await?;
        Ok(Comments { own, columns: found.collect(), stays })
    }
}
