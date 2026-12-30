# SQL editor

## Completion
key: editor.complete

The list of suggestions opens as you type. Select a suggestion with the arrow keys or {=ctrl-n} and {=ctrl-p}, and press
{=enter} or {=tab} to insert it.

![Suggested joins after JOIN](completion)

In addition to names and keywords, the list contains:

- complete joins based on foreign keys
- all columns, after an alias and a dot
- a complete row, after `INSERT INTO customers`
- database names, after `USE`

## Templates
menu: Code > Statement Templates

A template inserts a piece of SQL when you type its name. For example, `sel` inserts `SELECT * FROM`. Press {=tab} to move
to the next placeholder.

![The list of templates](templates)

To create a template, select the SQL and choose **Save as Template…** from the **Code** menu. Write placeholders as `${name}`.
`${selected}` stands for the selected text.

You type some templates after a name. `orders.from` becomes `SELECT * FROM orders`, and `total.between` becomes a condition
on `total`.

| After | Templates |
| --- | --- |
| a table | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| a column | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## Checks and fixes #checks
key: editor.changes editor.next-problem

ripgrip underlines problems such as unknown names, `= NULL` and `DELETE` without `WHERE`. It has 38 checks. Press
{editor.changes} to see the fixes, or {editor.next-problem} to go to the next problem.

![A wrong name, and the suggestion to change it](editor-fixes)

{editor.changes} can also replace `*` with all columns, move a subquery to `WITH`, and combine several `OR` conditions into
`IN`.

You can turn off individual checks in **Settings** > **SQL Checks**. The **Problems** panel lists the problems of the open tab.

## Information and navigation #look-up
key: editor.describe editor.definition

Hover over a name or press {editor.describe} to see the columns of a table, the type of a column or the arguments of a
function. {editor.definition} goes to the definition, and {editor.data} opens the data of the table.

{editor.next-usage} goes to the next occurrence of the name. {editor.rename} renames an alias, column or table in the
statement. It does not change the database.

## Format SQL #format
menu: Code > Format SQL
key: editor.format

This formats the selected statements, or the whole text if you have not selected anything.

```sql
select id,total from orders where status='paid' and total>100
```

Result:

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![The page SQL Format in the settings](settings-format)

You can change the format in **Settings** > **SQL Format**. The page has 19 options and an example that shows their effect.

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
| {paste-earlier} | Paste from the clipboard history |

## Long scripts

{editor.statements} lists the statements of the script, and {editor.next-statement} goes to the next statement. To fold a
statement, click the arrow beside the line. You can fold the lines between `-- region` and `-- endregion` together.
