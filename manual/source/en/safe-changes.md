# Confirming and undoing changes

## Read-only and confirmation #ask
where: Data source > Options

To prevent accidental changes, you can set the following options for a data source. We recommend that you turn on one of them for production databases.

- **Read-only** blocks all changes.
- **Ask before changes** displays each change and runs it only after you confirm it.

![The question before an UPDATE](ask)

To run the statement, click **Run**. **Cancel** is selected by default so that you do not run it by accident.

## Warnings before risky statements #risky
menu: ripgrip > Settings

Regardless of the options of the data source, a confirmation window is displayed before the following statements are run:

- `UPDATE` and `DELETE` without `WHERE`
- Statements that delete data, such as `DROP` and `TRUNCATE`
- Structure changes that lock a large table

![The question before a table is dropped](risk)

Hover over **?** to see details and alternatives such as `CREATE INDEX CONCURRENTLY`. If you do not want to see these warnings, clear **Ask before risky schema changes** in the settings.

: Warnings about locks are only displayed for PostgreSQL, MySQL and SQL Server. For other databases, warnings are only displayed if data would be deleted. No warnings are displayed when you run a whole `.sql` file.

## Undo executed changes #undo
menu: Run > Undo Executed Changes
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

You can undo `UPDATE` and `DELETE` statements that have already been run. The previous rows are kept for 7 days. Select the statement in the list, check the rows and undo the change.

![Three rows of an UPDATE that would get their old city back](undo)

Rows that have been changed again since then are not restored. To restore them as well, select the corresponding option.

: Only single statements on tables with a primary key can be undone. Up to 10,000 rows or 32 MB are kept. `TRUNCATE`, `DROP` and rows that were deleted through a foreign key cannot be undone. If the previous rows could not be kept, a message is displayed in the output.

The previous rows are stored in a file on your computer that only you can read. If you clear **Keep old rows for undo** in the settings, the stored rows are deleted.
