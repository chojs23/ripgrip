//! Asks the relational engines about their indexes.

use std::collections::{HashMap, HashSet};

use super::{Session, oracle, status::Row};
use crate::{
    Catalog, DbError, Engine, ErrorKind, Result, Value,
    checkup::{Checkup, Facts, IndexFacts, IndexName, check},
    edit::{literal, qualified},
};

/// What a server is asked. All of these start with the schema and the table.
struct Questions {
    /// A row for each column of an index, in their order: the name of the index, the column, its
    /// signature, and whether the index is unique, fixed, partial, finds rows and includes more.
    indexes: String,
    /// The index, and how often it was used.
    uses: Option<&'static str>,
    /// The index and its size.
    bytes: Option<&'static str>,
    /// The number of rows, and whether it is a partition.
    tables: Option<&'static str>,
    since: Option<&'static str>,
}

/// Also for CockroachDB, whose indexes are all of the kind `prefix`, apart from the inverted ones. One that
/// could not be finished is not valid, and holds only some of the rows. A comparison is never true for
/// NULL, so an index without these still finds everything. An index that tells rows apart for a replica, or that
/// takes NULL for a value, does more than others that look the same, and so has to stay.
const POSTGRES_INDEXES: &str = "\
SELECT n.nspname, t.relname, c.relname, a.attname,
       concat_ws(' ', am.amname, pg_get_indexdef(i.indexrelid, k.position, true), i.indoption[k.position - 1]::text,
                 i.indclass[k.position - 1]::text, i.indcollation[k.position - 1]::text),
       i.indisunique::int,
       (c.relispartition OR i.indisreplident OR pg_get_indexdef(i.indexrelid) LIKE '%) NULLS NOT DISTINCT%'
        OR EXISTS (SELECT 1 FROM pg_constraint p
                                    WHERE p.conindid = i.indexrelid AND p.contype IN ('p', 'u', 'x')))::int,
       (i.indpred IS NOT NULL OR NOT i.indisvalid)::int,
       (am.amname IN ('btree', 'hash', 'prefix') AND i.indisvalid
        AND (i.indpred IS NULL OR trim(both '()' FROM pg_get_expr(i.indpred, i.indrelid))
                                  = pg_get_indexdef(i.indexrelid, k.position, true) || ' IS NOT NULL'))::int,
       (i.indnatts > i.indnkeyatts)::int
FROM pg_index i
JOIN pg_class c ON c.oid = i.indexrelid
JOIN pg_class t ON t.oid = i.indrelid
JOIN pg_namespace n ON n.oid = t.relnamespace
JOIN pg_am am ON am.oid = c.relam
CROSS JOIN LATERAL generate_series(1, i.indnkeyatts::int) AS k (position)
LEFT JOIN pg_attribute a
       ON a.attrelid = i.indrelid AND a.attnum = i.indkey[k.position - 1] AND a.attnum > 0
WHERE t.relkind IN ('r', 'p') AND n.nspname NOT IN ('pg_catalog', 'information_schema', 'crdb_internal')
ORDER BY 1, 2, 3, k.position";

/// The server computes these tables for each query, so it has to join them as a whole. It also takes 15 ms for each
/// `pg_get_indexdef`, which only an index on an expression needs.
const COCKROACH_INDEXES: &str = "\
SELECT n.nspname, t.relname, c.relname, a.attname,
       concat_ws(' ', am.amname,
                 CASE WHEN a.attname LIKE 'crdb_internal_%' THEN pg_get_indexdef(i.indexrelid, k.position, true)
                      ELSE quote_ident(a.attname) END,
                 i.indoption[k.position - 1]::text, i.indclass[k.position - 1]::text, i.indcollation[k.position - 1]::text),
       i.indisunique::int, (p.conindid IS NOT NULL)::int, (i.indpred IS NOT NULL OR NOT i.indisvalid)::int,
       (am.amname = 'prefix' AND i.indisvalid
        AND (i.indpred IS NULL OR trim(both '()' FROM pg_get_expr(i.indpred, i.indrelid))
                                  = quote_ident(a.attname) || ' IS NOT NULL'))::int,
       (i.indnatts > i.indnkeyatts)::int
FROM pg_index i
INNER HASH JOIN pg_class c ON c.oid = i.indexrelid
INNER HASH JOIN pg_class t ON t.oid = i.indrelid
INNER HASH JOIN pg_namespace n ON n.oid = t.relnamespace
INNER HASH JOIN pg_am am ON am.oid = c.relam
CROSS JOIN LATERAL generate_series(1, i.indnkeyatts::int) AS k (position)
LEFT HASH JOIN pg_attribute a
       ON a.attrelid = i.indrelid AND a.attnum = i.indkey[k.position - 1] AND a.attnum > 0
