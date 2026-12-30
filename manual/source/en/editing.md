# Editing data

ripgrip saves your changes in the database when you submit them.

![A changed, a deleted and a new row](edit-pending)

Changed cells are blue, deleted rows are gray, and new rows are green.

## Edit cells #cells

Double-click a cell, or select it and press {=enter}. Press {=tab} to move to the next cell. If you select several cells and type a value, ripgrip enters it in all of them.

| | |
| --- | --- |
| {data.null} | Set to NULL |
| {data.default} | Set to the default value of the column |
| {data.choose} | Choose from a list, for foreign keys, enums and booleans |
| {data.sql} | Enter an SQL expression such as `now()` |
| {data.clone} | Clone the row |
| {data.delete} | Delete the selected rows |
| {=secondary-z} | Undo the last change |

With the context menu, you can generate a UUID, save a cell to a file or load it from a file.

## Paste from a spreadsheet #paste

Copy cells in Excel or another program and press {=secondary-v}. ripgrip fills the cells from the selected one on and adds new rows if there are not enough.

## Submit changes #submit
key: run

Click **Preview Pending Changes** to check the SQL. Click the green arrow or press {run} to submit the changes. ripgrip submits all changes in one transaction.

![The statements for the changes above](edit-preview)

If someone else has changed the same cell since you loaded it, ripgrip asks which value to keep.

![A cell with two new values](edit-newer)

**Revert Changes** discards all changes that you have not submitted.

## Limits

You cannot edit:

- views, and results that read from several tables
- results without the primary key of the table
- computed columns

You can edit a table without a primary key if ripgrip can distinguish its rows.
