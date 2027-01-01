//! How large some tables are, without counting their rows.
//!
//! This runs in the session of the user, as only that one knows its temporary tables and where a name without
//! a schema leads to. So it must not fail there: PostgreSQL would end an open transaction of the user.

use super::{Session, status::Row};
use crate::{
    Collector, Engine, ErrorKind, Result, Value, Window,
    edit::{literal, quote},
    risks::{Sizes, TableName, TableSize},
};

impl Session {
    pub async fn table_sizes(&mut self, tables: &[TableName]) -> Result<Sizes> {
        // The user has not asked for any of this, so it does not belong into the output.
        let on_step = self.log.as_mut().and_then(|log| log.on_step.take());
        let sizes = self.sizes(tables).await;
        if let Some(log) = &mut self.log {
            log.on_step = on_step;
        }
        sizes
    }

    async fn sizes(&mut self, tables: &[TableName]) -> Result<Sizes> {
        let mut sizes = Sizes::default();
        for table in tables {
            let mut size = match self.engine {
                Engine::Mysql => self.mysql_size(table).await?,
                // The numbers of another database are in that database.
                Engine::SqlServer if table.0.len() > 2 => Some(TableSize::default()),
                Engine::Sqlite => self.sqlite_size(table).await?,
                Engine::DuckDb => self.duckdb_size(table).await?,
                _ => {
                    let row = self.rows(&self.size_query(table)).await?.into_iter().next().map(Row);
                    row.map(|row| TableSize { rows: known(&row, 0), bytes: known(&row, 1) })
                }
            };
            // An estimate never says for sure that there is nothing to lose.
            if matches!(self.engine, Engine::Mysql | Engine::SqlServer)
                && let Some(size) = &mut size
                && size.rows.is_some_and(|rows| rows < 2)
            {
                let path: Vec<_> = table.0.iter().map(|part| quote(self.engine, part)).collect();
                size.rows = (!self.has_rows(&path.join(".")).await?).then_some(0);
            }
            sizes.tables.insert(table.clone(), size);
        }
        if self.engine == Engine::Mysql && !tables.is_empty() && self.is_mariadb().await? {
            sizes.blocks_nobody = mariadb_version(&self.number("SELECT VERSION()").await?) >= Some((11, 2));
        }
        Ok(sizes)
    }

    fn size_query(&self, table: &TableName) -> String {
        let text = |text: &str| literal(self.engine, &Value::Text(text.to_owned()));
        let (schema, name) = parts(table);
        if self.engine == Engine::SqlServer {
            let path: Vec<_> = table.0.iter().map(|part| quote(self.engine, part)).collect();
            return format!(
                "SELECT SUM(rows), NULL FROM sys.partitions
                 WHERE object_id = OBJECT_ID({}, 'U') AND index_id < 2 GROUP BY object_id",
                text(&path.join("."))
            );
        }
        // Nobody may have counted the rows for a while, so this looks at how the table has grown since. The size of
        // a partitioned table is in its partitions.
        let size = match self.engine {
            Engine::Postgres => {
                // Without rows at the last count, there can be some by now.
                "CASE WHEN c.relkind = 'r' AND c.relpages > 0 AND c.reltuples > 0
                      THEN (c.reltuples / c.relpages
                            * (pg_relation_size(c.oid) / current_setting('block_size')::int))::bigint END,
                 CASE WHEN c.relkind = 'r' THEN pg_relation_size(c.oid) END"
            }
            _ => "NULL, NULL",
        };
        let place = match schema {
            Some(schema) => format!("n.nspname = {}", text(schema)),
            None => "pg_table_is_visible(c.oid)".into(),
        };
        format!(
            "SELECT {size} FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
             WHERE c.relkind IN ('r', 'p') AND c.relname = {} AND {place} AND n.nspname NOT LIKE 'pg_temp%'",
            text(name)
        )
    }

