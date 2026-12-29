# SQL editor
Completion, checks and shortcuts for writing SQL. All of it knows the tables of your database and the dialect of your server.

## Completion
key: editor.complete

Suggestions come while you type. {=enter} or {=tab} takes one. Move with the arrows, or with {=ctrl-n} and {=ctrl-p}.

![Suggested joins after JOIN](completion)

Besides names and keywords, you get:

- whole joins, from the foreign keys
- all columns after an alias and a dot
- a complete row after `INSERT INTO customers`
- databases after `USE`

## Templates
menu: Code > Statement Templates

Type `sel` and take the suggestion for `SELECT * FROM`. {=tab} goes to the next gap.

![The list of templates](templates)

To make your own, select some SQL and choose **Save as Template…** in the menu **Code**. Gaps are written as `${name}`, and
`${selected}` is where the selected text goes.

Some templates work behind a name. They turn `orders.from` into `SELECT * FROM orders`, and `total.between` into a condition.

| Behind | Templates |
| --- | --- |
| a table | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| a column | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## Checks and fixes #checks
key: editor.changes editor.next-problem

A wavy line marks a problem: a name that doesn't exist, `= NULL`, a `DELETE` without `WHERE` and 35 more. {editor.changes}
shows what can be done about it. {editor.next-problem} goes to the next one.

![A wrong name, and the suggestion to change it](editor-fixes)

{editor.changes} also helps where nothing is wrong. It replaces `*` with all columns, moves a subquery to `WITH`, or
turns a row of `OR` into `IN`.

You can turn off single checks in **Settings** > **SQL Checks**. The panel **Problems** lists all of them for the open tab.

## Look up and go to #look-up
key: editor.describe editor.definition

Hover over a name, or press {editor.describe}, to see what it is: the columns of a table, the type of a column, the arguments of a
function. {editor.definition} goes to where it comes from. {editor.data} opens the data of the table.

{editor.next-usage} goes to the next place with the same name. {editor.rename} renames an alias, a column or a table everywhere in the
statement. The database itself is not changed.

## Format
menu: Code > Format SQL
key: editor.format

```sql
select id,total from orders where status='paid' and total>100
```

becomes

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![The page SQL Format in the settings](settings-format)

The settings have 19 options, with an example that changes as you try them.

## Edit faster #lines

| | |
| --- | --- |
| {editor.duplicate} | Duplicate the line or the selection |
| {editor.delete-line} | Delete the line |
| {editor.move-line-up} {editor.move-line-down} | Move the line |
| {editor.comment} | Turn the lines into a comment, or back |
| {editor.next-occurrence} | Select the next equal word, for several carets at once |
| {editor.columns} | Select a block of columns |
| {editor.extend} {editor.shrink} | Select more or less: word, condition, clause, statement |
| {editor.surround} | Put something around the selection, such as `coalesce( )` or `CASE` |
| {paste-earlier} | Paste something that you copied earlier |

## Long scripts

{editor.statements} lists all statements of the script. {editor.next-statement} goes to the next one. Click the arrow beside a line to fold it. Lines
between `-- region` and `-- endregion` fold together.
