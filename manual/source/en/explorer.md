# Database Explorer

The explorer shows the tables, columns, keys, indexes and routines of each data source as a tree.

![A table with its columns in the explorer](explorer)

## Open objects
key: explorer

Double-click a table or press {=enter} to open its data. Press {=shift-enter} to open it beside the current tab, or
{explorer.ddl} to see the SQL that creates it.

All other commands are in the context menu.

![The context menu of a table](table-menu)

**New Statement** creates a `SELECT`, `INSERT` or `UPDATE` statement with all columns. You can also drag tables and columns
into a console to insert their names.

## Filter
key: explorer.filter

Press {explorer.filter} and type part of a name. The tree shows only the matching items.

![The filter with the text cust](explorer-filter)

If you type while the tree is focused, the selection moves to the next matching item without filtering the tree.

## Choose databases and schemas #choose-schemas
where: Right-click > Choose Schemas

The number beside a database, for example “3 of 6”, shows how many of its schemas are displayed. Click it to choose the
schemas. System schemas such as `pg_catalog`, `mysql` and `sys` are in the list, but they are not displayed by default.

![The list of schemas of a database](schemas)

Schemas that are not displayed are also left out of [Go to](search#go-to). Completion still includes them.

## View options

Click the eye button to show or hide the folders for tables and columns, empty folders, types and comments, or to sort
columns by name.

## Refresh
key: reload

ripgrip loads the structure once and updates it after changes that you make in ripgrip. To load changes made elsewhere, click the explorer and press
{reload}.
