# Tables and schemas

## Modify a table #modify
where: Right-click a table > Modify Table
key: explorer.modify

The dialog has separate tabs for columns, indexes and foreign keys. At the bottom, you see the SQL for the changes. To create
a table, right-click a schema and choose **New Table…**. The same dialog opens.

![A new column, and the statement that adds it](modify-table)

SQLite cannot change every part of an existing table. For such changes, ripgrip creates a new table, copies the rows and replaces
the old table.

## Rename, truncate and drop #drop
key: explorer.rename explorer.drop

ripgrip shows the SQL and asks before it runs. To drop several objects, select all of them first. ripgrip drops them in the order that the foreign keys require.

## Views and routines #routines

**New View in Console** opens a console with a statement that creates a view. **Call in Console** creates a statement that calls
the routine. ripgrip asks for the arguments when you run it.

To change a view or routine, press {explorer.ddl} to open its DDL and choose **DDL to Console**. Then edit and run the
statement.

## Changes to large tables #locks

ripgrip shows a [warning](safe-changes#risky) before it runs a change that would block other users.
