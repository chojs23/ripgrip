# Database Explorer

The explorer displays the tables, columns, keys, indexes and routines of your data sources as a tree.

![A table with its columns in the explorer](explorer)

## Open objects
key: explorer

To view the data of a table, double-click the table or press {=enter}. To open it beside the current tab, press {=shift-enter}. To view the SQL that creates the table (DDL), press {explorer.ddl}.

Right-click a table to see the other commands that are available for it.

![The context menu of a table](table-menu)

With **New Statement**, you can create a `SELECT`, `INSERT` or `UPDATE` statement that contains all columns. If you drag a table or column into a console, its name is inserted.

## Filter
key: explorer.filter

You can filter the tree by name to show only the items you need. Press {explorer.filter} and type part of a name.

![The filter with the text cust](explorer-filter)

You can also find an item without filtering the tree. Click the tree and type a name to select the next matching item.

## Choose databases and schemas #choose-schemas
where: Right-click > Choose Schemas

You can choose which schemas are displayed in the explorer. Click the number beside the name of a database and select the schemas to show. For example, “3 of 6” means that 3 of the 6 schemas are displayed.

![The list of schemas of a database](schemas)

System schemas such as `pg_catalog`, `mysql` and `sys` are hidden by default. If you need them, select them in the list.

Hidden schemas are also excluded from the results of [Go to](search#go-to). They are still included in code completion.

## View options

Click the eye button to change the following options:

- Group tables and columns in folders
- Show empty folders
- Show types and comments
- Sort columns by name

## Refresh
key: reload

The structure of a database is loaded when you first connect to it. If you change the structure in ripgrip, the explorer is updated as well. If the structure was changed in another program, click the explorer and press {reload} to refresh it.
