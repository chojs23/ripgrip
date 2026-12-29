# Database Explorer
The tree on the left has all your databases, with their tables, columns, keys, indexes and routines.

![A table with its columns in the explorer](explorer)

## Open things
key: explorer

Double-click a table for its data, or press {=enter}. {=shift-enter} opens it beside the current tab. {explorer.ddl} shows
the SQL that creates it.

Right-click for everything else. The menu also shows the shortcuts.

![The context menu of a table](table-menu)

**New Statement** starts a `SELECT`, `INSERT` or `UPDATE` with all columns filled in. You can also drag tables and
columns into a console. With several of them selected, they come as a list.

## Filter
key: explorer.filter

{explorer.filter} goes to the filter. The tree then shows only what fits, with the found letters marked.

![The filter with the text cust](explorer-filter)

Or just start typing while the tree has the focus. That only jumps to the next line that fits.

## Choose databases and schemas #choose-schemas
where: Right-click > Choose Schemas

Next to a database it says how many of its schemas are shown, for example “3 of 6”. Click it for the list. The system's own
schemas, such as `pg_catalog`, `mysql` or `sys`, are in there too, but not ticked.

![The list of schemas of a database](schemas)

What you hide here is also hidden in [Go to](search#go-to). Completion still knows it.

## View options

The eye at the top changes how the tree looks: folders for tables and columns, empty folders, types and comments, and
whether columns are sorted by name.

## Refresh
key: reload

ripgrip reads the structure once and sees its own changes. If somebody else has changed something, press {reload} while the
explorer has the focus.
