# Database check

where: Right-click a data source or database > Check Database
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

The check finds common problems with indexes and keys and creates the SQL to fix them.

![Two foreign keys without an index](checkup)

| List | Problem |
| --- | --- |
| **Missing Indexes** | A foreign key has no index, so deletes and joins read the whole table |
| **Unused Indexes** | The index makes writing slower, but no query uses it |
| **Duplicates** | Another index starts with the same columns |
| **No Primary Key** | The rows of the table cannot be identified |

Select a line and click **Create Index…** or **Drop Index…**. ripgrip shows the SQL before it runs. If you tick **Do not block
writing**, others can write to the table while the statement runs.

: Index usage is counted from the last restart of the server, and separately on each replica. If the server was restarted
recently, an index that is needed can be listed as unused.
