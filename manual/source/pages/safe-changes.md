# Safe changes
What keeps you from changing the wrong thing, and what helps if it happens anyway.

## Read-only and questions #ask
where: Data source > Options

**Read-only** lets nothing through. **Ask before changes** shows what is about to happen, and {=enter} doesn't confirm it by accident.

![The question before an UPDATE](ask)

For a production database, one of the two is worth it.

## Warnings before risky statements #risky
menu: ripgrip > Settings

Whatever the data source, ripgrip asks before it runs:

- an `UPDATE` or `DELETE` without `WHERE`
- a statement that loses data, such as `DROP` or `TRUNCATE`
- a change of the structure that would block a large table for others

![The question before a table is dropped](risk)

The **?** says more, for example that `CREATE INDEX CONCURRENTLY` would not block anybody.
You can turn this off with **Ask before risky schema changes** in the settings.

: The locks are known for PostgreSQL, MySQL and SQL Server. For the others you only get warnings about lost data. A `.sql` file that runs as a whole doesn't ask.

## Undo a change that already ran #undo
menu: Run > Undo Executed Changes
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

When you run an `UPDATE` or `DELETE`, ripgrip keeps the old rows for 7 days. Choose the statement from the list, look at the
rows, and put them back.

![Three rows of an UPDATE that would get their old city back](undo)

If a row has changed again since then, ripgrip tells you and leaves it out, unless you tick it.

: This works for single statements on tables with a primary key, up to 10,000 rows or 32 MB. Not for `TRUNCATE`, `DROP` and rows that
a foreign key deletes along. The output says so when rows are not kept.

The old rows are in a file on your computer that only you can read. **Keep old rows for undo** in the settings turns this off and
deletes them.
