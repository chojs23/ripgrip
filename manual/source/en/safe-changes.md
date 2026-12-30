# Confirming and undoing changes

## Read-only and confirmation #ask
where: Data source > Options

**Read-only** blocks all changes. **Ask before changes** shows each change and runs it only after you confirm. Pressing
{=enter} does not run it.

![The question before an UPDATE](ask)

We recommend turning on one of these options for production databases.

## Warnings before risky statements #risky
menu: ripgrip > Settings

ripgrip asks before it runs these statements, whatever you have set for the data source:

- `UPDATE` and `DELETE` without `WHERE`
- statements that delete data, such as `DROP` and `TRUNCATE`
- structure changes that lock a large table

![The question before a table is dropped](risk)

Hover over **?** to see the details and alternatives such as `CREATE INDEX CONCURRENTLY`. To turn off the warnings, clear **Ask
before risky schema changes** in the settings.

: Lock warnings are available for PostgreSQL, MySQL and SQL Server. For other databases, ripgrip only warns about data loss.
There are no warnings when you run a whole `.sql` file.

## Undo executed changes #undo
menu: Run > Undo Executed Changes
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

ripgrip keeps the old rows of an `UPDATE` or `DELETE` statement for 7 days. Choose the statement in the list, check
the rows and undo the change.

![Three rows of an UPDATE that would get their old city back](undo)

ripgrip does not restore rows that have changed again since then, unless you tick the option for them.

: You can undo single statements on tables with a primary key, up to 10,000 rows or 32 MB. You cannot undo `TRUNCATE`, `DROP` or the deletion of rows through a foreign key. If ripgrip could not keep the old rows, you see a message in the output.

ripgrip saves the old rows in a file on your computer that only you can read. It deletes them if you clear **Keep old rows for undo** in the settings.
