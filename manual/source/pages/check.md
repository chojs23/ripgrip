# Database check
Looks for common problems in the structure, with the statement that fixes each one.

where: Right-click a data source or database > Check Database
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

![Two foreign keys without an index](checkup)

| List | What is wrong |
| --- | --- |
| **Missing Indexes** | A foreign key has no index, so deletes and joins read the whole table |
| **Unused Indexes** | An index costs time on each write, but no query has used it |
| **Duplicates** | Another index starts with the same columns |
| **No Primary Key** | Nothing tells the rows apart |

Select a line and click **Create Index…** or **Drop Index…**. You see the SQL before it runs. With **Do not block
writing**, others can go on with their work in the meantime.

: Whether an index is used is counted since the last restart of the server, and separately on each replica. Wait
for a typical month before you drop one.