LEFT HASH JOIN (SELECT DISTINCT conindid FROM pg_constraint WHERE contype IN ('p', 'u', 'x')) p
       ON p.conindid = i.indexrelid
WHERE t.relkind IN ('r', 'p') AND n.nspname NOT IN ('pg_catalog', 'information_schema', 'crdb_internal')
ORDER BY 1, 2, 3, k.position";

const POSTGRES_USES: &str = "\
SELECT schemaname, relname, indexrelname, idx_scan FROM pg_stat_user_indexes";

const POSTGRES_BYTES: &str = "\
SELECT schemaname, relname, indexrelname, pg_relation_size(indexrelid) FROM pg_stat_user_indexes";

/// It is -1 as long as nobody has counted.
const POSTGRES_TABLES: &str = "\
SELECT n.nspname, c.relname, CASE WHEN c.reltuples >= 0 THEN c.reltuples::bigint END, c.relispartition::int
FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
WHERE c.relkind IN ('r', 'p') AND n.nspname NOT IN ('pg_catalog', 'information_schema')";

const POSTGRES_SINCE: &str = "\
SELECT to_char(stats_reset, 'YYYY-MM-DD') FROM pg_stat_database WHERE datname = current_database()";

const COCKROACH_USES: &str = "\
SELECT t.schema_name, t.name, i.index_name, coalesce(u.total_reads, 0)
FROM crdb_internal.table_indexes i
JOIN crdb_internal.tables t ON t.table_id = i.descriptor_id
LEFT JOIN crdb_internal.index_usage_statistics u ON u.table_id = i.descriptor_id AND u.index_id = i.index_id
WHERE t.database_name = current_database() AND t.drop_time IS NULL";

const COCKROACH_TABLES: &str = "\
SELECT t.schema_name, t.name, s.estimated_row_count, 0
FROM crdb_internal.tables t JOIN crdb_internal.table_row_statistics s ON s.table_id = t.table_id
WHERE t.database_name = current_database() AND t.drop_time IS NULL";

/// Only MySQL has indexes on expressions, and MariaDB does not know the column for them. The name of
/// the index keeps two of them apart.
const MYSQL_INDEXES: &str = "\
SELECT TABLE_SCHEMA, TABLE_NAME, INDEX_NAME, IF(SUB_PART IS NULL, COLUMN_NAME, NULL),
       CONCAT_WS(' ', INDEX_TYPE, COALESCE(COLUMN_NAME, INDEX_NAME), COLLATION, SUB_PART),
       IF(NON_UNIQUE, 0, 1), IF(INDEX_NAME = 'PRIMARY', 1, 0), 0, IF(INDEX_TYPE IN ('BTREE', 'HASH'), 1, 0), 0
FROM information_schema.STATISTICS
WHERE TABLE_SCHEMA NOT IN ('mysql', 'sys', 'information_schema', 'performance_schema')
ORDER BY TABLE_SCHEMA, TABLE_NAME, INDEX_NAME, SEQ_IN_INDEX";

/// A table that nobody has opened since the start of the server is not in there.
const MYSQL_USES: &str = "\
SELECT OBJECT_SCHEMA, OBJECT_NAME, INDEX_NAME, COUNT_STAR
FROM performance_schema.table_io_waits_summary_by_index_usage WHERE INDEX_NAME IS NOT NULL";

const MYSQL_BYTES: &str = "\
SELECT database_name, table_name, index_name, stat_value * @@innodb_page_size
FROM mysql.innodb_index_stats WHERE stat_name = 'size'";

const MYSQL_TABLES: &str = "\
SELECT TABLE_SCHEMA, TABLE_NAME, TABLE_ROWS, 0 FROM information_schema.TABLES WHERE TABLE_TYPE = 'BASE TABLE'";

const MYSQL_SINCE: &str = "\
SELECT DATE_FORMAT(NOW() - INTERVAL VARIABLE_VALUE SECOND, '%Y-%m-%d')
FROM performance_schema.global_status WHERE VARIABLE_NAME = 'Uptime'";

