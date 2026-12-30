# Editing data

You can edit data directly in tables and query results. Your changes are not saved in the database until you submit them.

![A changed, a deleted and a new row](edit-pending)

Changed cells are displayed in blue, deleted rows in gray and new rows in green.

## Edit cells #cells

Double-click a cell, or select it and press {=enter}. Enter a value and press {=tab} to move to the next cell. If you select several cells and type a value, it is entered in all selected cells.

You can also select cells or rows and use the following shortcuts:

| | |
| --- | --- |
| {data.null} | Set to NULL |
| {data.default} | Set to the default value of the column |
| {data.choose} | Select from a list (foreign keys, enums, booleans) |
| {data.sql} | Enter an SQL expression such as `now()` |
| {data.clone} | Clone the row |
| {data.delete} | Delete the selected rows |
| {=secondary-z} | Undo the last change |

Right-click a cell to generate a UUID, save the value to a file or load a value from a file.

## Paste from a spreadsheet #paste

You can paste cells that you have copied in Excel or a similar program. Select the first cell of the target range and press {=secondary-v}. If there are not enough rows, new rows are added.

## Submit changes #submit
key: run

1. Click **Preview Pending Changes** and check the SQL.
2. Click the green arrow or press {run}.

All changes are saved in a single transaction.

![The statements for the changes above](edit-preview)

If another user has changed the same cell since you loaded the data, you are asked which value to save.

![A cell with two new values](edit-newer)

To discard all changes that you have not submitted, click **Revert Changes**.

## Limits

You cannot edit the following data:

- Views
- Results that read from several tables
- Results that do not include the primary key of the table
- Computed columns

In a table without a primary key, you cannot edit rows that have the same values in all columns as another row.
