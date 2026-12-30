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
| **No Primary Key** | The table has no key that identifies its rows |

Select a line and click **Create Index…** or **Drop Index…**. ripgrip shows the SQL before it runs. If you tick **Do not block
writing**, others can write to the table while the statement runs.

: For **Unused Indexes**, the server counts from the date at the top right, for example “Since 2026-12-01”. MySQL, MariaDB and SQL Server start again after each restart. If the date is recent, the list can contain indexes that you need. Each replica counts its own usage.