/// The clustered index is the table itself.
const MSSQL_INDEXES: &str = "\
SELECT s.name, o.name, i.name, c.name,
       CAST(i.type AS varchar(9)) + ' ' + CAST(c.column_id AS varchar(9))
           + CASE WHEN x.is_descending_key = 1 THEN ' DESC' ELSE '' END,
       CASE WHEN i.is_unique = 1 THEN 1 ELSE 0 END,
       CASE WHEN i.is_primary_key = 1 OR i.is_unique_constraint = 1 OR i.type = 1 THEN 1 ELSE 0 END,
       CASE WHEN i.has_filter = 1 OR i.is_disabled = 1 THEN 1 ELSE 0 END,
       CASE WHEN i.type IN (1, 2) AND i.is_disabled = 0
                 AND (i.has_filter = 0 OR i.filter_definition = '(' + QUOTENAME(c.name) + ' IS NOT NULL)')
            THEN 1 ELSE 0 END,
       CASE WHEN EXISTS (SELECT 1 FROM sys.index_columns y WHERE y.object_id = i.object_id
                         AND y.index_id = i.index_id AND y.is_included_column = 1) THEN 1 ELSE 0 END
FROM sys.indexes i
JOIN sys.tables o ON o.object_id = i.object_id
JOIN sys.schemas s ON s.schema_id = o.schema_id
JOIN sys.index_columns x ON x.object_id = i.object_id AND x.index_id = i.index_id AND x.key_ordinal > 0
JOIN sys.columns c ON c.object_id = x.object_id AND c.column_id = x.column_id
WHERE i.name IS NOT NULL AND i.is_hypothetical = 0
ORDER BY 1, 2, 3, x.key_ordinal";

const MSSQL_USES: &str = "\
SELECT s.name, o.name, i.name, COALESCE(u.user_seeks + u.user_scans + u.user_lookups, 0)
FROM sys.indexes i
JOIN sys.tables o ON o.object_id = i.object_id
JOIN sys.schemas s ON s.schema_id = o.schema_id
LEFT JOIN sys.dm_db_index_usage_stats u
       ON u.database_id = DB_ID() AND u.object_id = i.object_id AND u.index_id = i.index_id
WHERE i.name IS NOT NULL";

const MSSQL_BYTES: &str = "\
SELECT s.name, o.name, i.name, SUM(p.used_page_count) * 8192
FROM sys.dm_db_partition_stats p
JOIN sys.indexes i ON i.object_id = p.object_id AND i.index_id = p.index_id
JOIN sys.tables o ON o.object_id = i.object_id
JOIN sys.schemas s ON s.schema_id = o.schema_id
WHERE i.name IS NOT NULL GROUP BY s.name, o.name, i.name";

const MSSQL_TABLES: &str = "\
SELECT s.name, o.name, SUM(p.rows), 0
FROM sys.partitions p
JOIN sys.tables o ON o.object_id = p.object_id
JOIN sys.schemas s ON s.schema_id = o.schema_id
WHERE p.index_id < 2 GROUP BY s.name, o.name";

const MSSQL_SINCE: &str = "SELECT CONVERT(char(10), sqlserver_start_time, 23) FROM sys.dm_os_sys_info";

/// SQLite does not tell the expression of an index, so the name of the index keeps two of them apart.
fn sqlite_indexes(catalog: &Catalog) -> String {
    let parts = catalog.schemas.iter().map(|schema| {
        let master = qualified(Engine::Sqlite, &schema.name, "sqlite_master");
        let schema = literal(Engine::Sqlite, &Value::Text(schema.name.clone()));
        format!(
            "SELECT {schema}, m.name, i.name, c.name,
                    coalesce(c.name, 'expression of ' || i.name) || ' ' || c.\"desc\" || ' ' || coalesce(c.coll, ''),
                    i.\"unique\", i.origin <> 'c', i.partial, NOT i.partial, 0, c.seqno
             FROM {master} m JOIN pragma_index_list(m.name, {schema}) i JOIN pragma_index_xinfo(i.name, {schema}) c
             WHERE m.type = 'table' AND c.key = 1"
        )
    });
    format!("SELECT * FROM ({}) ORDER BY 1, 2, 3, 11", parts.collect::<Vec<_>>().join(" UNION ALL "))
}

