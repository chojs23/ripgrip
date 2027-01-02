# SQL editor

## Completion
key: editor.complete

Suggestions are displayed as you type. Select an item with the arrow keys or {=ctrl-n} and {=ctrl-p}, and press {=enter} or {=tab} to insert it.

![Suggested joins after JOIN](completion)

In addition to table names, column names and keywords, the following items can be completed:

- Complete join clauses based on foreign keys
- After an alias and a dot: all columns
- After `INSERT INTO customers`: all values of a row
- After `SELECT` or `GROUP BY`: all columns at once
- After `USE`: database names
- After `::` and for new columns: data types

You can change the completion in **Settings** > **SQL Editor**, for example to add an alias to table names or to suggest only names from the current schema.

SQL in a string is colored and completed as well, for example after `EXECUTE` or `PREPARE … FROM`. For other strings, write `/* language=SQL */` in front of them.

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

Problems in your SQL are underlined, for example names that do not exist, `= NULL` and `DELETE` without `WHERE`.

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
- {editor.arguments}: show the arguments of a function
- {editor.definition}: go to the definition
- {editor.data}: open the data of the table
- {editor.next-usage}: go to the next place where the name is used
- {editor.usages}: find the name in all consoles and files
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

You can change the format in **Settings** > **SQL Format**.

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

## Macros #macros
menu: Edit > Macros

You can record keystrokes in the editor and play them again.

1. Select **Macros** > **Start or Stop Recording a Macro**.
2. Edit the text with the keyboard.
3. Click **Recording Macro** in the status bar, and enter a name to save the macro.

To repeat the recording, select **Play Last Macro**. To run a saved macro, select **Play Macro…**.

## Vim mode #vim

To use the keys of Vim in the editor, select **Vim mode** in **Settings** > **SQL Editor**. The current mode is displayed in the status bar.

| | |
| --- | --- |
| `is` `as` | The SQL statement at the caret, for example `dis` or `yas` |
| `gc` | Comment or uncomment, for example `gcc` for a line |
| `gd` | Go to the definition |
| `/` `?` | Search forward or backward |
| `:s` `:%s` | Replace in the line or in the whole text |
| `:w` `:q` `:wq` | Save, close, or save and close the tab |

On Windows and Linux, `Ctrl+B`, `Ctrl+D`, `Ctrl+F`, `Ctrl+R`, `Ctrl+U` and `Ctrl+V` are keys of Vim in the normal and visual modes.

## Long scripts

In a script with many statements, press {editor.statements} to open a list of the statements. To go to the next statement, press {editor.next-statement}.

To fold a statement, click the arrow beside the line. Lines between `-- region` and `-- endregion` can be folded together.
