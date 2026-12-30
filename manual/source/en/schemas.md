# Tables and schemas

## Modify a table #modify
where: Right-click a table > Modify Table
key: explorer.modify

You can change the structure of a table without writing SQL. Make your changes on the tabs for columns, indexes and foreign keys. The SQL that will be run is displayed at the bottom.

![A new column, and the statement that adds it](modify-table)

To create a table, right-click a schema and select **New Table…**. The same window opens as for modifying a table.

SQLite cannot change some parts of an existing table directly. In this case, ripgrip creates a new table with the changes, copies the data and replaces the old table with it.

## Rename, truncate and drop #drop
key: explorer.rename explorer.drop

When you rename, truncate or drop an object, a confirmation window with the SQL is displayed first.

You can also select several objects and drop them together. They are dropped in the order that the foreign keys require.

## Views and routines #routines

Views and routines are written as SQL in a console. Right-click them in the explorer to use the following commands:

- **New View in Console** inserts a statement that creates a view into a console.
- **Call in Console** inserts a statement that calls the routine into a console. You enter the arguments when you run it.

To change an existing view or routine, press {explorer.ddl} to open its DDL and select **DDL to Console**. Edit the SQL in the console and run it.

## Changes to large tables #locks

When you change the structure of a large table, other users might not be able to use the table until the change is complete. A [warning](safe-changes#risky) is displayed before such a change is run.
