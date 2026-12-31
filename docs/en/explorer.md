# Database Explorer

The explorer displays the tables, columns, keys, indexes, triggers, routines and other objects of your data sources as a tree.

![A table with its columns in the explorer](explorer)

## Open objects
key: explorer

To view the data of a table, double-click the table or press {=enter}. To open it beside the current tab, press {=shift-enter}. To view the SQL that creates the table (DDL), press {explorer.ddl}.

Right-click a table to see the other commands that are available for it.

![The context menu of a table](table-menu)

With **New Statement**, you can create a `SELECT`, `INSERT` or `UPDATE` statement that contains all columns. If you drag a table or column into a console, its name is inserted. To copy the name of a table together with its schema, press {explorer.copy-full-name}.

## Filter
key: explorer.filter

Press {explorer.filter} and type part of a name, or only some of its letters. For example, `cstm` finds `customers`.

![The filter with the text cust](explorer-filter)

You can also find an item without filtering the tree. Click the tree and type a name to select the next matching item.

## Choose databases and schemas #choose-schemas
where: Right-click > Choose Schemas

Click the number beside the name of a database and select the schemas to show.

![The list of schemas of a database](schemas)

System schemas such as `pg_catalog`, `mysql` and `sys` are hidden by default. If you need them, select them in the list.

To select schemas by name, enter a pattern such as `app_*, public` for **Schemas** on the [Options](data-sources#options) page of the data source.

Hidden schemas are not loaded, so their tables are not displayed in [Go to](search#go-to). Code completion only includes them in a console that uses the schema.

## View options

Click the eye button to change the following options:

- Group tables and columns in folders
- Show empty folders
- Show types and comments
- Sort columns by name

## Refresh
key: reload

The structure of a database is loaded when you first connect to it. If you change the structure in ripgrip, the explorer is updated as well. If the structure was changed in another program, click the explorer and press {reload} to refresh it. To refresh a single schema or table, right-click it and select **Refresh**.

If **names only** is displayed next to a schema, its columns are loaded table by table. To load all of them, right-click the schema and select **Load All Columns**.
