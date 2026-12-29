# Tables and schemas
Create and change the structure in a dialog, and see the SQL before it runs.

## Change a table #modify
where: Right-click a table > Modify Table
key: explorer.modify

Columns, indexes and foreign keys each have a tab. The SQL at the bottom always shows the difference to the table as it is now.
**New Table…** in the menu of a schema opens the same dialog.

![A new column, and the statement that adds it](modify-table)

SQLite can't change every part of a table. Where it can't, ripgrip creates a new table, copies the rows and
swaps the two.

## Rename, empty and drop #drop
key: explorer.rename explorer.drop

These show their SQL too, and ask before they run. To drop several objects, select them first. ripgrip finds an order that
the foreign keys allow.

## Views and routines #routines

**New View in Console** starts a console with a template. **Call in Console** writes the call of a routine, and asks for its arguments when you run it.

To change a view or routine, open its DDL with {explorer.ddl}, choose **DDL to Console** and run the new version.

## Before a large table is changed #locks

If a change would keep others waiting, ripgrip [asks first](safe-changes#risky).