impl Session {
    /// Looks at the tables of `catalog`.
    pub async fn checkup(&mut self, catalog: &Catalog) -> Result<Checkup> {
        if catalog.schemas.is_empty() {
            return Ok(check(self.engine, catalog, Facts::default()));
        }
        let questions = match self.engine {
            Engine::Postgres => Questions {
                indexes: POSTGRES_INDEXES.into(),
                uses: Some(POSTGRES_USES),
                bytes: Some(POSTGRES_BYTES),
                tables: Some(POSTGRES_TABLES),
                since: Some(POSTGRES_SINCE),
            },
            Engine::Cockroach => Questions {
                indexes: COCKROACH_INDEXES.into(),
                uses: Some(COCKROACH_USES),
                bytes: None,
                tables: Some(COCKROACH_TABLES),
                since: None,
            },
            Engine::Mysql => Questions {
                indexes: MYSQL_INDEXES.into(),
                uses: Some(MYSQL_USES),
                bytes: Some(MYSQL_BYTES),
                tables: Some(MYSQL_TABLES),
                since: Some(MYSQL_SINCE),
            },
            Engine::SqlServer => Questions {
                indexes: MSSQL_INDEXES.into(),
                uses: Some(MSSQL_USES),
                bytes: Some(MSSQL_BYTES),
                tables: Some(MSSQL_TABLES),
                since: Some(MSSQL_SINCE),
            },
            Engine::Oracle => Questions {
                indexes: oracle::indexes(),
                uses: None,
                bytes: Some(oracle::INDEX_BYTES),
                tables: Some(oracle::TABLE_ROWS),
                since: None,
            },
            Engine::Sqlite => {
                Questions { indexes: sqlite_indexes(catalog), uses: None, bytes: None, tables: None, since: None }
            }
            Engine::DuckDb
            | Engine::Redshift
            | Engine::ClickHouse
            | Engine::Redis
            | Engine::DynamoDb
            | Engine::MongoDb => {
                return Err(DbError::query(format!("{} has nothing to check", self.engine.label())));
            }
        };

        let mut facts = Facts { indexes: self.index_facts(&questions.indexes).await?, ..Facts::default() };
        if let Some(sql) = questions.uses {
            let mut uses = self.index_uses(sql).await;
            if let (Engine::Mysql, Ok(uses)) = (self.engine, &mut uses) {
                // A search in a full text index does not count as a use of it.
                facts.indexes.iter().filter(|index| !index.finds_rows).for_each(|index| {
                    uses.remove(&index.name);
                });
            }
            facts.uses = Some(uses);
        }
        if let Some(sql) = questions.bytes {
            facts.bytes = numbers(self.if_allowed(sql).await?);
        }
        let mut partitions = HashSet::new();
        for row in self.if_allowed(questions.tables.unwrap_or_default()).await? {
            let table = (row.text(0), row.text(1));
            if row.number(3) == 1 {
                partitions.insert(table.clone());
            }
            if row.0[2] != Value::Null {
                facts.rows.insert(table, row.number(2));
            }
        }
        facts.partitions = partitions;
        let since = self.if_allowed(questions.since.unwrap_or_default()).await?;
        facts.since = since.first().map(|row| row.text(0)).filter(|day| !day.is_empty());
        Ok(check(self.engine, catalog, facts))
    }

    async fn index_facts(&mut self, sql: &str) -> Result<Vec<IndexFacts>> {
        let mut indexes: Vec<IndexFacts> = Vec::new();
        for row in self.rows(sql).await?.into_iter().map(Row) {
            let name = index_name(&row);
            if indexes.last().is_none_or(|last| last.name != name) {
                let is = |column| row.number(column) == 1;
                indexes.push(IndexFacts {
                    name,
                    unique: is(5),
                    fixed: is(6),
                    partial: is(7),
                    // If there is a condition, it has to be about the first column.
                    finds_rows: is(8),
                    includes: is(9),
                    ..IndexFacts::default()
                });
            }
            if let Some(index) = indexes.last_mut() {
                index.columns.push(row.0[3].display());
                index.signature.push(row.text(4));
            }
        }
        Ok(indexes)
    }

    async fn index_uses(&mut self, sql: &str) -> Result<HashMap<IndexName, u64>> {
        // Without the performance schema, the table is there but stays empty.
        if self.engine == Engine::Mysql && self.number("SELECT @@performance_schema").await? != "1" {
            return Err(DbError::query("This server does not count how often it uses an index"));
        }
        Ok(numbers(self.rows(sql).await?.into_iter().map(Row).collect()))
    }

    /// The answer only adds to what is known, so it is no problem if the user may not see it.
    async fn if_allowed(&mut self, sql: &str) -> Result<Vec<Row>> {
        if sql.is_empty() {
            return Ok(Vec::new());
        }
        match self.rows(sql).await {
            Ok(rows) => Ok(rows.into_iter().map(Row).collect()),
            Err(error) if error.kind == ErrorKind::Query => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }
}

fn index_name(row: &Row) -> IndexName {
    (row.text(0), row.text(1), row.text(2))
}

fn numbers(rows: Vec<Row>) -> HashMap<IndexName, u64> {
    rows.iter().map(|row| (index_name(row), row.number(3))).collect()
}
