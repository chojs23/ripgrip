# Confirming and undoing changes

## Read-only and confirmation #ask
where: Data source > Options

**Read-only** blocks all changes. **Ask before changes** shows each change and runs it only after you confirm. Pressing
{=enter} does not run it.

![The question before an UPDATE](ask)

We recommend turning on one of these options for production databases.

## Warnings before risky statements #risky
menu: ripgrip > Settings

ripgrip always asks before it runs these statements:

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

When you run an `UPDATE` or `DELETE` statement, ripgrip keeps the old rows for 7 days. Choose the statement in the list, check
the rows and undo the change.

![Three rows of an UPDATE that would get their old city back](undo)

Rows that have changed again since then are not restored unless you tick the option for them.

: You can undo single statements on tables with a primary key, up to 10,000 rows or 32 MB. You cannot undo `TRUNCATE`, `DROP`
and rows that were deleted through a foreign key. If the old rows could not be kept, the output shows a message.

The old rows are saved in a file on your computer that only you can read. If you clear **Keep old rows for undo** in the
settings, the saved rows are deleted.
