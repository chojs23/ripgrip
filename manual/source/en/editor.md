# SQL editor

## Completion
key: editor.complete

Suggestions are displayed as you type. Select an item with the arrow keys or {=ctrl-n} and {=ctrl-p}, and press {=enter} or {=tab} to insert it.

![Suggested joins after JOIN](completion)

In addition to table names, column names and keywords, the following items can be completed:

- Complete join clauses based on foreign keys
- After an alias and a dot: all columns
- After `INSERT INTO customers`: all values of a row
- After `USE`: database names

## Templates
menu: Code > Statement Templates

With templates, you can insert frequently used SQL by typing a short name. For example, type `sel` and select it from the list to insert `SELECT * FROM`. If the template contains placeholders, press {=tab} to move to the next one.

![The list of templates](templates)

You can also create your own templates.

1. Select the SQL that you want to use as a template.
2. Select **Save as Template…** from the **Code** menu.
3. Write placeholders in the format `${name}`. `${selected}` is replaced with the text that is selected when you use the template.

Some templates are typed after the name of a table or column, separated by a dot. For example, `orders.from` is replaced with `SELECT * FROM orders`, and `total.between` with a condition on the column `total`.

| After | Templates |
| --- | --- |
| a table | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| a column | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## Checks and fixes #checks
key: editor.changes editor.next-problem

Problems in your SQL are underlined. There are 38 checks, for example for names that do not exist, for `= NULL` and for `DELETE` without `WHERE`.

- To see the available fixes, press {editor.changes}.
- To go to the next problem, press {editor.next-problem}.

![A wrong name, and the suggestion to change it](editor-fixes)

You can also press {editor.changes} to change SQL that has no problems, for example:

- Replace `*` with the names of all columns
- Move a subquery to `WITH`
- Combine several `OR` conditions into `IN`

You can turn off individual checks in **Settings** > **SQL Checks**. The problems of the open tab are listed in the **Problems** panel.

## Information and navigation #look-up
key: editor.describe editor.definition

Hover over a name to see the columns of a table, the type of a column or the arguments of a function. You can use the following shortcuts for the name at the caret:

- {editor.describe}: show information
- {editor.definition}: go to the definition
- {editor.data}: open the data of the table
- {editor.next-usage}: go to the next place where the name is used
- {editor.rename}: rename

Renaming changes all occurrences of an alias, column or table in the statement. The names in the database are not changed.

## Format SQL #format
menu: Code > Format SQL
key: editor.format

You can apply consistent line breaks and indentation to your SQL. If you have selected statements, only the selection is formatted. Otherwise, the whole text is formatted.

```sql
select id,total from orders where status='paid' and total>100
```

The SQL above is changed as follows:

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![The page SQL Format in the settings](settings-format)

You can change the format in **Settings** > **SQL Format**. There are 19 options, and an example shows the result of your settings.

## Editing shortcuts #lines

| | |
| --- | --- |
| {editor.duplicate} | Duplicate the line or selection |
| {editor.delete-line} | Delete the line |
| {editor.move-line-up} {editor.move-line-down} | Move the line up or down |
| {editor.comment} | Comment or uncomment the lines |
| {editor.next-occurrence} | Add the next occurrence of the word to the selection |
| {editor.columns} | Column selection |
| {editor.extend} {editor.shrink} | Extend or shrink the selection |
| {editor.surround} | Surround the selection, for example with `coalesce( )` or `CASE` |
| {paste-earlier} | Paste text that you copied earlier |

## Long scripts

In a script with many statements, press {editor.statements} to open a list of the statements. To go to the next statement, press {editor.next-statement}.

To fold a statement, click the arrow beside the line. Lines between `-- region` and `-- endregion` can be folded together.