    /// The list of tables can have a number of rows that is a day old. The plan of a query has a new one.
    async fn mysql_size(&mut self, table: &TableName) -> Result<Option<TableSize>> {
        let text = |text: &str| literal(Engine::Mysql, &Value::Text(text.to_owned()));
        let (schema, name) = parts(table);
        let exists = format!(
            "SELECT 1 FROM information_schema.TABLES
             WHERE TABLE_SCHEMA = {} AND TABLE_NAME = {} AND TABLE_TYPE = 'BASE TABLE'",
            schema.map_or("DATABASE()".into(), text),
            text(name)
        );
        if self.rows(&exists).await?.is_empty() {
            return Ok(None);
        }
        let path: Vec<_> = table.0.iter().map(|part| quote(Engine::Mysql, part)).collect();
        let plan = format!("EXPLAIN FORMAT=TRADITIONAL SELECT 1 FROM {}", path.join("."));
        let mut collector = Collector::new(Window::ALL);
        let rows = match self.fetch(&plan, Window::ALL, &mut collector, false).await {
            Ok(_) => collector.results.first().and_then(|result| {
                let column = result.columns.iter().position(|column| column.name == "rows")?;
                result.rows.first()?.get(column)?.display()?.parse().ok()
            }),
            // Somebody can be allowed to change a table, but not to read it.
            Err(error) if error.kind == ErrorKind::Query => None,
            Err(error) => return Err(error),
        };
        Ok(Some(TableSize { rows, bytes: None }))
    }

    /// There is no number of rows, but it is easy to see whether there are any.
    async fn sqlite_size(&mut self, table: &TableName) -> Result<Option<TableSize>> {
        let text = |text: &str| literal(Engine::Sqlite, &Value::Text(text.to_owned()));
        let (schema, name) = parts(table);
        let place = schema.map(|schema| format!(" AND schema = {} COLLATE NOCASE", text(schema))).unwrap_or_default();
        let found = format!(
            "SELECT schema FROM pragma_table_list
             WHERE type = 'table' AND name = {} COLLATE NOCASE{place} ORDER BY schema <> 'temp', schema <> 'main'",
            text(name)
        );
        let Some(schema) = self.rows(&found).await?.into_iter().next().map(|row| Row(row).text(0)) else {
            return Ok(None);
        };
        if schema == "temp" {
            return Ok(None);
        }
        let path = format!("{}.{}", quote(Engine::Sqlite, &schema), quote(Engine::Sqlite, name));
        let has_rows = self.has_rows(&path).await?;
        Ok(Some(TableSize { rows: (!has_rows).then_some(0), bytes: None }))
    }

    /// DuckDB counts the rows as they come and go, but those that are gone only some time later.
    async fn duckdb_size(&mut self, table: &TableName) -> Result<Option<TableSize>> {
        let text = |text: &str| literal(Engine::DuckDb, &Value::Text(text.to_lowercase()));
        // Those of another database are in another catalog.
        if table.0.len() > 2 {
            return Ok(Some(TableSize::default()));
        }
        let (schema, name) = parts(table);
        let place = schema.map(|schema| format!(" AND lower(schema_name) = {}", text(schema))).unwrap_or_default();
        let found = format!(
            "SELECT schema_name, table_name, estimated_size, temporary::INT FROM duckdb_tables()
             WHERE database_name IN (current_database(), 'temp') AND lower(table_name) = {}{place}
             ORDER BY NOT temporary, schema_name <> current_schema(), schema_name <> 'main'",
            text(name)
        );
        let Some(row) = self.rows(&found).await?.into_iter().next().map(Row) else { return Ok(None) };
        if known(&row, 3) == Some(1) {
            return Ok(None);
        }
        let path = format!("{}.{}", quote(Engine::DuckDb, &row.text(0)), quote(Engine::DuckDb, &row.text(1)));
        let rows = if self.has_rows(&path).await? { known(&row, 2) } else { Some(0) };
        Ok(Some(TableSize { rows, bytes: None }))
    }

    /// True as well for a table that this user may not read.
    async fn has_rows(&mut self, path: &str) -> Result<bool> {
        let found = format!("SELECT CASE WHEN EXISTS (SELECT 1 FROM {path}) THEN 1 ELSE 0 END");
        match self.number(&found).await {
            Ok(found) => Ok(found != "0"),
            Err(error) if error.kind == ErrorKind::Query => Ok(true),
            Err(error) => Err(error),
        }
    }
}

fn parts(table: &TableName) -> (Option<&str>, &str) {
    let mut path = table.0.iter().rev().map(String::as_str);
    let name = path.next().unwrap_or_default();
    (path.next(), name)
}

fn known(row: &Row, column: usize) -> Option<u64> {
    row.0.get(column).filter(|value| **value != Value::Null).map(|_| row.number(column))
}

/// The two numbers in `11.8.10-MariaDB`. Older servers put `5.5.5-` in front for the sake of old clients.
fn mariadb_version(version: &str) -> Option<(u32, u32)> {
    let version = version.strip_prefix("5.5.5-").unwrap_or(version);
    let mut numbers = version.split('.').map(|part| part.parse().ok());
    Some((numbers.next()??, numbers.next()??))
}
