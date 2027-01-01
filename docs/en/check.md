# Database check

where: Right-click a data source or database > Check Database
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, Oracle, SQLite

You can find common problems with indexes and keys, and create the SQL to fix them.

![Two foreign keys without an index](checkup)

| List | Problem |
| --- | --- |
| **Missing Indexes** | A foreign key has no index. Deletes and joins read the whole table |
| **Unused Indexes** | No query uses the index. It only slows down writing |
| **Duplicates** | Another index starts with the same columns |
| **No Primary Key** | The table has no key that identifies its rows |

Select an item and click **Create Index…** or **Drop Index…** to see the SQL that will be run. If you select **Do not block writing**, other users can write to the table while the statement is running.

: The list **Unused Indexes** is based on the usage statistics of the server. The date at the top right, for example “Since 2026-12-01”, is the date on which the server started counting. If this date is recent, the list can contain indexes that are needed. On MySQL, MariaDB and SQL Server, the statistics are reset each time the server is restarted. The usage on replicas is counted separately.
