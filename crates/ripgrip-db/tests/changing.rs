//! Which statements the user has to agree to, if the data source asks before changes. None of this needs a server.

use ripgrip_db::{Engine, as_script, may_change};

#[track_caller]
fn assert_told_apart(engines: &[Engine], changing: &[&str], harmless: &[&str]) {
    for engine in engines {
        for sql in changing {
            assert!(may_change(sql, *engine), "{engine:?} should ask before {sql}");
        }
        for sql in harmless {
            assert!(!may_change(sql, *engine), "{engine:?} should not ask before {sql}");
        }
    }
}

#[test]
fn changes_are_told_from_statements_that_only_read_or_steer_the_session() {
    use Engine::{Cockroach, DynamoDb, MongoDb, Mysql, Postgres, Redis, Redshift, SqlServer, Sqlite};

    let postgres_like = [Postgres, Cockroach, Redshift];
    assert_told_apart(
        &[Postgres, Cockroach, Redshift, Mysql, SqlServer, Sqlite],
        &[
            "UPDATE orders SET total = 0 WHERE id = 1",
            "-- the old ones\ndelete from orders where id < 5",
            "INSERT INTO orders (id) VALUES (1)",
            "WITH old AS (SELECT 1 AS id) DELETE FROM orders WHERE id IN (SELECT id FROM old)",
            "CREATE INDEX by_total ON orders (total)",
            "DROP TABLE orders",
            "GRANT SELECT ON orders TO ada",
            "SELECT 1; DELETE FROM orders",
        ],
        &[
            "",
            "-- DELETE FROM orders",
            "SELECT * FROM orders WHERE note = 'delete from' AND total IN (1, 2)",
            "WITH big (id) AS (SELECT id FROM orders) SELECT count(*), max(id) FROM big AS b (id)",
            "COMMIT",
            "ROLLBACK",
        ],
    );
    assert_told_apart(
        &postgres_like,
        &[
            "WITH gone AS (DELETE FROM orders RETURNING id) SELECT * FROM gone",
            "SELECT * INTO copied FROM orders",
            "SELECT close_month(2026)",
            "SELECT st_close_orders()",
            "SELECT * FROM billing.lower('A')",
            "SELECT shop.refresh()",
            "SELECT refresh('totals')",
            "SELECT comment (5) FROM orders",
            "SELECT * FROM partition('orders')",
            "SELECT id, over(5) FROM orders",
            "SELECT \"Reverse\"(5)",
            "SELECT nextval('order_ids')",
            "SELECT pg_terminate_backend(7)",
            "SELECT * FROM orders FOR UPDATE",
            "EXPLAIN ANALYZE DELETE FROM orders",
            "EXPLAIN (ANALYZE, VERBOSE) UPDATE orders SET total = 0",
            "EXECUTE purge",
            "CALL close_month(2026)",
            "DO $$ BEGIN DELETE FROM orders; END $$",
            "COPY orders FROM '/tmp/orders'",
            "REFRESH MATERIALIZED VIEW totals",
            "VACUUM orders",
            "NOTIFY jobs",
            "COMMIT PREPARED 'a'",
            "ROLLBACK PREPARED 'a'",
            "PREPARE TRANSACTION 'a'",
        ],
        &[
            "TABLE orders",
            "SELECT date_trunc('day', at), sum(total::numeric(8, 2)) FROM orders GROUP BY 1",
            "SELECT pg_catalog.pg_size_pretty(pg_total_relation_size('orders'))",
            "SELECT id, row_number() OVER (PARTITION BY customer) FROM orders AS o (id, customer)",
            "SELECT DISTINCT ON (id) CAST(id AS varchar(8)), left(note, 1), replace(note, 'a', ''), INTERVAL '1 day'
             FROM orders JOIN LATERAL (SELECT 1) AS a ON (true) LEFT JOIN (VALUES (1)) AS b (id) USING (id)
             WHERE NOT (id = ANY (ARRAY[1]) OR EXISTS (SELECT 1)) AND (id) IN (1) AND note LIKE ('a') AND id BETWEEN (1) AND (2)
             GROUP BY GROUPING SETS ((id), ()) HAVING (count(*) FILTER (WHERE (true)) > ALL (SELECT 1))
             ORDER BY (CASE WHEN (true) THEN (1) ELSE (2) END), ROW (1, 2) LIMIT (1) OFFSET (2)",
            "WITH a AS NOT MATERIALIZED (SELECT 1) SELECT sum(id) OVER (ORDER BY (id)) FROM a WHERE note SIMILAR TO ('a|b')",
            "(SELECT 1) UNION ALL (SELECT 2) INTERSECT (SELECT 3) EXCEPT (SELECT 4)",
            "EXPLAIN DELETE FROM orders",
            "EXPLAIN ANALYZE SELECT count(*) FROM orders",
            "SHOW search_path",
            "SET search_path = shop, public",
            "SET LOCAL statement_timeout = '5s'",
            "RESET ALL",
            "BEGIN ISOLATION LEVEL SERIALIZABLE",
            "START TRANSACTION READ ONLY",
            "ROLLBACK TO SAVEPOINT a",
            "PREPARE purge AS DELETE FROM orders",
            "FETCH 10 FROM found",
        ],
    );
    assert_told_apart(
        &[Cockroach],
        &[
            "UPSERT INTO orders VALUES (1)",
            "SELECT * FROM [DELETE FROM orders RETURNING id]",
            "WITH new AS (UPSERT INTO orders VALUES (1) RETURNING id) SELECT * FROM new",
            "SET CLUSTER SETTING sql.defaults.distsql = 'off'",
            "CANCEL QUERY '15'",
        ],
        &[
            "SELECT * FROM [SHOW TABLES]",
            "SELECT ARRAY[1, 2], IF(id > 1, 'a', 'b') FROM orders",
            "USE shop",
            "SHOW JOBS",
        ],
    );
    assert_told_apart(
        &[Redshift],
        &["UNLOAD ('SELECT 1') TO 's3://bucket'"],
        &[
            "SET query_group TO 'reports'",
            "SELECT id FROM orders QUALIFY (row_number() OVER (ORDER BY id)) = 1 MINUS (SELECT 1)",
        ],
    );
    assert_told_apart(
        &[Mysql],
        &[
            "REPLACE INTO orders VALUES (1)",
            "SELECT * FROM orders INTO OUTFILE '/tmp/orders'",
            "SELECT close_month(2026)",
            "SET @done = close_month(2026)",
            r"SET @'it\'s' = close_month(2026)",
            "SELECT shop.refresh()",
            "SET GLOBAL max_connections = 10",
            "SET /*!50000 GLOBAL */ max_connections = 10",
            "SET @@global.max_connections = 10",
            "SET PERSIST max_connections = 10",
            "SET PASSWORD = 'secret'",
            "SET STATEMENT max_statement_time = 1 FOR DELETE FROM orders",
            "START REPLICA",
            "BEGIN NOT ATOMIC DELETE FROM orders; END",
            "DESCRIBE ANALYZE DELETE a FROM orders a JOIN orders b ON a.id = b.id",
            "LOCK TABLES orders WRITE",
            "KILL 7",
            "FLUSH TABLES",
            "CALL close_month(2026)",
        ],
        &[
            "SELECT DATE_FORMAT(NOW(), '%Y'), CAST(total AS DECIMAL(8, 2)), IF(total > 1, 'a', 'b') FROM orders",
            "SELECT * FROM orders WHERE MATCH (note) AGAINST ('gift')",
            "SET NAMES utf8mb4",
            "SET @from = DATE_SUB(NOW(), INTERVAL 1 DAY)",
            "SET SESSION sql_mode = ''",
            "USE shop",
            "SHOW CREATE TABLE orders",
            "DESC orders",
            "EXPLAIN UPDATE orders SET total = 0",
            "EXPLAIN ANALYZE SELECT * FROM orders",
            "START TRANSACTION",
            "BEGIN",
            "SELECT IF(id > 1, REPEAT(note, 2), INTERVAL(id, 1, 5)), CONVERT(id, CHAR(8)) FROM orders",
            "SELECT IF(IS_UUID(note), RIGHT(note, 1), LEFT(note, 1)) FROM orders PARTITION (p0) USE INDEX (by_id)",
            "SELECT ISNULL(id), DATABASE(), SCHEMA(), INSERT(note, 1, 1, 'a'), TRUNCATE(total, 1), DEFAULT(total) FROM orders",
        ],
    );
    assert_told_apart(
        &[SqlServer],
        &[
            "SELECT 1 DELETE FROM orders",
            "MERGE orders USING new ON orders.id = new.id WHEN MATCHED THEN DELETE;",
            "IF 1 = 1 UPDATE orders SET total = 0",
            "SELECT * INTO copied FROM orders",
            "SELECT NEXT VALUE FOR order_ids",
            "SELECT * FROM orders WITH (XLOCK)",
            "SELECT * FROM OPENQUERY(other, 'DELETE FROM orders')",
            "EXEC close_month 2026",
            "close_month 2026",
            "[dbo].[close_month] 2026",
            "apply 2026",
            "partition.switch_out 5",
            "\"dbo\".close_month 2026",
            "WAITFOR (RECEIVE * FROM jobs)",
        ],
        &[
            "SELECT TOP (5) * FROM dbo.orders WITH (NOLOCK)",
            "DECLARE @id int = 1\nSELECT * FROM orders WHERE id = @id",
            "EXEC sp_help 'orders'",
            "SELECT dbo.total_of(1)",
            "PRINT 'a'",
            "WHILE 1 = 0 BREAK",
            "RAISERROR ('a', 1, 1)",
            "OPEN found",
            "THROW",
            "GO",
            "BEGIN TRANSACTION",
            "SAVE TRANSACTION a",
            "SET NOCOUNT ON",
            "USE shop",
        ],
    );
    assert_told_apart(
        &[Sqlite],
        &[
            "REPLACE INTO orders VALUES (1)",
            "PRAGMA user_version = 5",
            "PRAGMA main.journal_mode(WAL)",
            "PRAGMA optimize",
            "VACUUM",
            "REINDEX",
        ],
        &[
            "PRAGMA user_version",
            "PRAGMA main.table_info('orders')",
            "PRAGMA foreign_keys = ON",
            "SELECT * FROM pragma_table_info('orders')",
            "EXPLAIN QUERY PLAN DELETE FROM orders",
            "ATTACH 'other.db' AS other",
            "BEGIN IMMEDIATE",
        ],
    );
    assert_told_apart(
        &[Redis],
        &[
            "SET greeting hello",
            "del greeting",
            "GET a\nFLUSHALL",
            "EVAL \"return 1\" 0",
            "CONFIG SET maxmemory 1",
            "JSON.NEW a",
        ],
        &[
            "GET greeting",
            "hgetall user:1",
            "SCAN 0 MATCH user:*",
            "INFO memory",
            "SELECT 3",
            "MULTI",
            "CONFIG GET maxmemory",
        ],
    );
    assert_told_apart(
        &[MongoDb],
        &[
            "db.orders.updateOne({_id: 1}, {$set: {total: 0}})",
            "db.orders.aggregate([{$match: {}}, {$out: 'copied'}])",
            "db.orders.drop()",
            "db.runCommand({delete: 'orders', deletes: [{q: {}, limit: 0}]})",
            "db.orders.find()\ndb.orders.deleteMany({})",
        ],
        &[
            "db.orders.find({status: 'deleteMany'}).sort({at: -1}).limit(5)",
            "db.orders.aggregate([{$group: {_id: '$status'}}])",
            "db.runCommand({ping: 1})",
            "db.adminCommand({listDatabases: 1})",
            "rs.status()",
            "use shop",
            "show collections",
        ],
    );
    assert_told_apart(
        &[DynamoDb],
        &[
            "UPDATE \"orders\" SET total = 0 WHERE id = 1",
            "INSERT INTO \"orders\" VALUE {'id': 1}",
            "DELETE FROM \"orders\" WHERE id = 1",
        ],
        &["SELECT * FROM \"orders\" WHERE begins_with(id, 'a')"],
    );
}

#[test]
fn a_statement_of_a_script_ends_after_its_comment() {
    let statements = ["CREATE VIEW a AS SELECT 1 -- one".to_owned(), "CREATE VIEW b AS SELECT 2".to_owned()];
    let script = as_script(Engine::Sqlite, &statements);
    assert_eq!(script, "CREATE VIEW a AS SELECT 1 -- one\n;\n\nCREATE VIEW b AS SELECT 2;\n");
}
